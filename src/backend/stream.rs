use std::fmt;

use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};

/// Declares what a provider can actually do. Catalog-only providers must never
/// be offered to the player as if they had resolved a video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCapability {
    CatalogOnly,
    Playable,
    External,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LanguageTag(String);

impl LanguageTag {
    pub fn parse(value: impl Into<String>) -> Result<Self, String> {
        let value = value.into();
        let valid = !value.is_empty()
            && value.len() <= 35
            && value
                .split('-')
                .all(|part| !part.is_empty() && part.len() <= 8 && part.chars().all(|character| character.is_ascii_alphanumeric()));
        if !valid {
            return Err(format!("invalid BCP-47 language tag: {value}"));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LanguageTag {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

impl HttpHeader {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Result<Self, String> {
        let name = name.into();
        let value = value.into();
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') || value.contains(['\r', '\n'])
        {
            return Err("invalid HTTP header".to_string());
        }
        Ok(Self { name, value })
    }

    pub fn as_mpv_value(&self) -> String {
        format!("{}: {}", self.name, self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioTrack {
    pub language: LanguageTag,
    pub title: Option<String>,
    pub url: Option<Url>,
    #[serde(default)]
    pub headers: Vec<HttpHeader>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleTrack {
    pub language: LanguageTag,
    pub title: Option<String>,
    pub url: Url,
    pub default: bool,
    pub forced: bool,
    #[serde(default)]
    pub headers: Vec<HttpHeader>,
}

/// Fully resolved playback input. Every network requirement belongs to the
/// candidate instead of being hard-coded globally in the MPV launcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamCandidate {
    pub provider: String,
    pub host: String,
    pub url: Url,
    pub quality: Option<String>,
    #[serde(default)]
    pub audio: Vec<AudioTrack>,
    #[serde(default)]
    pub subtitles: Vec<SubtitleTrack>,
    #[serde(default)]
    pub headers: Vec<HttpHeader>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl StreamCandidate {
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|expiry| expiry <= now)
    }

    pub fn is_directly_playable(&self) -> bool {
        matches!(self.url.scheme(), "http" | "https" | "file") && !self.is_expired(Utc::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_accept_bcp47_and_reject_malformed_values() {
        assert_eq!("pt-BR", LanguageTag::parse("pt-BR").unwrap().as_str());
        assert_eq!("es-419", LanguageTag::parse("es-419").unwrap().as_str());
        assert!(LanguageTag::parse("pt_BR").is_err());
    }

    #[test]
    fn headers_reject_newline_injection() {
        assert!(HttpHeader::new("Referer", "https://example.test/").is_ok());
        assert!(HttpHeader::new("Referer", "ok\r\nX-Evil: yes").is_err());
    }
}
