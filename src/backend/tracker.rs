use std::error::Error;

use anime_tui::SearchTerm;
use futures::Future;
use serde::{Deserialize, Serialize};

pub mod anilist;

#[derive(Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct AnimeToTrack {
    pub id: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MarkAsRead<'a> {
    pub id: &'a str,
    pub episode_number: u32,
    pub installment_number: Option<u32>,
    pub completed: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PlanToReadArgs<'a> {
    pub id: &'a str,
}

pub trait AnimeTracker: Send + Clone + 'static {
    fn search_anime_by_title(
        &self,
        title: SearchTerm,
    ) -> impl Future<Output = Result<Option<AnimeToTrack>, Box<dyn std::error::Error>>> + Send;

    /// Implementors may require api key / account token in order to perform this operation
    fn mark_anime_as_read_with_episode_count(
        &self,
        anime: MarkAsRead<'_>,
    ) -> impl Future<Output = Result<(), Box<dyn Error>>> + Send;

    /// Implementors may require api key / account token in order to perform this operation
    fn mark_anime_as_plan_to_read(
        &self,
        anime_to_plan_to_read: PlanToReadArgs<'_>,
    ) -> impl Future<Output = Result<(), Box<dyn Error>>> + Send;
}

async fn update_reading_progress(
    anime_title: SearchTerm,
    episode_number: u32,
    installment_number: Option<u32>,
    completed: bool,
    tracker: impl AnimeTracker,
) -> Result<(), Box<dyn Error>> {
    let response = tracker.search_anime_by_title(anime_title).await?;
    if let Some(anime) = response {
        tracker
            .mark_anime_as_read_with_episode_count(MarkAsRead {
                id: &anime.id,
                episode_number,
                installment_number,
                completed,
            })
            .await?;
    }
    Ok(())
}

async fn update_plan_to_read(anime_title: SearchTerm, tracker: impl AnimeTracker) -> Result<(), Box<dyn Error>> {
    let response = tracker.search_anime_by_title(anime_title).await?;
    if let Some(anime) = response {
        tracker.mark_anime_as_plan_to_read(PlanToReadArgs { id: &anime.id }).await?;
    }
    Ok(())
}

pub fn track_anime<T, F>(
    tracker: Option<T>,
    anime_title: String,
    episode_number: u32,
    installment_number: Option<u32>,
    completed: bool,
    on_error: F,
) where
    T: AnimeTracker,
    F: Fn(String) + Send + 'static,
{
    if let Some(tracker) = tracker {
        tokio::spawn(async move {
            let title = SearchTerm::trimmed(&anime_title);
            if let Some(search_term) = title {
                let response = update_reading_progress(search_term, episode_number, installment_number, completed, tracker).await;
                if let Err(e) = response {
                    on_error(e.to_string());
                }
            }
        });
    }
}

pub fn track_anime_plan_to_read<T, F>(tracker: Option<T>, anime_title: String, on_error: F)
where
    T: AnimeTracker,
    F: Fn(String) + Send + 'static,
{
    if let Some(tracker) = tracker {
        tokio::spawn(async move {
            let title = SearchTerm::trimmed(&anime_title);
            if let Some(search_term) = title {
                let response = update_plan_to_read(search_term, tracker).await;
                if let Err(e) = response {
                    on_error(e.to_string());
                }
            }
        });
    }
}
