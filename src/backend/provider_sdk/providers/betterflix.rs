use std::time::Duration;

use reqwest::Client;
use scraper::Html;
use serde::Deserialize;
use serde_json::Value;

use super::{
    CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, absolute, first_text, http_client,
    selector, source_error,
};
use crate::backend::stream::ProviderCapability;

const BASE_URL: &str = "https://betterflix.click/";

#[derive(Clone)]
pub struct BetterflixSource {
    client: Client,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuickResult {
    id: Value,
    title: String,
    #[serde(default)]
    poster: String,
    #[serde(default)]
    link_type: String,
}

#[derive(Debug, Deserialize)]
struct RawEpisode {
    episode_number: Value,
}

impl BetterflixSource {
    pub fn new() -> Self {
        Self {
            client: http_client(Duration::from_secs(8)),
        }
    }
}

impl Default for BetterflixSource {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSource for BetterflixSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "betterflix",
            name: "Betterflix",
            languages: &["pt-BR", "en"],
            capability: ProviderCapability::CatalogOnly,
            priority: 20,
            timeout: Duration::from_secs(8),
        }
    }

    fn search<'a>(&'a self, query: &'a str) -> SourceFuture<'a, Vec<SourceAnime>> {
        Box::pin(async move {
            let results: Vec<QuickResult> = self
                .client
                .get(absolute(BASE_URL, "api/quick-search")?)
                .query(&[("q", query), ("lang", "pt")])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            Ok(results
                .into_iter()
                .map(|item| {
                    let id = match item.id {
                        Value::String(value) => value,
                        value => value.to_string(),
                    };
                    let route = if item.link_type == "movie" { "filme" } else { "serie" };
                    SourceAnime {
                        provider: self.manifest().id.to_string(),
                        id: format!("{BASE_URL}{route}/{id}"),
                        title: item.title,
                        cover: item.poster,
                        description: String::new(),
                    }
                })
                .collect())
        })
    }

    fn details<'a>(&'a self, source: &'a SourceAnime) -> SourceFuture<'a, SourceDetails> {
        Box::pin(async move {
            let html = self.client.get(&source.id).send().await?.error_for_status()?.text().await?;
            let document = Html::parse_document(&html);
            let data = document
                .select(&selector("#slug-data-layer"))
                .next()
                .ok_or_else(|| source_error("Betterflix page has no slug data"))?;
            let media_id = data.value().attr("data-id").ok_or_else(|| source_error("Betterflix media id missing"))?;
            let season = data.value().attr("data-season").unwrap_or("1");
            let raw = data.value().attr("data-initial-episodes").unwrap_or("[]");
            let parsed: Vec<RawEpisode> = serde_json::from_str(raw)?;
            let title = first_text(&document, "h1");
            let episodes = parsed
                .into_iter()
                .map(|episode| {
                    let number = episode
                        .episode_number
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| episode.episode_number.to_string());
                    SourceEpisode {
                        provider: self.manifest().id.to_string(),
                        id: format!("{BASE_URL}api/player?id={media_id}&type=tv&season={season}&episode={number}"),
                        anime_id: source.id.clone(),
                        anime_title: title.clone(),
                        number: number.clone(),
                        season: season.to_string(),
                        title: format!("Episódio {number}"),
                    }
                })
                .collect();
            Ok(SourceDetails {
                anime: SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: source.id.clone(),
                    title,
                    cover: source.cover.clone(),
                    description: first_text(&document, ".description, .sinopse, p"),
                },
                episodes,
            })
        })
    }
}
