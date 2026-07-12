use std::collections::HashSet;
use std::error::Error;
use std::future::Future;

use anime_tui::SearchTerm;
use bytes::Bytes;

use super::anime_fire::{AnimeFire, AnimeFireFilterProvider, AnimeFireFilterWidget};
use super::animes_online::AnimesOnline;
use super::{
    Anime, AnimePageProvider, AnimeProvider, AnimeProviders, DecodeBytesToImage, Episode, EpisodeBookmarked, EpisodeFilters,
    EpisodePageUrl, EpisodeToRead, FeedPageProvider, FetchEpisodeBookmarked, GetAnimesResponse, GetEpisodePages,
    GetEpisodesResponse, GetRawImage, GoToReadEpisode, HomePageAnimeProvider, Languages, LatestEpisode, ListOfEpisodes, Pagination,
    PopularAnime, ProviderIdentity, ReaderPageProvider, RecentlyAddedAnime, SearchAnime, SearchAnimeById, SearchAnimePanel,
    SearchEpisodeById, SearchPageProvider,
};
use crate::config::ImageQuality;

const ANIMES_ONLINE_PREFIX: &str = "animes-online::";

/// Cadeia PT-BR usada no runtime. O AnimeFire continua prioritário por entregar
/// MP4 direto; AnimesOnline amplia o catálogo quando o título não existe nele.
#[derive(Clone, Default)]
pub struct PtBrProvider {
    anime_fire: AnimeFire,
    animes_online: AnimesOnline,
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

fn normalized_title(title: &str) -> String {
    title
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl ProviderIdentity for PtBrProvider {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::AnimeFire
    }
}

impl GetRawImage for PtBrProvider {
    fn get_raw_image(&self, url: &str) -> impl Future<Output = Result<Bytes, Box<dyn Error>>> + Send {
        self.anime_fire.get_raw_image(url)
    }
}

impl DecodeBytesToImage for PtBrProvider {}

impl SearchAnimeById for PtBrProvider {
    fn get_anime_by_id(&self, anime_id: &str) -> impl Future<Output = Result<Anime, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let anime_id = anime_id.to_string();
        async move {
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
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
            if let Some(id) = fallback_id(&anime_id) {
                animes_online.search_episode(&episode_id, id).await
            } else {
                anime_fire.search_episode(&episode_id, &anime_id).await
            }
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
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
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
        async move { anime_fire.get_popular_animes().await }
    }

    fn get_recently_added_animes(&self) -> impl Future<Output = Result<Vec<RecentlyAddedAnime>, Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        async move { anime_fire.get_recently_added_animes().await }
    }
}

impl FetchEpisodeBookmarked for PtBrProvider {
    fn fetch_episode_bookmarked(
        &self,
        mut episode: EpisodeBookmarked,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        async move {
            if let Some(id) = fallback_id(&episode.anime_id).map(str::to_string) {
                episode.anime_id = id;
                animes_online.fetch_episode_bookmarked(episode).await
            } else {
                anime_fire.fetch_episode_bookmarked(episode).await
            }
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
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        async move {
            if let Some(id) = fallback_id(&anime_id) {
                animes_online.read_episode(&episode_id, id).await
            } else {
                anime_fire.read_episode(&episode_id, &anime_id).await
            }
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
        let anime_id = anime_id.to_string();
        async move {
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
        let anime_id = anime_id.to_string();
        async move {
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
        let anime_fire = self.anime_fire.clone();
        let animes_online = self.animes_online.clone();
        let raw_term = search_term.map(|term| term.get().to_string());
        async move {
            let mut provider_page = pagination.clone();
            provider_page.items_per_page = pagination.items_per_page.div_ceil(2);
            let fallback_page = provider_page.clone();
            let primary_term = raw_term.as_deref().and_then(SearchTerm::trimmed_lowercased);
            let fallback_term = raw_term.as_deref().and_then(SearchTerm::trimmed_lowercased);
            let primary_request = async {
                anime_fire
                    .search_animes(primary_term, (), provider_page)
                    .await
                    .map_err(|error| error.to_string())
            };
            let fallback_request = async {
                animes_online
                    .search_animes(fallback_term, (), fallback_page)
                    .await
                    .map_err(|error| error.to_string())
            };
            let (primary, fallback) = tokio::join!(primary_request, fallback_request);
            if let (Err(primary_error), Err(fallback_error)) = (&primary, &fallback) {
                return Err(
                    format!("fontes PT-BR indisponíveis: AnimeFire: {}; AnimesOnline: {}", primary_error, fallback_error).into()
                );
            }

            let primary = primary.unwrap_or_default();
            let fallback = fallback.unwrap_or_default();
            let total_animes = primary.total_animes.saturating_add(fallback.total_animes);
            let mut animes = primary.animes;
            let mut seen = animes.iter().map(|anime| normalized_title(&anime.title)).collect::<HashSet<_>>();
            for anime in fallback.animes.into_iter().map(prefix_fallback_search) {
                if seen.insert(normalized_title(&anime.title)) {
                    animes.push(anime);
                }
            }
            Ok(GetAnimesResponse {
                animes,
                total_animes,
                next_page: primary.next_page || fallback.next_page,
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
        let anime_id = anime_id.to_string();
        async move {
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
        let title = title.to_string();
        async move {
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
}
