use std::error::Error;
use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use filter_state::{ManganatoFilterState, ManganatoFiltersProvider};
use filter_widget::ManganatoFilterWidget;
use http::header::{ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CACHE_CONTROL, CONNECTION, REFERER};
use http::{HeaderMap, HeaderValue, StatusCode};
use anime_tui::SearchTerm;
use reqwest::cookie::Jar;
use reqwest::{Client, Url};
use response::{
    EpisodePageResponse, EpisodeUrls, GetPopularAnimesResponse, AnimePageData, ManganatoEpisodesResponse, NewAddedAnimes,
    SearchAnimeResponse, ToolTipItem, extract_id_from_url, from_timestamp,
};

use super::{
    Author, Episode, EpisodeOrderBy, EpisodePageUrl, DecodeBytesToImage, FeedPageProvider, FetchEpisodeBookmarked, Genres,
    GetEpisodePages, GetAnimesResponse, GetRawImage, GoToReadEpisode, HomePageAnimeProvider, Languages, LatestEpisode,
    ListOfEpisodes, AnimePageProvider, AnimeProvider, PopularAnime, ProviderIdentity, ReaderPageProvider, RecentlyAddedAnime,
    SearchEpisodeById, SearchAnimeById, SearchAnimePanel, SearchPageProvider,
};
use crate::backend::cache::{Cacher, InsertEntry};
use crate::backend::html_parser::{HtmlElement, ParseHtml};
use crate::backend::anime_provider::EpisodeToRead;

pub static ANIMENATO_BASE_URL: &str = "https://manganato.com";
static ANIMENATO_REFERER: &str = "https://chapmanganato.to";

pub mod filter_state;
pub mod filter_widget;
pub mod response;

/// Manganato: `https://manganato.com`
/// Some things to keep in mind:
/// - All `ids` of anime and episode are actually Urls
/// - The only language they provide is english,
/// - Since it is a website headers that mimic the behavior of a browser must be used, including a User agent like : `Mozilla/5.0
///   (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0`
/// - There is no way of getting images with lower or higher quality, so `image_quality` doesnt apply to animento
/// - The `Referer` header `https://chapmanganato.to` must be used to get episode pages when reading a episode or else cloudfare
///   blocks the request, it is not required on the rest of requests
#[derive(Clone, Debug)]
pub struct ManganatoProvider {
    client: reqwest::Client,
    base_url: Url,
    episode_pages_header: HeaderMap,
    cache_provider: Arc<dyn Cacher>,
}

impl ManganatoProvider {
    const EPISODE_PAGE_CACHE_DURATION: Duration = Duration::from_secs(30);
    const HOME_PAGE_CACHE_DURATION: Duration = Duration::from_secs(10);
    pub const ANIMENATO_ANIME_LANGUAGE: &[Languages] = &[Languages::English];
    const ANIME_PAGE_CACHE_DURATION: Duration = Duration::from_secs(40);
    const SEARCH_PAGE_CACHE_DURATION: Duration = Duration::from_secs(5);

    pub fn new(base_url: Url, cache_provider: Arc<dyn Cacher>) -> Self {
        let mut default_headers = HeaderMap::new();

        default_headers.insert(REFERER, HeaderValue::from_static("https://google.com"));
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
        episode_pages_header.insert(REFERER, HeaderValue::from_static(ANIMENATO_REFERER));
        episode_pages_header.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
        episode_pages_header.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, deflate"));
        episode_pages_header
            .insert(ACCEPT, HeaderValue::from_static("image/avif,image/webp,image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5"));

        let client = Client::builder()
            .cookie_provider(Arc::new(Jar::default()))
            .default_headers(default_headers)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0")
            .build()
            .unwrap();

        Self {
            client,
            base_url,
            cache_provider,
            episode_pages_header,
        }
    }

    /// The search query / term in manganato needs to be something like this: "Oshi no ko" =>
    /// "oshi_no_ko"
    fn format_search_term(search_term: SearchTerm) -> String {
        let mut search: String = search_term.get().split(" ").fold(String::new(), |mut acc, word| {
            let _ = write!(acc, "{}_", word);
            acc
        });

        search.pop();
        search
    }

    /// From one endpoint we can get both the episode to read and the list of episodes so thats why
    /// this method exists
    /// `episode_id` is expected to be a full url like: `https://chapmanganato.to/anime-bp1004524/episode-20`
    /// this is because on manganato a episode doesnt have a id per se
    /// and the `anime_id` is actually not required
    async fn get_episode_page(&self, anime_id: &str, episode_id: &str) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
        let cache = self.cache_provider.get(episode_id)?;

        match cache {
            Some(cached) => {
                let response = EpisodePageResponse::parse_html(HtmlElement::new(cached.data))?;

                let episode_to_read: EpisodeToRead = EpisodeToRead {
                    id: episode_id.to_string(),
                    title: response.title.unwrap_or("no title".to_string()),
                    number: response.number.parse().unwrap(),
                    installment_number: response.installment_number,
                    num_page_bookmarked: None,
                    language: Languages::English,
                    pages_url: response.pages_url.urls.into_iter().flat_map(|raw_url| Url::parse(&raw_url)).collect(),
                };

                let list_of_episodes = ListOfEpisodes::from(response.episodes_list);

                Ok((episode_to_read, list_of_episodes))
            },
            None => {
                let response = self.client.get(episode_id).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not search episode of anime on manganato with id : {anime_id}, status code : {}, {episode_id}",
                        response.status()
                    )
                    .into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: episode_id,
                        data: &doc,
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let response = EpisodePageResponse::parse_html(HtmlElement::new(doc))?;

                let episode_to_read: EpisodeToRead = EpisodeToRead {
                    id: episode_id.to_string(),
                    title: response.title.unwrap_or("no title".to_string()),
                    number: response.number.parse().unwrap(),
                    installment_number: response.installment_number,
                    num_page_bookmarked: None,
                    language: Languages::English,
                    pages_url: response.pages_url.urls.into_iter().flat_map(|raw_url| Url::parse(&raw_url)).collect(),
                };

                let list_of_episodes = ListOfEpisodes::from(response.episodes_list);

                Ok((episode_to_read, list_of_episodes))
            },
        }
    }
}

impl ProviderIdentity for ManganatoProvider {
    fn name(&self) -> super::AnimeProviders {
        super::AnimeProviders::Manganato
    }
}

impl GetRawImage for ManganatoProvider {
    async fn get_raw_image(&self, url: &str) -> Result<bytes::Bytes, Box<dyn Error>> {
        let response = self
            .client
            .get(url)
            .timeout(Duration::from_secs(3))
            .headers(self.episode_pages_header.clone())
            .send()
            .await?;

        if response.status() != StatusCode::OK {
            return Err(format!("Could not get image on manganato with url : {url}").into());
        }

        Ok(response.bytes().await?)
    }
}

impl DecodeBytesToImage for ManganatoProvider {}

impl SearchAnimePanel for ManganatoProvider {}

impl SearchAnimeById for ManganatoProvider {
    /// `anime_id` is expected to be the url which points to the anime page
    /// example `https://manganato.com/anime-js987275`
    async fn get_anime_by_id(&self, anime_id: &str) -> Result<super::Anime, Box<dyn Error>> {
        let cache = self.cache_provider.get(anime_id)?;

        match cache {
            Some(cached_page) => {
                let anime = AnimePageData::parse_html(HtmlElement::new(cached_page.data))?;

                let authors = if anime.authors.is_empty() {
                    None
                } else {
                    Some(Author {
                        name: anime.authors,
                        ..Default::default()
                    })
                };

                Ok(super::Anime {
                    id: anime_id.to_string(),
                    id_safe_for_download: extract_id_from_url(anime_id),
                    title: anime.title,
                    genres: anime.genres.into_iter().map(Genres::from).collect(),
                    description: anime.description,
                    status: anime.status.into(),
                    cover_img_url: anime.cover_url.clone(),
                    languages: Self::ANIMENATO_ANIME_LANGUAGE.into(),
                    rating: anime.rating,
                    // There is no way of knowing the artist/artists of the anime on manganato
                    artist: None,
                    author: authors,
                })
            },
            None => {
                let response = self.client.get(anime_id).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("anime page with id : {anime_id} could not be found on manganato").into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: anime_id,
                        data: &doc,
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let anime = AnimePageData::parse_html(HtmlElement::new(doc))?;

                let authors = if anime.authors.is_empty() {
                    None
                } else {
                    Some(Author {
                        name: anime.authors,
                        ..Default::default()
                    })
                };

                Ok(super::Anime {
                    id: anime_id.to_string(),
                    id_safe_for_download: extract_id_from_url(anime_id),
                    title: anime.title,
                    genres: anime.genres.into_iter().map(Genres::from).collect(),
                    description: anime.description,
                    status: anime.status.into(),
                    cover_img_url: anime.cover_url.clone(),
                    languages: Self::ANIMENATO_ANIME_LANGUAGE.into(),
                    rating: anime.rating,
                    // There is no way of knowing the artist/artists of the anime on manganato
                    artist: None,
                    author: authors,
                })
            },
        }
    }
}

impl SearchEpisodeById for ManganatoProvider {
    async fn search_episode(&self, episode_id: &str, anime_id: &str) -> Result<super::EpisodeToRead, Box<dyn Error>> {
        let episode = self.get_episode_page(anime_id, episode_id).await?;
        Ok(episode.0)
    }
}

impl HomePageAnimeProvider for ManganatoProvider {
    async fn get_popular_animes(&self) -> Result<Vec<super::PopularAnime>, Box<dyn Error>> {
        let cache = self.cache_provider.get(self.base_url.as_str())?;
        match cache {
            Some(cached) => {
                let response = GetPopularAnimesResponse::parse_html(HtmlElement::new(cached.data))?;

                Ok(response.animes.into_iter().map(PopularAnime::from).collect())
            },
            None => {
                let response = self.client.get(self.base_url.clone()).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(
                        format!("could not get popular animes on manganato, details about the response : {:#?}", response).into()
                    );
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: self.base_url.as_str(),
                        data: &doc,
                        duration: Self::HOME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let response = GetPopularAnimesResponse::parse_html(HtmlElement::new(doc))?;

                Ok(response.animes.into_iter().map(PopularAnime::from).collect())
            },
        }
    }

    async fn get_recently_added_animes(&self) -> Result<Vec<super::RecentlyAddedAnime>, Box<dyn Error>> {
        let cache = self.cache_provider.get(self.base_url.as_str())?;

        match cache {
            Some(cached) => {
                let new_animes = NewAddedAnimes::parse_html(HtmlElement::new(cached.data))?;

                let tool_tip_response = self.client.get(format!("{}/homepage_tooltips_json", self.base_url)).send().await?;

                if tool_tip_response.status() != StatusCode::OK {
                    return Err(format!(
                        "could not find recently added animes on manganato, status code : {}",
                        tool_tip_response.status()
                    )
                    .into());
                }

                let tool_tip_response: Vec<ToolTipItem> = tool_tip_response.json().await?;
                let mut response: Vec<RecentlyAddedAnime> = vec![];

                for new_anime in new_animes.animes.into_iter() {
                    let from_tool_tip = tool_tip_response
                        .iter()
                        .find(|data| data.id == new_anime.id_tooltip)
                        .cloned()
                        .unwrap_or_default();

                    let anime = RecentlyAddedAnime {
                        id: new_anime.id,
                        title: from_tool_tip.name,
                        description: from_tool_tip.description,
                        cover_img_url: from_tool_tip.image,
                    };

                    response.push(anime);
                }

                Ok(response)
            },
            None => {
                let response = self.client.get(self.base_url.clone()).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(
                        format!("could not find recently added animes on manganato, status code : {}", response.status()).into()
                    );
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: self.base_url.as_str(),
                        data: &doc,
                        duration: Self::HOME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let new_animes = NewAddedAnimes::parse_html(HtmlElement::new(doc))?;

                let tool_tip_response = self.client.get(format!("{}/homepage_tooltips_json", self.base_url)).send().await?;

                if tool_tip_response.status() != StatusCode::OK {
                    return Err(format!(
                        "could not find recently added animes on manganato, status code : {}",
                        tool_tip_response.status()
                    )
                    .into());
                }

                let tool_tip_response: Vec<ToolTipItem> = tool_tip_response.json().await?;
                let mut response: Vec<RecentlyAddedAnime> = vec![];

                for new_anime in new_animes.animes.into_iter() {
                    let from_tool_tip = tool_tip_response
                        .iter()
                        .find(|data| data.id == new_anime.id_tooltip)
                        .cloned()
                        .unwrap_or_default();

                    let anime = RecentlyAddedAnime {
                        id: new_anime.id,
                        title: from_tool_tip.name,
                        description: from_tool_tip.description,
                        cover_img_url: from_tool_tip.image,
                    };

                    response.push(anime);
                }

                Ok(response)
            },
        }
    }
}

impl SearchPageProvider for ManganatoProvider {
    type FiltersHandler = ManganatoFiltersProvider;
    type InnerState = ManganatoFilterState;
    type Widget = ManganatoFilterWidget;

    async fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        _filters: Self::InnerState,
        pagination: super::Pagination,
    ) -> Result<super::GetAnimesResponse, Box<dyn Error>> {
        let search = match search_term {
            Some(search) => ("keyw", Self::format_search_term(search)),
            None => ("", "".to_string()),
        };

        let endpoint = format!("{}/advanced_search", self.base_url);
        let query = &[("page", pagination.current_page.to_string()), ("s", "all".to_string()), search.clone()];
        let cache_id = format!("{endpoint}{}{}", pagination.current_page, search.1);

        let cache = self.cache_provider.get(&cache_id)?;

        match cache {
            Some(cached) => {
                let result = SearchAnimeResponse::parse_html(HtmlElement::new(cached.data))?;

                Ok(GetAnimesResponse::from(result))
            },
            None => {
                let response = self.client.get(endpoint).query(query).send().await?;

                if response.status() != StatusCode::OK {
                    return Err("could not search animes on manganato".into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &cache_id,
                        data: &doc,
                        duration: Self::SEARCH_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let result = SearchAnimeResponse::parse_html(HtmlElement::new(doc))?;

                Ok(GetAnimesResponse::from(result))
            },
        }
    }
}

impl GoToReadEpisode for ManganatoProvider {
    async fn read_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> Result<(super::EpisodeToRead, super::ListOfEpisodes), Box<dyn Error>> {
        self.get_episode_page(anime_id, episode_id).await
    }
}

impl GetEpisodePages for ManganatoProvider {
    /// On manganato `image_quality` has no effect because they dont provide ways to get images
    /// with lower or higher quality
    async fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        _anime_id: &str,
        _image_quality: crate::config::ImageQuality,
    ) -> Result<Vec<super::EpisodePageUrl>, Box<dyn Error>> {
        let cache = self.cache_provider.get(episode_id)?;
        match cache {
            Some(cached) => {
                let pages = EpisodeUrls::parse_html(HtmlElement::new(cached.data))?;

                let mut pages_url: Vec<EpisodePageUrl> = vec![];

                for page in pages.urls {
                    let url = Url::parse(&page).unwrap_or("https://localhost".parse().unwrap());
                    let extension = Path::new(&page).extension().unwrap().to_str().unwrap().to_string();

                    pages_url.push(EpisodePageUrl { url, extension });
                }
                Ok(pages_url)
            },
            None => {
                let response = self.client.get(episode_id).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("could not get pages url for episode with id : {episode_id}").into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: episode_id,
                        data: &doc,
                        duration: Self::EPISODE_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let pages = EpisodeUrls::parse_html(HtmlElement::new(doc))?;

                let mut pages_url: Vec<EpisodePageUrl> = vec![];

                for page in pages.urls {
                    let url = Url::parse(&page).unwrap_or("https://localhost".parse().unwrap());
                    let extension = Path::new(&page).extension().unwrap().to_str().unwrap().to_string();

                    pages_url.push(EpisodePageUrl { url, extension });
                }
                Ok(pages_url)
            },
        }
    }
}

impl FetchEpisodeBookmarked for ManganatoProvider {
    async fn fetch_episode_bookmarked(
        &self,
        episode: crate::backend::database::EpisodeBookmarked,
    ) -> Result<(super::EpisodeToRead, super::ListOfEpisodes), Box<dyn Error>> {
        let (mut episode_to_read, list_of_episodes) = self.get_episode_page(&episode.anime_id, &episode.id).await?;
        episode_to_read.num_page_bookmarked = episode.number_page_bookmarked;
        Ok((episode_to_read, list_of_episodes))
    }
}

impl ReaderPageProvider for ManganatoProvider {}

impl AnimePageProvider for ManganatoProvider {
    /// On manganato the episodes are not paginated, so it is important to paginate them
    /// client-side
    async fn get_episodes(
        &self,
        anime_id: &str,
        filters: super::EpisodeFilters,
        pagination: super::Pagination,
    ) -> Result<super::GetEpisodesResponse, Box<dyn Error>> {
        let cache = self.cache_provider.get(anime_id)?;

        match cache {
            Some(cached) => {
                let response = ManganatoEpisodesResponse::parse_html(HtmlElement::new(cached.data))?;

                let total_episodes = response.total_episodes;

                let mut episodes: Vec<Episode> = response
                    .episodes
                    .into_iter()
                    .map(|chap| Episode {
                        id: chap.page_url.clone(),
                        id_safe_for_download: format!("{}-{}", extract_id_from_url(anime_id), extract_id_from_url(chap.page_url)),
                        title: chap.title.unwrap_or("no title".to_string()),
                        installment_number: chap.installment,
                        scanlator: Some("Manganato".to_string()),
                        language: Languages::English,
                        episode_number: chap.number,
                        anime_id: anime_id.to_string(),
                        publication_date: from_timestamp(chap.uploaded_at.parse().unwrap_or_default()).unwrap_or_default(),
                    })
                    .collect();

                if filters.order == EpisodeOrderBy::Ascending {
                    episodes.reverse();
                }

                let from = pagination.index_to_slice_from();
                let to = pagination.to_index(total_episodes as usize);

                let episodes = episodes.as_slice().get(from..to).unwrap_or(&[]);

                Ok(super::GetEpisodesResponse {
                    episodes: episodes.to_vec(),
                    total_episodes,
                })
            },
            None => {
                let response = self.client.get(anime_id).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("could not find anime page for : {anime_id}").into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: anime_id,
                        data: &doc,
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let response = ManganatoEpisodesResponse::parse_html(HtmlElement::new(doc))?;

                let total_episodes = response.total_episodes;

                let mut episodes: Vec<Episode> = response
                    .episodes
                    .into_iter()
                    .map(|chap| Episode {
                        id: chap.page_url.clone(),
                        id_safe_for_download: format!("{}-{}", extract_id_from_url(anime_id), extract_id_from_url(chap.page_url)),
                        title: chap.title.unwrap_or("no title".to_string()),
                        installment_number: chap.installment,
                        scanlator: Some("Manganato".to_string()),
                        language: Languages::English,
                        episode_number: chap.number,
                        anime_id: anime_id.to_string(),
                        publication_date: from_timestamp(chap.uploaded_at.parse().unwrap_or_default()).unwrap_or_default(),
                    })
                    .collect();

                if filters.order == EpisodeOrderBy::Ascending {
                    episodes.reverse();
                }

                let from = pagination.index_to_slice_from();
                let to = pagination.to_index(total_episodes as usize);

                let episodes = episodes.as_slice().get(from..to).unwrap_or(&[]);

                Ok(super::GetEpisodesResponse {
                    episodes: episodes.to_vec(),
                    total_episodes,
                })
            },
        }
    }

    async fn get_all_episodes(&self, anime_id: &str, _language: Languages) -> Result<Vec<super::Episode>, Box<dyn Error>> {
        let cache = self.cache_provider.get(anime_id)?;

        match cache {
            Some(cached) => {
                let response = ManganatoEpisodesResponse::parse_html(HtmlElement::new(cached.data))?;

                let episodes: Vec<Episode> = response
                    .episodes
                    .into_iter()
                    .map(|chap| Episode {
                        id: chap.page_url.clone(),
                        id_safe_for_download: format!("{}-{}", extract_id_from_url(anime_id), extract_id_from_url(chap.page_url)),
                        title: chap.title.unwrap_or("no title".to_string()),
                        installment_number: chap.installment,
                        scanlator: Some("Manganato".to_string()),
                        language: Languages::English,
                        episode_number: chap.number,
                        anime_id: anime_id.to_string(),
                        publication_date: from_timestamp(chap.uploaded_at.parse().unwrap_or_default()).unwrap_or_default(),
                    })
                    .collect();

                Ok(episodes)
            },
            None => {
                let response = self.client.get(anime_id).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("could not find anime page for : {anime_id}").into());
                }

                let doc = response.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: anime_id,
                        data: &doc,
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let response = ManganatoEpisodesResponse::parse_html(HtmlElement::new(doc))?;

                let episodes: Vec<Episode> = response
                    .episodes
                    .into_iter()
                    .map(|chap| Episode {
                        id: chap.page_url.clone(),
                        id_safe_for_download: format!("{}-{}", extract_id_from_url(anime_id), extract_id_from_url(chap.page_url)),
                        title: chap.title.unwrap_or("no title".to_string()),
                        installment_number: chap.installment,
                        scanlator: Some("Manganato".to_string()),
                        language: Languages::English,
                        episode_number: chap.number,
                        anime_id: anime_id.to_string(),
                        publication_date: from_timestamp(chap.uploaded_at.parse().unwrap_or_default()).unwrap_or_default(),
                    })
                    .collect();

                Ok(episodes)
            },
        }
    }
}

impl FeedPageProvider for ManganatoProvider {
    async fn get_latest_episodes(&self, anime_id: &str) -> Result<Vec<super::LatestEpisode>, Box<dyn Error>> {
        let cache = self.cache_provider.get(anime_id)?;
        match cache {
            Some(cached) => {
                let data = ManganatoEpisodesResponse::parse_html(HtmlElement::new(cached.data))?;

                Ok(data
                    .episodes
                    .into_iter()
                    .take(4)
                    .map(|chap| LatestEpisode {
                        id: chap.page_url,
                        title: chap.title.unwrap_or("no title".to_string()),
                        episode_number: chap.number,
                        anime_id: anime_id.to_string(),
                        language: Languages::English,
                        installment_number: chap.installment,
                        publication_date: from_timestamp(chap.uploaded_at.parse().unwrap_or_default()).unwrap_or_default(),
                    })
                    .collect())
            },
            None => {
                let doc = self.client.get(anime_id).send().await?.text().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: anime_id,
                        data: &doc,
                        duration: Self::ANIME_PAGE_CACHE_DURATION,
                    })
                    .ok();

                let data = ManganatoEpisodesResponse::parse_html(HtmlElement::new(doc))?;

                Ok(data
                    .episodes
                    .into_iter()
                    .take(4)
                    .map(|chap| LatestEpisode {
                        id: chap.page_url,
                        title: chap.title.unwrap_or("no title".to_string()),
                        episode_number: chap.number,
                        anime_id: anime_id.to_string(),
                        language: Languages::English,
                        installment_number: chap.installment,
                        publication_date: from_timestamp(chap.uploaded_at.parse().unwrap_or_default()).unwrap_or_default(),
                    })
                    .collect())
            },
        }
    }
}

impl AnimeProvider for ManganatoProvider {}

#[cfg(test)]
mod tests {

    use httpmock::Method::GET;
    use httpmock::MockServer;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::backend::cache::mock::EmptyCache;
    use crate::backend::anime_provider::{EpisodeFilters, Anime, Pagination};
    use crate::config::ImageQuality;

    static HOME_PAGE_DOCUMENT: &str = include_str!("../../../data_test/manganato/home_page.html");
    static SEARCH_DOCUMENT: &str = include_str!("../../../data_test/manganato/search.html");
    static ANIME_PAGE_DOCUMENT: &str = include_str!("../../../data_test/manganato/anime_page.html");
    static EPISODE_PAGE_DOCUMENT: &str = include_str!("../../../data_test/manganato/episode_page.html");

    #[test]
    fn expected_manganato_endpoints() {
        assert_eq!("https://manganato.com", ANIMENATO_BASE_URL);
    }

    #[test]
    fn parses_search_term_correctly() {
        let searchterm = SearchTerm::trimmed_lowercased("death note").unwrap();

        assert_eq!("death_note", ManganatoProvider::format_search_term(searchterm));

        let searchterm = SearchTerm::trimmed_lowercased("oshi no ko").unwrap();

        assert_eq!("oshi_no_ko", ManganatoProvider::format_search_term(searchterm));
    }

    #[tokio::test]
    async fn it_calls_image_endpoint() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let expected = b"some image bytes";

        let request = server
            .mock_async(|when, then| {
                // The referer is important to be presented, if not when requesting a episode page
                // it will be blocked by cloudfare
                when.method(GET).header_exists("user-agent").header("referer", "https://chapmanganato.to");

                then.status(200).body(expected.clone());
            })
            .await;

        let manganato = ManganatoProvider::new(server.url("/manganatotest").parse().unwrap(), EmptyCache::new_arc());

        let response = manganato.get_raw_image(server.base_url().as_str()).await?;

        request.assert_async().await;

        assert_eq!(expected.to_vec(), response);

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_popular_anime() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET).header_exists("user-agent").path_contains("home_page");

                then.status(200).body(HOME_PAGE_DOCUMENT);
            })
            .await;

        let manganato = ManganatoProvider::new(server.url("/home_page").parse().unwrap(), EmptyCache::new_arc());

        let response = manganato.get_popular_animes().await?;

        request.assert_async().await;

        assert!(!response.is_empty());

        assert_eq!(25, response.len());

        Ok(())
    }

    #[tokio::test]
    async fn it_searches_anime_with_search_term() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .path_contains("advanced_search")
                    .query_param("s", "all")
                    .query_param("page", "1")
                    .query_param("keyw", "oshi_no_ko");

                then.status(200).body(SEARCH_DOCUMENT);
            })
            .await;

        let manganato = ManganatoProvider::new(server.url("/").parse().unwrap(), EmptyCache::new_arc());

        let response = manganato
            .search_animes(SearchTerm::trimmed_lowercased("oshi no ko"), ManganatoFilterState {}, Pagination::default())
            .await?;

        request.assert_async().await;

        assert!(!response.animes.is_empty());

        assert_eq!(24, response.animes.len());

        assert_eq!(607, response.total_animes);

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_anime_page() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET);
                then.status(200).body(include_str!("../../../data_test/manganato/anime_page.html"));
            })
            .await;

        let base_url = server.url("");

        let manganato = ManganatoProvider::new(base_url.clone().parse().unwrap(), EmptyCache::new_arc());

        // shikanoko nokonoko koshitantan
        let response = manganato.get_anime_by_id(server.url("/anime-jq986499").as_str()).await?;

        request.assert_async().await;

        let expected: Anime = Anime {
            id: format!("{base_url}/anime-jq986499"),
            id_safe_for_download: "anime-jq986499".to_string(),
            ..Default::default()
        };

        //Only this is important to test, the rest is tested in manganato/response.rs
        assert_eq!(expected.id_safe_for_download, response.id_safe_for_download);
        assert_eq!(expected.id, response.id);

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_episodes_of_anime_paginated() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET);
                then.status(200).body(ANIME_PAGE_DOCUMENT);
            })
            .await;

        let base_url = server.url("");

        let manganato = ManganatoProvider::new(base_url.clone().parse().unwrap(), EmptyCache::new_arc());

        // shikanoko nokonoko koshitantan
        let response = manganato
            .get_episodes(server.url("/anime-jq986499").as_str(), EpisodeFilters::default(), Pagination::default())
            .await?;

        request.assert_async().await;

        assert!(!response.episodes.is_empty());

        assert_eq!(48, response.total_episodes);

        let expected: Episode = Episode {
            id: format!("https://chapmanganato.to/anime-jq986499/episode-27"),
            id_safe_for_download: "anime-jq986499-episode-27".to_string(),
            publication_date: chrono::DateTime::from_timestamp(1722694402, 0).unwrap().date_naive(),
            ..Default::default()
        };

        let result = response.episodes.iter().last().ok_or("Expected episode was not found")?;

        assert_eq!(expected.id, result.id);
        assert_eq!(expected.id_safe_for_download, result.id_safe_for_download);
        assert_eq!(expected.publication_date, result.publication_date);

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_all_episodes() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET);
                then.status(200).body(ANIME_PAGE_DOCUMENT);
            })
            .await;

        let base_url = server.url("");

        let manganato = ManganatoProvider::new(base_url.clone().parse().unwrap(), EmptyCache::new_arc());

        let response = manganato
            .get_all_episodes(server.url("/anime-jq986499").as_str(), Languages::default())
            .await?;

        request.assert_async().await;

        assert!(!response.is_empty());

        assert_eq!(48, response.len());

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_episode_page() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET);
                then.status(200).body(EPISODE_PAGE_DOCUMENT);
            })
            .await;

        let base_url = server.url("");

        let manganato = ManganatoProvider::new(base_url.clone().parse().unwrap(), EmptyCache::new_arc());

        // shikanoko nokonoko koshitantan
        let (episode_to_read, episode_list) = manganato.read_episode(&server.url("/anime-jq986499/episode-27"), "").await?;

        request.assert_async().await;

        assert_eq!(23, episode_to_read.pages_url.len());

        let installment = episode_list.installments.as_slice().last().ok_or("no installment in episode list was found")?;

        let episodes = installment.episodes.as_slice();

        for chap in episodes {
            Url::parse(&chap.id).expect("id of episodes in episode list must be valid urls");
        }

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_episode_page_bookmarked() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET);
                then.status(200).body(EPISODE_PAGE_DOCUMENT);
            })
            .await;

        let base_url = server.url("");

        let manganato = ManganatoProvider::new(base_url.clone().parse().unwrap(), EmptyCache::new_arc());

        let (episode_to_read, _) = manganato
            .fetch_episode_bookmarked(crate::backend::database::EpisodeBookmarked {
                id: server.url("/anime-jq986499/episode-27"),
                ..Default::default()
            })
            .await?;

        request.assert_async().await;

        assert_eq!(23, episode_to_read.pages_url.len());

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_episode_pages_with_url_and_extension() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET);
                then.status(200).body(EPISODE_PAGE_DOCUMENT);
            })
            .await;

        let base_url = server.url("");

        let manganato = ManganatoProvider::new(base_url.clone().parse().unwrap(), EmptyCache::new_arc());

        let result = manganato
            .get_episode_pages_url_with_extension(&server.url("/anime-jq986499/episode-27"), "", ImageQuality::Low)
            .await?;

        request.assert_async().await;

        assert_eq!(23, result.len());

        let last_page = result.last().ok_or("no last page found")?;

        let expected: EpisodePageUrl = EpisodePageUrl {
            url: Url::parse(
                "https://v4.mkklcdnv6tempv2.com/img/tab_24/03/51/42/jq986499/vol5_episode_27_come_back_nokotan/23-1722675417-o.webp",
            )?,
            extension: "webp".to_string(),
        };

        assert_eq!(expected, *last_page);

        Ok(())
    }

    #[tokio::test]
    async fn it_gets_latest_episodes_of_anime() -> Result<(), Box<dyn Error>> {
        let server = MockServer::start_async().await;

        let request = server
            .mock_async(|when, then| {
                when.method(GET);
                then.status(200).body(ANIME_PAGE_DOCUMENT);
            })
            .await;

        let base_url = server.url("");

        let manganato = ManganatoProvider::new(base_url.clone().parse().unwrap(), EmptyCache::new_arc());

        let anime_id = server.url("/anime-jq986499");

        let result = manganato.get_latest_episodes(&anime_id).await?;

        request.assert_async().await;

        assert_eq!(4, result.len());

        Ok(())
    }
}
