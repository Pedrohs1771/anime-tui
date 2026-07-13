use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use scraper::Html;
use serde::Deserialize;

use super::blogger::{BloggerResolver, find_blogger_embed};
use super::{
    CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, absolute, first_text, http_client,
    number_from, selector, source_error, text,
};
use crate::backend::stream::ProviderCapability;

const BASE_URL: &str = "https://goyabu.io/";

#[derive(Clone)]
pub struct GoyabuSource {
    client: Client,
    blogger: BloggerResolver,
}

#[derive(Deserialize)]
struct RawEpisode {
    link: String,
    episodio: String,
}

impl GoyabuSource {
    pub fn new() -> Self {
        Self {
            client: http_client(Duration::from_secs(10)),
            blogger: BloggerResolver::new(),
        }
    }
}

impl Default for GoyabuSource {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSource for GoyabuSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "goyabu",
            name: "Goyabu",
            languages: &["pt-BR"],
            capability: ProviderCapability::Playable,
            priority: 40,
            timeout: Duration::from_secs(10),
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
            for card in document.select(&selector(".anime-card, article.containerAnimes, article")) {
                let Some(link) = card.select(&selector("a")).next() else {
                    continue;
                };
                let Some(href) = link.value().attr("href") else {
                    continue;
                };
                let image = card.select(&selector("img")).next();
                let title = card
                    .select(&selector(".animeTitle, .title, h3"))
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
            let title = first_text(&document, ".div_anime_names h1, h1");
            if title.is_empty() {
                return Err(source_error("Goyabu details page has no title"));
            }
            let regex = Regex::new(r#"(?:const|var)\s+(?:all)?[Ee]pisodes\s*=\s*(\[[^;]+\])\s*;"#)?;
            let raw = regex
                .captures(&html)
                .and_then(|captures| captures.get(1))
                .ok_or_else(|| source_error("Goyabu did not expose its episode catalog"))?;
            let parsed: Vec<RawEpisode> = serde_json::from_str(raw.as_str())?;
            let mut episodes = parsed
                .into_iter()
                .map(|episode| SourceEpisode {
                    provider: self.manifest().id.to_string(),
                    id: absolute(BASE_URL, &episode.link).unwrap_or(episode.link),
                    anime_id: source.id.clone(),
                    anime_title: title.clone(),
                    number: episode.episodio.clone(),
                    season: "1".to_string(),
                    title: format!("Episódio {}", episode.episodio),
                })
                .collect::<Vec<_>>();
            episodes.sort_by(|left, right| {
                left.number
                    .parse::<f64>()
                    .unwrap_or_default()
                    .total_cmp(&right.number.parse::<f64>().unwrap_or_default())
            });
            Ok(SourceDetails {
                anime: SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: source.id.clone(),
                    title,
                    cover: document
                        .select(&selector(".anime-poster img, .poster img"))
                        .next()
                        .and_then(|image| image.value().attr("src"))
                        .map(|cover| absolute(BASE_URL, cover))
                        .transpose()?
                        .unwrap_or_else(|| source.cover.clone()),
                    description: first_text(&document, ".sinopse, .description, .entry-content p"),
                },
                episodes,
            })
        })
    }

    fn resolve<'a>(&'a self, episode: &'a SourceEpisode) -> SourceFuture<'a, Vec<crate::backend::stream::StreamCandidate>> {
        Box::pin(async move {
            let html = self.client.get(&episode.id).send().await?.error_for_status()?.text().await?;
            let embed = find_blogger_embed(&html).ok_or_else(|| source_error("Goyabu episode has no Blogger player"))?;
            self.blogger.resolve(&embed, self.manifest().id).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::global::APP_USER_AGENT;

    #[test]
    fn extracts_the_embedded_episode_json() {
        let html = r#"<script>const allEpisodes = [{"link":"/41439","episodio":"12"}];</script>"#;
        let regex = Regex::new(r#"(?:const|var)\s+(?:all)?[Ee]pisodes\s*=\s*(\[[^;]+\])\s*;"#).unwrap();
        let parsed: Vec<RawEpisode> = serde_json::from_str(regex.captures(html).unwrap().get(1).unwrap().as_str()).unwrap();
        assert_eq!("12", parsed[0].episodio);
    }

    #[tokio::test]
    #[ignore = "live Goyabu + Blogger RPC + headless MPV probe"]
    async fn live_made_in_abyss_opens_through_blogger() {
        let source = GoyabuSource::new();
        let anime = source
            .search("Made in Abyss")
            .await
            .unwrap()
            .into_iter()
            .find(|anime| super::super::normalized(&anime.title) == "madeinabyss")
            .expect("Goyabu should list Made in Abyss");
        let episode = source
            .details(&anime)
            .await
            .unwrap()
            .episodes
            .into_iter()
            .find(|episode| episode.number == "1")
            .expect("Goyabu should list episode 1");
        let candidate = source.resolve(&episode).await.unwrap().remove(0);
        let output = tokio::time::timeout(
            Duration::from_secs(25),
            tokio::process::Command::new("mpv")
                .args([
                    "--no-config",
                    "--vo=null",
                    "--ao=null",
                    "--frames=1",
                    "--network-timeout=10",
                    &format!("--user-agent={}", APP_USER_AGENT.as_str()),
                    "--http-header-fields=Referer: https://www.blogger.com/",
                    "--",
                    candidate.url.as_str(),
                ])
                .output(),
        )
        .await
        .expect("MPV probe timed out")
        .expect("MPV should start");

        assert!(output.status.success(), "MPV rejected Goyabu/Blogger: {}", String::from_utf8_lossy(&output.stderr));
    }
}
