use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;

use crate::backend::AppDirectories;
use crate::backend::error_log::write_to_error_log;
use crate::backend::anime_provider::{Episode, Languages, AnimePageProvider};
use crate::backend::tracker::{AnimeTracker, track_anime};
use crate::common::format_error_message_tracking_reading_history;
use crate::config::{DownloadType, AnimeTuiConfig};
use crate::view::pages::anime::AnimePageEvents;

#[derive(Debug)]
pub struct DownloadAllEpisodes<T: AnimePageProvider> {
    pub client: Arc<T>,
    pub anime_id: String,
    pub anime_id_safe_for_download: String,
    pub anime_title: String,
    pub lang: Languages,
    pub config: AnimeTuiConfig,
    pub tx: UnboundedSender<AnimePageEvents>,
}

// This is needed in order to avoid any api request limits
fn get_download_delay(total_episodes: usize) -> u64 {
    if total_episodes < 40 {
        2
    } else if (40..100).contains(&total_episodes) {
        4
    } else {
        8
    }
}

pub async fn download_all_episodes<T: AnimePageProvider>(args: DownloadAllEpisodes<T>) {
    // Download logic removed for player MVP
    args.tx.send(AnimePageEvents::DownloadAllEpisodesError).ok();
}

#[derive(Debug)]
pub struct DownloadSingleEpisode<T: AnimePageProvider, S: AnimeTracker> {
    pub client: Arc<T>,
    pub anime_tracker: Option<S>,
    pub anime_id: String,
    pub anime_id_safe_for_download: String,
    pub anime_title: String,
    pub episode: Episode,
    pub config: AnimeTuiConfig,
    pub tx: UnboundedSender<AnimePageEvents>,
}

pub async fn download_single_episode<T: AnimePageProvider, S: AnimeTracker>(args: DownloadSingleEpisode<T, S>) {
    // Download logic removed for player MVP
    args.tx.send(AnimePageEvents::DownloadError(args.episode.id)).ok();
}

#[cfg(test)]
mod tests {
    //use std::fs;
    //use std::ops::AddAssign;
    //use std::path::{Path, PathBuf};
    //
    //use fake::faker::name::en::Name;
    //use fake::Fake;
    //use anime_tui::exists;
    //use pretty_assertions::assert_eq;
    //use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
    //use uuid::Uuid;
    //
    //use super::*;
    //use crate::backend::api_responses::{EpisodeAttribute, EpisodeData};
    //use crate::backend::fetch::fake_api_client::MockMangadexClient;
    //
    //async fn validate_progress_sent(
    //    mut rx: UnboundedReceiver<AnimePageEvents>,
    //    expected_amount_files: f64,
    //    expected_id_sent: String,
    //) {
    //    let mut iterations = 0.0;
    //    for _ in 0..(expected_amount_files as usize) {
    //        let event = rx.recv().await.expect("no event was sent");
    //        match event {
    //            AnimePageEvents::SetDownloadProgress(ratio_progress, anime_id) => {
    //                assert_eq!(anime_id, expected_id_sent);
    //                assert_eq!(iterations / expected_amount_files, ratio_progress);
    //                iterations.add_assign(1.0);
    //            },
    //            _ => panic!("wrong event was sent"),
    //        }
    //    }
    //}
    //
    //async fn validate_download_all_episode_progress(mut rx: UnboundedReceiver<AnimePageEvents>, total_episodes: f64) {
    //    for _ in 0..(total_episodes as usize) {
    //        let event = rx.recv().await.expect("no event was sent");
    //        match event {
    //            AnimePageEvents::SetDownloadAllEpisodesProgress => {},
    //            AnimePageEvents::SaveEpisodeDownloadStatus(_, _) => {},
    //            _ => panic!("wrong event was sent"),
    //        }
    //    }
    //}
    //
    //fn create_tests_directory() -> Result<PathBuf, std::io::Error> {
    //    let base_directory = Path::new("./test_results/anime_page_tasks");
    //
    //    if !exists!(&base_directory) {
    //        fs::create_dir_all(base_directory)?;
    //    }
    //
    //    Ok(base_directory.to_path_buf())
    //}
    //
    //fn get_episode_for_testing() -> DownloadEpisode {
    //    DownloadEpisode::new(
    //        &Uuid::new_v4().to_string(),
    //        &Uuid::new_v4().to_string(),
    //        &Name().fake::<String>(),
    //        &Name().fake::<String>(),
    //        "1",
    //        &Name().fake::<String>(),
    //        &Languages::default().as_human_readable(),
    //    )
    //}
    //
    //#[tokio::test]
    //#[ignore]
    //async fn download_a_episode_given_a_api_response_raw_images_reporting_pages_progress() -> Result<(), Box<dyn Error>> {
    //    let episode_to_download = get_episode_for_testing();
    //    let directory_to_download = create_tests_directory()?;
    //
    //    let (sender_progress, receiver_progress) = unbounded_channel::<AnimePageEvents>();
    //    let expected_amount_files = 3;
    //    let episode_id = Uuid::new_v4().to_string();
    //    let report_progress = true;
    //
    //    download_episode_task(
    //        episode_to_download.clone(),
    //        MockMangadexClient::new().with_amount_returning_items(expected_amount_files),
    //        ImageQuality::Low,
    //        directory_to_download.clone(),
    //        DownloadType::Raw,
    //        episode_id.clone(),
    //        report_progress,
    //        sender_progress,
    //    )
    //    .await?;
    //
    //    validate_progress_sent(receiver_progress, expected_amount_files as f64, episode_id).await;
    //
    //    Ok(())
    //}
    //
    //#[tokio::test]
    //#[ignore]
    //async fn download_a_episode_given_a_api_response_cbz() -> Result<(), Box<dyn std::error::Error>> {
    //    let (sender_progress, receiver_progress) = unbounded_channel::<AnimePageEvents>();
    //    let expected_amount_files = 3;
    //
    //    let episode_id = Uuid::new_v4().to_string();
    //    let report_progress = true;
    //
    //    download_episode_task(
    //        get_episode_for_testing(),
    //        MockMangadexClient::new().with_amount_returning_items(expected_amount_files),
    //        ImageQuality::Low,
    //        create_tests_directory()?,
    //        DownloadType::Cbz,
    //        episode_id.clone(),
    //        report_progress,
    //        sender_progress,
    //    )
    //    .await?;
    //
    //    validate_progress_sent(receiver_progress, expected_amount_files as f64, episode_id).await;
    //
    //    Ok(())
    //}
    //
    //#[tokio::test]
    //#[ignore]
    //async fn download_a_episode_given_a_api_response_epub_with_progress() -> Result<(), Box<dyn std::error::Error>> {
    //    let (sender_progress, receiver_progress) = unbounded_channel::<AnimePageEvents>();
    //
    //    let expected_amount_files = 3;
    //    let episode_id = Uuid::new_v4().to_string();
    //    let should_report_progress = true;
    //
    //    download_episode_task(
    //        get_episode_for_testing(),
    //        MockMangadexClient::new().with_amount_returning_items(expected_amount_files),
    //        ImageQuality::Low,
    //        create_tests_directory()?,
    //        DownloadType::Epub,
    //        episode_id.clone(),
    //        should_report_progress,
    //        sender_progress,
    //    )
    //    .await?;
    //
    //    validate_progress_sent(receiver_progress, expected_amount_files as f64, episode_id).await;
    //
    //    Ok(())
    //}
    //
    //#[tokio::test]
    //#[ignore]
    //async fn download_all_episodes_expected_events() -> Result<(), Box<dyn std::error::Error>> {
    //    let directory_to_download = create_tests_directory()?;
    //    let (sender, mut rx) = unbounded_channel::<AnimePageEvents>();
    //    let total_episodes = 3;
    //
    //    let mut episodes: Vec<EpisodeData> = vec![];
    //    for index in 0..total_episodes {
    //        episodes.push(EpisodeData {
    //            id: Uuid::new_v4().into(),
    //            type_field: "episode".into(),
    //            attributes: EpisodeAttribute {
    //                episode: Some(index.to_string()),
    //                ..Default::default()
    //            },
    //            ..Default::default()
    //        })
    //    }
    //
    //    let response = EpisodeResponse {
    //        data: episodes,
    //
    //        ..Default::default()
    //    };
    //
    //    let api_client = MockMangadexClient::new().with_amount_returning_items(2).with_episode_response(response);
    //
    //    let anime_id = Uuid::new_v4().to_string();
    //    let anime_title = Uuid::new_v4().to_string();
    //    let language = Languages::default();
    //    let file_format = DownloadType::Cbz;
    //    let image_quality = ImageQuality::Low;
    //
    //    download_all_episodes(api_client, DownloadAllEpisodes {
    //        sender,
    //        anime_id,
    //        anime_title,
    //        image_quality,
    //        directory_to_download: directory_to_download.clone(),
    //        file_format,
    //        language,
    //    })
    //    .await?;
    //
    //    let expected_event = rx.recv().await.expect("no event was sent");
    //
    //    assert_eq!(AnimePageEvents::StartDownloadProgress(total_episodes as f64), expected_event);
    //
    //    validate_download_all_episode_progress(rx, total_episodes as f64).await;
    //
    //    Ok(())
    //}
}
