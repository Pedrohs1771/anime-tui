use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use filter_state::{WeebcentralFilterState, WeebcentralFiltersProvider};
use filter_widget::WeebcentralFilterWidget;
use http::header::{ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CACHE_CONTROL, CONNECTION, HOST, REFERER};
use http::{HeaderMap, HeaderValue, StatusCode};
use anime_tui::SearchTerm;
use reqwest::{Client, Url};
use response::{
    EpisodePageData, EpisodePagesLinks, LatestAnimes, AnimePageData, PopularAnimesWeebCentral, SearchPageAnimes,
    WeebcentralEpisodes,
};

use super::{
    Episode, EpisodeFilters, EpisodeOrderBy, EpisodePageUrl, DecodeBytesToImage, FeedPageProvider, FetchEpisodeBookmarked,
    GetEpisodePages, GetEpisodesResponse, GetAnimesResponse, GetRawImage, GoToReadEpisode, HomePageAnimeProvider, Languages,
    LatestEpisode, ListOfEpisodes, Anime, AnimePageProvider, AnimeProvider, AnimeProviders, Pagination, PopularAnime,
    ProviderIdentity, ReaderPageProvider, RecentlyAddedAnime, SearchEpisodeById, SearchAnimeById, SearchAnimePanel,
    SearchPageProvider,
};
use crate::backend::cache::{CacheDuration, Cacher, InsertEntry};
use crate::backend::html_parser::{HtmlElement, ParseHtml};
use crate::backend::anime_provider::EpisodeToRead;
use crate::config::ImageQuality;
use crate::global::get_random_user_agent;

pub mod filter_state;
pub mod filter_widget;
mod response;

pub static WEEBCENTRAL_BASE_URL: &str = "https://weebcentral.com/";

/// Weebcentral: `https://weebcentral.com/`
/// Some things to keep in mind:
/// - This site does not provide which installment a episode is in and the episode's title is also not provided
/// - The url of a Anime page can be built like this: `https://weebcentral.com/series/{anime_id}`
/// - The url of a Episode page can be built like this: `https://weebcentral.com/episode/{episode_id}`
/// - The only language they provide is english,
/// - Since it is a website headers that mimic the behavior of a browser must be used, including a User agent like : `Mozilla/5.0
///   (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0`
/// - There is no way of getting images with lower or higher quality, so `image_quality` doesnt apply to weebcentral
/// - The `Referer` header `https://weebcentral.com/` must be used to get episode pages when reading a episode or else cloudfare
///   blocks the request, it is not required in other requests
#[derive(Clone, Debug)]
pub struct WeebcentralProvider {
    client: Client,
    base_url: Url,
    episode_pages_header: HeaderMap,
    cache_provider: Arc<dyn Cacher>,
}

impl WeebcentralProvider {
    const EPISODE_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::Long;
    const HOME_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::Short;
    const ANIME_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::LongLong;
    /// The search page cache is the shortest because it may change a lot
    const SEARCH_PAGE_CACHE_DURATION: CacheDuration = CacheDuration::VeryShort;

    pub fn new(base_url: Url, cache_provider: Arc<dyn Cacher>) -> Self {
        let mut default_headers = HeaderMap::new();

        default_headers.insert(REFERER, HeaderValue::from_static("https://google.com"));
        default_headers.insert(HOST, HeaderValue::from_static("weebcentral.com"));
        default_headers.insert(ACCEPT, HeaderValue::from_static("*/*"));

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

        let mut episode_pages_header = HeaderMap::new();

        episode_pages_header.insert(CACHE_CONTROL, HeaderValue::from_static("max-age=604800"));
        episode_pages_header.insert(REFERER, HeaderValue::from_static(WEEBCENTRAL_BASE_URL));
        episode_pages_header.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
        episode_pages_header.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, deflate"));

        episode_pages_header
            .insert(ACCEPT, HeaderValue::from_static("image/avif,image/webp,image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5"));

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
            episode_pages_header,
        }
    }

    /// Constructs the url with which we can get the pages of a episode
    /// Returns https://weebcentral.com/episodes/01JJB9BP43FHYCHAAZDVXKPSEW/images?is_prev=False&current_page=1&reading_style=long_strip
    fn make_episode_pages_url(&self, episode_id: &str) -> String {
        format!("{}episodes/{episode_id}/images?is_prev=False&current_page=1&reading_style=long_strip", self.base_url)
    }

    /// Constructs the url with which we can get the list of episodes of a anime
    /// Returns https://weebcentral.com/series/01JEXZK546WKQ91SNBTXYPT3VN/full-episode-list
    fn make_full_episode_list_url(&self, anime_id: &str) -> String {
        format!("{}series/{anime_id}/full-episode-list", self.base_url)
    }

    /// Constructs the url with which we can get the episode page
    /// Returns https://weebcentral.com/episodes/01JEXZK546WKQ91SNBTXYPT3VN
    fn make_episode_page_url(&self, episode_id: &str) -> String {
        format!("{}episodes/{episode_id}", self.base_url)
    }

    /// Constructs the url with which we can get the anime page
    /// Returns https://weebcentral.com/series/01JEXZK546WKQ91SNBTXYPT3VN
    fn make_anime_page_url(&self, anime_id: &str) -> String {
        format!("{}series/{anime_id}", self.base_url)
    }

    /// Weebcentral doesn't provide:
    /// - title
    /// - installment_number
    /// - thus installment_number cannot be set
    fn map_episode_to_read(&self, episode_id: &str, episode_data: EpisodePageData, pages: Vec<EpisodePageUrl>) -> EpisodeToRead {
        EpisodeToRead {
            id: episode_id.to_string(),
            title: "".to_string(),
            number: episode_data.number.parse().unwrap_or_default(),
            installment_number: None,
            num_page_bookmarked: None,
            language: Languages::English,
            pages_url: pages.into_iter().map(|page| page.url).collect(),
        }
    }

    /// Weebcentral doesn't provide:
    /// - episode title
    /// - installment_number
    fn map_episodes(&self, episodes: WeebcentralEpisodes, anime_id: &str) -> Vec<Episode> {
        episodes
            .episodes
            .into_iter()
            .map(|chap| Episode {
                id: chap.id.clone(),
                id_safe_for_download: chap.id,
                anime_id: anime_id.to_string(),
                title: "".to_string(),
                language: Languages::English,
                episode_number: chap.number,
                installment_number: None,
                scanlator: Some("Weeb central".to_string()),
                publication_date: Some(chap.datetime),
            })
            .collect()
    }

    fn map_episodes_with_filters(
        &self,
        episodes: WeebcentralEpisodes,
        anime_id: &str,
        filters: EpisodeFilters,
        pagination: Pagination,
    ) -> GetEpisodesResponse {
        let total_episodes = episodes.episodes.len();

        let mut episodes: Vec<Episode> = self.map_episodes(episodes, anime_id);

        if filters.order == EpisodeOrderBy::Ascending {
            episodes.reverse();
        }

        let from = pagination.index_to_slice_from();
        let to = pagination.to_index(total_episodes);

        let episodes = episodes.as_slice().get(from..to).unwrap_or(&[]);

        GetEpisodesResponse {
            total_episodes: total_episodes as u32,
            episodes: episodes.to_vec(),
        }
    }

    /// Weebcentral doesn't provide:
    /// - episode title
    /// - installment_number
    fn map_episodes_latest_episodes(&self, episodes: WeebcentralEpisodes, anime_id: &str) -> Vec<LatestEpisode> {
        episodes
            .episodes
            .into_iter()
            .take(5)
            .map(|chap| LatestEpisode {
                id: chap.id.clone(),
                anime_id: anime_id.to_string(),
                title: "".to_string(),
                language: Languages::English,
                episode_number: chap.number,
                installment_number: None,
                publication_date: Some(chap.datetime),
            })
            .collect()
    }

    async fn get_episode(&self, episode_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
        let pages_url = self.get_episode_pages_url_with_extension(episode_id, "", ImageQuality::default()).await?;

        let episode_page_url = self.make_episode_page_url(episode_id);

        let cache = self.cache_provider.get(&episode_page_url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let episode_data = EpisodePageData::parse_html(HtmlElement::new(doc))?;

                Ok(self.map_episode_to_read(episode_id, episode_data, pages_url))
            },
            None => {
                let response = self.client.get(&episode_page_url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("Could not get additional data for episode with id: {episode_id} {response:#?}").into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &episode_page_url,
                        data: doc.as_bytes(),
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let episode_data = EpisodePageData::parse_html(HtmlElement::new(doc))?;

                Ok(self.map_episode_to_read(episode_id, episode_data, pages_url))
            },
        }
    }

    async fn get_list_of_episodes(&self, anime_id: &str) -> Result<ListOfEpisodes, Box<dyn Error>> {
        let url = self.make_full_episode_list_url(anime_id);

        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;

                Ok(ListOfEpisodes::from(episodes))
            },
            None => {
                let response = self.client.get(&url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get list of episodes on weebcentral, more details about the response: {response:#?}"
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &url,
                        data: doc.as_bytes(),
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;

                Ok(ListOfEpisodes::from(episodes))
            },
        }
    }
}

impl GetRawImage for WeebcentralProvider {
    async fn get_raw_image(&self, url: &str) -> Result<bytes::Bytes, Box<dyn Error>> {
        let cache = self.cache_provider.get(url)?;

        match cache {
            Some(cached) => Ok(cached.data.into()),
            None => {
                let response = self.client.get(url).headers(self.episode_pages_header.clone()).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("Could not get image on weebcentral with url: {url}").into());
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

impl DecodeBytesToImage for WeebcentralProvider {}

impl SearchAnimePanel for WeebcentralProvider {}

impl HomePageAnimeProvider for WeebcentralProvider {
    async fn get_popular_animes(&self) -> Result<Vec<super::PopularAnime>, Box<dyn Error>> {
        let cache = self.cache_provider.get(self.base_url.as_str())?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let response = PopularAnimesWeebCentral::parse_html(HtmlElement::new(doc))?;

                Ok(response.animes.into_iter().map(PopularAnime::from).collect())
            },
            None => {
                let response = self.client.get(self.base_url.clone()).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "could not get popular animes on weebcentral, more details about the response : {response:#?}"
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

                let response = PopularAnimesWeebCentral::parse_html(HtmlElement::new(doc))?;

                Ok(response.animes.into_iter().map(PopularAnime::from).collect())
            },
        }
    }

    async fn get_recently_added_animes(&self) -> Result<Vec<super::RecentlyAddedAnime>, Box<dyn Error>> {
        let cache = self.cache_provider.get(self.base_url.as_str())?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let new_animes = LatestAnimes::parse_html(HtmlElement::new(doc))?;

                Ok(new_animes.animes.into_iter().map(RecentlyAddedAnime::from).collect())
            },
            None => {
                let response = self.client.get(self.base_url.clone()).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "could not find recently added animes on weebcentral, more details about the response: {}",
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

                let new_animes = LatestAnimes::parse_html(HtmlElement::new(doc))?;

                Ok(new_animes.animes.into_iter().map(RecentlyAddedAnime::from).collect())
            },
        }
    }
}

impl SearchAnimeById for WeebcentralProvider {
    async fn get_anime_by_id(&self, anime_id: &str) -> Result<super::Anime, Box<dyn Error>> {
        let url = self.make_anime_page_url(anime_id);
        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let anime = AnimePageData::parse_html(HtmlElement::new(doc))?;

                Ok(Anime::from(anime))
            },
            None => {
                let response = self.client.get(&url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "anime page with id: {anime_id} could not be found on weebcentral, more details about the response: {response:#?}"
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

                let anime = AnimePageData::parse_html(HtmlElement::new(doc))?;

                Ok(Anime::from(anime))
            },
        }
    }
}

impl GoToReadEpisode for WeebcentralProvider {
    async fn read_episode(&self, episode_id: &str, anime_id: &str) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
        let episode = self.get_episode(episode_id).await?;
        let list_of_episodes = self.get_list_of_episodes(anime_id).await?;
        Ok((episode, list_of_episodes))
    }
}

impl GetEpisodePages for WeebcentralProvider {
    /// On Weebcentral `anime_id` is not required to get a episode's pages and neither is
    /// `image_quality`
    async fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        anime_id: &str,
        image_quality: crate::config::ImageQuality,
    ) -> Result<Vec<EpisodePageUrl>, Box<dyn Error>> {
        let url = self.make_episode_pages_url(episode_id);

        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let pages = EpisodePagesLinks::parse_html(HtmlElement::new(doc))?;

                Ok(pages.pages.into_iter().map(EpisodePageUrl::from).collect())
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

                let pages = EpisodePagesLinks::parse_html(HtmlElement::new(doc))?;

                Ok(pages.pages.into_iter().map(EpisodePageUrl::from).collect())
            },
        }
    }
}

impl FetchEpisodeBookmarked for WeebcentralProvider {
    async fn fetch_episode_bookmarked(
        &self,
        episode: crate::backend::database::EpisodeBookmarked,
    ) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
        self.read_episode(&episode.id, &episode.anime_id).await
    }
}

impl AnimePageProvider for WeebcentralProvider {
    async fn get_episodes(
        &self,
        anime_id: &str,
        filters: super::EpisodeFilters,
        pagination: super::Pagination,
    ) -> Result<super::GetEpisodesResponse, Box<dyn Error>> {
        let full_list_url = self.make_full_episode_list_url(anime_id);

        let cache = self.cache_provider.get(&full_list_url)?;
        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;
                Ok(self.map_episodes_with_filters(episodes, anime_id, filters, pagination))
            },
            None => {
                let response = self.client.get(&full_list_url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get episodes for anime: {anime_id}, more details about the response: {response:#?}"
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &full_list_url,
                        data: doc.as_bytes(),
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;

                Ok(self.map_episodes_with_filters(episodes, anime_id, filters, pagination))
            },
        }
    }

    async fn get_all_episodes(&self, anime_id: &str, language: Languages) -> Result<Vec<Episode>, Box<dyn Error>> {
        let full_list_url = self.make_full_episode_list_url(anime_id);

        let cache = self.cache_provider.get(&full_list_url)?;
        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;

                Ok(self.map_episodes(episodes, anime_id))
            },
            None => {
                let response = self.client.get(&full_list_url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get episodes for anime: {anime_id}, more details about the response: {response:#?}"
                    )
                    .into());
                }
                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &full_list_url,
                        data: doc.as_bytes(),
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;

                Ok(self.map_episodes(episodes, anime_id))
            },
        }
    }
}

impl SearchEpisodeById for WeebcentralProvider {
    async fn search_episode(&self, episode_id: &str, anime_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
        let episode = self.get_episode(episode_id).await?;
        Ok(episode)
    }
}

impl ReaderPageProvider for WeebcentralProvider {}

impl SearchPageProvider for WeebcentralProvider {
    type FiltersHandler = WeebcentralFiltersProvider;
    type InnerState = WeebcentralFilterState;
    type Widget = WeebcentralFilterWidget;

    async fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        filters: Self::InnerState,
        pagination: super::Pagination,
    ) -> Result<GetAnimesResponse, Box<dyn Error>> {
        let limit = 24;
        let offset = if pagination.current_page == 1 { 0 } else { limit * pagination.current_page };

        let search = match search_term {
            Some(text) => format!("text={text}"),
            None => "".to_string(),
        };

        let url = format!(
            "{}search/data?{search}&limit={limit}&offset={offset}&sort=Best+Match&order=Descending&official=Any&anime=Any&adult=Any&display_mode=Full+Display",
            self.base_url
        );

        let cache = self.cache_provider.get(&url)?;

        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let animes = SearchPageAnimes::parse_html(HtmlElement::new(doc))?;

                Ok(GetAnimesResponse::from(animes))
            },
            None => {
                let res = self.client.get(&url).send().await?;

                if res.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not search on weebcentral with url: {url}, more details about the response: {res:#?}"
                    )
                    .into());
                }

                let doc = res.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &url,
                        data: doc.as_bytes(),
                        duration: Self::SEARCH_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let animes = SearchPageAnimes::parse_html(HtmlElement::new(doc))?;

                Ok(GetAnimesResponse::from(animes))
            },
        }
    }
}

impl FeedPageProvider for WeebcentralProvider {
    async fn get_latest_episodes(&self, anime_id: &str) -> Result<Vec<LatestEpisode>, Box<dyn Error>> {
        let full_list_url = self.make_full_episode_list_url(anime_id);

        let cache = self.cache_provider.get(&full_list_url)?;
        match cache {
            Some(cached) => {
                let doc: String = String::from_utf8(cached.data)?;
                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;

                Ok(self.map_episodes_latest_episodes(episodes, anime_id))
            },
            None => {
                let response = self.client.get(&full_list_url).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get episodes for anime: {anime_id}, more details about the response: {response:#?}"
                    )
                    .into());
                }
                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &full_list_url,
                        data: doc.as_bytes(),
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let episodes = WeebcentralEpisodes::parse_html(HtmlElement::new(doc))?;

                Ok(self.map_episodes_latest_episodes(episodes, anime_id))
            },
        }
    }
}

impl ProviderIdentity for WeebcentralProvider {
    fn name(&self) -> super::AnimeProviders {
        AnimeProviders::Weebcentral
    }
}

impl AnimeProvider for WeebcentralProvider {}

#[cfg(test)]
mod tests {

    use httpmock::Method::GET;
    use httpmock::MockServer;

    use super::*;
    use crate::backend::cache::mock::EmptyCache;

    #[tokio::test]
    async fn it_calls_image_endpoint_with_expected_headers() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let expected = b"some image bytes";

        let request = server
            .mock_async(|when, then| {
                // The referer is important to be presented, if not when requesting a episode page
                // it will be blocked by cloudfare
                when.method(GET).header_exists("user-agent").header("referer", "https://weebcentral.com/");

                then.status(200).body(*expected);
            })
            .await;

        let weebcentral_provider = WeebcentralProvider::new(server.url("/weebcentraltest").parse().unwrap(), EmptyCache::new_arc());

        let response = weebcentral_provider.get_raw_image(server.base_url().as_str()).await?;

        request.assert_async().await;

        assert_eq!(expected.to_vec(), response);

        Ok(())
    }
}
