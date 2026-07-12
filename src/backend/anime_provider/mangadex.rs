use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration as StdDuration;

use api_responses::*;
use bytes::Bytes;
use chrono::Months;
use filter_widget::MangadexFilterWidget;
use filters::api_parameter::{Filters, IntoParam};
use filters::filter_provider::MangadexFilterProvider;
use http::header::{ACCEPT, ACCEPT_ENCODING, CACHE_CONTROL};
use http::{HeaderMap, HeaderValue, StatusCode};
use anime_tui::SearchTerm;
use reqwest::{Client, Response, Url};

use super::{
    Artist, Author, Episode, EpisodePageUrl, EpisodeToRead, DecodeBytesToImage, FeedPageProvider, FetchEpisodeBookmarked, Genres,
    GetEpisodePages, GetEpisodesResponse, GetAnimesResponse, GetRawImage, GoToReadEpisode, HomePageAnimeProvider, Languages,
    ListOfEpisodes, Anime, AnimePageProvider, AnimeProvider, AnimeProviders, AnimeStatus, PopularAnime, ProviderIdentity, Rating,
    ReaderPageProvider, RecentlyAddedAnime, SearchEpisodeById, SearchAnimeById, SearchAnimePanel, SearchPageProvider,
};
use crate::backend::cache::{CacheDuration, Cacher, InsertEntry};
use crate::backend::database::EpisodeBookmarked;
use crate::backend::anime_provider::filters::FiltersCache;
use crate::config::ImageQuality;
use crate::global::APP_USER_AGENT;
use crate::view::widgets::StatefulWidgetFrame;

pub mod api_responses;
pub mod filter_widget;
pub mod filters;

pub static API_URL_BASE: &str = "https://api.mangadex.org";

pub static COVER_IMG_URL_BASE: &str = "https://uploads.mangadex.org/covers";

pub static ANIMEDEX_CACHE_FILENAME: &str = "filters.toml";

pub static ANIMEDEX_CACHE_BASE_DIRECTORY: LazyLock<PathBuf> = LazyLock::new(|| {
    directories::ProjectDirs::from("", "", "anime-tui")
        .map(|project_dirs| project_dirs.cache_dir().join("mangadex").to_path_buf())
        .unwrap_or_default()
});

/// Mangadex: `https://mangadex.org`
/// This is the first anime provider since the first versions of anime-tui, thats why it is the
/// default
/// the implementation of `AnimeProvider` is mostly based on the api requests made on the website
/// which can be seen in the network tab in the dev-tools
/// documentation on how to use the mangadex api can be found [here](https://api.mangadex.org/docs)
/// Mangadex can:
/// - Provide anime translated in multiple languages
/// - Provide an option to fetch episode pages with lower quality `https://api.mangadex.org/docs/04-episode/retrieving-episode/#2-construct-page-urls`
/// - Has, in my opinion the most advanced search with multiple genres and options
#[derive(Clone, Debug)]
pub struct MangadexClient {
    client: reqwest::Client,
    cache_provider: Arc<dyn Cacher>,
    api_url_base: Url,
    cover_img_url_base: Url,
    image_quality: ImageQuality,
}

impl MangadexClient {
    /// see: `https://api.mangadex.org/docs/04-episode/retrieving-episode/#2-construct-page-urls`
    fn make_cover_img_url_lower_quality(&self, anime_id: &str, file_name: &str) -> String {
        let file_name = format!("{}/{anime_id}/{file_name}.256.jpg", self.cover_img_url_base);
        file_name
    }

    /// see: `https://api.mangadex.org/docs/04-episode/retrieving-episode/#2-construct-page-urls`
    fn make_cover_img_url(&self, anime_id: &str, file_name: &str) -> String {
        let file_name = format!("{}/{anime_id}/{file_name}.512.jpg", self.cover_img_url_base);
        file_name
    }

    pub fn new(api_url_base: Url, cover_img_url_base: Url, cache_provider: Arc<dyn Cacher>) -> Self {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, deflate"));
        default_headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        default_headers.insert(CACHE_CONTROL, HeaderValue::from_static("max-age=604800"));

        let client = Client::builder()
            .default_headers(default_headers)
            .timeout(StdDuration::from_secs(10))
            .user_agent(&*APP_USER_AGENT)
            .build()
            .unwrap();

        Self {
            client,
            api_url_base,
            cover_img_url_base,
            cache_provider,
            image_quality: ImageQuality::default(),
        }
    }

    pub fn with_image_quality(mut self, image_quality: ImageQuality) -> Self {
        self.image_quality = image_quality;
        self
    }

    /// Check if mangadex is available
    pub async fn check_status(&self) -> Result<Response, reqwest::Error> {
        let endpoint = format!("{}/ping", self.api_url_base);
        self.client.get(endpoint).send().await
    }

    pub async fn search_list_of_episodes(
        &self,
        anime_id: &str,
        language: Languages,
    ) -> Result<AggregateEpisodeResponse, Box<dyn Error>> {
        let endpoint =
            format!("{}/anime/{}/aggregate?translatedLanguage[]={}", self.api_url_base, anime_id, language.as_iso_code());

        let cache = self.cache_provider.get(&endpoint)?;

        match cache {
            Some(cached) => Ok(serde_json::from_slice(&cached.data)?),
            None => {
                let response: AggregateEpisodeResponse = self.client.get(&endpoint).send().await?.json().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &endpoint,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::Long,
                    })
                    .ok();

                Ok(response)
            },
        }
    }

    /// Used in `anime` page to request the the amount of follows and stars a anime has
    async fn get_anime_statistics(&self, id_anime: &str) -> Result<AnimeStatisticsResponse, reqwest::Error> {
        let endpoint = format!("{}/statistics/anime/{id_anime}", self.api_url_base);

        let response: AnimeStatisticsResponse =
            self.client.get(endpoint).timeout(StdDuration::from_secs(1)).send().await?.json().await?;

        Ok(response)
    }

    /// Request the tags / genres available on mangadex used in `FilterWidget`
    async fn get_tags(&self) -> Result<Response, reqwest::Error> {
        let endpoint = format!("{}/anime/tag", self.api_url_base);

        self.client.get(endpoint).send().await
    }

    /// Used in `FilterWidget` to search an author and artist
    async fn get_authors(&self, name_to_search: SearchTerm) -> Result<Response, reqwest::Error> {
        let endpoint = format!("{}/author?name={name_to_search}", self.api_url_base);

        self.client.get(endpoint).send().await
    }

    fn map_popular_animes(&self) -> impl Fn(Data) -> PopularAnime + '_ {
        |anime| {
            let mut cover_img_url = String::new();

            for rel in &anime.relationships {
                if let Some(attributes) = &rel.attributes
                    && rel.type_field.as_str() == "cover_art"
                {
                    let file_name = attributes.file_name.as_ref().unwrap().to_string();
                    cover_img_url = self.make_cover_img_url(&anime.id, &file_name);
                }
            }

            let status = match anime.attributes.status.as_str() {
                "ongoing" => AnimeStatus::Ongoing,
                "hiatus" => AnimeStatus::Hiatus,
                "completed" => AnimeStatus::Completed,
                "cancelled" => AnimeStatus::Cancelled,
                _ => AnimeStatus::default(),
            };

            let mut genres: Vec<Genres> = anime.attributes.tags.into_iter().map(Genres::from).collect();

            let content_rating = match anime.attributes.content_rating.as_str() {
                "suggestive" => Rating::Moderate,
                "pornographic" | "erotica" => Rating::Nsfw,
                _ => Rating::Normal,
            };

            genres.push(Genres::new(anime.attributes.content_rating, content_rating));

            if let Some(pb) = anime.attributes.publication_demographic {
                genres.push(Genres::new(pb, Rating::Normal));
            }

            PopularAnime {
                id: anime.id,
                description: anime.attributes.description.map(|desc| desc.en.unwrap_or_default()).unwrap_or_default(),
                genres,
                title: anime.attributes.title.into(),
                status: Some(status),
                cover_img_url,
            }
        }
    }

    async fn map_anime_found_by_id(&self, anime: GetAnimeByIdResponse) -> Anime {
        let id = anime.data.id;

        let title = anime.data.attributes.title.into();

        let mut genres: Vec<Genres> = anime.data.attributes.tags.into_iter().map(Genres::from).collect();

        let content_rating = match anime.data.attributes.content_rating.as_str() {
            "suggestive" => Rating::Moderate,
            "pornographic" | "erotica" => Rating::Nsfw,
            _ => Rating::Normal,
        };

        genres.push(Genres::new(anime.data.attributes.content_rating, content_rating));

        if let Some(pb) = anime.data.attributes.publication_demograpchic {
            genres.push(Genres::new(pb, Rating::Normal));
        }

        let description = anime
            .data
            .attributes
            .description
            .map(|desc| desc.en.unwrap_or_default())
            .unwrap_or_default();

        let status = match anime.data.attributes.status.as_str() {
            "ongoing" => AnimeStatus::Ongoing,
            "hiatus" => AnimeStatus::Hiatus,
            "completed" => AnimeStatus::Completed,
            "cancelled" => AnimeStatus::Cancelled,
            _ => AnimeStatus::default(),
        };

        let mut cover_img_url: String = String::new();
        let mut author: Option<Author> = Option::default();
        let mut artist: Option<Artist> = Option::default();

        for rel in &anime.data.relationships {
            if let Some(attributes) = &rel.attributes {
                match rel.type_field.as_str() {
                    "cover_art" => {
                        let file_name = attributes.file_name.as_ref().unwrap().to_string();
                        cover_img_url = self.make_cover_img_url_lower_quality(&id, &file_name);
                    },
                    "author" => {
                        let name = rel.attributes.as_ref().unwrap().name.as_ref().cloned().unwrap_or_default();
                        author = Some(Author {
                            id: rel.id.clone(),
                            name,
                        })
                    },
                    "artist" => {
                        let name = rel.attributes.as_ref().unwrap().name.as_ref().cloned().unwrap_or_default();
                        artist = Some(Artist {
                            id: rel.id.clone(),
                            name,
                        })
                    },
                    _ => {},
                }
            }
        }

        let languages: Vec<Languages> = anime
            .data
            .attributes
            .available_translated_languages
            .into_iter()
            .flatten()
            .flat_map(|lang| Languages::try_from_iso_code(&lang))
            .collect();

        let rating = self.get_anime_statistics(&id).await.ok().unwrap_or_default();
        let rating = rating
            .statistics
            .get(&id)
            .cloned()
            .unwrap_or_default()
            .rating
            .average
            .unwrap_or_default()
            .ceil();

        let rating = format!("{rating} out of 10");
        Anime {
            rating,
            id: id.clone(),
            id_safe_for_download: id,
            title,
            genres,
            description,
            status,
            cover_img_url,
            languages,
            artist,
            author,
        }
    }

    fn map_response_to_pages_url(&self, response: EpisodePagesResponse, image_quality: ImageQuality) -> Vec<EpisodePageUrl> {
        let base_url = response.get_image_url_endpoint(image_quality);

        let image_file_names = match image_quality {
            ImageQuality::Low => response.episode.data_saver,
            ImageQuality::High => response.episode.data,
        };

        let mut pages_url: Vec<EpisodePageUrl> = vec![];

        for file_name in image_file_names {
            // No panics should ocurr with these unwraps if the response is Ok
            let url = Url::parse(&format!("{base_url}/{file_name}")).unwrap();
            let extension = Path::new(&file_name).extension().unwrap().to_str().unwrap().to_string();
            pages_url.push(EpisodePageUrl { url, extension });
        }

        pages_url
    }

    fn map_episode_response(&self, anime_id: String) -> impl Fn(EpisodeData) -> Episode + '_ {
        move |episode| {
            let id = episode.id;
            let title = episode.attributes.title.unwrap_or("No title".to_string());
            let language = Languages::try_from_iso_code(&episode.attributes.translated_language).unwrap_or_default();
            let episode_number = episode.attributes.episode.unwrap_or("0".to_string());
            let installment_number = episode.attributes.installment;

            let scanlator = episode
                .relationships
                .iter()
                .find(|rel| rel.type_field == "scanlation_group")
                .map(|rel| rel.attributes.as_ref().unwrap().name.to_string());

            let publication_date = episode.attributes.readable_at;

            Episode {
                id: id.clone(),
                id_safe_for_download: id,
                anime_id: anime_id.clone(),
                title,
                language,
                episode_number,
                installment_number,
                scanlator,
                publication_date: chrono::DateTime::parse_from_rfc3339(&publication_date).ok().map(|da| da.date_naive()),
            }
        }
    }

    fn map_latest_episode(&self, anime_id: String) -> impl Fn(EpisodeData) -> super::LatestEpisode {
        move |chap| {
            let id = chap.id;

            let language = Languages::try_from_iso_code(chap.attributes.translated_language.as_str()).unwrap_or_default();

            let episode_number = chap.attributes.episode.unwrap_or("0".to_string());
            let title = chap.attributes.title.unwrap_or("No title".to_string());
            let publication_date = chap.attributes.readable_at;
            let installment_number = chap.attributes.installment;

            super::LatestEpisode {
                id,
                title,
                anime_id: anime_id.clone(),
                language,
                episode_number,
                publication_date: chrono::DateTime::parse_from_rfc3339(&publication_date).ok().map(|da| da.date_naive()),
                installment_number,
            }
        }
    }

    fn save_filters_on_close(&self, filters: Filters) {
        std::thread::spawn(move || {
            let filters_cache_writer = FiltersCache::new(&*ANIMEDEX_CACHE_BASE_DIRECTORY, ANIMEDEX_CACHE_FILENAME);

            filters_cache_writer
                .write_to_cache(&filters)
                .inspect_err(|e| {
                    #[cfg(not(test))]
                    {
                        use crate::backend::error_log::{ErrorType, write_to_error_log};

                        write_to_error_log(ErrorType::String(&e.to_string()));
                    }
                })
                .ok();
        });
    }
}

impl GetRawImage for MangadexClient {
    async fn get_raw_image(&self, url: &str) -> Result<Bytes, Box<dyn Error>> {
        let cache = self.cache_provider.get(url)?;
        match cache {
            Some(cached) => Ok(cached.data.into()),
            None => {
                let response = self.client.get(url).timeout(StdDuration::from_secs(10)).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("Could not get image on mangadex with url : {url}").into());
                }
                let bytes = response.bytes().await?;
                self.cache_provider
                    .cache(InsertEntry {
                        id: url,
                        data: &bytes,
                        duration: CacheDuration::LongLong,
                    })
                    .ok();

                Ok(bytes)
            },
        }
    }
}

impl DecodeBytesToImage for MangadexClient {}

impl HomePageAnimeProvider for MangadexClient {
    async fn get_recently_added_animes(&self) -> Result<Vec<RecentlyAddedAnime>, Box<dyn Error>> {
        let language = Languages::get_preferred_lang().as_iso_code();

        let endpoint = format!("{}/anime", self.api_url_base);

        let response = self
            .client
            .get(endpoint)
            .query(&[
                ("limit", "5"),
                ("contentRating[]", "safe"),
                ("order[createdAt]", "desc"),
                ("includes[]", "cover_art"),
                ("includes[]", "artist"),
                ("includes[]", "author"),
                ("hasAvailableEpisodes", "true"),
                ("availableTranslatedLanguage[]", language),
            ])
            .send()
            .await?;

        if response.status() != StatusCode::OK {
            return Err(
                format!("Could not get recently added animes on mangadex, more details about the request : {response:#?}").into()
            );
        }

        let response: SearchAnimeResponse = response.json().await?;

        Ok(response
            .data
            .into_iter()
            .map(|anime| {
                let mut cover_img_url = String::new();

                for rel in &anime.relationships {
                    if let Some(attributes) = &rel.attributes
                        && rel.type_field.as_str() == "cover_art"
                    {
                        let file_name = attributes.file_name.as_ref().unwrap().to_string();
                        cover_img_url = self.make_cover_img_url_lower_quality(&anime.id, &file_name);
                    }
                }
                RecentlyAddedAnime {
                    id: anime.id,
                    title: anime.attributes.title.into(),
                    description: anime
                        .attributes
                        .description
                        .map(|desc| desc.en.unwrap_or("No description".to_string()))
                        .unwrap_or("No description".to_string()),
                    cover_img_url,
                }
            })
            .collect())
    }

    async fn get_popular_animes(&self) -> Result<Vec<PopularAnime>, Box<dyn Error>> {
        let current_date = chrono::offset::Local::now().date_naive().checked_sub_months(Months::new(1)).unwrap();
        let language = Languages::get_preferred_lang().as_iso_code();

        let endpoint = format!("{}/anime", self.api_url_base);

        let from_date = format!("{current_date}T00:00:00");

        let id_popular_anime_cache = format!("{endpoint}{from_date}-popular_anime");

        let cache = self.cache_provider.get(&id_popular_anime_cache)?;

        match cache {
            Some(cached) => {
                let response: SearchAnimeResponse = serde_json::from_slice(&cached.data)?;

                Ok(response.data.into_iter().map(self.map_popular_animes()).collect())
            },
            None => {
                let response = self
                    .client
                    .get(endpoint)
                    .query(&[
                        ("includes[]", "cover_art"),
                        ("includes[]", "artist"),
                        ("includes[]", "author"),
                        ("order[followedCount]", "desc"),
                        ("contentRating[]", "safe"),
                        ("hasAvailableEpisodes", "true"),
                        ("availableTranslatedLanguage[]", language),
                        ("createdAtSince", from_date.as_str()),
                    ])
                    .send()
                    .await?;

                if response.status() != StatusCode::OK {
                    return Err(
                        format!("Could not get popular animes on mangadex, more details about the request: {response:#?}").into()
                    );
                }

                let response: SearchAnimeResponse = response.json().await?;

                let response = response.data.into_iter().map(self.map_popular_animes()).collect();

                self.cache_provider
                    .cache(InsertEntry {
                        id: &id_popular_anime_cache,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::Short,
                    })
                    .ok();

                Ok(response)
            },
        }
    }
}

impl SearchAnimeById for MangadexClient {
    async fn get_anime_by_id(&self, anime_id: &str) -> Result<super::Anime, Box<dyn Error>> {
        let endpoint = format!("{}/anime/{anime_id}", self.api_url_base);
        let id_cache = format!("{endpoint}-anime-by-id");
        let cache = self.cache_provider.get(&id_cache)?;

        match cache {
            Some(cached) => Ok(serde_json::from_slice(&cached.data)?),
            None => {
                let response = self
                    .client
                    .get(endpoint)
                    .query(&[("includes[]", "cover_art"), ("includes[]", "author"), ("includes[]", "artist")])
                    .send()
                    .await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "failed to get anime of id {anime_id} on mangadex, more details about the response: \n {response:#?}"
                    )
                    .into());
                }

                let anime: GetAnimeByIdResponse = response.json().await?;

                let response = self.map_anime_found_by_id(anime).await;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &id_cache,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::LongLong,
                    })
                    .ok();

                Ok(response)
            },
        }
    }
}

impl GoToReadEpisode for MangadexClient {
    async fn read_episode(&self, episode_id: &str, anime_id: &str) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
        let episode = self.search_episode(episode_id, anime_id).await?;

        let list_of_episodes = self.search_list_of_episodes(anime_id, episode.language).await?;

        Ok((episode, list_of_episodes.into()))
    }
}

impl GetEpisodePages for MangadexClient {
    async fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        _anime_id: &str,
        image_quality: ImageQuality,
    ) -> Result<Vec<EpisodePageUrl>, Box<dyn Error>> {
        let endpoint = format!("{}/at-home/server/{episode_id}", self.api_url_base);
        let cache = self.cache_provider.get(&endpoint)?;
        match cache {
            Some(cached) => {
                let response: EpisodePagesResponse = serde_json::from_slice(&cached.data)?;

                Ok(self.map_response_to_pages_url(response, self.image_quality))
            },
            None => {
                let response = self.client.get(&endpoint).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                                "Could not get the pages url for episode with id {episode_id} on mangadex, details about the response : {response:#?}"
                )
                    .into());
                }

                let response: EpisodePagesResponse = response.json().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &endpoint,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::Long,
                    })
                    .ok();

                Ok(self.map_response_to_pages_url(response, self.image_quality))
            },
        }
    }
}

impl AnimePageProvider for MangadexClient {
    async fn get_episodes(
        &self,
        anime_id: &str,
        filters: super::EpisodeFilters,
        pagination: super::Pagination,
    ) -> Result<GetEpisodesResponse, Box<dyn Error>> {
        let endpoint = format!("{}/anime/{anime_id}/feed", self.api_url_base);

        let offset = (pagination.current_page.saturating_sub(1)) * pagination.items_per_page;

        let order = match filters.order {
            super::EpisodeOrderBy::Ascending => "asc",
            super::EpisodeOrderBy::Descending => "desc",
        };

        let id_cache = format!("{endpoint}{offset}{order}get-episodes-cache");

        let cache = self.cache_provider.get(&id_cache)?;

        match cache {
            Some(cached) => {
                let response: EpisodeResponse = serde_json::from_slice(&cached.data)?;

                let total_items = response.total;

                let response: Vec<super::Episode> =
                    response.data.into_iter().map(self.map_episode_response(anime_id.to_string())).collect();

                Ok(GetEpisodesResponse {
                    episodes: response,
                    total_episodes: total_items as u32,
                })
            },
            None => {
                let response = self
                    .client
                    .get(endpoint)
                    .query(&[
                        ("includes[]", "scanlation_group"),
                        ("limit", &pagination.items_per_page.to_string()),
                        ("offset", &offset.to_string()),
                        ("order", order),
                        ("contentRating[]", "safe"),
                        ("contentRating[]", "suggestive"),
                        ("contentRating[]", "erotica"),
                        ("contentRating[]", "pornographic"),
                        ("order[installment]", order),
                        ("order[episode]", order),
                        ("includeExternalUrl", "0"),
                        ("translatedLanguage[]", filters.language.as_iso_code()),
                    ])
                    .send()
                    .await?;

                if response.status() != StatusCode::OK {
                    return Err(format!("Could not get episodes for anime with id : {anime_id}").into());
                }

                let response: EpisodeResponse = response.json().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &id_cache,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::Long,
                    })
                    .ok();

                let total_items = response.total;

                let response: Vec<super::Episode> =
                    response.data.into_iter().map(self.map_episode_response(anime_id.to_string())).collect();

                Ok(GetEpisodesResponse {
                    episodes: response,
                    total_episodes: total_items as u32,
                })
            },
        }
    }

    async fn get_all_episodes(&self, anime_id: &str, language: Languages) -> Result<Vec<Episode>, Box<dyn Error>> {
        let language = language.as_iso_code();

        let endpoint = format!("{}/anime/{anime_id}/feed", self.api_url_base);

        let id_cache = format!("{endpoint}get-all-episodes");
        let cache = self.cache_provider.get(&id_cache)?;

        match cache {
            Some(cached) => {
                let response: EpisodeResponse = serde_json::from_slice(&cached.data)?;

                let response: Vec<Episode> =
                    response.data.into_iter().map(self.map_episode_response(anime_id.to_string())).collect();

                Ok(response)
            },
            None => {
                let response = self
                    .client
                    .get(endpoint)
                    .query(&[
                        // According to https://api.mangadex.org/docs/2-limitations limit is restricted to
                        // 500 max
                        ("limit", "500"),
                        ("offset", "0"),
                        ("order[installment]", "asc"),
                        ("order[episode]", "asc"),
                        ("translatedLanguage[]", language),
                        ("includes[]", "scanlation_group"),
                        ("includeExternalUrl", "0"),
                        ("contentRating[]", "safe"),
                        ("contentRating[]", "suggestive"),
                        ("contentRating[]", "erotica"),
                        ("contentRating[]", "pornographic"),
                    ])
                    .timeout(StdDuration::from_secs(10))
                    .send()
                    .await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get all episodes for anime with id {anime_id} on mangadex, details about the response: {response:#?}"
                    )
                    .into());
                }

                let response: EpisodeResponse = response.json().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &id_cache,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::Long,
                    })
                    .ok();

                let response: Vec<Episode> =
                    response.data.into_iter().map(self.map_episode_response(anime_id.to_string())).collect();

                Ok(response)
            },
        }
    }
}

impl SearchEpisodeById for MangadexClient {
    async fn search_episode(&self, episode_id: &str, _anime_id: &str) -> Result<EpisodeToRead, Box<dyn std::error::Error>> {
        let endpoint = format!("{}/episode/{episode_id}", self.api_url_base);
        let cache = self.cache_provider.get(&endpoint)?;

        match cache {
            Some(cached) => {
                let response: OneEpisodeResponse = serde_json::from_slice(&cached.data)?;

                let pages_url: Vec<Url> = self
                    .get_episode_pages_url_with_extension(episode_id, "", self.image_quality)
                    .await?
                    .into_iter()
                    .map(|page| page.url)
                    .collect();

                let language =
                    Languages::try_from_iso_code(response.data.attributes.translated_language.as_str()).unwrap_or_default();

                Ok(EpisodeToRead {
                    id: response.data.id,
                    title: response.data.attributes.title.unwrap_or("No title".to_string()),
                    number: response
                        .data
                        .attributes
                        .episode
                        .map(|num| num.parse().unwrap_or_default())
                        .unwrap_or_default(),
                    installment_number: response.data.attributes.installment,
                    num_page_bookmarked: None,
                    language,
                    pages_url,
                })
            },
            None => {
                let response = self.client.get(&endpoint).send().await?;

                if response.status() != StatusCode::OK {
                    return Err(format!(
                        "Could not get episode of id {episode_id} on mangadex, details about the request: {response:#?}"
                    )
                    .into());
                }

                let response: OneEpisodeResponse = response.json().await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &endpoint,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::Long,
                    })
                    .ok();

                let pages_url: Vec<Url> = self
                    .get_episode_pages_url_with_extension(episode_id, "", self.image_quality)
                    .await?
                    .into_iter()
                    .map(|page| page.url)
                    .collect();

                let language =
                    Languages::try_from_iso_code(response.data.attributes.translated_language.as_str()).unwrap_or_default();

                Ok(EpisodeToRead {
                    id: response.data.id,
                    title: response.data.attributes.title.unwrap_or("No title".to_string()),
                    number: response
                        .data
                        .attributes
                        .episode
                        .map(|num| num.parse().unwrap_or_default())
                        .unwrap_or_default(),
                    installment_number: response.data.attributes.installment,
                    num_page_bookmarked: None,
                    language,
                    pages_url,
                })
            },
        }
    }
}

impl SearchAnimePanel for MangadexClient {}

impl FetchEpisodeBookmarked for MangadexClient {
    async fn fetch_episode_bookmarked(
        &self,
        episode: EpisodeBookmarked,
    ) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
        let episode_found = self.search_episode(&episode.id, "").await?;

        let list_of_episodes: AggregateEpisodeResponse =
            self.search_list_of_episodes(&episode.anime_id, episode_found.language).await?;

        Ok((episode_found, ListOfEpisodes::from(list_of_episodes)))
    }
}

impl ReaderPageProvider for MangadexClient {}

impl SearchPageProvider for MangadexClient {
    type FiltersHandler = MangadexFilterProvider;
    type InnerState = Filters;
    type Widget = MangadexFilterWidget;

    async fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        filters: Self::InnerState,
        pagination: super::Pagination,
    ) -> Result<GetAnimesResponse, Box<dyn Error>> {
        let offset = (pagination.current_page - 1) * pagination.items_per_page;

        let search_by_title = match search_term {
            Some(search) => format!("title={search}"),
            None => "".to_string(),
        };

        let filters_to_save = filters.clone();
        let filters = filters.into_param();
        let items_per_page = pagination.items_per_page;

        let url = format!(
            "{}/anime?{search_by_title}&includes[]=cover_art&includes[]=author&includes[]=artist&limit={items_per_page}&offset={offset}{filters}&includedTagsMode=AND&excludedTagsMode=OR&hasAvailableEpisodes=true",
            self.api_url_base,
        );

        let response: SearchAnimeResponse = self.client.get(url).send().await?.json().await?;

        let total_animes = response.total;

        let animes: Vec<super::SearchAnime> = response
            .data
            .into_iter()
            .map(|anime| {
                let id = anime.id;

                let title: String = anime.attributes.title.into();

                let mut genres: Vec<Genres> = anime.attributes.tags.into_iter().map(Genres::from).collect();

                let content_rating = match anime.attributes.content_rating.as_str() {
                    "suggestive" => Rating::Moderate,
                    "pornographic" | "erotica" => Rating::Nsfw,
                    _ => Rating::Normal,
                };

                genres.push(Genres::new(anime.attributes.content_rating, content_rating));

                let description = anime.attributes.description.map(|desc| desc.en.unwrap_or_default()).unwrap_or_default();

                let status = match anime.attributes.status.as_str() {
                    "ongoing" => AnimeStatus::Ongoing,
                    "hiatus" => AnimeStatus::Hiatus,
                    "completed" => AnimeStatus::Completed,
                    "cancelled" => AnimeStatus::Cancelled,
                    _ => AnimeStatus::default(),
                };

                let mut cover_img_url = String::new();
                let mut author: Option<Author> = Option::default();
                let mut artist: Option<Artist> = Option::default();
                for rel in &anime.relationships {
                    if let Some(attributes) = &rel.attributes {
                        match rel.type_field.as_str() {
                            "cover_art" => {
                                let file_name = attributes.file_name.as_ref().unwrap().to_string();
                                cover_img_url = self.make_cover_img_url_lower_quality(&id, &file_name);
                            },
                            "author" => {
                                let name = rel.attributes.as_ref().unwrap().name.as_ref().cloned().unwrap_or_default();
                                author = Some(Author {
                                    id: rel.id.clone(),
                                    name,
                                })
                            },
                            "artist" => {
                                let name = rel.attributes.as_ref().unwrap().name.as_ref().cloned().unwrap_or_default();
                                artist = Some(Artist {
                                    id: rel.id.clone(),
                                    name,
                                })
                            },
                            _ => {},
                        }
                    }
                }

                let languages: Vec<Languages> = anime
                    .attributes
                    .available_translated_languages
                    .into_iter()
                    .flatten()
                    .flat_map(|lang| Languages::try_from_iso_code(&lang))
                    .collect();

                super::SearchAnime {
                    id,
                    title,
                    description: Some(description),
                    genres,
                    artist,
                    author,
                    cover_img_url,
                    languages,
                    status: Some(status),
                }
            })
            .collect();

        self.save_filters_on_close(filters_to_save);

        Ok(GetAnimesResponse {
            next_page: !animes.is_empty(),
            animes,
            total_animes,
        })
    }
}

impl FeedPageProvider for MangadexClient {
    async fn get_latest_episodes(&self, anime_id: &str) -> Result<Vec<super::LatestEpisode>, Box<dyn Error>> {
        let endpoint = format!("{}/anime/{anime_id}/feed", self.api_url_base);
        let id_cache = format!("{endpoint}latest-episodes");

        let cache = self.cache_provider.get(&id_cache)?;

        match cache {
            Some(cached) => {
                let response: EpisodeResponse = serde_json::from_slice(&cached.data)?;

                Ok(response.data.into_iter().map(self.map_latest_episode(anime_id.to_string())).collect())
            },
            None => {
                let response: EpisodeResponse = self
                    .client
                    .get(endpoint)
                    .query(&[
                        ("limit", "5"),
                        ("offset", "0"),
                        ("includes[]", "scanlation_group"),
                        ("order[readableAt]", "desc"),
                        ("contentRating[]", "safe"),
                        ("contentRating[]", "suggestive"),
                        ("contentRating[]", "erotica"),
                        ("contentRating[]", "pornographic"),
                    ])
                    .send()
                    .await?
                    .json()
                    .await?;

                self.cache_provider
                    .cache(InsertEntry {
                        id: &id_cache,
                        data: &serde_json::to_vec(&response)?,
                        duration: CacheDuration::Short,
                    })
                    .ok();

                Ok(response.data.into_iter().map(self.map_latest_episode(anime_id.to_string())).collect())
            },
        }
    }
}

impl ProviderIdentity for MangadexClient {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::Mangadex
    }
}

impl AnimeProvider for MangadexClient {}

/// Returns the cached mangadex filters or default if it hasnt been cached yet
pub fn get_cached_filters() -> Filters {
    FiltersCache::new(&*ANIMEDEX_CACHE_BASE_DIRECTORY, ANIMEDEX_CACHE_FILENAME)
        .get_cached_filters()
        .unwrap_or_default()
}

#[cfg(test)]
mod test {
    use cache::mock::EmptyCache;
    use httpmock::Method::GET;
    use httpmock::MockServer;
    use anime_provider::{EpisodeFilters, LatestEpisode, Anime, Pagination, SearchAnime};
    use pretty_assertions::assert_eq;
    use reqwest::StatusCode;
    use uuid::Uuid;

    use self::api_responses::authors::AuthorsResponse;
    use self::api_responses::feed::OneAnimeResponse;
    use self::api_responses::tags::TagsResponse;
    use self::api_responses::{AggregateEpisodeResponse, EpisodeResponse, SearchAnimeResponse};
    use super::*;
    use crate::backend::*;

    #[test]
    fn expected_mangadex_endpoints() {
        assert_eq!("https://api.mangadex.org", API_URL_BASE);
        assert_eq!("https://uploads.mangadex.org/covers", COVER_IMG_URL_BASE);
    }

    #[tokio::test]
    async fn it_search_animes() {
        let server = MockServer::start_async().await;

        let expected = GetAnimesResponse {
            animes: vec![SearchAnime {
                id: "some_id".to_string(),
                title: "No title".to_string(),
                genres: vec![Genres::default()],
                description: Some("".to_string()),
                status: Some(AnimeStatus::Ongoing),
                ..Default::default()
            }],
            total_animes: 5,
            next_page: true,
        };

        let response = SearchAnimeResponse {
            total: 5,
            data: vec![Data {
                id: "some_id".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .path_contains("/anime")
                    .query_param("title", "some title")
                    .header_exists("User-Agent")
                    .query_param("includes[]", "cover_art")
                    .query_param("includes[]", "artist")
                    .query_param("includes[]", "author")
                    .query_param_exists("limit")
                    .query_param_exists("offset");

                then.status(200).header("content-type", "application/json").json_body_obj(&response);
            })
            .await;

        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let response = client
            .search_animes(SearchTerm::trimmed_lowercased("some title"), Filters::default(), Pagination::from_first_page(1))
            .await
            .expect("an issue ocurrend when calling search_animes");

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn get_cover_image_works() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected = "some_image_bytes".as_bytes();

        let request = server
            .mock_async(|when, then| {
                when.method(GET).path_contains("id_anime").header_exists("User-Agent");

                then.status(200).header("content-type", "image/jpeg").body(expected);
            })
            .await;

        let response = client
            .get_raw_image(&server.url("/id_anime.jpg"))
            .await
            .expect("could not get cover for a anime");

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn get_anime_episodes() {
        let server = MockServer::start_async().await;

        let expected = GetEpisodesResponse {
            episodes: vec![Episode {
                anime_id: "id_anime".to_string(),
                title: "No title".to_string(),
                language: Languages::Unkown,
                episode_number: "0".to_string(),
                ..Default::default()
            }],
            total_episodes: 1,
        };

        let response = EpisodeResponse {
            total: 1,
            data: vec![EpisodeData::default()],
            ..Default::default()
        };

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("id_anime")
                    .path_contains("feed")
                    .query_param("offset", "0")
                    .query_param("translatedLanguage[]", "en")
                    .query_param("order[installment]", "desc")
                    .query_param("order[episode]", "desc");

                then.status(200).header("content-type", "application/json").json_body_obj(&response);
            })
            .await;

        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let response = client
            .get_episodes("id_anime", EpisodeFilters::default(), Pagination::default())
            .await
            .expect("could not get anime episodes");

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn get_popular_animes() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected: Vec<PopularAnime> = vec![PopularAnime {
            id: "some_id".to_string(),
            title: "No title".to_string(),
            genres: vec![Genres::default()],
            status: Some(AnimeStatus::Ongoing),
            ..Default::default()
        }];

        let response = SearchAnimeResponse {
            data: vec![Data {
                id: "some_id".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("/anime")
                    .query_param("includes[]", "cover_art")
                    .query_param("includes[]", "artist")
                    .query_param("includes[]", "author")
                    .query_param("order[followedCount]", "desc")
                    .query_param("contentRating[]", "safe")
                    .query_param("availableTranslatedLanguage[]", "en")
                    .query_param_exists("createdAtSince");

                then.status(200).json_body_obj(&response);
            })
            .await;

        let response = client.get_popular_animes().await.expect("Could not send request to get anime statistics");

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn get_recently_added_mangadex() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected = vec![RecentlyAddedAnime {
            id: "some_id".to_string(),
            title: "No title".to_string(),
            description: "No description".to_string(),
            ..Default::default()
        }];
        let response = SearchAnimeResponse {
            data: vec![Data {
                id: "some_id".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("/anime")
                    .query_param("includes[]", "cover_art")
                    .query_param("includes[]", "artist")
                    .query_param("includes[]", "author")
                    .query_param("limit", "5")
                    .query_param("contentRating[]", "safe")
                    .query_param("order[createdAt]", "desc")
                    .query_param("availableTranslatedLanguage[]", "en");

                then.status(200).json_body_obj(&response);
            })
            .await;

        let response = client
            .get_recently_added_animes()
            .await
            .expect("Could not send request to get recently added animes");

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn get_anime_page() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected = Anime {
            id: "some_id".to_string(),
            rating: "0 out of 10".to_string(),
            id_safe_for_download: "some_id".to_string(),
            genres: vec![Genres::default()],
            title: "No title".to_string(),
            ..Default::default()
        };

        let response = OneAnimeResponse {
            data: Data {
                id: "some_id".to_string(),
                attributes: Attributes {
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };

        let anime_id = "some_id";

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("/anime")
                    .path_contains(anime_id)
                    .query_param("includes[]", "cover_art")
                    .query_param("includes[]", "artist")
                    .query_param("includes[]", "author");

                then.status(200).json_body_obj(&response);
            })
            .await;

        let response = client.get_anime_by_id("some_id").await.unwrap();

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn get_latest_episodes() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected = vec![LatestEpisode {
            anime_id: "some_id".to_string(),
            title: "No title".to_string(),
            language: Languages::Unkown,
            episode_number: "0".to_string(),
            ..Default::default()
        }];

        let response = EpisodeResponse {
            data: vec![EpisodeData::default()],
            ..Default::default()
        };
        let anime_id = "some_id";

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("/anime")
                    .path_contains(anime_id)
                    .path_contains("feed")
                    .query_param("limit", "5")
                    .query_param("includes[]", "scanlation_group")
                    .query_param("offset", "0")
                    .query_param("contentRating[]", "safe")
                    .query_param("contentRating[]", "suggestive")
                    .query_param("contentRating[]", "erotica")
                    .query_param("contentRating[]", "pornographic")
                    .query_param("order[readableAt]", "desc");

                then.status(200).json_body_obj(&response);
            })
            .await;

        let response = client
            .get_latest_episodes(anime_id)
            .await
            .expect("Could not send request to get latest episode of a anime");

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn get_tags_mangadex() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected = TagsResponse::default();

        let request = server
            .mock_async(|when, then| {
                when.method(GET).header_exists("User-Agent").path_contains("/anime").path_contains("tag");

                then.status(200).json_body_obj(&expected);
            })
            .await;

        let response = client.get_tags().await.expect("Could not send request to get mangadex tags");

        request.assert_async().await;

        let response: TagsResponse = response.json().await.expect("Could not deserialize get_tags response");

        assert_eq!(response, expected);
    }

    #[tokio::test]
    async fn search_author_and_artist_mangadex() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected = AuthorsResponse::default();
        let search_term = "some_author";

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("/author")
                    .query_param("name", search_term);

                then.status(200).json_body_obj(&expected);
            })
            .await;

        let response = client
            .get_authors(SearchTerm::trimmed_lowercased(search_term).unwrap())
            .await
            .expect("Could not send request to get mangadex author / artist");

        request.assert_async().await;

        let response: AuthorsResponse = response.json().await.expect("Could not deserialize get_authors response");

        assert_eq!(response, expected);
    }

    #[tokio::test]
    async fn get_all_episodes_for_anime() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let expected = vec![Episode {
            anime_id: "some_id".to_string(),
            title: "No title".to_string(),
            language: Languages::Unkown,
            episode_number: "0".to_string(),
            ..Default::default()
        }];

        let response = EpisodeResponse {
            data: vec![EpisodeData::default()],
            ..Default::default()
        };
        let anime_id = "some_id";

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("/anime")
                    .path_contains("feed")
                    .path_contains(anime_id)
                    .query_param("limit", "500")
                    .query_param("offset", "0")
                    .query_param("translatedLanguage[]", "en")
                    .query_param("includes[]", "scanlation_group")
                    .query_param("includeExternalUrl", "0")
                    .query_param("order[installment]", "asc")
                    .query_param("order[episode]", "asc")
                    .query_param("contentRating[]", "safe")
                    .query_param("contentRating[]", "suggestive")
                    .query_param("contentRating[]", "erotica")
                    .query_param("contentRating[]", "pornographic");

                then.status(200).json_body_obj(&response);
            })
            .await;

        let response = client
            .get_all_episodes(anime_id, Languages::English)
            .await
            .expect("Could not send request to get all episodes of a anime");

        request.assert_async().await;

        assert_eq!(expected, response);
    }

    #[tokio::test]
    async fn check_mangadex_status() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let request = server
            .mock_async(|when, then| {
                when.method(GET).header_exists("User-Agent").path_contains("/ping");

                then.status(200);
            })
            .await;

        let response = client
            .check_status()
            .await
            .expect("Could not send request to check mangadex status of a anime");

        request.assert_async().await;

        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn it_searches_all_episodes_in_sequence() {
        let server = MockServer::start_async().await;
        let client =
            MangadexClient::new(server.base_url().parse().unwrap(), server.base_url().parse().unwrap(), EmptyCache::new_arc());

        let anime_id = Uuid::new_v4().to_string();

        let expected_response = AggregateEpisodeResponse::default();

        let request = server
            .mock_async(|when, then| {
                when.method(GET)
                    .header_exists("User-Agent")
                    .path_contains("anime")
                    .path_contains(&anime_id)
                    .path_contains("/aggregate")
                    .query_param("translatedLanguage[]", "en");

                then.status(200).json_body_obj(&expected_response);
            })
            .await;

        let response = client.search_list_of_episodes(&anime_id, Languages::English).await.unwrap();

        request.assert_async().await;

        assert_eq!(expected_response, response);
    }
}
