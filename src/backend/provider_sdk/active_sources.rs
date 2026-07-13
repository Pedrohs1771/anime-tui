use std::error::Error;
use std::time::Duration;

use reqwest::{Client, Url};
use scraper::{ElementRef, Html, Selector};

use super::providers::blogger::{BloggerResolver, find_blogger_embed};
use super::{PlaybackProvider, ProviderManifest, ResolveFuture, ResolveRequest};
use crate::backend::stream::{AudioTrack, HttpHeader, LanguageTag, ProviderCapability, StreamCandidate};
use crate::global::APP_USER_AGENT;

const ANITUBE_BASE: &str = "https://www.anitube.zip/";

#[derive(Debug, Clone, Copy)]
pub struct ActiveSourceDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub language: &'static str,
    pub capability: ProviderCapability,
    pub priority: u16,
}

/// Ordem importada de `providers_active`. A capacidade reflete o gate real:
/// somente mídia direta verificada entra no fallback automático.
pub const ACTIVE_SOURCES: [ActiveSourceDescriptor; 8] = [
    ActiveSourceDescriptor {
        id: "anitube",
        name: "AniTube",
        language: "pt-BR",
        capability: ProviderCapability::Playable,
        priority: 10,
    },
    ActiveSourceDescriptor {
        id: "betterflix",
        name: "Betterflix",
        language: "pt-BR",
        capability: ProviderCapability::CatalogOnly,
        priority: 20,
    },
    ActiveSourceDescriptor {
        id: "gogoanime",
        name: "Gogoanime",
        language: "en",
        capability: ProviderCapability::External,
        priority: 30,
    },
    ActiveSourceDescriptor {
        id: "goyabu",
        name: "Goyabu",
        language: "pt-BR",
        capability: ProviderCapability::Playable,
        priority: 40,
    },
    ActiveSourceDescriptor {
        id: "anroll",
        name: "Anroll",
        language: "pt-BR",
        capability: ProviderCapability::External,
        priority: 50,
    },
    ActiveSourceDescriptor {
        id: "anime-fire",
        name: "AnimeFire",
        language: "pt-BR",
        capability: ProviderCapability::Playable,
        priority: 60,
    },
    ActiveSourceDescriptor {
        id: "anime-world",
        name: "AnimeWorld",
        language: "it",
        capability: ProviderCapability::External,
        priority: 70,
    },
    ActiveSourceDescriptor {
        id: "animes-online",
        name: "AnimesOnlineCC",
        language: "pt-BR",
        capability: ProviderCapability::Playable,
        priority: 80,
    },
];

#[derive(Clone)]
pub struct AniTubeProvider {
    client: Client,
    manifest: ProviderManifest,
    blogger: BloggerResolver,
}

#[derive(Debug)]
struct SearchResult {
    title: String,
    url: Url,
}

impl AniTubeProvider {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent(APP_USER_AGENT.as_str())
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .pool_max_idle_per_host(8)
                .build()
                .expect("AniTube HTTP client configuration must be valid"),
            manifest: ProviderManifest {
                id: "anitube",
                name: "AniTube",
                capability: ProviderCapability::Playable,
                languages: vec![LanguageTag::parse("pt-BR").expect("static language is valid")],
                priority: 20,
                timeout: Duration::from_secs(12),
                allowed_media_hosts: vec!["anitube.zip", "imagesskill.com", "anivideo.net", "googlevideo.com"],
            },
            blogger: BloggerResolver::new(),
        }
    }

    async fn search(&self, title: &str) -> Result<Vec<SearchResult>, Box<dyn Error + Send + Sync>> {
        let html = self
            .client
            .get(ANITUBE_BASE)
            .query(&[("s", title)])
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let document = Html::parse_document(&html);
        let cards = selector(".aniItem, .post-item, article, .aniItemContainer");
        let links = selector("a");
        let images = selector("img");
        let titles = selector(".title, h2, h3, .aniItemTitulo");
        let base = Url::parse(ANITUBE_BASE)?;
        let mut results = document
            .select(&cards)
            .filter_map(|card| {
                let link = card.select(&links).next()?;
                let href = link.value().attr("href")?;
                let title = card
                    .select(&titles)
                    .next()
                    .map(element_text)
                    .filter(|title| !title.is_empty())
                    .or_else(|| card.select(&images).next()?.value().attr("alt").map(str::to_string))?;
                Some(SearchResult {
                    title,
                    url: base.join(href).ok()?,
                })
            })
            .collect::<Vec<_>>();
        results.sort_by_key(|result| title_rank(title, &result.title));
        results.dedup_by(|left, right| left.url == right.url);
        Ok(results)
    }

    async fn episode_url(&self, anime_url: &Url, episode: &str) -> Result<Url, Box<dyn Error + Send + Sync>> {
        let html = self.client.get(anime_url.clone()).send().await?.error_for_status()?.text().await?;
        let document = Html::parse_document(&html);
        let episode_links = selector(".pagAniListaContainer a, .targetClose a, a[href*='/video/']");
        document
            .select(&episode_links)
            .filter_map(|link| {
                let href = link.value().attr("href")?;
                let text = element_text(link);
                let number = last_number(&text).or_else(|| last_number(href))?;
                same_episode(&number, episode).then(|| anime_url.join(href).ok()).flatten()
            })
            .next()
            .ok_or_else(|| format!("AniTube does not list episode {episode}").into())
    }

    async fn stream_url(&self, episode_url: &Url) -> Result<Url, Box<dyn Error + Send + Sync>> {
        let html = self.client.get(episode_url.clone()).send().await?.error_for_status()?.text().await?;
        let document = Html::parse_document(&html);
        let iframe = selector("iframe");
        let video = selector("video source");
        let players = document
            .select(&video)
            .chain(document.select(&iframe))
            .filter_map(|node| node.value().attr("src"))
            .filter_map(|raw| episode_url.join(raw).ok())
            .collect::<Vec<_>>();
        for player in &players {
            if let Some(direct) = player
                .query_pairs()
                .find_map(|(key, value)| (key == "d").then_some(value.into_owned()))
                .and_then(|value| Url::parse(&value).ok())
            {
                return Ok(direct);
            }
        }
        players
            .into_iter()
            .find(is_media_url)
            .ok_or_else(|| "AniTube player did not expose direct HLS/MP4".into())
    }

    async fn playable_candidates(&self, player_url: Url) -> Result<Vec<StreamCandidate>, Box<dyn Error + Send + Sync>> {
        let player_host = player_url.host_str().unwrap_or_default();
        let is_wrapper_host = host_matches_local(player_host, "anitube.zip") || host_matches_local(player_host, "anivideo.net");
        if !is_wrapper_host && is_media_url(&player_url) {
            return self.direct_candidate(player_url);
        }

        let response = self.client.get(player_url.clone()).header("Referer", ANITUBE_BASE).send().await?;
        let final_url = response.url().clone();
        if !response.status().is_success() {
            return Err(format!("AniTube player {player_url} redirected to {final_url} with HTTP {}", response.status()).into());
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if content_type.starts_with("video/") || content_type.contains("mpegurl") || content_type.contains("dash+xml") {
            return self.direct_candidate(final_url);
        }

        let html = response.text().await?;
        if let Some(embed) = find_blogger_embed(&html) {
            return self
                .blogger
                .resolve(&embed, self.manifest.id)
                .await
                .map_err(|error| -> Box<dyn Error + Send + Sync> { error });
        }
        Err(format!("AniTube player {} did not resolve direct media", final_url).into())
    }

    fn direct_candidate(&self, url: Url) -> Result<Vec<StreamCandidate>, Box<dyn Error + Send + Sync>> {
        let host = url.host_str().ok_or("AniTube stream URL has no host")?.to_string();
        Ok(vec![StreamCandidate {
            provider: self.manifest.id.to_string(),
            host,
            url,
            quality: Some("HLS/MP4 auto".to_string()),
            audio: vec![AudioTrack {
                language: LanguageTag::parse("pt-BR").expect("static language is valid"),
                title: Some("Português (Brasil)".to_string()),
                url: None,
                headers: vec![],
            }],
            subtitles: vec![],
            headers: vec![HttpHeader::new("Referer", ANITUBE_BASE)?],
            expires_at: None,
        }])
    }

    async fn resolve_inner(&self, request: &ResolveRequest) -> Result<Vec<StreamCandidate>, Box<dyn Error + Send + Sync>> {
        let anime = self.search(&request.title).await?.into_iter().next().ok_or("AniTube title not found")?;
        let episode = self.episode_url(&anime.url, &request.episode).await?;
        let player = self.stream_url(&episode).await?;
        self.playable_candidates(player).await
    }
}

impl Default for AniTubeProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackProvider for AniTubeProvider {
    fn manifest(&self) -> &ProviderManifest {
        &self.manifest
    }

    fn resolve<'a>(&'a self, request: &'a ResolveRequest) -> ResolveFuture<'a> {
        Box::pin(async move { self.resolve_inner(request).await })
    }
}

fn selector(value: &str) -> Selector {
    Selector::parse(value).expect("static AniTube selector is valid")
}

fn element_text(element: ElementRef<'_>) -> String {
    element
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .map(|character| match character {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn title_rank(query: &str, candidate: &str) -> (u8, u8, usize) {
    let query = normalized(query);
    let candidate = normalized(candidate);
    let base = candidate
        .strip_suffix("dubladotodososepisodios")
        .or_else(|| candidate.strip_suffix("todososepisodios"))
        .unwrap_or(&candidate);
    let score = if base == query {
        0
    } else if base.starts_with(&query) {
        1
    } else if base.contains(&query) {
        2
    } else {
        3
    };
    let dubbed_penalty = u8::from(!candidate.contains("dublado"));
    (score, dubbed_penalty, candidate.len())
}

fn last_number(value: &str) -> Option<String> {
    value
        .split(|character: char| !character.is_ascii_digit() && character != '.')
        .rfind(|part| !part.is_empty())
        .map(str::to_string)
}

fn same_episode(left: &str, right: &str) -> bool {
    match (left.parse::<f64>(), right.parse::<f64>()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn is_media_url(url: &Url) -> bool {
    let value = url.as_str().to_ascii_lowercase();
    value.contains(".m3u8") || value.contains(".mp4")
}

fn host_matches_local(host: &str, expected: &str) -> bool {
    host == expected || host.strip_suffix(expected).is_some_and(|prefix| prefix.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_sources_keep_the_requested_order_and_capabilities() {
        assert_eq!(
            ["anitube", "betterflix", "gogoanime", "goyabu", "anroll", "anime-fire", "anime-world", "animes-online"],
            ACTIVE_SOURCES.map(|source| source.id)
        );
        assert_eq!(ProviderCapability::Playable, ACTIVE_SOURCES[0].capability);
        assert_eq!(ProviderCapability::Playable, ACTIVE_SOURCES[3].capability);
        assert_eq!(ProviderCapability::Playable, ACTIVE_SOURCES[7].capability);
    }

    #[test]
    fn exact_and_shorter_titles_rank_before_unrelated_seasons() {
        assert!(
            title_rank("Mob Psycho 100", "Mob Psycho 100 Dublado – Todos os Episódios")
                < title_rank("Mob Psycho 100", "Mob Psycho 100 III Dublado")
        );
    }

    #[tokio::test]
    #[ignore = "live AniTube + MPV probe"]
    async fn live_mob_psycho_resolves_direct_ptbr_hls() {
        let provider = AniTubeProvider::new();
        let request = ResolveRequest {
            title: "Mob Psycho 100".to_string(),
            season: None,
            episode: "1".to_string(),
            preferred_audio: LanguageTag::parse("pt-BR").unwrap(),
            prefer_dub: None,
        };
        let candidates = provider.resolve(&request).await.expect("AniTube should resolve Mob Psycho 100");
        let candidate = candidates.first().expect("AniTube should return direct media");
        provider
            .manifest()
            .validate_candidate(candidate)
            .unwrap_or_else(|error| panic!("candidate {} should pass provider gate: {error}", candidate.url));
        let mut command = tokio::process::Command::new("mpv");
        command.args(["--no-config", "--vo=null", "--ao=null", "--frames=1", "--ytdl=no"]);
        for header in &candidate.headers {
            command.arg(format!("--http-header-fields-append={}", header.as_mpv_value()));
        }
        let output = tokio::time::timeout(Duration::from_secs(25), command.arg("--").arg(candidate.url.as_str()).output())
            .await
            .expect("MPV probe timed out")
            .expect("MPV should start");
        assert!(
            output.status.success(),
            "MPV rejected AniTube: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
