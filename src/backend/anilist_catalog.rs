use std::collections::HashSet;
use std::error::Error;
use std::time::Duration;

use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};

use crate::backend::preferences::text;
use crate::global::APP_USER_AGENT;

const ANILIST_GRAPHQL_URL: &str = "https://graphql.anilist.co";
const PAGE_SIZE: u8 = 15;

const DISCOVERY_QUERY: &str = r#"
query AnimeTuiDiscovery($page: Int!, $perPage: Int!, $sort: [MediaSort!]) {
  Page(page: $page, perPage: $perPage) {
    pageInfo { currentPage hasNextPage }
    media(type: ANIME, sort: $sort, isAdult: false) {
      id
      title { romaji english native }
      synonyms
      description(asHtml: false)
      format
      status
      episodes
      averageScore
      popularity
      trending
      seasonYear
      coverImage { extraLarge large color }
      genres
    }
  }
}
"#;

const SEARCH_QUERY: &str = r#"
query AnimeTuiSearch($page: Int!, $perPage: Int!, $search: String!) {
  Page(page: $page, perPage: $perPage) {
    pageInfo { currentPage hasNextPage }
    media(type: ANIME, search: $search, isAdult: false, sort: SEARCH_MATCH) {
      id
      title { romaji english native }
      synonyms
      description(asHtml: false)
      format status episodes averageScore popularity trending seasonYear
      coverImage { extraLarge large color }
      genres
    }
  }
}
"#;

const BY_ID_QUERY: &str = r#"
query AnimeTuiById($id: Int!) {
  Media(id: $id, type: ANIME) {
    id
    title { romaji english native }
    synonyms
    description(asHtml: false)
    format status episodes averageScore popularity trending seasonYear
    coverImage { extraLarge large color }
    genres
  }
}
"#;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiscoveryKind {
    #[default]
    Trending,
    Popular,
    TopRated,
}

impl DiscoveryKind {
    pub fn cycle(self) -> Self {
        match self {
            Self::Trending => Self::Popular,
            Self::Popular => Self::TopRated,
            Self::TopRated => Self::Trending,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Trending => text("Em alta", "Trending"),
            Self::Popular => text("Mais vistos", "Most popular"),
            Self::TopRated => text("Melhor avaliados", "Top rated"),
        }
    }

    fn sort(self) -> [&'static str; 2] {
        match self {
            Self::Trending => ["TRENDING_DESC", "POPULARITY_DESC"],
            Self::Popular => ["POPULARITY_DESC", "SCORE_DESC"],
            Self::TopRated => ["SCORE_DESC", "POPULARITY_DESC"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryAnime {
    pub anilist_id: u32,
    pub title: String,
    pub search_title: String,
    pub search_titles: Vec<String>,
    pub description: String,
    pub cover_url: String,
    pub cover_color: Option<String>,
    pub genres: Vec<String>,
    pub format: String,
    pub status: String,
    pub episodes: Option<u32>,
    pub score: Option<u8>,
    pub popularity: u32,
    pub trending: u32,
    pub year: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryPage {
    pub items: Vec<DiscoveryAnime>,
    pub page: u32,
    pub has_next_page: bool,
}

#[derive(Clone)]
pub struct AniListCatalog {
    client: Client,
    endpoint: Url,
}

impl Default for AniListCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl AniListCatalog {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent(APP_USER_AGENT.as_str())
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(15))
                .build()
                .expect("AniList client configuration must be valid"),
            endpoint: Url::parse(ANILIST_GRAPHQL_URL).expect("AniList URL must be valid"),
        }
    }

    #[cfg(test)]
    pub fn with_endpoint(endpoint: Url) -> Self {
        Self {
            endpoint,
            ..Self::new()
        }
    }

    pub async fn discover(&self, kind: DiscoveryKind, page: u32) -> Result<DiscoveryPage, Box<dyn Error>> {
        let request = GraphqlRequest {
            query: DISCOVERY_QUERY,
            variables: DiscoveryVariables {
                page: page.max(1),
                per_page: PAGE_SIZE,
                sort: kind.sort(),
            },
        };
        let response = self
            .client
            .post(self.endpoint.clone())
            .json(&request)
            .send()
            .await?
            .error_for_status()?
            .json::<GraphqlResponse>()
            .await?;

        if let Some(errors) = response.errors.filter(|errors| !errors.is_empty()) {
            return Err(errors.into_iter().map(|error| error.message).collect::<Vec<_>>().join("; ").into());
        }

        let page = response.data.ok_or("AniList returned no discovery data")?.page;
        Ok(DiscoveryPage {
            page: page.page_info.current_page,
            has_next_page: page.page_info.has_next_page,
            items: page.media.into_iter().map(DiscoveryAnime::from).collect(),
        })
    }

    pub async fn search(&self, search: &str, page: u32, per_page: u8) -> Result<DiscoveryPage, Box<dyn Error>> {
        let response = self
            .client
            .post(self.endpoint.clone())
            .json(&serde_json::json!({
                "query": SEARCH_QUERY,
                "variables": { "page": page.max(1), "perPage": per_page.clamp(1, 50), "search": search }
            }))
            .send()
            .await?
            .error_for_status()?
            .json::<GraphqlResponse>()
            .await?;
        if let Some(errors) = response.errors.filter(|errors| !errors.is_empty()) {
            return Err(errors.into_iter().map(|error| error.message).collect::<Vec<_>>().join("; ").into());
        }
        let page = response.data.ok_or("AniList returned no search data")?.page;
        Ok(DiscoveryPage {
            page: page.page_info.current_page,
            has_next_page: page.page_info.has_next_page,
            items: page.media.into_iter().map(DiscoveryAnime::from).collect(),
        })
    }

    pub async fn by_id(&self, id: u32) -> Result<DiscoveryAnime, Box<dyn Error>> {
        let response = self
            .client
            .post(self.endpoint.clone())
            .json(&serde_json::json!({ "query": BY_ID_QUERY, "variables": { "id": id } }))
            .send()
            .await?
            .error_for_status()?
            .json::<MediaGraphqlResponse>()
            .await?;
        if let Some(errors) = response.errors.filter(|errors| !errors.is_empty()) {
            return Err(errors.into_iter().map(|error| error.message).collect::<Vec<_>>().join("; ").into());
        }
        Ok(response.data.ok_or("AniList returned no media data")?.media.into())
    }
}

#[derive(Serialize)]
struct GraphqlRequest {
    query: &'static str,
    variables: DiscoveryVariables,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoveryVariables {
    page: u32,
    per_page: u8,
    sort: [&'static str; 2],
}

#[derive(Deserialize)]
struct GraphqlResponse {
    data: Option<GraphqlData>,
    errors: Option<Vec<GraphqlError>>,
}

#[derive(Deserialize)]
struct GraphqlError {
    message: String,
}

#[derive(Deserialize)]
struct GraphqlData {
    #[serde(rename = "Page")]
    page: PagePayload,
}

#[derive(Deserialize)]
struct MediaGraphqlResponse {
    data: Option<MediaGraphqlData>,
    errors: Option<Vec<GraphqlError>>,
}

#[derive(Deserialize)]
struct MediaGraphqlData {
    #[serde(rename = "Media")]
    media: MediaPayload,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PagePayload {
    page_info: PageInfo,
    media: Vec<MediaPayload>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    current_page: u32,
    has_next_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MediaPayload {
    id: u32,
    title: MediaTitle,
    description: Option<String>,
    cover_image: CoverImage,
    genres: Vec<String>,
    format: Option<String>,
    status: Option<String>,
    episodes: Option<u32>,
    average_score: Option<u8>,
    popularity: Option<u32>,
    trending: Option<u32>,
    season_year: Option<u16>,
    #[serde(default)]
    synonyms: Vec<String>,
}

#[derive(Deserialize)]
struct MediaTitle {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoverImage {
    extra_large: Option<String>,
    large: Option<String>,
    color: Option<String>,
}

impl From<MediaPayload> for DiscoveryAnime {
    fn from(media: MediaPayload) -> Self {
        let search_title = media
            .title
            .romaji
            .clone()
            .or_else(|| media.title.english.clone())
            .or_else(|| media.title.native.clone())
            .unwrap_or_else(|| format!("AniList #{}", media.id));
        let title = media.title.english.clone().unwrap_or_else(|| search_title.clone());
        let mut seen_titles = HashSet::new();
        let search_titles =
            [Some(search_title.clone()), media.title.english.clone(), media.title.romaji.clone(), media.title.native.clone()]
                .into_iter()
                .flatten()
                .chain(media.synonyms)
                .filter(|title| !title.trim().is_empty())
                .filter(|title| seen_titles.insert(title.to_lowercase()))
                .collect::<Vec<_>>();
        Self {
            anilist_id: media.id,
            title,
            search_title,
            search_titles,
            description: clean_description(
                media
                    .description
                    .as_deref()
                    .unwrap_or_else(|| text("Sinopse ainda não disponível.", "Synopsis is not available yet.")),
            ),
            cover_url: media.cover_image.extra_large.or(media.cover_image.large).unwrap_or_default(),
            cover_color: media.cover_image.color,
            genres: media.genres.into_iter().map(|genre| localized_genre(&genre).to_string()).collect(),
            format: localized_format(media.format.as_deref()).to_string(),
            status: localized_status(media.status.as_deref()),
            episodes: media.episodes,
            score: media.average_score,
            popularity: media.popularity.unwrap_or_default(),
            trending: media.trending.unwrap_or_default(),
            year: media.season_year,
        }
    }
}

fn clean_description(value: &str) -> String {
    let with_breaks = value.replace("<br><br>", "\n\n").replace("<br />", "\n").replace("<br>", "\n");
    let mut result = String::with_capacity(with_breaks.len());
    let mut in_tag = false;
    for character in with_breaks.chars() {
        match character {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => result.push(character),
            _ => {},
        }
    }
    result
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn localized_status(value: Option<&str>) -> String {
    match value {
        Some("RELEASING") => text("Em lançamento", "Releasing"),
        Some("FINISHED") => text("Completo", "Finished"),
        Some("NOT_YET_RELEASED") => text("Em breve", "Not yet released"),
        Some("CANCELLED") => text("Cancelado", "Cancelled"),
        Some("HIATUS") => text("Em hiato", "Hiatus"),
        _ => text("Status desconhecido", "Unknown status"),
    }
    .to_string()
}

fn localized_format(value: Option<&str>) -> &'static str {
    match value {
        Some("MOVIE") => text("Filme", "Movie"),
        Some("TV_SHORT") => text("Curta de TV", "TV short"),
        Some("SPECIAL") => text("Especial", "Special"),
        Some("MUSIC") => text("Clipe musical", "Music"),
        Some("ONA") => "ONA",
        Some("OVA") => "OVA",
        Some("TV") => "TV",
        _ => "Anime",
    }
}

fn localized_genre(value: &str) -> &str {
    match value {
        "Action" => text("Ação", "Action"),
        "Adventure" => text("Aventura", "Adventure"),
        "Comedy" => text("Comédia", "Comedy"),
        "Fantasy" => text("Fantasia", "Fantasy"),
        "Horror" => text("Terror", "Horror"),
        "Mahou Shoujo" => text("Garota mágica", "Mahou Shoujo"),
        "Music" => text("Música", "Music"),
        "Mystery" => text("Mistério", "Mystery"),
        "Psychological" => text("Psicológico", "Psychological"),
        "Sci-Fi" => text("Ficção científica", "Sci-Fi"),
        "Slice of Life" => text("Cotidiano", "Slice of Life"),
        "Sports" => text("Esportes", "Sports"),
        "Supernatural" => text("Sobrenatural", "Supernatural"),
        "Thriller" => text("Suspense", "Thriller"),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use httpmock::Method::POST;
    use httpmock::MockServer;

    use super::*;

    #[tokio::test]
    async fn loads_and_normalizes_a_discovery_page() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST).path("/");
            then.status(200).json_body(serde_json::json!({
                "data": { "Page": {
                    "pageInfo": { "currentPage": 1, "hasNextPage": true },
                    "media": [{
                        "id": 1,
                        "title": { "romaji": "Sousou no Frieren", "english": "Frieren", "native": null },
                        "synonyms": ["Frieren: Beyond Journey's End"],
                        "description": "Uma <i>jornada</i>.<br><br>(Source: Test)",
                        "format": "TV",
                        "status": "FINISHED",
                        "episodes": 28,
                        "averageScore": 91,
                        "popularity": 500000,
                        "trending": 120,
                        "seasonYear": 2023,
                        "coverImage": { "extraLarge": "https://img.test/frieren.jpg", "large": null, "color": "#abcdef" },
                        "genres": ["Adventure", "Fantasy"]
                    }]
                }}
            }));
        });

        let catalog = AniListCatalog::with_endpoint(server.url("/").parse().unwrap());
        let page = catalog.discover(DiscoveryKind::Trending, 1).await.unwrap();

        mock.assert();
        assert!(page.has_next_page);
        assert_eq!("Frieren", page.items[0].title);
        assert_eq!("Uma jornada. (Source: Test)", page.items[0].description);
        assert_eq!(Some(91), page.items[0].score);
        assert!(page.items[0].search_titles.iter().any(|title| title == "Frieren: Beyond Journey's End"));
    }
}
