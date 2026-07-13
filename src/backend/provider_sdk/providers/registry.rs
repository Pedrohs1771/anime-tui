use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::future::join_all;
use futures::stream::{FuturesUnordered, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::anime_fire::AnimeFireSource;
use super::anime_world::AnimeWorldSource;
use super::animes_online::AnimesOnlineSource;
use super::anitube::AniTubeSource;
use super::anroll::AnrollSource;
use super::betterflix::BetterflixSource;
use super::gogoanime::GogoanimeSource;
use super::goyabu::GoyabuSource;
use super::{CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceError, normalized, source_error, title_matches};
use crate::backend::source_health;
use crate::backend::stream::StreamCandidate;

pub const MESH_ANIME_PREFIX: &str = "source-mesh::";
pub const MESH_EPISODE_PREFIX: &str = "source-mesh-episode::";

type SearchCache = HashMap<(String, String), (Instant, Vec<UnifiedAnime>)>;
type DetailsCache = HashMap<String, (Instant, UnifiedDetails)>;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AnimeAlias {
    provider: String,
    id: String,
    title: String,
    cover: String,
    description: String,
}

impl From<SourceAnime> for AnimeAlias {
    fn from(value: SourceAnime) -> Self {
        Self {
            provider: value.provider,
            id: value.id,
            title: value.title,
            cover: value.cover,
            description: value.description,
        }
    }
}

impl From<AnimeAlias> for SourceAnime {
    fn from(value: AnimeAlias) -> Self {
        Self {
            provider: value.provider,
            id: value.id,
            title: value.title,
            cover: value.cover,
            description: value.description,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AnimeKey {
    title: String,
    aliases: Vec<AnimeAlias>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EpisodeAlias {
    provider: String,
    id: String,
    anime_id: String,
    anime_title: String,
    number: String,
    season: String,
    title: String,
}

impl From<SourceEpisode> for EpisodeAlias {
    fn from(value: SourceEpisode) -> Self {
        Self {
            provider: value.provider,
            id: value.id,
            anime_id: value.anime_id,
            anime_title: value.anime_title,
            number: value.number,
            season: value.season,
            title: value.title,
        }
    }
}

impl From<EpisodeAlias> for SourceEpisode {
    fn from(value: EpisodeAlias) -> Self {
        Self {
            provider: value.provider,
            id: value.id,
            anime_id: value.anime_id,
            anime_title: value.anime_title,
            number: value.number,
            season: value.season,
            title: value.title,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EpisodeKey {
    anime_title: String,
    number: String,
    season: String,
    aliases: Vec<EpisodeAlias>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedAnime {
    pub id: String,
    pub title: String,
    pub cover: String,
    pub description: String,
    pub providers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedEpisode {
    pub id: String,
    pub number: String,
    pub season: String,
    pub title: String,
    pub providers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedDetails {
    pub anime: UnifiedAnime,
    pub episodes: Vec<UnifiedEpisode>,
}

#[derive(Clone)]
pub struct SourceRegistry {
    sources: Arc<Vec<Arc<dyn CatalogSource>>>,
    search_cache: Arc<Mutex<SearchCache>>,
    details_cache: Arc<Mutex<DetailsCache>>,
}

impl Default for SourceRegistry {
    fn default() -> Self {
        Self::bundled()
    }
}

impl SourceRegistry {
    pub fn bundled() -> Self {
        let mut sources: Vec<Arc<dyn CatalogSource>> = vec![
            Arc::new(AniTubeSource::new()),
            Arc::new(BetterflixSource::new()),
            Arc::new(GogoanimeSource::new()),
            Arc::new(GoyabuSource::new()),
            Arc::new(AnrollSource::new()),
            Arc::new(AnimeFireSource::new()),
            Arc::new(AnimeWorldSource::new()),
            Arc::new(AnimesOnlineSource::new()),
        ];
        sources.sort_by_key(|source| source.manifest().priority);
        Self {
            sources: Arc::new(sources),
            search_cache: Arc::new(Mutex::new(HashMap::new())),
            details_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn manifests(&self) -> Vec<super::SourceManifest> {
        self.sources.iter().map(|source| source.manifest()).collect()
    }

    pub fn owns_anime_id(id: &str) -> bool {
        id.starts_with(MESH_ANIME_PREFIX)
    }

    pub fn owns_episode_id(id: &str) -> bool {
        id.starts_with(MESH_EPISODE_PREFIX)
    }

    pub fn episode_metadata(id: &str) -> Result<(String, String, String), SourceError> {
        let key: EpisodeKey = decode(MESH_EPISODE_PREFIX, id)?;
        Ok((key.number, key.season, key.anime_title))
    }

    pub async fn search(&self, query: &str, language: &str) -> Result<Vec<UnifiedAnime>, SourceError> {
        let cache_key = (normalized(query), language.to_string());
        if let Some((stored_at, results)) = self.search_cache.lock().await.get(&cache_key)
            && stored_at.elapsed() < Duration::from_secs(300)
        {
            return Ok(results.clone());
        }

        let attempts =
            self.sources
                .iter()
                .filter(|source| source.manifest().languages.contains(&language))
                .map(|source| async move {
                    let manifest = source.manifest();
                    let result = tokio::time::timeout(manifest.timeout, source.search(query)).await;
                    (manifest.priority, result)
                });
        let mut found = Vec::new();
        for (priority, result) in join_all(attempts).await {
            if let Ok(Ok(items)) = result {
                found.extend(
                    items
                        .into_iter()
                        .filter(|item| title_matches(query, &item.title))
                        .map(|item| (priority, item)),
                );
            }
        }
        found.sort_by_key(|(priority, _)| *priority);

        let mut groups: BTreeMap<String, Vec<SourceAnime>> = BTreeMap::new();
        for (_, anime) in found {
            let aliases = groups.entry(canonical_title_key(&anime.title)).or_default();
            if !aliases.iter().any(|alias| alias.provider == anime.provider && alias.id == anime.id) {
                aliases.push(anime);
            }
        }
        let mut unified = groups
            .into_values()
            .filter_map(|aliases| build_unified_anime(aliases).ok())
            .collect::<Vec<_>>();
        unified.sort_by_key(|anime| {
            let exact = canonical_title_key(&anime.title) != canonical_title_key(query);
            (exact, anime.title.len())
        });
        self.search_cache.lock().await.insert(cache_key, (Instant::now(), unified.clone()));
        Ok(unified)
    }

    pub async fn details(&self, anime_id: &str) -> Result<UnifiedDetails, SourceError> {
        if let Some((stored_at, details)) = self.details_cache.lock().await.get(anime_id)
            && stored_at.elapsed() < Duration::from_secs(600)
        {
            return Ok(details.clone());
        }

        let key: AnimeKey = decode(MESH_ANIME_PREFIX, anime_id)?;
        let attempts = key.aliases.iter().filter_map(|alias| {
            let source = self.source(&alias.provider)?;
            let anime = SourceAnime::from(alias.clone());
            Some(async move {
                tokio::time::timeout(source.manifest().timeout, source.details(&anime))
                    .await
                    .ok()
                    .and_then(Result::ok)
            })
        });
        let details = join_all(attempts).await.into_iter().flatten().collect::<Vec<_>>();
        if details.is_empty() {
            return Err(source_error(format!("nenhum provider retornou detalhes para {}", key.title)));
        }
        let details = merge_details(key, details)?;
        self.details_cache
            .lock()
            .await
            .insert(anime_id.to_string(), (Instant::now(), details.clone()));
        Ok(details)
    }

    pub async fn resolve_episode(&self, episode_id: &str) -> Result<Vec<StreamCandidate>, SourceError> {
        let key: EpisodeKey = decode(MESH_EPISODE_PREFIX, episode_id)?;
        let mut candidates = self.resolve_aliases(&key.aliases).await;
        if candidates.is_empty() {
            candidates = self.discover_fallbacks(&key).await;
        }
        let mut seen = HashSet::new();
        candidates.retain(|candidate| seen.insert(candidate.url.to_string()));
        let candidates = source_health::rank(candidates);
        if candidates.is_empty() {
            Err(source_error(format!("nenhuma fonte direta resolveu {} episódio {}", key.anime_title, key.number)))
        } else {
            Ok(candidates)
        }
    }

    async fn resolve_aliases(&self, aliases: &[EpisodeAlias]) -> Vec<StreamCandidate> {
        let mut attempts = aliases
            .iter()
            .filter_map(|alias| {
                let source = self.source(&alias.provider)?;
                let episode = SourceEpisode::from(alias.clone());
                Some(async move {
                    tokio::time::timeout(source.manifest().timeout, source.resolve(&episode))
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default()
                })
            })
            .collect::<FuturesUnordered<_>>();
        while let Some(candidates) = attempts.next().await {
            if !candidates.is_empty() {
                return candidates;
            }
        }
        Vec::new()
    }

    async fn discover_fallbacks(&self, key: &EpisodeKey) -> Vec<StreamCandidate> {
        let mut attempts = self
            .sources
            .iter()
            .map(|source| async move {
                let manifest = source.manifest();
                let result = tokio::time::timeout(manifest.timeout, source.search(&key.anime_title)).await.ok()?.ok()?;
                let anime = result
                    .into_iter()
                    .find(|anime| canonical_title_key(&anime.title) == canonical_title_key(&key.anime_title))?;
                let details = tokio::time::timeout(manifest.timeout, source.details(&anime)).await.ok()?.ok()?;
                let episode = details.episodes.into_iter().find(|episode| {
                    episode.number.parse::<f64>().ok() == key.number.parse::<f64>().ok()
                        && (episode.season == key.season || key.season == "1")
                })?;
                tokio::time::timeout(manifest.timeout, source.resolve(&episode)).await.ok()?.ok()
            })
            .collect::<FuturesUnordered<_>>();
        while let Some(candidates) = attempts.next().await {
            if let Some(candidates) = candidates.filter(|candidates| !candidates.is_empty()) {
                return candidates;
            }
        }
        Vec::new()
    }

    fn source(&self, id: &str) -> Option<&Arc<dyn CatalogSource>> {
        self.sources.iter().find(|source| source.manifest().id == id)
    }
}

fn build_unified_anime(aliases: Vec<SourceAnime>) -> Result<UnifiedAnime, SourceError> {
    let primary = aliases
        .iter()
        .min_by_key(|alias| display_title_rank(&alias.title))
        .ok_or_else(|| source_error("empty anime aliases"))?;
    let key = AnimeKey {
        title: primary.title.clone(),
        aliases: aliases.clone().into_iter().map(AnimeAlias::from).collect(),
    };
    Ok(UnifiedAnime {
        id: encode(MESH_ANIME_PREFIX, &key)?,
        title: primary.title.clone(),
        cover: aliases
            .iter()
            .find_map(|alias| (!alias.cover.is_empty()).then_some(alias.cover.clone()))
            .unwrap_or_default(),
        description: aliases
            .iter()
            .find_map(|alias| (!alias.description.is_empty()).then_some(alias.description.clone()))
            .unwrap_or_default(),
        providers: aliases.into_iter().map(|alias| alias.provider).collect(),
    })
}

fn merge_details(key: AnimeKey, details: Vec<SourceDetails>) -> Result<UnifiedDetails, SourceError> {
    let aliases = key.aliases.clone().into_iter().map(SourceAnime::from).collect::<Vec<_>>();
    let mut anime = build_unified_anime(aliases)?;
    if let Some(description) = details
        .iter()
        .find_map(|details| (!details.anime.description.is_empty()).then_some(details.anime.description.clone()))
    {
        anime.description = description;
    }

    let mut groups: BTreeMap<(String, String), Vec<SourceEpisode>> = BTreeMap::new();
    for details in details {
        for episode in details.episodes {
            groups
                .entry((episode.season.clone(), numeric_key(&episode.number)))
                .or_default()
                .push(episode);
        }
    }
    let mut episodes = groups
        .into_values()
        .filter_map(|aliases| {
            let primary = aliases.first()?;
            let key = EpisodeKey {
                anime_title: anime.title.clone(),
                number: primary.number.clone(),
                season: primary.season.clone(),
                aliases: aliases.clone().into_iter().map(EpisodeAlias::from).collect(),
            };
            Some(UnifiedEpisode {
                id: encode(MESH_EPISODE_PREFIX, &key).ok()?,
                number: primary.number.clone(),
                season: primary.season.clone(),
                title: primary.title.clone(),
                providers: aliases.into_iter().map(|episode| episode.provider).collect(),
            })
        })
        .collect::<Vec<_>>();
    episodes.sort_by(|left, right| {
        left.season
            .parse::<u32>()
            .unwrap_or(1)
            .cmp(&right.season.parse::<u32>().unwrap_or(1))
            .then_with(|| {
                left.number
                    .parse::<f64>()
                    .unwrap_or_default()
                    .total_cmp(&right.number.parse::<f64>().unwrap_or_default())
            })
    });
    Ok(UnifiedDetails { anime, episodes })
}

fn numeric_key(value: &str) -> String {
    format!("{:020.6}", value.parse::<f64>().unwrap_or_default())
}

fn canonical_title_key(value: &str) -> String {
    let mut key = normalized_title_key(value);
    for suffix in ["todososepisodios", "animecompleto", "legendado"] {
        if let Some(stripped) = key.strip_suffix(suffix) {
            key = stripped.to_string();
        }
    }
    key
}

fn display_title_rank(value: &str) -> (bool, usize) {
    let normalized = normalized_title_key(value);
    (canonical_title_key(value) != normalized, normalized.len())
}

fn normalized_title_key(value: &str) -> String {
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
            'ñ' => 'n',
            'ý' | 'ÿ' => 'y',
            character => character,
        })
        .collect()
}

fn encode<T: Serialize>(prefix: &str, value: &T) -> Result<String, SourceError> {
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(value)?)))
}

fn decode<T: for<'de> Deserialize<'de>>(prefix: &str, value: &str) -> Result<T, SourceError> {
    let payload = value.strip_prefix(prefix).ok_or_else(|| source_error("invalid source mesh identifier"))?;
    Ok(serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_identifiers_round_trip_without_exposing_provider_urls() {
        let key = AnimeKey {
            title: "Made in Abyss".to_string(),
            aliases: vec![AnimeAlias {
                provider: "anitube".to_string(),
                id: "/anime/made-in-abyss".to_string(),
                title: "Made in Abyss".to_string(),
                cover: String::new(),
                description: String::new(),
            }],
        };
        let encoded = encode(MESH_ANIME_PREFIX, &key).unwrap();
        let decoded: AnimeKey = decode(MESH_ANIME_PREFIX, &encoded).unwrap();

        assert!(SourceRegistry::owns_anime_id(&encoded));
        assert_eq!("Made in Abyss", decoded.title);
        assert!(!encoded.contains("/anime/"));
    }

    #[test]
    fn bundled_registry_keeps_the_requested_provider_order() {
        let registry = SourceRegistry::bundled();
        assert_eq!(
            ["anitube", "betterflix", "gogoanime", "goyabu", "anroll", "anime-fire", "anime-world", "animes-online"],
            registry
                .manifests()
                .into_iter()
                .map(|manifest| manifest.id)
                .collect::<Vec<_>>()
                .as_slice()
        );
    }

    #[test]
    fn provider_boilerplate_is_deduplicated_without_merging_seasons_or_dubs() {
        assert_eq!(canonical_title_key("Made In Abyss"), canonical_title_key("Made In Abyss - Todos os Episódios"));
        assert_ne!(canonical_title_key("Made In Abyss"), canonical_title_key("Made In Abyss: Retsujitsu no Ougonkyou"));
        assert_ne!(canonical_title_key("Made In Abyss"), canonical_title_key("Made In Abyss Dublado"));
        assert_eq!((false, 11), display_title_rank("Made In Abyss"));
    }

    #[tokio::test]
    #[ignore = "live source-mesh catalog and fallback probe"]
    async fn live_made_in_abyss_keeps_seasons_separate_and_merges_episode_sources() {
        let registry = SourceRegistry::bundled();
        let results = registry.search("Made in Abyss", "pt-BR").await.unwrap();
        assert_eq!(
            1,
            results.iter().filter(|anime| canonical_title_key(&anime.title) == "madeinabyss").count(),
            "provider boilerplate must not duplicate the base season"
        );
        assert_eq!(
            1,
            results
                .iter()
                .filter(|anime| canonical_title_key(&anime.title) == "madeinabyssretsujitsunoougonkyou")
                .count(),
            "provider boilerplate must not duplicate the second season"
        );
        let base = results
            .iter()
            .find(|anime| normalized(&anime.title) == "madeinabyss")
            .expect("the base season should be a distinct result");
        assert!(
            results.iter().any(|anime| normalized(&anime.title).contains("retsujitsunoougonkyou")),
            "the second season should remain discoverable as its own title"
        );

        let details = registry.details(&base.id).await.unwrap();
        assert!(details.episodes.len() >= 13, "the base season should expose its complete catalog");
        assert!(details.episodes[0].providers.len() >= 2, "episode aliases from multiple providers should be merged");
        let candidates = registry.resolve_episode(&details.episodes[0].id).await.unwrap();
        assert!(
            candidates.iter().any(|candidate| candidate.is_directly_playable()),
            "the merged episode should resolve direct media"
        );
    }

    #[tokio::test]
    #[ignore = "live Great Teacher Onizuka source-mesh regression"]
    async fn live_great_teacher_onizuka_resolves_episode_one() {
        let registry = SourceRegistry::bundled();
        let results = registry.search("Great Teacher Onizuka", "pt-BR").await.unwrap();
        eprintln!("results: {:#?}", results.iter().map(|anime| (&anime.title, &anime.providers)).collect::<Vec<_>>());
        let anime = results
            .iter()
            .find(|anime| canonical_title_key(&anime.title) == "greatteacheronizuka")
            .expect("GTO should be discoverable");
        let details = registry.details(&anime.id).await.unwrap();
        eprintln!("episodes={} providers={:?}", details.episodes.len(), details.anime.providers);
        let episode = details.episodes.first().expect("GTO should expose episode 1");
        let candidates = registry.resolve_episode(&episode.id).await.unwrap();
        eprintln!(
            "candidates: {:#?}",
            candidates
                .iter()
                .map(|candidate| (&candidate.provider, &candidate.host, &candidate.quality, candidate.url.as_str()))
                .collect::<Vec<_>>()
        );
        assert!(candidates.iter().any(StreamCandidate::is_directly_playable));
        let candidate = &candidates[0];
        let mut command = tokio::process::Command::new("mpv");
        command.args(["--no-config", "--vo=null", "--ao=null", "--frames=1", "--network-timeout=10", "--ytdl=no"]);
        for header in &candidate.headers {
            if header.name.eq_ignore_ascii_case("user-agent") {
                command.arg(format!("--user-agent={}", header.value));
            } else {
                command.arg(format!("--http-header-fields-append={}", header.as_mpv_value()));
            }
        }
        let output = tokio::time::timeout(Duration::from_secs(25), command.arg("--").arg(candidate.url.as_str()).output())
            .await
            .expect("MPV probe timed out")
            .expect("MPV should start");
        assert!(output.status.success(), "MPV rejected GTO: {}", String::from_utf8_lossy(&output.stderr));
    }
}
