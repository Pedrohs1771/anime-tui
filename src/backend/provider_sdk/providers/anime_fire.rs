use std::time::Duration;

use anime_tui::SearchTerm;

use super::{CatalogSource, SourceAnime, SourceDetails, SourceEpisode, SourceFuture, SourceManifest, convert_error};
use crate::backend::anime_provider::anime_fire::AnimeFire;
use crate::backend::anime_provider::{
    AnimePageProvider, Languages, Pagination, SearchAnimeById, SearchEpisodeById, SearchPageProvider,
};
use crate::backend::stream::ProviderCapability;

#[derive(Clone, Default)]
pub struct AnimeFireSource {
    provider: AnimeFire,
}

impl AnimeFireSource {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CatalogSource for AnimeFireSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "anime-fire",
            name: "AnimeFire",
            languages: &["pt-BR"],
            capability: ProviderCapability::Playable,
            priority: 60,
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
            let resolved = self
                .provider
                .search_episode(&episode.id, &episode.anime_id)
                .await
                .map_err(convert_error)?;
            Ok(resolved.playable_streams())
        })
    }
}
