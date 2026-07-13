use std::time::Duration;

use anime_tui::SearchTerm;
use reqwest::Client;

use super::blogger::{BloggerResolver, find_blogger_embed};
use super::{
    CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, absolute, convert_error, http_client,
    source_error,
};
use crate::backend::anime_provider::animes_online::AnimesOnline;
use crate::backend::anime_provider::{AnimePageProvider, Languages, Pagination, SearchAnimeById, SearchPageProvider};
use crate::backend::stream::ProviderCapability;

const BASE_URL: &str = "https://animesonlinecc.to/";

#[derive(Clone)]
pub struct AnimesOnlineSource {
    provider: AnimesOnline,
    client: Client,
    blogger: BloggerResolver,
}

impl AnimesOnlineSource {
    pub fn new() -> Self {
        Self {
            provider: AnimesOnline::new(),
            client: http_client(Duration::from_secs(10)),
            blogger: BloggerResolver::new(),
        }
    }
}

impl Default for AnimesOnlineSource {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSource for AnimesOnlineSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "animes-online",
            name: "AnimesOnlineCC",
            languages: &["pt-BR"],
            capability: ProviderCapability::Playable,
            priority: 80,
            timeout: Duration::from_secs(12),
        }
    }

    fn search<'a>(&'a self, query: &'a str) -> SourceFuture<'a, Vec<SourceAnime>> {
        Box::pin(async move {
            let result = self
                .provider
                .search_animes(SearchTerm::trimmed_lowercased(query), (), Pagination {
                    current_page: 1,
                    items_per_page: 100,
                    total_items: 0,
                })
                .await
                .map_err(convert_error)?;
            Ok(result
                .animes
                .into_iter()
                .map(|anime| SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: anime.id,
                    title: anime.title,
                    cover: anime.cover_img_url,
                    description: anime.description.unwrap_or_default(),
                })
                .collect())
        })
    }

    fn details<'a>(&'a self, source: &'a SourceAnime) -> SourceFuture<'a, SourceDetails> {
        Box::pin(async move {
            let anime = self.provider.get_anime_by_id(&source.id).await.map_err(convert_error)?;
            let episodes = self
                .provider
                .get_all_episodes(&source.id, Languages::BrazilianPortuguese)
                .await
                .map_err(convert_error)?
                .into_iter()
                .map(|episode| SourceEpisode {
                    provider: self.manifest().id.to_string(),
                    id: episode.id,
                    anime_id: source.id.clone(),
                    anime_title: anime.title.clone(),
                    number: episode.episode_number.clone(),
                    season: episode.installment_number.unwrap_or_else(|| "1".to_string()),
                    title: episode.title,
                })
                .collect();
            Ok(SourceDetails {
                anime: SourceAnime {
                    provider: self.manifest().id.to_string(),
                    id: anime.id,
                    title: anime.title,
                    cover: anime.cover_img_url,
                    description: anime.description,
                },
                episodes,
            })
        })
    }

    fn resolve<'a>(&'a self, episode: &'a SourceEpisode) -> SourceFuture<'a, Vec<crate::backend::stream::StreamCandidate>> {
        Box::pin(async move {
            let path = if episode.id.starts_with("http") {
                episode.id.clone()
            } else {
                absolute(BASE_URL, &format!("episodio/{}/", episode.id.trim_matches('/')))?
            };
            let html = self.client.get(path).send().await?.error_for_status()?.text().await?;
            let embed = find_blogger_embed(&html).ok_or_else(|| source_error("AnimesOnline episode has no Blogger player"))?;
            self.blogger.resolve(&embed, self.manifest().id).await
        })
    }
}
