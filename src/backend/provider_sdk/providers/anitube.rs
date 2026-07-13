use std::time::Duration;

use reqwest::{Client, Url};
use scraper::Html;

use super::{
    CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, absolute, first_text, http_client,
    number_from, selector, source_error, text,
};
use crate::backend::provider_sdk::active_sources::AniTubeProvider;
use crate::backend::provider_sdk::{PlaybackProvider, ResolveRequest};
use crate::backend::stream::{LanguageTag, ProviderCapability};

const BASE_URL: &str = "https://www.anitube.zip/";

#[derive(Clone)]
pub struct AniTubeSource {
    client: Client,
    playback: AniTubeProvider,
}

impl AniTubeSource {
    pub fn new() -> Self {
        Self {
            client: http_client(Duration::from_secs(12)),
            playback: AniTubeProvider::new(),
        }
    }
}

impl Default for AniTubeSource {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSource for AniTubeSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "anitube",
            name: "AniTube",
            languages: &["pt-BR"],
            capability: ProviderCapability::Playable,
            priority: 10,
            timeout: Duration::from_secs(12),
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
            let cards = selector(".aniItem, .post-item, article, .aniItemContainer");
            let mut results = Vec::new();
            for card in document.select(&cards) {
                let Some(link) = card.select(&selector("a")).next() else {
                    continue;
                };
                let Some(href) = link.value().attr("href") else {
                    continue;
                };
                let image = card.select(&selector("img")).next();
                let title = card
                    .select(&selector(".title, h2, h3, .aniItemTitulo"))
                    .next()
                    .map(text)
                    .filter(|title| !title.is_empty())
                    .or_else(|| image.and_then(|image| image.value().attr("alt")).map(str::to_string));
                let Some(title) = title else {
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
            let title = first_text(&document, "h1.entry-title, h1, .pagAniTitulo");
            if title.is_empty() {
                return Err(source_error("AniTube details page has no title"));
            }
            let cover = document
                .select(&selector(".entry-content img, .poster img, .pagAniImage img"))
                .next()
                .and_then(|image| image.value().attr("data-src").or_else(|| image.value().attr("src")))
                .map(|cover| absolute(BASE_URL, cover))
                .transpose()?
                .unwrap_or_else(|| source.cover.clone());
            let anime_url = Url::parse(&source.id)?;
            let mut episodes = document
                .select(&selector(".pagAniListaContainer a, .targetClose a, a[href*='/video/']"))
                .filter_map(|link| {
                    let href = link.value().attr("href")?;
                    let label = text(link);
                    let number = number_from(&label).or_else(|| number_from(href))?;
                    Some(SourceEpisode {
                        provider: self.manifest().id.to_string(),
                        id: anime_url.join(href).ok()?.to_string(),
                        anime_id: source.id.clone(),
                        anime_title: title.clone(),
                        number: number.clone(),
                        season: "1".to_string(),
                        title: format!("Episódio {number}"),
                    })
                })
                .collect::<Vec<_>>();
            episodes.sort_by(|left, right| {
                left.number
                    .parse::<f64>()
                    .unwrap_or_default()
                    .total_cmp(&right.number.parse::<f64>().unwrap_or_default())
            });
            episodes.dedup_by(|left, right| left.number == right.number);
            Ok(SourceDetails {
                anime: SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: source.id.clone(),
                    title,
                    cover,
                    description: first_text(&document, ".entry-content p, .sinopse, .description"),
                },
                episodes,
            })
        })
    }

    fn resolve<'a>(&'a self, episode: &'a SourceEpisode) -> SourceFuture<'a, Vec<crate::backend::stream::StreamCandidate>> {
        Box::pin(async move {
            let request = ResolveRequest {
                title: episode.anime_title.clone(),
                season: episode.season.parse().ok(),
                episode: episode.number.clone(),
                preferred_audio: LanguageTag::parse("pt-BR").map_err(source_error)?,
                prefer_dub: None,
            };
            self.playback.resolve(&request).await
        })
    }
}
