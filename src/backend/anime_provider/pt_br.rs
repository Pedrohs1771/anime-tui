use std::collections::HashSet;
use std::error::Error;
use std::future::Future;

use anime_tui::SearchTerm;
use bytes::Bytes;

use super::anime_fire::{AnimeFire, AnimeFireFilterProvider, AnimeFireFilterWidget};
use super::animes_online::AnimesOnline;
use super::english::EnglishProvider;
use super::{
    Anime, AnimePageProvider, AnimeProvider, AnimeProviders, DecodeBytesToImage, Episode, EpisodeBookmarked, EpisodeFilters,
    EpisodePageUrl, EpisodeToRead, FeedPageProvider, FetchEpisodeBookmarked, GetAnimesResponse, GetEpisodePages,
    GetEpisodesResponse, GetRawImage, GoToReadEpisode, HomePageAnimeProvider, Languages, LatestEpisode, ListOfEpisodes, Pagination,
    PopularAnime, ProviderIdentity, ReaderPageProvider, RecentlyAddedAnime, SearchAnime, SearchAnimeById, SearchAnimePanel,
    SearchEpisodeById, SearchPageProvider,
};
use crate::backend::preferences::{self, AudioPreference};
use crate::backend::provider_sdk::active_sources::AniTubeProvider;
use crate::backend::provider_sdk::allanime::AllAnimeProvider;
use crate::backend::provider_sdk::providers::{SourceRegistry, UnifiedDetails};
use crate::backend::provider_sdk::{PlaybackProvider, ResolveRequest};
use crate::backend::stream::LanguageTag;
use crate::config::ImageQuality;

const ANIMES_ONLINE_PREFIX: &str = "animes-online::";

/// Catálogo PT-BR agregado. AnimeFire é reproduzível; AnimesOnline amplia a
/// descoberta, mas permanece catalog-only até resolver um stream direto.
#[derive(Clone, Default)]
pub struct PtBrProvider {
    anime_fire: AnimeFire,
    animes_online: AnimesOnline,
    all_anime: AllAnimeProvider,
    anitube: AniTubeProvider,
    english: EnglishProvider,
    source_mesh: SourceRegistry,
}

impl PtBrProvider {
    pub fn new() -> Self {
        Self::default()
    }
}

fn fallback_id(id: &str) -> Option<&str> {
    id.strip_prefix(ANIMES_ONLINE_PREFIX)
}

fn prefix_fallback_id(id: &str) -> String {
    format!("{ANIMES_ONLINE_PREFIX}{id}")
}

fn prefix_fallback_search(mut anime: SearchAnime) -> SearchAnime {
    anime.id = prefix_fallback_id(&anime.id);
    anime
}

fn prefix_fallback_anime(mut anime: Anime) -> Anime {
    anime.id = prefix_fallback_id(&anime.id);
    anime.id_safe_for_download = prefix_fallback_id(&anime.id_safe_for_download);
    anime
}

fn prefix_fallback_episode(mut episode: Episode) -> Episode {
    episode.anime_id = prefix_fallback_id(&episode.anime_id);
    episode
}

fn prefix_fallback_popular(mut anime: PopularAnime) -> PopularAnime {
    anime.id = prefix_fallback_id(&anime.id);
    anime
}

fn prefix_fallback_recent(mut anime: RecentlyAddedAnime) -> RecentlyAddedAnime {
    anime.id = prefix_fallback_id(&anime.id);
    anime
}

fn normalized_title(title: &str) -> String {
    title
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn discard_provider_error<T>(result: Result<T, Box<dyn Error>>) -> Option<T> {
    result.ok()
}

fn english_is_preferred() -> bool {
    matches!(
        preferences::get().audio_preference,
        AudioPreference::EnglishAutomatic | AudioPreference::EnglishDubbed | AudioPreference::EnglishSubbed
    )
}

fn episode_number(episode_id: &str) -> String {
    episode_id
        .rsplit_once("::")
        .map(|(_, number)| number)
        .or_else(|| episode_id.rsplit_once("-episodio-").map(|(_, number)| number))
        .unwrap_or(episode_id)
        .to_string()
}

fn title_from_provider_id(anime_id: &str) -> String {
    anime_id
        .trim_start_matches(ANIMES_ONLINE_PREFIX)
        .trim_end_matches("-todos-os-episodios")
        .trim_end_matches("-todos-os-episódios")
        .trim_end_matches("-dublado")
        .trim_end_matches("-legendado")
        .replace('-', " ")
}

async fn global_episode_fallback(
    provider: AllAnimeProvider,
    anime_id: &str,
    episode_id: &str,
) -> Result<EpisodeToRead, Box<dyn Error>> {
    let number = episode_number(episode_id);
    let request = ResolveRequest {
        title: title_from_provider_id(anime_id),
        season: None,
        episode: number.clone(),
        preferred_audio: LanguageTag::parse("en").map_err(|error| -> Box<dyn Error> { error.into() })?,
        prefer_dub: match preferences::get().audio_preference {
            AudioPreference::EnglishDubbed => Some(true),
            AudioPreference::EnglishSubbed => Some(false),
            _ => None,
        },
    };
    let candidates = provider.resolve(&request).await.map_err(|error| -> Box<dyn Error> { error })?;
    let first = candidates.first().ok_or("AllAnime returned no playable stream")?;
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

async fn anime_fire_episode_fallback(
    provider: AnimeFire,
    source_anime_id: &str,
    source_episode_id: &str,
) -> Result<EpisodeToRead, Box<dyn Error>> {
    let title = title_from_provider_id(source_anime_id);
    let anime = provider
        .find_anime_by_title(&title)
        .await?
        .ok_or("equivalent title was not found on AnimeFire")?;
    let number = episode_number(source_episode_id);
    let episodes = provider.get_all_episodes(&anime.id, Languages::BrazilianPortuguese).await?;
    let episode = episodes
        .into_iter()
        .find(|episode| episode.episode_number.parse::<f64>().ok() == number.parse::<f64>().ok())
        .ok_or_else(|| format!("episode {number} was not found on AnimeFire"))?;
    provider.search_episode(&episode.id, &anime.id).await
}

async fn resolve_ptbr_mesh(
    anime_fire: AnimeFire,
    animes_online: AnimesOnline,
    anitube: AniTubeProvider,
    all_anime: AllAnimeProvider,
    anime_id: &str,
    episode_id: &str,
) -> Result<EpisodeToRead, Box<dyn Error>> {
    let source_id = fallback_id(anime_id).unwrap_or(anime_id);
    let number = episode_number(episode_id);
    let request = ResolveRequest {
        title: title_from_provider_id(source_id),
        season: None,
        episode: number.clone(),
        preferred_audio: LanguageTag::parse("pt-BR").map_err(|error| -> Box<dyn Error> { error.into() })?,
        prefer_dub: Some(true),
    };
    let catalog_fallback = fallback_id(anime_id).is_some();
    let primary_future = async {
        if catalog_fallback {
            if let Some(episode) = discard_provider_error(animes_online.search_episode(episode_id, source_id).await) {
                return Some(episode);
            }
            discard_provider_error(anime_fire_episode_fallback(anime_fire, source_id, episode_id).await)
        } else {
            discard_provider_error(anime_fire.search_episode(episode_id, source_id).await)
        }
    };
    let anitube_future = async {
        anitube
            .resolve(&request)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|candidate| anitube.manifest().validate_candidate(candidate).is_ok())
            .collect::<Vec<_>>()
    };
    let (primary, anitube_candidates) = tokio::join!(primary_future, anitube_future);

    if let Some(mut primary) = primary {
        let mut seen = primary.streams.iter().map(|stream| stream.url.to_string()).collect::<HashSet<_>>();
        primary
            .streams
            .extend(anitube_candidates.into_iter().filter(|stream| seen.insert(stream.url.to_string())));
        return Ok(primary);
    }

    if let Some(first) = anitube_candidates.first() {
        return Ok(EpisodeToRead {
            id: episode_id.to_string(),
            title: format!("Episódio {number}"),
            number: number.parse().unwrap_or_default(),
            installment_number: Some("1".to_string()),
            num_page_bookmarked: None,
            language: Languages::BrazilianPortuguese,
            pages_url: vec![first.url.clone()],
            video_quality: first.quality.clone(),
            video_source: Some("AniTube PT-BR".to_string()),
            streams: anitube_candidates,
        });
    }

    global_episode_fallback(all_anime, source_id, episode_id).await
}

fn episodes_to_list(episodes: &[Episode]) -> ListOfEpisodes {
    ListOfEpisodes {
        installments: super::SortedInstallments::new(vec![super::Installments {
            installment: "1".to_string(),
            kind: super::InstallmentKind::TvSeason,
            episodes: super::SortedEpisodes::new(
                episodes
                    .iter()
                    .map(|episode| super::EpisodeReader {
                        id: episode.id.clone(),
                        number: episode.episode_number.clone(),
                        installment: "1".to_string(),
                    })
                    .collect(),
            ),
        }]),
    }
}

fn mesh_language() -> Languages {
    if english_is_preferred() { Languages::English } else { Languages::BrazilianPortuguese }
}

fn mesh_search_result(anime: crate::backend::provider_sdk::providers::UnifiedAnime, language: Languages) -> SearchAnime {
    SearchAnime {
        id: anime.id,
        title: anime.title,
        genres: vec![],
        description: (!anime.description.is_empty()).then_some(anime.description),
        status: None,
        cover_img_url: anime.cover,
        languages: vec![language],
        artist: None,
        author: None,
    }
}

fn mesh_anime(details: &UnifiedDetails, language: Languages) -> Anime {
    Anime {
        id: details.anime.id.clone(),
        id_safe_for_download: details.anime.id.clone(),
        title: details.anime.title.clone(),
        genres: vec![],
        description: details.anime.description.clone(),
        status: super::AnimeStatus::Ongoing,
        cover_img_url: details.anime.cover.clone(),
        languages: vec![language],
        rating: String::new(),
        episode_count: Some(details.episodes.len() as u32),
        artist: None,
        author: None,
    }
}

fn mesh_episodes(details: &UnifiedDetails, language: Languages) -> Vec<Episode> {
    details
        .episodes
        .iter()
        .map(|episode| Episode {
            id: episode.id.clone(),
            id_safe_for_download: episode.id.clone(),
            anime_id: details.anime.id.clone(),
            title: episode.title.clone(),
            language,
            episode_number: episode.number.clone(),
            installment_number: Some(episode.season.clone()),
            scanlator: Some(episode.providers.join(" + ")),
            publication_date: None,
        })
        .collect()
}

async fn resolve_mesh_episode(
    source_mesh: SourceRegistry,
    all_anime: AllAnimeProvider,
    episode_id: &str,
    language: Languages,
) -> Result<EpisodeToRead, Box<dyn Error>> {
    let (number, season, anime_title) =
        SourceRegistry::episode_metadata(episode_id).map_err(|error| -> Box<dyn Error> { error })?;
    let streams = match source_mesh.resolve_episode(episode_id).await {
        Ok(streams) => streams,
        Err(_) => {
            let request = ResolveRequest {
                title: anime_title,
                season: season.parse().ok(),
                episode: number.clone(),
                preferred_audio: LanguageTag::parse("en").map_err(|error| -> Box<dyn Error> { error.into() })?,
                prefer_dub: match preferences::get().audio_preference {
                    AudioPreference::EnglishDubbed => Some(true),
                    AudioPreference::EnglishSubbed => Some(false),
                    _ => None,
                },
            };
            all_anime.resolve(&request).await.map_err(|error| -> Box<dyn Error> { error })?
        },
    };
    let first = streams.first().ok_or("source mesh returned no playable stream")?;
    let language = if streams.iter().all(|stream| stream.provider == "all-anime") { Languages::English } else { language };
    Ok(EpisodeToRead {
        id: episode_id.to_string(),
        title: if language == Languages::English { format!("Episode {number}") } else { format!("Episódio {number}") },
        number: number.parse().unwrap_or_default(),
        installment_number: Some(season),
        num_page_bookmarked: None,
        language,
        pages_url: vec![first.url.clone()],
        video_quality: first.quality.clone(),
        video_source: Some(streams.iter().map(|stream| stream.provider.as_str()).collect::<Vec<_>>().join(" + ")),
        streams,
    })
}

impl ProviderIdentity for PtBrProvider {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::AnimeFire
    }
}

impl GetRawImage for PtBrProvider {
    fn get_raw_image(&self, url: &str) -> impl Future<Output = Result<Bytes, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let url = url.to_string();
        async move { anime_fire.get_raw_image(&url).await }
    }
}

impl DecodeBytesToImage for PtBrProvider {}

impl SearchAnimeById for PtBrProvider {
    fn get_anime_by_id(&self, anime_id: &str) -> impl Future<Output = Result<Anime, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        let anime_id = anime_id.to_string();
        async move {
            if SourceRegistry::owns_anime_id(&anime_id) {
                let details = source_mesh.details(&anime_id).await.map_err(|error| -> Box<dyn Error> { error })?;
                return Ok(mesh_anime(&details, mesh_language()));
            }
            if EnglishProvider::owns_id(&anime_id) {
                return english.get_anime_by_id(&anime_id).await;
            }
            if let Some(id) = fallback_id(&anime_id) {
                return animes_online.get_anime_by_id(id).await.map(prefix_fallback_anime);
            }
            anime_fire.get_anime_by_id(&anime_id).await
        }
    }
}

impl SearchEpisodeById for PtBrProvider {
    fn search_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<EpisodeToRead, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let all_anime = self.all_anime.clone();
        let anitube = self.anitube.clone();
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
            if SourceRegistry::owns_episode_id(&episode_id) {
                return resolve_mesh_episode(source_mesh, all_anime, &episode_id, mesh_language()).await;
            }
            if EnglishProvider::owns_id(&anime_id) {
                return english.search_episode(&episode_id, &anime_id).await;
            }
            if english_is_preferred() {
                return global_episode_fallback(all_anime, &anime_id, &episode_id).await;
            }
            resolve_ptbr_mesh(anime_fire, animes_online, anitube, all_anime, &anime_id, &episode_id).await
        }
    }
}

impl GetEpisodePages for PtBrProvider {
    fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        anime_id: &str,
        image_quality: ImageQuality,
    ) -> impl Future<Output = Result<Vec<EpisodePageUrl>, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let all_anime = self.all_anime.clone();
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
            if SourceRegistry::owns_episode_id(&episode_id) {
                return Ok(resolve_mesh_episode(source_mesh, all_anime, &episode_id, mesh_language())
                    .await?
                    .pages_url
                    .into_iter()
                    .map(|url| EpisodePageUrl {
                        url,
                        extension: "video".to_string(),
                    })
                    .collect());
            }
            if EnglishProvider::owns_id(&anime_id) {
                return english.get_episode_pages_url_with_extension(&episode_id, &anime_id, image_quality).await;
            }
            if let Some(id) = fallback_id(&anime_id) {
                animes_online.get_episode_pages_url_with_extension(&episode_id, id, image_quality).await
            } else {
                anime_fire
                    .get_episode_pages_url_with_extension(&episode_id, &anime_id, image_quality)
                    .await
            }
        }
    }
}

impl HomePageAnimeProvider for PtBrProvider {
    fn get_popular_animes(&self) -> impl Future<Output = Result<Vec<PopularAnime>, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let english = self.english.clone();
        async move {
            if english_is_preferred() {
                return english.get_popular_animes().await;
            }
            let primary_request = async { anime_fire.get_popular_animes().await.map_err(|error| error.to_string()) };
            let fallback_request = async { animes_online.get_popular_animes().await.map_err(|error| error.to_string()) };
            let (primary, fallback) = tokio::join!(primary_request, fallback_request);
            let mut merged =
                merge_home_results(primary, fallback.map(|items| items.into_iter().map(prefix_fallback_popular).collect()))?;
            let mut seen = HashSet::new();
            merged.retain(|anime| seen.insert(normalized_title(&anime.title)));
            Ok(merged)
        }
    }

    fn get_recently_added_animes(&self) -> impl Future<Output = Result<Vec<RecentlyAddedAnime>, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let english = self.english.clone();
        async move {
            if english_is_preferred() {
                return english.get_recently_added_animes().await;
            }
            let primary_request = async { anime_fire.get_recently_added_animes().await.map_err(|error| error.to_string()) };
            let fallback_request = async { animes_online.get_recently_added_animes().await.map_err(|error| error.to_string()) };
            let (primary, fallback) = tokio::join!(primary_request, fallback_request);
            let mut merged =
                merge_home_results(primary, fallback.map(|items| items.into_iter().map(prefix_fallback_recent).collect()))?;
            let mut seen = HashSet::new();
            merged.retain(|anime| seen.insert(normalized_title(&anime.title)));
            Ok(merged)
        }
    }
}

fn merge_home_results<T>(primary: Result<Vec<T>, String>, fallback: Result<Vec<T>, String>) -> Result<Vec<T>, Box<dyn Error>> {
    match (primary, fallback) {
        (Ok(mut primary), Ok(fallback)) => {
            primary.extend(fallback);
            Ok(primary)
        },
        (Ok(primary), Err(_)) => Ok(primary),
        (Err(_), Ok(fallback)) => Ok(fallback),
        (Err(primary), Err(fallback)) => {
            Err(format!("fontes de catálogo indisponíveis: AnimeFire: {primary}; AnimesOnline: {fallback}").into())
        },
    }
}

impl FetchEpisodeBookmarked for PtBrProvider {
    fn fetch_episode_bookmarked(
        &self,
        mut episode: EpisodeBookmarked,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let all_anime = self.all_anime.clone();
        let anitube = self.anitube.clone();
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        async move {
            let anime_id = episode.anime_id.clone();
            if SourceRegistry::owns_anime_id(&anime_id) && SourceRegistry::owns_episode_id(&episode.id) {
                let details = source_mesh.details(&anime_id).await.map_err(|error| -> Box<dyn Error> { error })?;
                let episodes = mesh_episodes(&details, mesh_language());
                let mut selected = resolve_mesh_episode(source_mesh, all_anime.clone(), &episode.id, mesh_language()).await?;
                selected.num_page_bookmarked = episode.number_page_bookmarked;
                return Ok((selected, episodes_to_list(&episodes)));
            }
            if EnglishProvider::owns_id(&anime_id) {
                return english.fetch_episode_bookmarked(episode).await;
            }
            let episodes = if let Some(id) = fallback_id(&anime_id) {
                animes_online.get_all_episodes(id, Languages::BrazilianPortuguese).await?
            } else {
                anime_fire.get_all_episodes(&anime_id, Languages::BrazilianPortuguese).await?
            };
            let mut selected = if english_is_preferred() {
                global_episode_fallback(all_anime, &anime_id, &episode.id).await?
            } else {
                resolve_ptbr_mesh(anime_fire, animes_online, anitube, all_anime, &anime_id, &episode.id).await?
            };
            selected.num_page_bookmarked = episode.number_page_bookmarked;
            Ok((selected, episodes_to_list(&episodes)))
        }
    }
}

impl GoToReadEpisode for PtBrProvider {
    fn read_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let all_anime = self.all_anime.clone();
        let anitube = self.anitube.clone();
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
            if SourceRegistry::owns_anime_id(&anime_id) && SourceRegistry::owns_episode_id(&episode_id) {
                let details = source_mesh.details(&anime_id).await.map_err(|error| -> Box<dyn Error> { error })?;
                let episodes = mesh_episodes(&details, mesh_language());
                let selected = resolve_mesh_episode(source_mesh, all_anime.clone(), &episode_id, mesh_language()).await?;
                return Ok((selected, episodes_to_list(&episodes)));
            }
            if EnglishProvider::owns_id(&anime_id) {
                return english.read_episode(&episode_id, &anime_id).await;
            }
            let episodes = if let Some(id) = fallback_id(&anime_id) {
                animes_online.get_all_episodes(id, Languages::BrazilianPortuguese).await?
            } else {
                anime_fire.get_all_episodes(&anime_id, Languages::BrazilianPortuguese).await?
            };
            let selected = if english_is_preferred() {
                global_episode_fallback(all_anime, &anime_id, &episode_id).await?
            } else {
                resolve_ptbr_mesh(anime_fire, animes_online, anitube, all_anime, &anime_id, &episode_id).await?
            };
            Ok((selected, episodes_to_list(&episodes)))
        }
    }
}

impl AnimePageProvider for PtBrProvider {
    fn get_episodes(
        &self,
        anime_id: &str,
        filters: EpisodeFilters,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetEpisodesResponse, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        let anime_id = anime_id.to_string();
        async move {
            if SourceRegistry::owns_anime_id(&anime_id) {
                let details = source_mesh.details(&anime_id).await.map_err(|error| -> Box<dyn Error> { error })?;
                let mut episodes = mesh_episodes(&details, mesh_language());
                if matches!(filters.order, super::EpisodeOrderBy::Descending) {
                    episodes.reverse();
                }
                let total = episodes.len() as u32;
                let from = pagination.index_to_slice_from().min(episodes.len());
                let to = pagination.to_index(episodes.len());
                return Ok(GetEpisodesResponse {
                    episodes: episodes[from..to].to_vec(),
                    total_episodes: total,
                });
            }
            if EnglishProvider::owns_id(&anime_id) {
                return english.get_episodes(&anime_id, filters, pagination).await;
            }
            if let Some(id) = fallback_id(&anime_id) {
                let mut response = animes_online.get_episodes(id, filters, pagination).await?;
                response.episodes = response.episodes.into_iter().map(prefix_fallback_episode).collect();
                Ok(response)
            } else {
                anime_fire.get_episodes(&anime_id, filters, pagination).await
            }
        }
    }

    fn get_all_episodes(
        &self,
        anime_id: &str,
        language: Languages,
    ) -> impl Future<Output = Result<Vec<Episode>, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        let anime_id = anime_id.to_string();
        async move {
            if SourceRegistry::owns_anime_id(&anime_id) {
                let details = source_mesh.details(&anime_id).await.map_err(|error| -> Box<dyn Error> { error })?;
                return Ok(mesh_episodes(&details, language));
            }
            if EnglishProvider::owns_id(&anime_id) {
                return english.get_all_episodes(&anime_id, language).await;
            }
            if let Some(id) = fallback_id(&anime_id) {
                Ok(animes_online
                    .get_all_episodes(id, language)
                    .await?
                    .into_iter()
                    .map(prefix_fallback_episode)
                    .collect())
            } else {
                anime_fire.get_all_episodes(&anime_id, language).await
            }
        }
    }
}

impl SearchPageProvider for PtBrProvider {
    type FiltersHandler = AnimeFireFilterProvider;
    type InnerState = ();
    type Widget = AnimeFireFilterWidget;

    fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        _filters: Self::InnerState,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetAnimesResponse, Box<dyn Error>>> + Send {
        let english = self.english.clone();
        let source_mesh = self.source_mesh.clone();
        let raw_term = search_term.map(|term| term.get().to_string());
        async move {
            let Some(query) = raw_term.filter(|query| !query.trim().is_empty()) else {
                return Ok(GetAnimesResponse::default());
            };
            if english_is_preferred() {
                let english_request = async {
                    english
                        .search_animes(SearchTerm::trimmed_lowercased(&query), (), Pagination {
                            current_page: 1,
                            items_per_page: 100,
                            total_items: 0,
                        })
                        .await
                        .map_err(|error| error.to_string())
                };
                let mesh_request = source_mesh.search(&query, "en");
                let (english_result, mesh_result) = tokio::join!(english_request, mesh_request);
                let mut animes = english_result.unwrap_or_default().animes;
                let mut seen = animes.iter().map(|anime| normalized_title(&anime.title)).collect::<HashSet<_>>();
                for anime in mesh_result
                    .unwrap_or_default()
                    .into_iter()
                    .map(|anime| mesh_search_result(anime, Languages::English))
                {
                    if seen.insert(normalized_title(&anime.title)) {
                        animes.push(anime);
                    }
                }
                let total = animes.len() as u32;
                let from = pagination.index_to_slice_from().min(animes.len());
                let to = pagination.to_index(animes.len());
                return Ok(GetAnimesResponse {
                    animes: animes[from..to].to_vec(),
                    total_animes: total,
                    next_page: to < total as usize,
                });
            }
            let animes = source_mesh
                .search(&query, "pt-BR")
                .await
                .map_err(|error| -> Box<dyn Error> { error })?
                .into_iter()
                .map(|anime| mesh_search_result(anime, Languages::BrazilianPortuguese))
                .collect::<Vec<_>>();
            let total_animes = animes.len() as u32;
            let from = pagination.index_to_slice_from().min(animes.len());
            let to = pagination.to_index(animes.len());
            Ok(GetAnimesResponse {
                animes: animes[from..to].to_vec(),
                total_animes,
                next_page: to < total_animes as usize,
            })
        }
    }
}

impl SearchAnimePanel for PtBrProvider {}
impl ReaderPageProvider for PtBrProvider {}

impl FeedPageProvider for PtBrProvider {
    fn get_latest_episodes(&self, anime_id: &str) -> impl Future<Output = Result<Vec<LatestEpisode>, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let english = self.english.clone();
        let anime_id = anime_id.to_string();
        async move {
            if EnglishProvider::owns_id(&anime_id) || english_is_preferred() {
                return english.get_latest_episodes(&anime_id).await;
            }
            if let Some(id) = fallback_id(&anime_id) {
                animes_online.get_latest_episodes(id).await
            } else {
                anime_fire.get_latest_episodes(&anime_id).await
            }
        }
    }

    fn find_anime_by_title(&self, title: &str) -> impl Future<Output = Result<Option<Anime>, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let english = self.english.clone();
        let title = title.to_string();
        async move {
            if english_is_preferred() {
                return english.find_anime_by_title(&title).await;
            }
            let primary_request = async { anime_fire.find_anime_by_title(&title).await.map_err(|error| error.to_string()) };
            let fallback_request = async { animes_online.find_anime_by_title(&title).await.map_err(|error| error.to_string()) };
            let (primary, fallback) = tokio::join!(primary_request, fallback_request);
            match primary {
                Ok(Some(anime)) => Ok(Some(anime)),
                _ => fallback.map(|anime| anime.map(prefix_fallback_anime)).map_err(Into::into),
            }
        }
    }
}

impl AnimeProvider for PtBrProvider {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_ids_round_trip_without_colliding_with_animefire() {
        let prefixed = prefix_fallback_id("naruto");

        assert_eq!("animes-online::naruto", prefixed);
        assert_eq!(Some("naruto"), fallback_id(&prefixed));
        assert_eq!(None, fallback_id("naruto-dublado-todos-os-episodios"));
    }

    #[tokio::test]
    #[ignore = "live cross-provider fallback; run explicitly"]
    async fn animefire_slug_resolves_through_english_fallback() {
        let episode = global_episode_fallback(
            AllAnimeProvider::new(),
            "naruto-shippuuden-dublado-todos-os-episodios",
            "naruto-shippuuden-dublado::1",
        )
        .await
        .expect("AllAnime fallback should resolve the equivalent title and episode");

        assert_eq!(Languages::English, episode.language);
        assert_eq!(Some("AllAnime English"), episode.video_source.as_deref());
        assert!(!episode.playable_streams().is_empty());
    }

    #[tokio::test]
    #[ignore = "live AnimesOnline catalog to AnimeFire playback bridge"]
    async fn animes_online_episode_prefers_a_direct_ptbr_stream() {
        let episode = anime_fire_episode_fallback(AnimeFire::new(), "naruto", "naruto-classico-episodio-1")
            .await
            .expect("the catalog episode should resolve through a direct PT-BR source");

        assert_eq!(Languages::BrazilianPortuguese, episode.language);
        assert_eq!(Some("AnimeFire PT-BR"), episode.video_source.as_deref());
        assert!(!episode.playable_streams().is_empty());
    }

    #[tokio::test]
    #[ignore = "live PT-BR mesh + AniTube fallback"]
    async fn mob_psycho_mesh_contains_a_verified_anitube_fallback() {
        let episode = resolve_ptbr_mesh(
            AnimeFire::new(),
            AnimesOnline::new(),
            AniTubeProvider::new(),
            AllAnimeProvider::new(),
            "mob-psycho-100-todos-os-episodios",
            "mob-psycho-100::1",
        )
        .await
        .expect("Mob Psycho 100 should resolve in the PT-BR mesh");

        assert!(episode.streams.iter().any(|stream| stream.provider == "anitube"));
    }
}
