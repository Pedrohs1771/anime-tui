use std::time::Duration;

use reqwest::Client;
use scraper::Html;

use super::{
    CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, absolute, first_text, http_client,
    number_from, selector, source_error, text,
};
use crate::backend::stream::ProviderCapability;

const BASE_URL: &str = "https://www.animeworld.so/";

#[derive(Clone)]
pub struct AnimeWorldSource {
    client: Client,
}

impl AnimeWorldSource {
    pub fn new() -> Self {
        Self {
            client: http_client(Duration::from_secs(8)),
        }
    }
}

impl Default for AnimeWorldSource {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSource for AnimeWorldSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "anime-world",
            name: "AnimeWorld",
            languages: &["it", "en"],
            capability: ProviderCapability::External,
            priority: 70,
            timeout: Duration::from_secs(8),
        }
    }

    fn search<'a>(&'a self, query: &'a str) -> SourceFuture<'a, Vec<SourceAnime>> {
        Box::pin(async move {
            let html = self
                .client
                .get(absolute(BASE_URL, "filter")?)
                .query(&[("keyword", query)])
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            let document = Html::parse_document(&html);
            let mut results = Vec::new();
            for item in document.select(&selector(".film-list .item")) {
                let Some(link) = item.select(&selector("a.name")).next() else {
                    continue;
                };
                let Some(href) = link.value().attr("href") else {
                    continue;
                };
                let title = text(link);
                if title.is_empty() {
                    continue;
                }
                results.push(SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: absolute(BASE_URL, href)?,
                    title,
                    cover: item
                        .select(&selector("img"))
                        .next()
                        .and_then(|image| image.value().attr("src"))
                        .map(|cover| absolute(BASE_URL, cover))
                        .transpose()?
                        .unwrap_or_default(),
                    description: String::new(),
                });
            }
            Ok(results)
        })
    }

    fn details<'a>(&'a self, source: &'a SourceAnime) -> SourceFuture<'a, SourceDetails> {
        Box::pin(async move {
            let html = self.client.get(&source.id).send().await?.error_for_status()?.text().await?;
            let document = Html::parse_document(&html);
            let title = first_text(&document, "h1.name");
            if title.is_empty() {
                return Err(source_error("AnimeWorld details page has no title"));
            }
            let episodes = document
                .select(&selector(".episode a"))
                .enumerate()
                .filter_map(|(index, link)| {
                    let href = link.value().attr("href")?;
                    let number = number_from(&text(link)).unwrap_or_else(|| (index + 1).to_string());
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
                    description: first_text(&document, ".desc, .description, p"),
                },
                episodes,
            })
        })
    }
}
