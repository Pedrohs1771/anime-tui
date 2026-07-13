use std::collections::HashMap;
use std::error::Error;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use reqwest::Client;
use tokio::sync::OnceCell;

use super::anime_fire::{AnimeFireFilterProvider, AnimeFireFilterWidget};
use super::*;
use crate::backend::anilist_catalog::{AniListCatalog, DiscoveryAnime, DiscoveryKind};
use crate::backend::preferences::{self, AudioPreference};
use crate::backend::provider_sdk::allanime::{AllAnimeCatalog, AllAnimeProvider};
use crate::global::APP_USER_AGENT;

const ID_PREFIX: &str = "english::";
const CATALOG_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const STREAM_CACHE_TTL: Duration = Duration::from_secs(2 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum CatalogPreference {
    Automatic,
    Dub,
    Sub,
}

impl From<Option<bool>> for CatalogPreference {
    fn from(value: Option<bool>) -> Self {
        match value {
            Some(true) => Self::Dub,
            Some(false) => Self::Sub,
            None => Self::Automatic,
        }
    }
}

#[derive(Clone)]
struct CachedCatalog {
    loaded_at: Instant,
    catalog: AllAnimeCatalog,
}

#[derive(Clone)]
struct CachedStreams {
    loaded_at: Instant,
    streams: Vec<crate::backend::stream::StreamCandidate>,
}

type StreamCacheKey = (String, String, String);
type StreamCache = Arc<Mutex<HashMap<StreamCacheKey, Arc<OnceCell<CachedStreams>>>>>;

#[derive(Clone)]
pub struct EnglishProvider {
    catalog: AniListCatalog,
    playback: AllAnimeProvider,
    client: Client,
    anime_cache: Arc<Mutex<HashMap<u32, DiscoveryAnime>>>,
    catalog_cache: Arc<Mutex<HashMap<(u32, CatalogPreference), CachedCatalog>>>,
    stream_cache: StreamCache,
}

impl EnglishProvider {
    pub fn new() -> Self {
        Self {
            catalog: AniListCatalog::new(),
            playback: AllAnimeProvider::new(),
            client: Client::builder()
                .user_agent(APP_USER_AGENT.as_str())
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .build()
                .expect("English provider HTTP client configuration must be valid"),
            anime_cache: Arc::new(Mutex::new(HashMap::new())),
            catalog_cache: Arc::new(Mutex::new(HashMap::new())),
            stream_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn owns_id(id: &str) -> bool {
        id.starts_with(ID_PREFIX)
    }

    fn remember(&self, anime: &DiscoveryAnime) {
        if let Ok(mut cache) = self.anime_cache.lock() {
            cache.insert(anime.anilist_id, anime.clone());
        }
    }

    fn remember_all(&self, anime: &[DiscoveryAnime]) {
        if let Ok(mut cache) = self.anime_cache.lock() {
            cache.extend(anime.iter().cloned().map(|anime| (anime.anilist_id, anime)));
        }
    }

    async fn discovery_for(&self, anime_id: &str) -> Result<DiscoveryAnime, Box<dyn Error>> {
        let (anilist_id, _) = decode_id(anime_id)?;
        if let Some(anime) = self.anime_cache.lock().ok().and_then(|cache| cache.get(&anilist_id).cloned()) {
            return Ok(anime);
        }
        let anime = self.catalog.by_id(anilist_id).await?;
        self.remember(&anime);
        Ok(anime)
    }

    async fn catalog_for_anime_with_preference(
        &self,
        anime_id: &str,
        preference: Option<bool>,
    ) -> Result<AllAnimeCatalog, Box<dyn Error>> {
        let (anilist_id, fallback_title) = decode_id(anime_id)?;
        let cache_key = (anilist_id, CatalogPreference::from(preference));
        if let Some(cached) = self
            .catalog_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&cache_key).cloned())
            .filter(|cached| cached.loaded_at.elapsed() < CATALOG_CACHE_TTL)
        {
            return Ok(cached.catalog);
        }

        let mut titles = self.discovery_for(anime_id).await?.search_titles;
        if !titles.iter().any(|title| title.eq_ignore_ascii_case(&fallback_title)) {
            titles.insert(0, fallback_title);
        }
        let catalog = self
            .playback
            .catalog_for_titles(&titles, preference)
            .await
            .map_err(|error| -> Box<dyn Error> { error })?;
        if let Ok(mut cache) = self.catalog_cache.lock() {
            cache.insert(cache_key, CachedCatalog {
                loaded_at: Instant::now(),
                catalog: catalog.clone(),
            });
        }
        Ok(catalog)
    }

    async fn catalog_for_anime(&self, anime_id: &str) -> Result<AllAnimeCatalog, Box<dyn Error>> {
        self.catalog_for_anime_with_preference(anime_id, preferred_dub()).await
    }

    async fn streams_for_catalog(
        &self,
        catalog: &AllAnimeCatalog,
        episode: &str,
    ) -> Result<Vec<crate::backend::stream::StreamCandidate>, Box<dyn Error>> {
        let cache_key = (catalog.show_id.clone(), catalog.mode.clone(), episode.to_string());
        let cell = {
            let mut cache = self.stream_cache.lock().map_err(|_| "English stream cache is unavailable")?;
            if cache
                .get(&cache_key)
                .and_then(|cell| cell.get())
                .is_some_and(|cached| cached.loaded_at.elapsed() >= STREAM_CACHE_TTL)
            {
                cache.remove(&cache_key);
            }
            cache.entry(cache_key).or_insert_with(|| Arc::new(OnceCell::new())).clone()
        };
        let cached = cell
            .get_or_try_init(|| async {
                let streams = self.playback.resolve_catalog_episode(catalog, episode).await?;
                Ok::<_, Box<dyn Error + Send + Sync>>(CachedStreams {
                    loaded_at: Instant::now(),
                    streams,
                })
            })
            .await
            .map_err(|error| -> Box<dyn Error> { error.to_string().into() })?;
        Ok(cached.streams.clone())
    }

    fn prefetch_first_episode(&self, catalog: &AllAnimeCatalog) {
        let Some(episode) = catalog.episodes.first().cloned() else {
            return;
        };
        let provider = self.clone();
        let catalog = catalog.clone();
        tokio::spawn(async move {
            let _ = provider.streams_for_catalog(&catalog, &episode).await;
        });
    }

    async fn resolve_episode(&self, anime_id: &str, episode_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
        let number = episode_id.strip_prefix("english-episode::").unwrap_or(episode_id).to_string();
        let catalog = self.catalog_for_anime(anime_id).await?;
        let candidates = match self.streams_for_catalog(&catalog, &number).await.map_err(|error| error.to_string()) {
            Ok(candidates) => candidates,
            Err(primary_error) => {
                let alternate = self
                    .catalog_for_anime_with_preference(anime_id, Some(catalog.mode != "dub"))
                    .await
                    .map_err(|alternate_error| {
                        format!("English source failed ({primary_error}); alternate catalog failed ({alternate_error})")
                    })?;
                self.streams_for_catalog(&alternate, &number)
                    .await
                    .map_err(|alternate_error| -> Box<dyn Error> {
                        format!("English source failed ({primary_error}); alternate source failed ({alternate_error})").into()
                    })?
            },
        };
        let first = candidates.first().ok_or("AllAnime returned no playable English stream")?;
        Ok(EpisodeToRead {
            id: episode_id.to_string(),
            title: format!("Episode {number}"),
            number: number.parse().unwrap_or_default(),
            installment_number: Some("1".to_string()),
            num_page_bookmarked: None,
            language: Languages::English,
            pages_url: vec![first.url.clone()],
            video_quality: first.quality.clone(),
            video_source: Some("AllAnime English".to_string()),
            streams: candidates,
        })
    }

    async fn all_episodes(&self, anime_id: &str) -> Result<Vec<Episode>, Box<dyn Error>> {
        let catalog = self.catalog_for_anime(anime_id).await?;
        self.prefetch_first_episode(&catalog);
        Ok(catalog
            .episodes
            .into_iter()
            .map(|number| Episode {
                id: format!("english-episode::{number}"),
                id_safe_for_download: format!("english-episode-{number}"),
                anime_id: anime_id.to_string(),
                title: format!("Episode {number}"),
                language: Languages::English,
                episode_number: number,
                installment_number: Some("1".to_string()),
                scanlator: Some(if catalog.mode == "dub" { "English dub" } else { "English sub" }.to_string()),
                publication_date: None,
            })
            .collect())
    }
}

impl Default for EnglishProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn preferred_dub() -> Option<bool> {
    match preferences::get().audio_preference {
        AudioPreference::EnglishDubbed => Some(true),
        AudioPreference::EnglishSubbed => Some(false),
        _ => None,
    }
}

fn encode_id(anime: &DiscoveryAnime) -> String {
    format!("{ID_PREFIX}{}::{}", anime.anilist_id, URL_SAFE_NO_PAD.encode(anime.search_title.as_bytes()))
}

fn decode_id(id: &str) -> Result<(u32, String), Box<dyn Error>> {
    let encoded = id.strip_prefix(ID_PREFIX).ok_or("not an English provider id")?;
    let (anilist_id, title) = encoded.split_once("::").ok_or("malformed English provider id")?;
    Ok((anilist_id.parse()?, String::from_utf8(URL_SAFE_NO_PAD.decode(title)?)?))
}

fn status(value: &str) -> AnimeStatus {
    match value {
        "Finished" | "Completo" => AnimeStatus::Completed,
        "Cancelled" | "Cancelado" => AnimeStatus::Cancelled,
        "Hiatus" | "Em hiato" => AnimeStatus::Hiatus,
        _ => AnimeStatus::Ongoing,
    }
}

fn genres(values: &[String]) -> Vec<Genres> {
    values.iter().cloned().map(|title| Genres::new(title, Rating::Normal)).collect()
}

fn as_search(anime: DiscoveryAnime) -> SearchAnime {
    SearchAnime {
        id: encode_id(&anime),
        title: anime.title,
        genres: genres(&anime.genres),
        description: Some(anime.description),
        status: Some(status(&anime.status)),
        cover_img_url: anime.cover_url,
        languages: vec![Languages::English],
        artist: None,
        author: None,
    }
}

fn as_anime(anime: DiscoveryAnime) -> Anime {
    Anime {
        id: encode_id(&anime),
        id_safe_for_download: format!("anilist-{}", anime.anilist_id),
        title: anime.title,
        genres: genres(&anime.genres),
        description: anime.description,
        status: status(&anime.status),
        cover_img_url: anime.cover_url,
        languages: vec![Languages::English],
        rating: anime
            .score
            .map_or_else(|| "N/A".to_string(), |score| format!("{:.1}", f32::from(score) / 10.0)),
        episode_count: anime.episodes,
        artist: None,
        author: None,
    }
}

fn episode_list(episodes: &[Episode]) -> ListOfEpisodes {
    ListOfEpisodes {
        installments: SortedInstallments::new(vec![Installments {
            installment: "1".to_string(),
            kind: InstallmentKind::TvSeason,
            episodes: SortedEpisodes::new(
                episodes
                    .iter()
                    .map(|episode| EpisodeReader {
                        id: episode.id.clone(),
                        number: episode.episode_number.clone(),
                        installment: "1".to_string(),
                    })
                    .collect(),
            ),
        }]),
    }
}

impl ProviderIdentity for EnglishProvider {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::AnimeFire
    }
}

impl GetRawImage for EnglishProvider {
    fn get_raw_image(&self, url: &str) -> impl Future<Output = Result<Bytes, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let url = url.to_string();
        async move { Ok(client.get(url).send().await?.error_for_status()?.bytes().await?) }
    }
}

impl DecodeBytesToImage for EnglishProvider {}

impl SearchAnimeById for EnglishProvider {
    fn get_anime_by_id(&self, anime_id: &str) -> impl Future<Output = Result<Anime, Box<dyn Error>>> + Send {
        let catalog = self.catalog.clone();
        let provider = self.clone();
        let id = decode_id(anime_id).map(|(id, _)| id).map_err(|error| error.to_string());
        async move {
            let id = id.map_err(|error| -> Box<dyn Error> { error.into() })?;
            let anime = catalog.by_id(id).await?;
            provider.remember(&anime);
            Ok(as_anime(anime))
        }
    }
}

impl SearchEpisodeById for EnglishProvider {
    fn search_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<EpisodeToRead, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move { provider.resolve_episode(&anime_id, &episode_id).await }
    }
}

impl GetEpisodePages for EnglishProvider {
    fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        anime_id: &str,
        _image_quality: ImageQuality,
    ) -> impl Future<Output = Result<Vec<EpisodePageUrl>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
            Ok(provider
                .resolve_episode(&anime_id, &episode_id)
                .await?
                .pages_url
                .into_iter()
                .map(|url| EpisodePageUrl {
                    extension: if url.path().contains(".m3u8") { "m3u8" } else { "mp4" }.to_string(),
                    url,
                })
                .collect())
        }
    }
}

impl HomePageAnimeProvider for EnglishProvider {
    fn get_popular_animes(&self) -> impl Future<Output = Result<Vec<PopularAnime>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        async move {
            let items = provider.catalog.discover(DiscoveryKind::Popular, 1).await?.items;
            provider.remember_all(&items);
            Ok(items
                .into_iter()
                .map(|anime| PopularAnime {
                    id: encode_id(&anime),
                    title: anime.title,
                    genres: genres(&anime.genres),
                    description: anime.description,
                    status: Some(status(&anime.status)),
                    cover_img_url: anime.cover_url,
                })
                .collect())
        }
    }

    fn get_recently_added_animes(&self) -> impl Future<Output = Result<Vec<RecentlyAddedAnime>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        async move {
            let items = provider.catalog.discover(DiscoveryKind::Trending, 1).await?.items;
            provider.remember_all(&items);
            Ok(items
                .into_iter()
                .map(|anime| RecentlyAddedAnime {
                    id: encode_id(&anime),
                    title: anime.title,
                    description: anime.description,
                    cover_img_url: anime.cover_url,
                })
                .collect())
        }
    }
}

impl FetchEpisodeBookmarked for EnglishProvider {
    fn fetch_episode_bookmarked(
        &self,
        episode: EpisodeBookmarked,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let provider = self.clone();
        async move {
            let episodes = provider.all_episodes(&episode.anime_id).await?;
            let mut selected = provider.resolve_episode(&episode.anime_id, &episode.id).await?;
            selected.num_page_bookmarked = episode.number_page_bookmarked;
            Ok((selected, episode_list(&episodes)))
        }
    }
}

impl GoToReadEpisode for EnglishProvider {
    fn read_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let provider = self.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
            let episodes = provider.all_episodes(&anime_id).await?;
            Ok((provider.resolve_episode(&anime_id, &episode_id).await?, episode_list(&episodes)))
        }
    }
}

impl AnimePageProvider for EnglishProvider {
    fn get_episodes(
        &self,
        anime_id: &str,
        filters: EpisodeFilters,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetEpisodesResponse, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let anime_id = anime_id.to_string();
        async move {
            let mut episodes = provider.all_episodes(&anime_id).await?;
            if matches!(filters.order, EpisodeOrderBy::Descending) {
                episodes.reverse();
            }
            let total_episodes = episodes.len() as u32;
            let from = pagination.index_to_slice_from().min(episodes.len());
            let to = pagination.to_index(episodes.len());
            Ok(GetEpisodesResponse {
                episodes: episodes[from..to].to_vec(),
                total_episodes,
            })
        }
    }

    fn get_all_episodes(
        &self,
        anime_id: &str,
        _language: Languages,
    ) -> impl Future<Output = Result<Vec<Episode>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let anime_id = anime_id.to_string();
        async move { provider.all_episodes(&anime_id).await }
    }
}

impl SearchPageProvider for EnglishProvider {
    type FiltersHandler = AnimeFireFilterProvider;
    type InnerState = ();
    type Widget = AnimeFireFilterWidget;

    fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        _filters: Self::InnerState,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetAnimesResponse, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let query = search_term.map(|term| term.get().to_string());
        async move {
            let Some(query) = query else {
                return Ok(GetAnimesResponse::default());
            };
            let result = provider
                .catalog
                .search(&query, pagination.current_page, pagination.items_per_page.min(50) as u8)
                .await?;
            provider.remember_all(&result.items);
            let total_animes = result.items.len() as u32;
            Ok(GetAnimesResponse {
                animes: result.items.into_iter().map(as_search).collect(),
                total_animes,
                next_page: result.has_next_page,
            })
        }
    }
}

impl SearchAnimePanel for EnglishProvider {}
impl ReaderPageProvider for EnglishProvider {}

impl FeedPageProvider for EnglishProvider {
    fn get_latest_episodes(&self, anime_id: &str) -> impl Future<Output = Result<Vec<LatestEpisode>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let anime_id = anime_id.to_string();
        async move {
            Ok(provider
                .all_episodes(&anime_id)
                .await?
                .into_iter()
                .rev()
                .take(5)
                .map(|episode| LatestEpisode {
                    id: episode.id,
                    anime_id: episode.anime_id,
                    title: episode.title,
                    language: Languages::English,
                    episode_number: episode.episode_number,
                    installment_number: episode.installment_number,
                    publication_date: None,
                })
                .collect())
        }
    }

    fn find_anime_by_title(&self, title: &str) -> impl Future<Output = Result<Option<Anime>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let title = title.to_string();
        async move {
            let anime = provider.catalog.search(&title, 1, 1).await?.items.into_iter().next();
            if let Some(anime) = anime.as_ref() {
                provider.remember(anime);
            }
            Ok(anime.map(as_anime))
        }
    }
}

impl AnimeProvider for EnglishProvider {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_ids_preserve_anilist_id_and_playback_title() {
        let anime = DiscoveryAnime {
            anilist_id: 21,
            title: "One Piece".to_string(),
            search_title: "One Piece".to_string(),
            search_titles: vec![],
            description: String::new(),
            cover_url: String::new(),
            cover_color: None,
            genres: vec![],
            format: "TV".to_string(),
            status: "Releasing".to_string(),
            episodes: None,
            score: None,
            popularity: 0,
            trending: 0,
            year: None,
        };
        let id = encode_id(&anime);

        assert!(EnglishProvider::owns_id(&id));
        assert_eq!((21, "One Piece".to_string()), decode_id(&id).unwrap());
    }

    #[tokio::test]
    #[ignore = "live AniList + AllAnime integration test"]
    async fn live_english_catalog_episodes_and_stream_are_consistent() {
        let provider = EnglishProvider::new();
        let search = provider
            .search_animes(SearchTerm::trimmed("One Piece"), (), Pagination::from_first_page(10))
            .await
            .expect("English catalog search should work");
        let result = search.animes.first().expect("One Piece should be present");
        assert!(EnglishProvider::owns_id(&result.id));
        assert_eq!(vec![Languages::English], result.languages);

        let anime = provider.get_anime_by_id(&result.id).await.expect("AniList details should load");
        let episodes = provider
            .get_episodes(
                &anime.id,
                EpisodeFilters {
                    order: EpisodeOrderBy::Ascending,
                    language: Languages::English,
                },
                Pagination::from_first_page(16),
            )
            .await
            .expect("AllAnime episodes should load");
        let first = episodes.episodes.first().expect("episode one should exist");
        let stream = provider
            .search_episode(&first.id, &anime.id)
            .await
            .expect("English stream should resolve");
        assert_eq!(Languages::English, stream.language);
        assert!(!stream.playable_streams().is_empty());
    }

    #[tokio::test]
    #[ignore = "live regression for AniList aliases and cached AllAnime playback"]
    async fn live_feed_alias_resolves_without_repeating_the_catalog_lookup() {
        let provider = EnglishProvider::new();
        let search = provider
            .search_animes(SearchTerm::trimmed("The World's Strongest Rearguard"), (), Pagination::from_first_page(10))
            .await
            .expect("AniList feed title should be searchable");
        let result = search.animes.first().expect("feed title should exist on AniList");

        let episodes_started = Instant::now();
        let episodes = provider
            .get_all_episodes(&result.id, Languages::English)
            .await
            .expect("an AniList alias should match the AllAnime catalog");
        let catalog_elapsed = episodes_started.elapsed();
        let first = episodes.first().expect("the matched show should contain episodes");

        let stream_started = Instant::now();
        let stream = provider
            .search_episode(&first.id, &result.id)
            .await
            .expect("the first available episode should resolve directly");
        let stream_elapsed = stream_started.elapsed();

        eprintln!("resolved {} episodes; catalog={catalog_elapsed:?}; cached stream={stream_elapsed:?}", episodes.len());
        assert!(!stream.playable_streams().is_empty());

        let retry_started = Instant::now();
        let retried = provider
            .search_episode(&first.id, &result.id)
            .await
            .expect("a resolved stream should be served from memory");
        let retry_elapsed = retry_started.elapsed();
        assert!(retry_elapsed < Duration::from_millis(250), "cached retry took {retry_elapsed:?}");

        let playable = retried.playable_streams();
        let candidate = playable.first().expect("a direct candidate should exist");
        let socket = crate::backend::mpv::unique_socket_path();
        let input = crate::backend::mpv::unique_input_config_path();
        std::fs::write(&input, "").expect("temporary MPV input file should be writable");
        let mut arguments = crate::backend::mpv::mpv_arguments(&socket, &input, candidate, None, &preferences::get());
        arguments.insert(arguments.len() - 2, "--frames=1".to_string());
        arguments.insert(arguments.len() - 2, "--tls-verify=yes".to_string());
        let mut command = tokio::process::Command::new("mpv");
        command.args(arguments);
        let output = tokio::time::timeout(Duration::from_secs(30), command.output())
            .await
            .expect("MPV probe timed out")
            .expect("MPV could not be started");
        assert!(
            output.status.success(),
            "MPV rejected the current feed candidate ({}): stdout={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        std::fs::remove_file(socket).ok();
        std::fs::remove_file(input).ok();
    }
}
