use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures::future::join_all;

use super::source_health;
use super::stream::{LanguageTag, ProviderCapability, StreamCandidate};

pub mod active_sources;
pub mod allanime;
pub mod providers;

pub type ResolveFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<StreamCandidate>, Box<dyn Error + Send + Sync>>> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct ProviderManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub capability: ProviderCapability,
    pub languages: Vec<LanguageTag>,
    /// Smaller values are tried first.
    pub priority: u16,
    pub timeout: Duration,
    pub allowed_media_hosts: Vec<&'static str>,
}

impl ProviderManifest {
    pub fn validate(&self) -> Result<(), ProviderGateError> {
        if self.id.is_empty()
            || !self
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(ProviderGateError::Manifest("provider id must use lowercase kebab-case".to_string()));
        }
        if self.name.trim().is_empty() {
            return Err(ProviderGateError::Manifest("provider name is empty".to_string()));
        }
        if self.languages.is_empty() {
            return Err(ProviderGateError::Manifest("provider must declare at least one BCP-47 language".to_string()));
        }
        for language in &self.languages {
            LanguageTag::parse(language.as_str()).map_err(ProviderGateError::Manifest)?;
        }
        if self.timeout.is_zero() || self.timeout > Duration::from_secs(30) {
            return Err(ProviderGateError::Manifest("provider timeout must be between 1 ms and 30 s".to_string()));
        }
        if self.capability == ProviderCapability::Playable && self.allowed_media_hosts.is_empty() {
            return Err(ProviderGateError::Manifest("playable provider must allow at least one media host".to_string()));
        }
        Ok(())
    }

    pub fn validate_candidate(&self, candidate: &StreamCandidate) -> Result<(), ProviderGateError> {
        if self.capability != ProviderCapability::Playable {
            return Err(ProviderGateError::Candidate("catalog-only/external provider cannot emit playback media".to_string()));
        }
        if candidate.provider != self.id {
            return Err(ProviderGateError::Candidate(format!(
                "candidate provider {} does not match manifest {}",
                candidate.provider, self.id
            )));
        }
        if candidate.url.scheme() != "https" {
            return Err(ProviderGateError::Candidate("network streams must use verified HTTPS".to_string()));
        }
        if !candidate.url.username().is_empty() || candidate.url.password().is_some() {
            return Err(ProviderGateError::Candidate("credentials are not allowed inside stream URLs".to_string()));
        }
        if !candidate.is_directly_playable() || candidate.quality.as_deref() == Some("iframe") {
            return Err(ProviderGateError::Candidate("candidate is expired, indirect or not playable".to_string()));
        }
        let host = candidate
            .url
            .host_str()
            .ok_or_else(|| ProviderGateError::Candidate("stream URL has no host".to_string()))?;
        if candidate.host != host {
            return Err(ProviderGateError::Candidate("declared host does not match stream URL".to_string()));
        }
        if !self.allowed_media_hosts.iter().any(|allowed| host_matches(host, allowed)) {
            return Err(ProviderGateError::Candidate(format!("media host {host} is not allowed by provider manifest")));
        }
        for header in &candidate.headers {
            super::stream::HttpHeader::new(&header.name, &header.value).map_err(ProviderGateError::Candidate)?;
        }
        Ok(())
    }
}

fn host_matches(host: &str, allowed: &str) -> bool {
    host == allowed || host.strip_suffix(allowed).is_some_and(|prefix| prefix.ends_with('.'))
}

#[derive(Debug, Clone)]
pub struct ResolveRequest {
    pub title: String,
    pub season: Option<u32>,
    pub episode: String,
    pub preferred_audio: LanguageTag,
    /// `Some(true)` requires dub first, `Some(false)` requires sub first and
    /// `None` keeps the provider's automatic order.
    pub prefer_dub: Option<bool>,
}

pub trait PlaybackProvider: Send + Sync {
    fn manifest(&self) -> &ProviderManifest;
    fn resolve<'a>(&'a self, request: &'a ResolveRequest) -> ResolveFuture<'a>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderGateError {
    Manifest(String),
    Candidate(String),
    Duplicate(String),
}

impl fmt::Display for ProviderGateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest(message) => write!(formatter, "invalid provider manifest: {message}"),
            Self::Candidate(message) => write!(formatter, "stream rejected by provider gate: {message}"),
            Self::Duplicate(id) => write!(formatter, "provider {id} is already registered"),
        }
    }
}

impl Error for ProviderGateError {}

#[derive(Debug, Clone)]
pub struct ProviderFailure {
    pub provider: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct Resolution {
    pub candidates: Vec<StreamCandidate>,
    pub failures: Vec<ProviderFailure>,
}

#[derive(Default)]
pub struct ProviderRegistry {
    providers: Vec<Arc<dyn PlaybackProvider>>,
    ids: HashSet<&'static str>,
}

impl ProviderRegistry {
    pub fn register(&mut self, provider: Arc<dyn PlaybackProvider>) -> Result<(), ProviderGateError> {
        provider.manifest().validate()?;
        if !self.ids.insert(provider.manifest().id) {
            return Err(ProviderGateError::Duplicate(provider.manifest().id.to_string()));
        }
        self.providers.push(provider);
        self.providers.sort_by_key(|provider| provider.manifest().priority);
        Ok(())
    }

    pub fn manifests(&self) -> Vec<&ProviderManifest> {
        self.providers.iter().map(|provider| provider.manifest()).collect()
    }

    /// Resolves providers concurrently, then preserves manifest priority and
    /// applies runtime health ranking. A slow fallback cannot block a healthy
    /// primary beyond its own bounded timeout.
    pub async fn resolve(&self, request: &ResolveRequest) -> Resolution {
        let attempts = self.providers.iter().map(|provider| async move {
            let manifest = provider.manifest();
            let result = tokio::time::timeout(manifest.timeout, provider.resolve(request)).await;
            (manifest, result)
        });

        let mut resolution = Resolution::default();
        for (manifest, result) in join_all(attempts).await {
            match result {
                Ok(Ok(candidates)) => {
                    for candidate in candidates {
                        match manifest.validate_candidate(&candidate) {
                            Ok(()) => resolution.candidates.push(candidate),
                            Err(error) => resolution.failures.push(ProviderFailure {
                                provider: manifest.id.to_string(),
                                reason: error.to_string(),
                            }),
                        }
                    }
                },
                Ok(Err(error)) => resolution.failures.push(ProviderFailure {
                    provider: manifest.id.to_string(),
                    reason: error.to_string(),
                }),
                Err(_) => resolution.failures.push(ProviderFailure {
                    provider: manifest.id.to_string(),
                    reason: format!("timeout after {} ms", manifest.timeout.as_millis()),
                }),
            }
        }
        resolution.candidates = source_health::rank(resolution.candidates);
        resolution
    }
}

#[cfg(test)]
mod tests {
    use reqwest::Url;

    use super::*;

    fn manifest() -> ProviderManifest {
        ProviderManifest {
            id: "example-provider",
            name: "Example provider",
            capability: ProviderCapability::Playable,
            languages: vec![LanguageTag::parse("pt-BR").unwrap()],
            priority: 10,
            timeout: Duration::from_secs(2),
            allowed_media_hosts: vec!["media.example.test"],
        }
    }

    fn candidate(url: &str) -> StreamCandidate {
        let url = Url::parse(url).unwrap();
        StreamCandidate {
            provider: "example-provider".to_string(),
            host: url.host_str().unwrap().to_string(),
            url,
            quality: Some("1080p".to_string()),
            audio: vec![],
            subtitles: vec![],
            headers: vec![],
            expires_at: None,
        }
    }

    #[test]
    fn gate_accepts_allowlisted_https_media() {
        assert!(
            manifest()
                .validate_candidate(&candidate("https://cdn.media.example.test/episode.m3u8"))
                .is_ok()
        );
    }

    #[test]
    fn gate_rejects_http_iframe_and_unlisted_hosts() {
        assert!(
            manifest()
                .validate_candidate(&candidate("http://media.example.test/episode.m3u8"))
                .is_err()
        );
        let mut iframe = candidate("https://media.example.test/embed/1");
        iframe.quality = Some("iframe".to_string());
        assert!(manifest().validate_candidate(&iframe).is_err());
        assert!(manifest().validate_candidate(&candidate("https://evil.example/episode.m3u8")).is_err());
    }
}
