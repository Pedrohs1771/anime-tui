use std::future::Future;

use bytes::Bytes;
use image::{DynamicImage, RgbaImage};

use super::*;

#[derive(Clone, Default)]
pub struct FixtureAnimeProvider;

impl ProviderIdentity for FixtureAnimeProvider {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::Fixture
    }
}

impl GetRawImage for FixtureAnimeProvider {
    fn get_raw_image(&self, _url: &str) -> impl Future<Output = Result<Bytes, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(Bytes::new()) })
    }
}

impl DecodeBytesToImage for FixtureAnimeProvider {
    fn get_image(&self, _cover_img_url: &str) -> impl Future<Output = Result<DynamicImage, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(DynamicImage::ImageRgba8(RgbaImage::new(100, 100))) })
    }
}

impl SearchAnimeById for FixtureAnimeProvider {
    fn get_anime_by_id(&self, anime_id: &str) -> impl Future<Output = Result<Anime, Box<dyn Error>>> + Send {
        Box::pin(async move {
            Ok(Anime {
                id: anime_id.to_string(),
                id_safe_for_download: anime_id.to_string(),
                title: format!("Fixture Anime {}", anime_id),
                genres: vec![],
                description: "A mocked anime for testing.".to_string(),
                status: AnimeStatus::Completed,
                cover_img_url: "mock_url".to_string(),
                languages: vec![Languages::English],
                rating: "safe".to_string(),
                episode_count: Some(12),
                artist: None,
                author: None,
            })
        })
    }
}

impl HomePageAnimeProvider for FixtureAnimeProvider {
    fn get_popular_animes(&self) -> impl Future<Output = Result<Vec<PopularAnime>, Box<dyn Error>>> + Send {
        Box::pin(async {
            Ok(vec![PopularAnime {
                id: "1".to_string(),
                title: "Popular Fixture 1".to_string(),
                genres: vec![],
                description: "Desc".to_string(),
                status: Some(AnimeStatus::Ongoing),
                cover_img_url: "url".to_string(),
            }])
        })
    }

    fn get_recently_added_animes(&self) -> impl Future<Output = Result<Vec<RecentlyAddedAnime>, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(vec![]) })
    }
}

impl GetEpisodePages for FixtureAnimeProvider {
    fn get_episode_pages_url_with_extension(
        &self,
        _episode_id: &str,
        _anime_id: &str,
        _image_quality: ImageQuality,
    ) -> impl Future<Output = Result<Vec<EpisodePageUrl>, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(vec![]) })
    }
}

impl SearchEpisodeById for FixtureAnimeProvider {
    fn search_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<EpisodeToRead, Box<dyn Error>>> + Send {
        Box::pin(async move {
            Ok(EpisodeToRead {
                id: episode_id.to_string(),
                title: "Mocked Episode".to_string(),
                number: EpisodeNumber::default(),
                installment_number: Some("1".to_string()),
                num_page_bookmarked: None,
                language: Languages::English,
                pages_url: vec![],
                video_quality: None,
                video_source: Some("Fixture".to_string()),
                streams: vec![],
            })
        })
    }
}

impl FetchEpisodeBookmarked for FixtureAnimeProvider {
    fn fetch_episode_bookmarked(
        &self,
        _episode: EpisodeBookmarked,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        Box::pin(async { Err("Not implemented".into()) })
    }
}

impl GoToReadEpisode for FixtureAnimeProvider {
    fn read_episode(
        &self,
        _episode_id: &str,
        _anime_id: &str,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        Box::pin(async { Err("Not implemented".into()) })
    }
}

impl AnimePageProvider for FixtureAnimeProvider {
    fn get_episodes(
        &self,
        _anime_id: &str,
        _filters: EpisodeFilters,
        _pagination: Pagination,
    ) -> impl Future<Output = Result<GetEpisodesResponse, Box<dyn Error>>> + Send {
        Box::pin(async {
            Ok(GetEpisodesResponse {
                episodes: vec![Episode {
                    id: "e1".to_string(),
                    id_safe_for_download: "e1".to_string(),
                    anime_id: "a1".to_string(),
                    title: "Episode 1".to_string(),
                    language: Languages::English,
                    episode_number: "1".to_string(),
                    installment_number: Some("1".to_string()),
                    scanlator: None,
                    publication_date: None,
                }],
                total_episodes: 1,
            })
        })
    }

    fn get_all_episodes(
        &self,
        _anime_id: &str,
        _language: Languages,
    ) -> impl Future<Output = Result<Vec<Episode>, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(vec![]) })
    }
}

impl SearchAnimePanel for FixtureAnimeProvider {}
impl ReaderPageProvider for FixtureAnimeProvider {}

use crate::view::widgets::StatefulWidgetFrame;

#[derive(Default)]
pub struct FixtureFilterProvider {
    pub is_open: bool,
}

impl EventHandler for FixtureFilterProvider {
    fn handle_events(&mut self, _events: Events) {}
}

static STATE: () = ();

impl FiltersHandler for FixtureFilterProvider {
    type InnerState = ();

    fn toggle(&mut self) {
        self.is_open = !self.is_open;
    }

    fn is_open(&self) -> bool {
        self.is_open
    }

    fn get_state(&self) -> &Self::InnerState {
        &STATE
    }

    fn is_typing(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub struct FixtureFilterWidget;

impl StatefulWidgetFrame for FixtureFilterWidget {
    type State = FixtureFilterProvider;

    fn render(&mut self, _area: ratatui::layout::Rect, _frame: &mut ratatui::Frame<'_>, _state: &mut Self::State) {}
}
impl FiltersWidget for FixtureFilterWidget {
    type FilterState = FixtureFilterProvider;
}

impl SearchPageProvider for FixtureAnimeProvider {
    type FiltersHandler = FixtureFilterProvider;
    type InnerState = ();
    type Widget = FixtureFilterWidget;

    fn search_animes(
        &self,
        _search_term: Option<SearchTerm>,
        _filters: Self::InnerState,
        _pagination: Pagination,
    ) -> impl Future<Output = Result<GetAnimesResponse, Box<dyn Error>>> + Send {
        Box::pin(async {
            Ok(GetAnimesResponse {
                animes: vec![],
                total_animes: 0,
                next_page: false,
            })
        })
    }
}

impl FeedPageProvider for FixtureAnimeProvider {
    fn get_latest_episodes(&self, _anime_id: &str) -> impl Future<Output = Result<Vec<LatestEpisode>, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(vec![]) })
    }

    fn find_anime_by_title(&self, _title: &str) -> impl Future<Output = Result<Option<Anime>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        Box::pin(async move { provider.get_anime_by_id("fixture").await.map(Some) })
    }
}

impl AnimeProvider for FixtureAnimeProvider {}
