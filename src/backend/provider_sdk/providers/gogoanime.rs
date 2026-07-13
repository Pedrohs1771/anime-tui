use std::time::Duration;

use reqwest::Client;
use scraper::Html;

use super::{
    CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, absolute, first_text, http_client,
    number_from, selector, source_error, text,
};
use crate::backend::stream::ProviderCapability;

const BASE_URL: &str = "https://gogoanime.by/";

#[derive(Clone)]
pub struct GogoanimeSource {
    client: Client,
}

impl GogoanimeSource {
    pub fn new() -> Self {
        Self {
            client: http_client(Duration::from_secs(8)),
        }
    }
}

impl Default for GogoanimeSource {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSource for GogoanimeSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "gogoanime",
            name: "Gogoanime",
            languages: &["en"],
            capability: ProviderCapability::External,
            priority: 30,
            timeout: Duration::from_secs(8),
        }
    }

    fn search<'a>(&'a self, query: &'a str) -> SourceFuture<'a, Vec<SourceAnime>> {
        Box::pin(async move {
            let html = self
                .client
                .get(BASE_URL)
                .query(&[("s", query)])
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            let document = Html::parse_document(&html);
            let mut results = Vec::new();
            for card in document.select(&selector(".listupd article, .listupd .bs, .listupd a.tip, a.series")) {
                let link = if card.value().attr("href").is_some() {
                    card
                } else if let Some(link) = card.select(&selector("a")).next() {
                    link
                } else {
                    continue;
                };
                let Some(href) = link.value().attr("href").filter(|href| href.contains("/series/")) else {
                    continue;
                };
                let image = card.select(&selector("img")).next();
                let title = link
                    .value()
                    .attr("title")
                    .map(str::to_string)
                    .or_else(|| card.select(&selector("h2")).next().map(text))
                    .or_else(|| image.and_then(|image| image.value().attr("alt")).map(str::to_string));
                let Some(title) = title.filter(|title| !title.is_empty()) else {
                    continue;
                };
                results.push(SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: absolute(BASE_URL, href)?,
                    title,
                    cover: image
                        .and_then(|image| image.value().attr("data-src").or_else(|| image.value().attr("src")))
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
            let title = first_text(&document, ".entry-title, h1");
            if title.is_empty() {
                return Err(source_error("Gogoanime details page has no title"));
            }
            let episodes = document
                .select(&selector(".episodes-container .episode-item a, .epl-num a"))
                .filter_map(|link| {
                    let href = link.value().attr("href")?;
                    let number = number_from(&text(link)).or_else(|| number_from(href))?;
                    Some(SourceEpisode {
                        provider: self.manifest().id.to_string(),
                        id: absolute(BASE_URL, href).ok()?,
                        anime_id: source.id.clone(),
                        anime_title: title.clone(),
                        number: number.clone(),
                        season: "1".to_string(),
                        title: format!("Episode {number}"),
                    })
                })
                .collect();
            Ok(SourceDetails {
                anime: SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: source.id.clone(),
                    title,
                    cover: source.cover.clone(),
                    description: first_text(&document, ".entry-content p"),
                },
                episodes,
            })
        })
    }
}
