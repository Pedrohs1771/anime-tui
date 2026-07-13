pub static BASE_ANILIST_API_URL: &str = "https://graphql.anilist.co";
static REDIRECT_URI: &str = "https://anilist.co/api/v2/oauth/pin";
static GET_ACCESS_TOKEN_URL: &str = "https://anilist.co/api/v2/oauth/token";
//https://anilist.co/api/v2/oauth/authorize?client_id={client_id}&redirect_uri={redirect_uri}&response_type=code"

use std::error::Error;
use std::time::Duration;

use anime_tui::SearchTerm;
use http::{HeaderMap, HeaderValue};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Body, Client, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::backend::tracker::{AnimeToTrack, AnimeTracker, MarkAsRead};
use crate::cli::AnilistTokenChecker;
use crate::global::APP_USER_AGENT;

#[derive(Debug, Deserialize, Serialize)]
pub struct GetAnimeByTitleQuery<'a> {
    title: &'a str,
}

/// The body that must be sent via POST request to anilist API
/// Composed of the `query` which models what to request
/// and `variables` to indicate the data that must be sent
pub trait GraphqlBody: Sized {
    fn query(&self) -> &'static str;
    fn variables(&self) -> serde_json::Value;
    fn into_json(self) -> serde_json::Value {
        json!(
            {
                "query" : self.query(),
                "variables" : self.variables()
            }
        )
    }

    fn into_body(self) -> String {
        self.into_json().to_string()
    }
}

impl<'a> GetAnimeByTitleQuery<'a> {
    fn new(title: &'a str) -> Self {
        Self { title }
    }
}

impl<'a> GraphqlBody for GetAnimeByTitleQuery<'a> {
    fn query(&self) -> &'static str {
        r#"
            query ($search: String) { 
              Media (search: $search, type: ANIME, sort : SEARCH_MATCH) { 
                id
              }
            }
            "#
    }

    fn variables(&self) -> serde_json::Value {
        json!({
            "search" : self.title
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MarkAnimeAsReadQuery {
    id: u32,
    episode_count: u32,
    completed: bool,
}

impl MarkAnimeAsReadQuery {
    fn new(id: u32, episode_count: u32, completed: bool) -> Self {
        Self {
            id,
            episode_count,
            completed,
        }
    }
}

impl GraphqlBody for MarkAnimeAsReadQuery {
    fn query(&self) -> &'static str {
        r#"
                mutation ($id: Int, $progress: Int, $status: MediaListStatus) {
                  SaveMediaListEntry(mediaId: $id, progress: $progress, status: $status) {
                    id
                  }
                }
            "#
    }

    fn variables(&self) -> serde_json::Value {
        json!({
            "id" : self.id,
            "progress" : self.episode_count
            ,"status": if self.completed { "COMPLETED" } else { "CURRENT" }
        })
    }
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct GetAnimeByTitleResponse {
    data: GetAnimeByTitleData,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct GetAnimeByTitleData {
    #[serde(rename = "Media")]
    media: Option<GetAnimeByTitleMedia>,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct GetAnimeByTitleMedia {
    id: u32,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct GetViewerQueryResponse {
    data: GetViewerQueryData,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct GetViewerQueryData {
    #[serde(rename = "Viewer")]
    viewer: Option<UserId>,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct UserId {
    id: u32,
}

#[derive(Debug, Deserialize, Serialize, Default, Clone)]
pub struct GetViewerBody;

impl GraphqlBody for GetViewerBody {
    fn query(&self) -> &'static str {
        r#"
                query {
                  Viewer {
                    id
                  }
                }
        "#
    }

    fn variables(&self) -> serde_json::Value {
        json!({})
    }
}

struct MarkAnimeAsPlanToRead(u32);

impl MarkAnimeAsPlanToRead {
    pub fn new(id: u32) -> Self {
        Self(id)
    }
}

impl GraphqlBody for MarkAnimeAsPlanToRead {
    fn query(&self) -> &'static str {
        r#"
            mutation ($id: Int) {
              SaveMediaListEntry(
                mediaId: $id
                status: PLANNING
              ) {
                id
              }
            }
        "#
    }

    fn variables(&self) -> serde_json::Value {
        json!({ "id" : self.0 })
    }
}

#[derive(Debug, Clone)]
pub struct Anilist {
    base_url: Url,
    access_token: String,
    client_id: String,
    client: Client,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GetAnilistAccessTokenBody {
    id: String,
    secret: String,
    code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnilistAccessTokenResponse {
    access_token: String,
}

impl GetAnilistAccessTokenBody {
    fn new(id: &str, secret: &str, code: &str) -> Self {
        Self {
            id: id.to_string(),
            secret: secret.to_string(),
            code: code.to_string(),
        }
    }
}

impl GetAnilistAccessTokenBody {
    fn into_json(self) -> serde_json::Value {
        json!({
            "grant_type": "authorization_code",
            "client_id": self.id,
            "client_secret": self.secret,
            "redirect_uri": REDIRECT_URI,
            "code": self.code,
        })
    }
}

impl From<GetAnilistAccessTokenBody> for Body {
    fn from(val: GetAnilistAccessTokenBody) -> Self {
        val.into_json().to_string().into()
    }
}

impl Anilist {
    pub fn new(base_url: Url) -> Self {
        let mut default_headers = HeaderMap::new();

        default_headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        default_headers.insert(ACCEPT, HeaderValue::from_static("application/json"));

        let client = Client::builder()
            .default_headers(default_headers)
            .timeout(Duration::from_secs(10))
            .user_agent(&*APP_USER_AGENT)
            .build()
            .unwrap();

        Self {
            base_url,
            client,
            client_id: String::default(),
            access_token: "".to_string(),
        }
    }

    pub fn with_token(mut self, token: String) -> Self {
        self.access_token = token;
        self
    }

    pub fn with_client_id(mut self, client_id: String) -> Self {
        self.client_id = client_id;
        self
    }

    async fn check_credentials_are_valid(&self) -> Result<bool, Box<dyn Error>> {
        if self.access_token.is_empty() {
            return Ok(false);
        }
        let response = self.execute::<GetViewerQueryResponse>(GetViewerBody.into_body(), true).await;
        Ok(matches!(
            response,
            Ok(GetViewerQueryResponse {
                data: GetViewerQueryData { viewer: Some(_) }
            })
        ))
    }

    async fn execute<T: DeserializeOwned>(&self, body: String, authenticated: bool) -> Result<T, Box<dyn Error>> {
        let mut request = self.client.post(self.base_url.clone()).body(body);
        if authenticated {
            if self.access_token.is_empty() {
                return Err("AniList authentication is required".into());
            }
            request = request.header(AUTHORIZATION, format!("Bearer {}", self.access_token));
        }
        let response = request.send().await?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let body = response.text().await?;
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(
                format!("AniList rate limit reached; retry after {} seconds", retry_after.as_deref().unwrap_or("60")).into()
            );
        }
        if !status.is_success() {
            return Err(format!("AniList request failed with HTTP {status}: {body}").into());
        }
        let value: serde_json::Value = serde_json::from_str(&body)?;
        if let Some(errors) = value.get("errors").and_then(serde_json::Value::as_array)
            && !errors.is_empty()
        {
            let messages = errors
                .iter()
                .filter_map(|error| error.get("message").and_then(serde_json::Value::as_str))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(format!("AniList GraphQL error: {messages}").into());
        }
        Ok(serde_json::from_value(value)?)
    }
}

impl From<GetAnimeByTitleResponse> for AnimeToTrack {
    fn from(value: GetAnimeByTitleResponse) -> Self {
        Self {
            id: value.data.media.map(|media| media.id).unwrap_or_default().to_string(),
        }
    }
}

impl AnimeTracker for Anilist {
    async fn search_anime_by_title(&self, title: SearchTerm) -> Result<Option<AnimeToTrack>, Box<dyn std::error::Error>> {
        let query = GetAnimeByTitleQuery::new(title.get());

        let response: GetAnimeByTitleResponse = self.execute(query.into_body(), false).await?;
        Ok(response.data.media.map(|media| AnimeToTrack {
            id: media.id.to_string(),
        }))
    }

    async fn mark_anime_as_read_with_episode_count(&self, anime: MarkAsRead<'_>) -> Result<(), Box<dyn Error>> {
        let id = anime.id.parse().map_err(|_| "invalid AniList media id")?;
        let query = MarkAnimeAsReadQuery::new(id, anime.episode_number, anime.completed);
        let _: serde_json::Value = self.execute(query.into_body(), true).await?;
        Ok(())
    }

    async fn mark_anime_as_plan_to_read(&self, anime_to_plan_to_read: super::PlanToReadArgs<'_>) -> Result<(), Box<dyn Error>> {
        let query = MarkAnimeAsPlanToRead::new(anime_to_plan_to_read.id.parse()?);

        let _: serde_json::Value = self.execute(query.into_body(), true).await?;
        Ok(())
    }
}

impl AnilistTokenChecker for Anilist {
    async fn verify_token(&self, token: String) -> Result<bool, Box<dyn Error>> {
        self.clone().with_token(token).check_credentials_are_valid().await
    }
}

#[cfg(test)]
mod tests {
    use httpmock::Method::POST;
    use httpmock::MockServer;
    use pretty_assertions::{assert_eq, assert_str_eq};
    use uuid::Uuid;

    use super::*;
    use crate::backend::tracker::PlanToReadArgs;

    trait RemoveWhitespace {
        /// Util trait for comparing two string without taking into account whitespaces and tabs (don't know a
        /// better, smarter way xd)
        fn remove_whitespace(&self) -> String;
    }

    impl RemoveWhitespace for serde_json::Value {
        fn remove_whitespace(&self) -> String {
            self.to_string().split_whitespace().map(|line| line.trim()).collect()
        }
    }

    #[test]
    fn get_anime_by_title_query_is_built_as_expected() {
        let expected = json!({
            "query" : r#"
                query ($search: String) { 
                  Media (search: $search, type: ANIME, sort : SEARCH_MATCH) { 
                    id
                  }
                }
            "#,
            "variables" : {
                "search" : "some_title"
            }
        });

        let query = GetAnimeByTitleQuery::new("some_title");

        let as_json = query.into_json();

        assert_str_eq!(expected.get("query").unwrap().remove_whitespace(), as_json.get("query").unwrap().remove_whitespace());
        assert_eq!(expected.get("variables"), as_json.get("variables"));
    }

    #[test]
    fn viewer_query_is_built_as_expected() {
        let expected = json!({
            "query" : r#"
                query {
                  Viewer {
                    id
                  }
                }
            "#,
            "variables" : {}
        });

        let query = GetViewerBody;

        let as_json = query.into_json();

        assert_str_eq!(expected.get("query").unwrap().remove_whitespace(), as_json.get("query").unwrap().remove_whitespace());
        assert_eq!(expected.get("variables"), as_json.get("variables"));
    }

    #[tokio::test]
    async fn anilist_searches_a_anime_by_its_title() {
        let server = MockServer::start_async().await;
        let base_url: Url = server.base_url().parse().unwrap();
        let anilist = Anilist::new(base_url.clone());

        let expected_anime = AnimeToTrack {
            id: "123123".to_string(),
        };

        let expected_server_response: GetAnimeByTitleResponse = GetAnimeByTitleResponse {
            data: GetAnimeByTitleData {
                media: Some(GetAnimeByTitleMedia {
                    id: expected_anime.id.parse().unwrap(),
                }),
            },
        };

        let expected_body_sent = GetAnimeByTitleQuery::new("some_title").into_json();

        let request = server
            .mock_async(|when, then| {
                when.method(POST).json_body_obj(&expected_body_sent);

                then.status(200).json_body_obj(&expected_server_response);
            })
            .await;

        let response = anilist
            .search_anime_by_title(SearchTerm::trimmed_lowercased("some_title").unwrap())
            .await
            .expect("should search anime by title");

        request.assert_async().await;

        assert_eq!(expected_anime, response.expect("should not be none"))
    }

    #[tokio::test]
    async fn anilist_searches_a_anime_by_its_title_and_returns_none_if_not_found() {
        let server = MockServer::start_async().await;
        let base_url: Url = server.base_url().parse().unwrap();
        let anilist = Anilist::new(base_url.clone());

        let expected_body_sent = GetAnimeByTitleQuery::new("some_title").into_json();

        let request = server
            .mock_async(|when, then| {
                when.method(POST).json_body_obj(&expected_body_sent);
                then.status(200).json_body(json!({"data": {"Media": null}}));
            })
            .await;

        let response = anilist
            .search_anime_by_title(SearchTerm::trimmed_lowercased("some_title").unwrap())
            .await
            .expect("should search anime by title");

        request.assert_async().await;
        assert!(response.is_none())
    }

    #[test]
    fn mark_as_read_query_is_built_as_expected() {
        let expected = json!({
            "query" : r#"
                mutation ($id: Int, $progress: Int, $status: MediaListStatus) {
                  SaveMediaListEntry(mediaId: $id, progress: $progress, status: $status) {
                    id
                  }
                }
            "#,
            "variables" : {
                 "id" : 123,
                  "progress" : 2,
                  "status": "CURRENT"

            }
        });

        let mark_as_read_query = MarkAnimeAsReadQuery::new(123, 2, false);

        let as_json = mark_as_read_query.into_json();

        assert_str_eq!(expected.get("query").unwrap().remove_whitespace(), as_json.get("query").unwrap().remove_whitespace());

        assert_eq!(expected.get("variables"), as_json.get("variables"));
    }

    #[test]
    fn mark_as_plan_to_read_query_is_built_as_expected() {
        let expected = json!({
            "query" : r#"
                mutation ($id: Int) {
                  SaveMediaListEntry(
                    mediaId: $id
                    status: PLANNING
                  ) {
                    id
                  }
                }
            "#,
            "variables" : {
                 "id" : 123,
            }
        });

        let mark_as_plan_to_read_query = MarkAnimeAsPlanToRead::new(123);

        let as_json = mark_as_plan_to_read_query.into_json();

        assert_str_eq!(expected.get("query").unwrap().remove_whitespace(), as_json.get("query").unwrap().remove_whitespace());

        assert_eq!(expected.get("variables"), as_json.get("variables"));
    }

    #[test]
    fn get_access_token_query_is_built_correctly() {
        let expected = json!({
            "grant_type": "authorization_code",
            "client_id": "22248",
            "client_secret": "some_secret",
            "redirect_uri": "https://anilist.co/api/v2/oauth/pin",
            "code": "some_code"
        });

        let query = GetAnilistAccessTokenBody::new("22248", "some_secret", "some_code");

        assert_eq!(expected, query.into_json());
    }

    #[tokio::test]
    async fn anilist_checks_its_access_token_is_valid() {
        let server = MockServer::start_async().await;

        let token = Uuid::new_v4().to_string();
        let base_url: Url = server.base_url().parse().unwrap();
        let anilist = Anilist::new(base_url).with_token(token.clone());
        //let mut anilist = Anilist::new(BASE_ANILIST_API_URL.parse().unwrap(), GET_ACCESS_TOKEN_URL.parse().unwrap());

        let expected_body_sent = GetViewerBody;

        let request = server
            .mock_async(|when, then| {
                when.method(POST)
                    .header("Authorization", format!("Bearer {token}"))
                    .json_body_obj(&expected_body_sent.clone().into_json());
                then.status(200).json_body(json!({"data": {"Viewer": {"id": 123}}}));
            })
            .await;

        let is_valid = anilist.check_credentials_are_valid().await.expect("should not fail");

        request.assert_async().await;

        assert!(is_valid);
    }

    #[tokio::test]
    async fn anilist_marks_anime_as_reading_with_episode_and_installment_count() {
        let server = MockServer::start_async().await;

        let access_token = Uuid::new_v4().to_string();
        let base_url: Url = server.base_url().parse().unwrap();
        let anilist = Anilist::new(base_url.clone()).with_token(access_token.clone());
        //let anilist = Anilist::new(BASE_ANILIST_API_URL.parse().unwrap(), base_url).with_token(access_token.clone());

        let anime_id = 86635;
        let episode = 10;
        let installment_number = 1;

        let expected_body_sent = MarkAnimeAsReadQuery::new(anime_id, episode, false).into_json();

        let request = server
            .mock_async(|when, then| {
                when.method(POST)
                    .header("Authorization", format!("Bearer {access_token}"))
                    .json_body_obj(&expected_body_sent);
                then.status(200).json_body(json!({"data": {"SaveMediaListEntry": {"id": 1}}}));
            })
            .await;

        anilist
            .mark_anime_as_read_with_episode_count(MarkAsRead {
                id: &anime_id.to_string(),
                episode_number: episode,
                installment_number: Some(installment_number),
                completed: false,
            })
            .await
            .expect("should be marked as read");

        request.assert_async().await;
    }

    #[tokio::test]
    async fn anilist_marks_anime_as_plan_to_read() {
        let server = MockServer::start_async().await;

        let access_token = Uuid::new_v4().to_string();
        let base_url: Url = server.base_url().parse().unwrap();
        let anilist = Anilist::new(base_url.clone()).with_token(access_token.clone());
        let anime_id = "86635";

        let expected_body_sent = MarkAnimeAsPlanToRead::new(anime_id.parse().unwrap()).into_json();

        let request = server
            .mock_async(|when, then| {
                when.method(POST)
                    .header("Authorization", format!("Bearer {access_token}"))
                    .json_body_obj(&expected_body_sent);
                then.status(200).json_body(json!({"data": {"SaveMediaListEntry": {"id": 1}}}));
            })
            .await;

        anilist
            .mark_anime_as_plan_to_read(PlanToReadArgs { id: anime_id })
            .await
            .expect("should not error");

        request.assert_async().await;
    }
}
