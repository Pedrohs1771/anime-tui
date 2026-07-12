use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Client, Url};
use serde_json::Value;
use tokio::sync::RwLock;

use crate::global::APP_USER_AGENT;

const GOOGLE_TRANSLATE_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

#[derive(Clone)]
pub struct PortugueseTranslator {
    client: Client,
    endpoint: Url,
    cache: Arc<RwLock<HashMap<String, String>>>,
}

impl Default for PortugueseTranslator {
    fn default() -> Self {
        Self::new()
    }
}

impl PortugueseTranslator {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent(APP_USER_AGENT.as_str())
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(8))
                .build()
                .expect("translation HTTP client configuration must be valid"),
            endpoint: Url::parse(GOOGLE_TRANSLATE_ENDPOINT).expect("translation endpoint must be valid"),
            cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    #[cfg(test)]
    pub fn with_endpoint(endpoint: Url) -> Self {
        Self {
            endpoint,
            ..Self::new()
        }
    }

    pub async fn to_brazilian_portuguese(&self, text: &str) -> Result<String, Box<dyn Error>> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(String::new());
        }
        if let Some(cached) = self.cache.read().await.get(text).cloned() {
            return Ok(cached);
        }

        let payload = self
            .client
            .get(self.endpoint.clone())
            .query(&[("client", "gtx"), ("sl", "auto"), ("tl", "pt-BR"), ("dt", "t"), ("q", text)])
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;
        let translated = payload
            .get(0)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|segment| segment.get(0).and_then(Value::as_str))
            .collect::<String>();
        if translated.trim().is_empty() {
            return Err("translation service returned an empty description".into());
        }

        self.cache.write().await.insert(text.to_string(), translated.clone());
        Ok(translated)
    }
}

#[cfg(test)]
mod tests {
    use httpmock::Method::GET;
    use httpmock::MockServer;

    use super::*;

    #[tokio::test]
    async fn translates_and_caches_a_description_in_portuguese() {
        let server = MockServer::start();
        let request = server.mock(|when, then| {
            when.method(GET).path("/").query_param("tl", "pt-BR").query_param("q", "A journey.");
            then.status(200)
                .json_body(serde_json::json!([[["Uma jornada.", "A journey.", null, null]], null, "en"]));
        });
        let translator = PortugueseTranslator::with_endpoint(server.url("/").parse().unwrap());

        let first = translator.to_brazilian_portuguese("A journey.").await.unwrap();
        let second = translator.to_brazilian_portuguese("A journey.").await.unwrap();

        assert_eq!("Uma jornada.", first);
        assert_eq!(first, second);
        assert_eq!(1, request.hits());
    }
}
