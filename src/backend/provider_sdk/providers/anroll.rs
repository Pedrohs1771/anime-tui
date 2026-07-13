use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use scraper::Html;

use super::{
    CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, absolute, first_text, http_client,
    number_from, selector, source_error, text,
};
use crate::backend::stream::ProviderCapability;

const BASE_URL: &str = "https://anroll.biz/";

#[derive(Clone)]
pub struct AnrollSource {
    client: Client,
}

impl AnrollSource {
    pub fn new() -> Self {
        Self {
            client: http_client(Duration::from_secs(8)),
        }
    }
}

impl Default for AnrollSource {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSource for AnrollSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "anroll",
            name: "Anroll",
            languages: &["pt-BR"],
            capability: ProviderCapability::External,
            priority: 50,
            timeout: Duration::from_secs(8),
        }
    }

    fn search<'a>(&'a self, query: &'a str) -> SourceFuture<'a, Vec<SourceAnime>> {
        Box::pin(async move {
            let html = self
                .client
                .get(absolute(BASE_URL, "search")?)
                .query(&[("q", query)])
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            let document = Html::parse_document(&html);
            let mut results = Vec::new();
            for link in document.select(&selector("a[href*='/anime/']")) {
                let Some(href) = link.value().attr("href") else {
                    continue;
                };
                let image = link.select(&selector("img")).next();
                let title = link
                    .value()
                    .attr("aria-label")
                    .or_else(|| link.value().attr("title"))
                    .map(str::to_string)
                    .or_else(|| link.select(&selector("h3")).next().map(text))
                    .or_else(|| image.and_then(|image| image.value().attr("alt")).map(str::to_string));
                let Some(title) = title.filter(|title| !title.is_empty()) else {
                    continue;
                };
                results.push(SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: absolute(BASE_URL, href)?,
                    title: title.trim_start_matches("ver detalhes de ").to_string(),
                    cover: image
                        .and_then(|image| image.value().attr("src"))
                        .map(|cover| absolute(BASE_URL, cover))
                        .transpose()?
                        .unwrap_or_default(),
                    description: String::new(),
                });
            }
            results.dedup_by(|left, right| left.id == right.id);
            Ok(results)
        })
    }

    fn details<'a>(&'a self, source: &'a SourceAnime) -> SourceFuture<'a, SourceDetails> {
        Box::pin(async move {
            let html = self.client.get(&source.id).send().await?.error_for_status()?.text().await?;
            let document = Html::parse_document(&html);
            let title = first_text(&document, ".anime-title, h1");
            if title.is_empty() {
                return Err(source_error("Anroll details page has no title"));
            }
            let player = Regex::new(r#"callPlayer\((?:`|')([^`']+)(?:`|')"#)?;
            let episodes = document
                .select(&selector(".episode-item"))
                .enumerate()
                .filter_map(|(index, item)| {
                    let id = player.captures(item.value().attr("onclick")?)?.get(1)?.as_str().to_string();
                    let number = item
                        .select(&selector(".episode-number"))
                        .next()
                        .map(text)
                        .and_then(|value| number_from(&value))
                        .unwrap_or_else(|| (index + 1).to_string());
                    Some(SourceEpisode {
                        provider: self.manifest().id.to_string(),
                        id,
                        anime_id: source.id.clone(),
                        anime_title: title.clone(),
                        number: number.clone(),
                        season: "1".to_string(),
                        title: format!("Episódio {number}"),
                    })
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
