//! # AnimePill Provider Module
//!
//! This module provides an implementation of the [`AnimeProvider`] trait for the AnimePill website
//! (`https://mangapill.com`). It handles fetching anime data, episodes, images, and search results
//! from the AnimePill website.
//!
//! ## Overview
//!
//! The `AnimePillProvider` struct implements various traits that enable it to:
//! - Fetch anime information by ID
//! - Search for animes with filters
//! - Retrieve episode lists and individual episodes
//! - Get episode page images
//! - Fetch popular and recently added animes from the home page
//! - Get latest episodes for feed functionality
//!
//! ## Key Features
//!
//! - **Caching**: All requests are cached with different durations based on content type
//! - **HTML Parsing**: Uses scrapers to parse HTML responses from the website
//! - **Browser-like Headers**: Mimics browser behavior to avoid Cloudflare blocking
//! - **Error Handling**: Comprehensive error types for different failure scenarios
//!
//! ## Important Notes
//!
//! - AnimePill only provides English language content
//! - Installment information and episode titles are not available
//! - Image quality settings do not apply (only one quality available)
//! - The `Referer` header is required for episode page requests to bypass Cloudflare
//!
//! ## Module Structure
//!
//! - `filter_state`: Defines filter state and handler for search functionality
//! - `filter_widget`: UI widget for displaying and interacting with filters
//! - `response`: Contains parsers and scrapers for extracting data from HTML responses
use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use http::header::{ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CACHE_CONTROL, CONNECTION, HOST, REFERER};
use http::{HeaderMap, HeaderValue, StatusCode};
use anime_tui::SearchTerm;
use reqwest::{Client, Url};
use response::{LatestAnimes, PopularAnimesAnimePill};

use super::{
    Episode, EpisodeFilters, EpisodeOrderBy, EpisodePageUrl, DecodeBytesToImage, FeedPageProvider, FetchEpisodeBookmarked,
    GetEpisodePages, GetEpisodesResponse, GetAnimesResponse, GetRawImage, GoToReadEpisode, HomePageAnimeProvider, Languages,
    LatestEpisode, ListOfEpisodes, Anime, AnimePageProvider, AnimeProvider, AnimeProviders, Pagination, PopularAnime,
    ProviderIdentity, ReaderPageProvider, RecentlyAddedAnime, SearchEpisodeById, SearchAnimeById, SearchAnimePanel,
    SearchPageProvider,
};
use crate::backend::cache::{CacheDuration, Cacher, InsertEntry};
use crate::backend::html_parser::HtmlElement;
use crate::backend::html_parser::scraper::Scraper;
use crate::backend::anime_provider::mangapill::filter_state::{AnimePillFilterState, AnimePillFiltersProvider};
use crate::backend::anime_provider::mangapill::filter_widget::AnimePillFilterWidget;
use crate::backend::anime_provider::mangapill::response::{
    EpisodePageDataError, EpisodePageDataParser, EpisodePagesScraper, EpisodesError, LatestAnimeError, AnimePageDataParser,
    AnimePageError, AnimePillEpisodesParser, PopularAnimeParseError, SearchPageError, SearchPageAnimesParser,
};
use crate::backend::anime_provider::{EpisodeToRead, Genres, SearchAnime};
use crate::global::get_random_user_agent;

pub mod filter_state;
pub mod filter_widget;
mod response;

/// Base URL for the AnimePill website
static ANIME_PILL_URL: &str = "https://mangapill.com";

/// AnimePill provider implementation for fetching anime data from `https://mangapill.com`
///
/// This struct implements the [`AnimeProvider`] trait and provides functionality to interact
/// with the AnimePill website. It handles HTTP requests, HTML parsing, caching, and data
/// transformation.
///
/// ## Important Limitations
///
/// - **Installment Information**: AnimePill does not provide installment numbers for episodes
/// - **Episode Titles**: Episode titles are not available from the API
/// - **Language Support**: Only English language content is available
/// - **Image Quality**: Image quality settings are ignored as only one quality is available
/// - **URL Format**:
///   - Anime pages: `https://mangapill.com/anime/{id}/{slug}`
///   - Episode pages: `https://mangapill.com/episodes/{id}-{episode_id}/{slug}`
///
/// ## Browser Headers
///
/// The provider uses browser-like headers including a random user agent to avoid detection.
/// The `Referer` header (`https://mangapill.com/`) is required for episode page requests
/// to bypass Cloudflare protection.
///
/// ## Caching Strategy
///
/// Different cache durations are used based on content type:
/// - Episode pages: Long duration (rarely change)
/// - Anime pages: Very long duration (static content)
/// - Home page: Short duration (updates frequently)
/// - Search results: Very short duration (highly dynamic)
///
/// ## Fields
///
/// - `client`: HTTP client configured with browser-like headers and cookie support
/// - `base_url`: Base URL for AnimePill website
/// - `cache_provider`: Cache implementation for storing responses
#[derive(Clone, Debug)]
pub struct AnimePillProvider {
    /// HTTP client for making requests to AnimePill
    client: Client,
    /// Base URL of the AnimePill website
    base_url: Url,
    /// Cache provider for storing and retrieving cached responses
    cache_provider: Arc<dyn Cacher>,
}

impl AnimePillProvider {
    /// Cache duration for episode pages (long-lived, rarely change)
    const EPISODE_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::Long;
    /// Cache duration for home page content (short-lived, updates frequently)
    const HOME_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::Short;
    /// Cache duration for anime detail pages (very long-lived, static content)
    const ANIME_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::LongLong;
    /// Cache duration for search results (very short-lived, highly dynamic)
    /// The search page cache is the shortest because it may change a lot
    const SEARCH_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::VeryShort;

    /// Creates a new `AnimePillProvider` instance
    ///
    /// # Arguments
    ///
    /// * `base_url` - The base URL for the AnimePill website
    /// * `cache_provider` - A cache implementation for storing HTTP responses
    ///
    /// # Returns
    ///
    /// A new `AnimePillProvider` instance with:
    /// - HTTP client configured with browser-like headers
    /// - Cookie store enabled for session management
    /// - 30-second timeout for requests
    /// - Random user agent to avoid detection
    ///
    /// # Headers Configured
    ///
    /// The client is configured with headers that mimic a real browser:
    /// - `Referer`: Set to AnimePill base URL (required for Cloudflare bypass)
    /// - `Host`: mangapill.com
    /// - `Accept`: HTML and JSON content types
    /// - `Accept-Encoding`: gzip, deflate
    /// - `Accept-Language`: en-US, en
    /// - `Connection`: keep-alive
    /// - `DNT`: 1 (Do Not Track)
    /// - Various `sec-fetch-*` headers for browser compatibility
    pub fn new(base_url: Url, cache_provider: Arc<dyn Cacher>) -> Self {
        let mut default_headers = HeaderMap::new();

        default_headers.insert(REFERER, HeaderValue::from_static(ANIME_PILL_URL));
        default_headers.insert(HOST, HeaderValue::from_static("mangapill.com"));
        default_headers.insert(ACCEPT, HeaderValue::from_static("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"));

        default_headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, deflate"));
        default_headers.insert(CACHE_CONTROL, HeaderValue::from_static("max-age=604800"));
        default_headers.insert(
            ACCEPT,
            HeaderValue::from_static("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8,application/json"),
        );

        default_headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.5"));
        default_headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));

        default_headers.insert("DNT", HeaderValue::from_static("1"));
        default_headers.insert("sec-fetch-site", HeaderValue::from_static("none"));
        default_headers.insert("sec-fetch-mode", HeaderValue::from_static("navigate"));
        default_headers.insert("sec-fetch-user", HeaderValue::from_static("?1"));
        default_headers.insert("sec-fetch-dest", HeaderValue::from_static("document"));

        let client = Client::builder()
            .cookie_store(true)
            .timeout(Duration::from_secs(30))
            .default_headers(default_headers)
            .user_agent(get_random_user_agent())
            .build()
            .unwrap();

        Self {
            client,
            base_url,
            cache_provider,
        }
    }

    /// Maps HTML document to a `EpisodeToRead` structure
    ///
    /// Parses the HTML content of a episode page and extracts episode information
    /// including the anime title, episode number, and page URLs.
    ///
    /// # Arguments
    ///
    /// * `doc` - HTML content of the episode page
    /// * `episode_id` - The episode identifier
    ///
    /// # Returns
    ///
    /// A `EpisodeToRead` struct containing:
    /// - Episode ID
    /// - Anime title (used as episode title since episode titles aren't available)
    /// - Episode number
    /// - Page URLs for all images in the episode
    ///
    /// # Errors
    ///
    /// Returns `EpisodePageDataError` if the HTML cannot be parsed or required
    /// data is missing.
    fn map_episode_to_read(&self, doc: String, episode_id: &str) -> Result<EpisodeToRead, EpisodePageDataError> {
        let html_parser = Scraper::new(HtmlElement::new(doc));
        let parser = EpisodePageDataParser::new(html_parser);

        let episode = parser.scrape_page()?;

        let episode: EpisodeToRead = EpisodeToRead {
            id: episode_id.to_string(),
            title: episode.anime_title,
            number: episode.number.to_string().parse().unwrap(),
            installment_number: None,
            num_page_bookmarked: None,
            language: Languages::default(),
            pages_url: episode.pages_url,
        };
        Ok(episode)
    }

    /// Maps HTML document to a `Anime` structure
    ///
    /// Parses the HTML content of a anime detail page and extracts comprehensive
    /// anime information including title, description, status, genres, and cover image.
    ///
    /// # Arguments
    ///
    /// * `doc` - HTML content of the anime page
    /// * `anime_id` - The anime identifier (e.g., "anime/580/blue-lock")
    ///
    /// # Returns
    ///
    /// A `Anime` struct containing:
    /// - Full anime ID and safe ID for downloads
    /// - Title and description
    /// - Publication status (Ongoing, Completed, etc.)
    /// - Genres/tags
    /// - Cover image URL
    /// - Language (always English for AnimePill)
    ///
    /// # Errors
    ///
    /// Returns `AnimePageError` if the HTML cannot be parsed, required data is missing,
    /// or the anime ID format is invalid.
    fn map_anime(&self, doc: String, anime_id: &str) -> Result<Anime, AnimePageError> {
        let html_parser = Scraper::new(HtmlElement::new(doc));
        let parser = AnimePageDataParser::new(html_parser);

        let anime = parser.scrape_anime_page()?;

        let id_safe_for_download = anime_id
            .split("/")
            .nth(1)
            .ok_or(format!("Could not extract id for anime: {}", anime_id))?
            .to_string();

        let anime = Anime {
            id: anime_id.to_string(),
            title: anime.title,
            description: anime.description.unwrap_or("No description".to_string()),
            status: anime.status.into(),
            cover_img_url: anime.cover_url,
            languages: vec![Languages::English],
            genres: anime.tags.into_iter().map(Genres::from).collect(),
            id_safe_for_download,
            ..Default::default()
        };

        Ok(anime)
    }

    /// Maps HTML document to a list of popular animes
    ///
    /// Parses the home page HTML to extract the list of popular animes displayed
    /// on the front page.
    ///
    /// # Arguments
    ///
    /// * `doc` - HTML content of the home page
    ///
    /// # Returns
    ///
    /// A vector of `PopularAnime` structs, each containing:
    /// - Anime ID and page URL
    /// - Title
    /// - Cover image URL
    /// - Description (latest episode number if available)
    ///
    /// # Errors
    ///
    /// Returns `PopularAnimeParseError` if the HTML cannot be parsed or the
    /// popular animes section is missing.
    fn map_popular_animes(&self, doc: String) -> Result<Vec<PopularAnime>, PopularAnimeParseError> {
        let html_parser = Scraper::new(HtmlElement::new(doc));
        let parser = PopularAnimesAnimePill::new(html_parser);

        let animes: Vec<PopularAnime> = parser
            .scrape_popular_animes()?
            .into_iter()
            .map(|ma| {
                let anime: PopularAnime = PopularAnime {
                    id: ma.page_url,
                    title: ma.title,
                    genres: vec![],
                    description: ma.latest_episode.map(|la| format!("Latest episode: {la}")).unwrap_or("".to_string()),
                    status: None,
                    cover_img_url: ma.cover_url,
                };
                anime
            })
            .collect();

        Ok(animes)
    }

    /// Maps HTML document to a list of recently added animes
    ///
    /// Parses the home page HTML to extract the list of recently added/updated animes
    /// displayed on the front page.
    ///
    /// # Arguments
    ///
    /// * `doc` - HTML content of the home page
    ///
    /// # Returns
    ///
    /// A vector of `RecentlyAddedAnime` structs, each containing:
    /// - Anime ID and page URL
    /// - Title
    /// - Cover image URL
    /// - Description (latest episode number if available)
    ///
    /// # Errors
    ///
    /// Returns `LatestAnimeError` if the HTML cannot be parsed or the
    /// recently added section is missing.
    fn map_latest_animes(&self, doc: String) -> Result<Vec<RecentlyAddedAnime>, LatestAnimeError> {
        let html_parser = Scraper::new(HtmlElement::new(doc));
        let parser = LatestAnimes::new(html_parser);

        let animes: Vec<RecentlyAddedAnime> = parser
            .scrape_latest_animes()?
            .into_iter()
            .map(|ma| {
                let anime: RecentlyAddedAnime = RecentlyAddedAnime {
                    id: ma.page_url,
                    title: ma.title,
                    description: ma.latest_episode.map(|la| format!("Latest episode: {la}")).unwrap_or("".to_string()),
                    cover_img_url: ma.cover_url,
                };
                anime
            })
            .collect();
        Ok(animes)
    }

    /// Maps HTML document to a paginated list of episodes
    ///
    /// Parses the anime detail page HTML to extract all episodes, applies filters
    /// (ordering), and paginates the results.
    ///
    /// # Arguments
    ///
    /// * `doc` - HTML content of the anime page
    /// * `anime_id` - The anime identifier
    /// * `filters` - Episode filters (ordering, etc.)
    /// * `pagination` - Pagination parameters (current page, items per page)
    ///
    /// # Returns
    ///
    /// A `GetEpisodesResponse` containing:
    /// - Paginated list of episodes
    /// - Total number of episodes
    ///
    /// # Notes
    ///
    /// - Episodes are sorted based on `filters.order` (Ascending/Descending)
    /// - Episode titles are empty strings (not provided by AnimePill)
    /// - Installment numbers are always `None` (not provided by AnimePill)
    ///
    /// # Errors
    ///
    /// Returns `EpisodesError` if the HTML cannot be parsed or the episodes
    /// section is missing.
    fn map_episodes_from_anime_page(
        &self,
        doc: String,
        anime_id: &str,
        filters: EpisodeFilters,
        pagination: Pagination,
    ) -> Result<GetEpisodesResponse, EpisodesError> {
        let html_parser = Scraper::new(HtmlElement::new(doc));
        let parser = AnimePillEpisodesParser::new(html_parser);

        let pages = parser.scrape_list_of_episodes()?;
        let total = pages.episodes.len();

        let mut episodes: Vec<Episode> = pages
            .episodes
            .into_iter()
            .map(|cha| Episode {
                id_safe_for_download: cha.full_url.split("/").nth(1).unwrap().to_string(),
                id: cha.full_url,
                anime_id: anime_id.to_string(),
                title: "".to_string(),
                episode_number: cha.number,
                ..Default::default()
            })
            .collect();

        if filters.order == EpisodeOrderBy::Ascending {
            episodes.reverse();
        }

        let res = GetEpisodesResponse {
            episodes: episodes
                .into_iter()
                .skip((pagination.items_per_page * (pagination.current_page - 1)) as usize)
                .take(pagination.items_per_page as usize)
                .collect(),
            total_episodes: total as u32,
        };

        Ok(res)
    }

    /// Maps HTML document to search results
    ///
    /// Parses the search page HTML to extract anime search results and determines
    /// if there are more pages available.
    ///
    /// # Arguments
    ///
    /// * `doc` - HTML content of the search results page
    /// * `_filters` - Filter state (currently unused for AnimePill)
    /// * `_pagination` - Pagination parameters (currently unused in mapping)
    ///
    /// # Returns
    ///
    /// A `GetAnimesResponse` containing:
    /// - List of matching animes with basic information
    /// - Total number of results (estimated if pagination exists)
    /// - Whether a next page is available
    ///
    /// # Notes
    ///
    /// - If pagination controls are found, total is set to 10000 (estimated)
    /// - All results are marked as English language
    /// - Status information is included when available
    ///
    /// # Errors
    ///
    /// Returns `SearchPageError` if the HTML cannot be parsed or the search
    /// results section is missing.
    fn map_search_result(
        &self,
        doc: String,
        _filters: <Self as SearchPageProvider>::InnerState,
        _pagination: Pagination,
    ) -> Result<GetAnimesResponse, SearchPageError> {
        let html_parser = Scraper::new(HtmlElement::new(doc));
        let parser = SearchPageAnimesParser::new(html_parser);

        let search_result = parser.scrape_search_page()?;
        let mut total = search_result.animes.len();

        let animes: Vec<SearchAnime> = search_result
            .animes
            .into_iter()
            .map(|ma| SearchAnime {
                id: ma.page_url,
                cover_img_url: ma.cover_url,
                title: ma.title,
                status: Some(ma.status.into()),
                languages: vec![Languages::English],
                ..Default::default()
            })
            .collect();

        if search_result.next_page.is_some() || search_result.previous_page.is_some() {
            total = 10000;
        }

        Ok(GetAnimesResponse {
            animes,
            total_animes: total as u32,
            next_page: search_result.next_page.is_some(),
        })
    }

    /// Creates a new `AnimePillProvider` with the default AnimePill URL
    ///
    /// Convenience method that initializes the provider with the standard
    /// AnimePill base URL (`https://mangapill.com`).
    ///
    /// # Arguments
    ///
    /// * `cache_provider` - A cache implementation for storing HTTP responses
    ///
    /// # Returns
    ///
    /// A new `AnimePillProvider` instance configured for the official AnimePill website
    #[inline]
    pub fn init(cache_provider: Arc<dyn Cacher>) -> Self {
        Self::new(ANIME_PILL_URL.parse().unwrap(), cache_provider)
    }

    /// Fetches a episode by ID with caching support
    ///
    /// Retrieves episode data from cache if available, otherwise fetches from
    /// the AnimePill website and caches the result.
    ///
    /// # Arguments
    ///
    /// * `episode_id` - The episode identifier (e.g., "episodes/9183-10009000/someone-hertz-episode-9")
    ///
    /// # Returns
    ///
    /// A `EpisodeToRead` struct containing episode information and page URLs
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The HTTP request fails
    /// - The response status is not OK
    /// - The HTML cannot be parsed
    /// - Required episode data is missing
    async fn get_episode(&self, episode_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
        let url = format!("{}{}", self.base_url, episode_id);
        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let episode = self.map_episode_to_read(doc, episode_id)?;

                Ok(episode)
            },
            None => {
                let response = self.client.get(&url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "anime page with id:  could not be found on AnimePill, more details about the response:
                        {response:#?}"
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &url,
                        data: doc.as_bytes(),
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                Ok(self.map_episode_to_read(doc, episode_id)?)
            },
        }
    }

    /// Fetches the complete list of episodes for a anime with caching support
    ///
    /// Retrieves all episodes for a anime from cache if available, otherwise
    /// fetches from the AnimePill website and caches the result.
    ///
    /// # Arguments
    ///
    /// * `anime_id` - The anime identifier (e.g., "anime/9183/someone-hertz")
    ///
    /// # Returns
    ///
    /// A `ListOfEpisodes` struct containing all episodes for the anime
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The HTTP request fails
    /// - The response status is not OK
    /// - The HTML cannot be parsed
    /// - The episodes section is missing
    async fn get_list_of_episodes(&self, anime_id: &str) -> Result<ListOfEpisodes, Box<dyn Error>> {
        let url = format!("{}{}", self.base_url, anime_id);
        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let html_parser = Scraper::new(HtmlElement::new(doc));
                let parser = AnimePillEpisodesParser::new(html_parser);

                let episodes = parser.scrape_list_of_episodes()?;

                let list_of_episodes: ListOfEpisodes = ListOfEpisodes::from(episodes);

                Ok(list_of_episodes)
            },
            None => {
                let response = self.client.get(&url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "anime page with id:  could not be found on AnimePill, more details about the response:
                        {response:#?}"
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &url,
                        data: doc.as_bytes(),
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let html_parser = Scraper::new(HtmlElement::new(doc));
                let parser = AnimePillEpisodesParser::new(html_parser);

                let episodes = parser.scrape_list_of_episodes()?;

                let list_of_episodes: ListOfEpisodes = ListOfEpisodes::from(episodes);

                Ok(list_of_episodes)
            },
        }
    }
}

/// Implementation of `GetRawImage` trait for fetching raw image bytes
///
/// This implementation handles fetching episode page images with caching support.
/// Images are cached with a long duration since they rarely change.
impl GetRawImage for AnimePillProvider {
    async fn get_raw_image(&self, url: &str) -> Result<bytes::Bytes, Box<dyn Error>> {
        let cache = self.cache_provider.get(url)?;

        match cache {
            Some(cached) => Ok(cached.data.into()),
            None => {
                let response = self.client.get(url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("Could not get image on AnimePill with url: {url}").into());
                }

                let bytes = response.bytes().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: url,
                        data: &bytes,
                        duration: CacheDuration::Long,
                    })
                    .ok();

                Ok(bytes)
            },
        }
    }
}

/// Implementation of `DecodeBytesToImage` trait
///
/// Provides functionality to decode raw image bytes into displayable image formats.
impl DecodeBytesToImage for AnimePillProvider {}

/// Implementation of `SearchAnimePanel` trait
///
/// Enables the provider to be used in search panel functionality.
impl SearchAnimePanel for AnimePillProvider {}

/// Implementation of `ProviderIdentity` trait
///
/// Identifies this provider as the AnimePill provider in the system.
impl ProviderIdentity for AnimePillProvider {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::Mangapill
    }
}

/// Implementation of `SearchAnimeById` trait for fetching anime by ID
///
/// Provides functionality to retrieve detailed anime information by its identifier.
/// Results are cached with a very long duration since anime details rarely change.
impl SearchAnimeById for AnimePillProvider {
    async fn get_anime_by_id(&self, anime_id: &str) -> Result<super::Anime, Box<dyn Error>> {
        let url = format!("{}{}", self.base_url, anime_id);
        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;

                Ok(self.map_anime(doc, anime_id)?)
            },
            None => {
                let response = self.client.get(&url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "anime page with id: {anime_id} could not be found on AnimePill, more details about the response:
                        {response:#?}"
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &url,
                        data: doc.as_bytes(),
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                Ok(self.map_anime(doc, anime_id)?)
            },
        }
    }
}

/// Implementation of `HomePageAnimeProvider` trait for home page content
///
/// Provides functionality to fetch popular and recently added animes from the
/// AnimePill home page. Results are cached with a short duration since home
/// page content updates frequently.
impl HomePageAnimeProvider for AnimePillProvider {
    async fn get_popular_animes(&self) -> Result<Vec<super::PopularAnime>, Box<dyn Error>> {
        let cache = self.cache_provider.get(self.base_url.as_str())?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;

                Ok(self.map_popular_animes(doc)?)
            },
            None => {
                let response = self.client.get(self.base_url.as_str()).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get popular animes on AnimePill, more details about the response : {response:#?}"
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: self.base_url.as_str(),
                        data: doc.as_bytes(),
                        duration: Self::HOME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                Ok(self.map_popular_animes(doc)?)
            },
        }
    }

    async fn get_recently_added_animes(&self) -> Result<Vec<super::RecentlyAddedAnime>, Box<dyn Error>> {
        let cache = self.cache_provider.get(self.base_url.as_str())?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;

                Ok(self.map_latest_animes(doc)?)
            },
            None => {
                let response = self.client.get(self.base_url.as_str()).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "could not find recently added animes on AnimePill, more details about the response: {}",
                        response.status()
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: self.base_url.as_str(),
                        data: doc.as_bytes(),
                        duration: Self::HOME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                Ok(self.map_latest_animes(doc)?)
            },
        }
    }
}

/// Implementation of `SearchEpisodeById` trait for finding episodes by ID
///
/// Provides functionality to search and retrieve a specific episode by its identifier.
impl SearchEpisodeById for AnimePillProvider {
    async fn search_episode(&self, episode_id: &str, _anime_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
        let episode = self.get_episode(episode_id).await?;
        Ok(episode)
    }
}

/// Implementation of `GoToReadEpisode` trait for reading episodes
///
/// Provides functionality to read a episode, returning both the episode data
/// and the complete list of episodes for navigation purposes.
impl GoToReadEpisode for AnimePillProvider {
    async fn read_episode(&self, episode_id: &str, anime_id: &str) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
        let episode = self.get_episode(episode_id).await?;
        let list_of_episodes = self.get_list_of_episodes(anime_id).await?;
        Ok((episode, list_of_episodes))
    }
}

/// Implementation of `GetEpisodePages` trait for fetching episode page URLs
///
/// Provides functionality to retrieve all page image URLs for a given episode.
/// The `image_quality` parameter is ignored as AnimePill only provides one quality.
/// Results are cached with a long duration.
impl GetEpisodePages for AnimePillProvider {
    async fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        _anime_id: &str,
        _image_quality: crate::config::ImageQuality,
    ) -> Result<Vec<EpisodePageUrl>, Box<dyn Error>> {
        let url = format!("{}{}", self.base_url, episode_id);

        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let html_parser = Scraper::new(HtmlElement::new(doc));
                let parser = EpisodePagesScraper::new(html_parser);

                let pages = parser.scrape_pages_from_episode()?;

                Ok(pages)
            },
            None => {
                let res = self.client.get(&url).send().await?;

                if res.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get episode pages for episode with id: {episode_id}, more detailes about the response: {res:#?}"
                    )
                    .into());
                }

                let doc = res.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &url,
                        data: doc.as_bytes(),
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let html_parser = Scraper::new(HtmlElement::new(doc));
                let parser = EpisodePagesScraper::new(html_parser);

                let pages = parser.scrape_pages_from_episode()?;

                Ok(pages)
            },
        }
    }
}

/// Implementation of `FetchEpisodeBookmarked` trait for bookmarked episodes
///
/// Provides functionality to fetch a bookmarked episode along with its anime's
/// episode list for navigation purposes.
impl FetchEpisodeBookmarked for AnimePillProvider {
    async fn fetch_episode_bookmarked(
        &self,
        episode: crate::backend::database::EpisodeBookmarked,
    ) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
        self.read_episode(&episode.id, &episode.anime_id).await
    }
}

/// Implementation of `AnimePageProvider` trait for anime page operations
///
/// Provides functionality to retrieve paginated episode lists for a anime with
/// filtering and ordering support. Also provides a method to get all episodes
/// without pagination.
impl AnimePageProvider for AnimePillProvider {
    async fn get_episodes(
        &self,
        anime_id: &str,
        filters: super::EpisodeFilters,
        pagination: super::Pagination,
    ) -> Result<super::GetEpisodesResponse, Box<dyn Error>> {
        let url = format!("{}{}", self.base_url, anime_id);

        let cache = self.cache_provider.get(&url)?;
        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;

                Ok(self.map_episodes_from_anime_page(doc, anime_id, filters, pagination)?)
            },
            None => {
                let response = self.client.get(&url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get episodes for anime: {anime_id}, more details about the response: {response:#?}"
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &url,
                        data: doc.as_bytes(),
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                Ok(self.map_episodes_from_anime_page(doc, anime_id, filters, pagination)?)
            },
        }
    }

    async fn get_all_episodes(&self, anime_id: &str, _language: Languages) -> Result<Vec<Episode>, Box<dyn Error>> {
        let res = self
            .get_episodes(anime_id, EpisodeFilters::default(), Pagination::new(1, 10000000, 10000000))
            .await?;

        Ok(res.episodes)
    }
}

/// Implementation of `ReaderPageProvider` trait
///
/// Enables the provider to be used in the reader page functionality.
impl ReaderPageProvider for AnimePillProvider {}

/// Implementation of `SearchPageProvider` trait for anime search
///
/// Provides functionality to search for animes with optional search terms and filters.
/// Results are cached with a very short duration since search results are highly dynamic.
///
/// ## Associated Types
///
/// - `FiltersHandler`: `AnimePillFiltersProvider` - Handles filter state and UI interactions
/// - `InnerState`: `AnimePillFilterState` - Filter state (currently empty for AnimePill)
/// - `Widget`: `AnimePillFilterWidget` - UI widget for displaying filters
impl SearchPageProvider for AnimePillProvider {
    type FiltersHandler = AnimePillFiltersProvider;
    type InnerState = AnimePillFilterState;
    type Widget = AnimePillFilterWidget;

    async fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        filters: Self::InnerState,
        pagination: super::Pagination,
    ) -> Result<GetAnimesResponse, Box<dyn Error>> {
        let current_page = pagination.current_page;
        let search = search_term.map(|se| format!("q={se}")).unwrap_or_default();

        let endpoint = format!("{}search?{}&page={current_page}", self.base_url, search);

        let cache = self.cache_provider.get(&endpoint)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;

                Ok(self.map_search_result(doc, filters, pagination)?)
            },
            None => {
                let response = self.client.get(&endpoint).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("Failed to search animes on mangapill, with the query:{endpoint} \n {response:#?}").into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &endpoint,
                        data: doc.as_bytes(),
                        duration: Self::SEARCH_PAGE_CACHE_DURATION,
                    })
                    .ok();

                Ok(self.map_search_result(doc, filters, pagination)?)
            },
        }
    }
}

/// Implementation of `FeedPageProvider` trait for feed functionality
///
/// Provides functionality to retrieve the latest episodes for a anime, typically
/// used for feed/update notifications. Returns the 4 most recent episodes.
impl FeedPageProvider for AnimePillProvider {
    async fn get_latest_episodes(&self, anime_id: &str) -> Result<Vec<LatestEpisode>, Box<dyn Error>> {
        let res = self
            .get_episodes(anime_id, EpisodeFilters::default(), Pagination::new(1, 10000, 4))
            .await?;
        Ok(res
            .episodes
            .into_iter()
            .map(|cha| LatestEpisode {
                id: cha.id,
                anime_id: anime_id.to_string(),
                title: cha.title,
                language: Languages::English,
                episode_number: cha.episode_number,
                installment_number: None,
                publication_date: None,
            })
            .collect())
    }
}

/// Implementation of `AnimeProvider` trait
///
/// This marker trait implementation indicates that `AnimePillProvider` is a
/// complete anime provider implementation that can be used throughout the application.
impl AnimeProvider for AnimePillProvider {}

#[cfg(test)]
mod tests {

    use httpmock::Method::GET;
    use httpmock::MockServer;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::backend::cache::mock::EmptyCache;
    use crate::backend::anime_provider::AnimeStatus;

    //#[tokio::test]
    //async fn it_calls_image_endpoint_with_expected_headers() -> Result<(), Box<dyn Error>> {
    //    let server = MockServer::start_async().await;
    //
    //    let expected = b"some image bytes";
    //
    //    let request = server
    //        .mock_async(|when, then| {
    //            // The referer is important to be presented, if not when requesting a episode page
    //            // it will be blocked by cloudfare
    //            when.method(GET)
    //                .header("user-agent", "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0")
    //                .header("referer", "https://AnimePill.com/");
    //
    //            then.status(200).body(*expected);
    //        })
    //        .await;
    //
    //    let AnimePill_provider = AnimePillProvider::new(server.url("/AnimePilltest").parse().unwrap(), EmptyCache::new_arc());
    //
    //    let response = AnimePill_provider.get_raw_image(server.base_url().as_str()).await?;
    //
    //    request.assert_async().await;
    //
    //    assert_eq!(expected.to_vec(), response);
    //
    //    Ok(())
    //}
    //

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_image_endpoints() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = anime_pill
            .get_raw_image("https://cdn.readdetectiveconan.com/file/mangapill/i/9295.jpeg?h=019a1638-5359-7d31-979c-c5b2f44275d0")
            .await?;

        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_anime_page() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = anime_pill.get_anime_by_id("anime/580/blue-lock").await?;

        let expected: Anime = Anime {
            id: "anime/580/blue-lock".to_string(),
            id_safe_for_download: "580".to_string(),
            title: "Blue Lock".to_string(),
            genres: ["Action", "Drama", "Shounen", "Sports"].into_iter().map(|ti| Genres {
                title: ti.to_string(),
                rating: crate::backend::anime_provider::Rating::Normal,
            }).collect(),
            description: r#"The story begins with Japan's elimination from the 2018 FIFA World Cup, which prompts the Japanese Football Union to start a programme scouting high school players who will begin training in preparation for the 2022 Cup. Isagi Youichi, a forward, receives an invitation to this programme soon after his team loses the chance to go to Nationals because he passed to his less-skilled teammate - who missed - without trying to make the game-changing goal by himself.Their coach will be Ego Jinpachi, who intends to "destroy Japanese loser football" by introducing a radical new training regimen: isolate 300 young forwards in a prison-like institution called "Blue Lock" and put them through rigorous training aimed at creating "the world's greatest egotist striker.""#.to_string(),
            status: crate::backend::anime_provider::AnimeStatus::Ongoing,
            cover_img_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/580.jpeg".to_string(),
            languages: vec![Languages::English],
            ..Default::default()
        };

        assert_eq!(expected, res);

        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_home_page() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = dbg!(anime_pill.get_popular_animes().await?);

        let expected: PopularAnime = PopularAnime {
            id: "anime/5281/sakamoto-days".to_string(),
            title: "Sakamoto Days".to_string(),
            genres: vec![],
            description: "Latest episode: #236".to_string(),
            status: None,
            cover_img_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/5281.jpeg".to_string(),
        };

        assert_eq!(expected, res.iter().find(|ma| ma.id == expected.id).unwrap().clone());

        let res = dbg!(anime_pill.get_recently_added_animes().await?);

        let expected: RecentlyAddedAnime = RecentlyAddedAnime {
            id: "anime/9183/someone-hertz".to_string(),
            title: "Someone Hertz".to_string(),
            description: "Latest episode: #9".to_string(),
            cover_img_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/9183.jpeg?h=01996198-f927-74ce-b9c7-713fb10c3dbf"
                .to_string(),
        };

        //assert_eq!(expected, res.iter().find(|ma| ma.id == expected.id).unwrap().clone());

        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_episode_page() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = dbg!(anime_pill.search_episode("episodes/9183-10009000/someone-hertz-episode-9", "").await?);

        let expected: EpisodeToRead = EpisodeToRead {
            id: "episodes/9183-10009000/someone-hertz-episode-9".to_string(),
            title: "Someone Hertz Episode 9".to_string(),
            number: 9 as f64,
            installment_number: None,
            num_page_bookmarked: None,
            language: Languages::default(),
            pages_url: vec![],
        };

        assert_eq!(expected.id, res.id);
        assert_eq!(expected.title, res.title);
        assert_eq!(expected.number, res.number);

        assert!(
            res.pages_url
                .iter()
                .find(|url| url.as_str()
                    == "https://cdn.readdetectiveconan.com/file/animep/9183/10009000/019a6958-979a-7dae-8666-4c15c4562c25/1.jpeg")
                .is_some()
        );

        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_list_of_episodes() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = dbg!(
            anime_pill
                .read_episode("episodes/9183-10009000/someone-hertz-episode-9", "anime/9183/someone-hertz")
                .await?
        );

        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_episode_pages() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = dbg!(
            anime_pill
                .get_episode_pages_url_with_extension(
                    "episodes/9183-10009000/someone-hertz-episode-9",
                    "anime/9183/someone-hertz",
                    ImageQuality::Low
                )
                .await?
        );

        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_get_episode_of_anime_page() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = dbg!(
            anime_pill
                .get_episodes("anime/9183/someone-hertz", EpisodeFilters::default(), Pagination::default())
                .await?
        );

        let res = anime_pill
            .get_episodes("anime/5281/sakamoto-days", EpisodeFilters::default(), Pagination::default())
            .await?;

        assert_eq!(236, res.total_episodes);
        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn test_search_animes() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = dbg!(
            anime_pill
                .search_animes(SearchTerm::trimmed("school"), AnimePillFilterState {}, Pagination::default())
                .await?
        );

        let expected: SearchAnime = SearchAnime {
            id: "anime/3760/school-days".to_string(),
            title: "School Days".to_string(),
            genres: vec![],
            description: None,
            status: Some(AnimeStatus::Completed),
            cover_img_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/3760.jpg".to_string(),
            languages: vec![Languages::default()],
            artist: None,
            author: None,
        };

        assert_eq!(expected, res.animes.first().unwrap().clone());

        let res = dbg!(
            anime_pill
                .search_animes(SearchTerm::trimmed(""), AnimePillFilterState {}, Pagination::default())
                .await?
        );

        Ok(())
    }

    #[cfg(feature = "local_only")]
    #[tokio::test]
    async fn tes_get_latest_episodes_of_anime() -> Result<(), Box<dyn Error>> {
        let anime_pill = AnimePillProvider::new(ANIME_PILL_URL.parse().unwrap(), EmptyCache::new_arc());

        let res = dbg!(anime_pill.get_latest_episodes("anime/3760/school-days").await?);

        Ok(())
    }
}
