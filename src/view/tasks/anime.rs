use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;

use crate::backend::AppDirectories;
use crate::backend::error_log::write_to_error_log;
use crate::backend::anime_downloader::cbz_downloader::CbzDownloader;
use crate::backend::anime_downloader::epub_downloader::EpubDownloader;
use crate::backend::anime_downloader::pdf_downloader::PdfDownloader;
use crate::backend::anime_downloader::raw_images::RawImagesDownloader;
use crate::backend::anime_downloader::{EpisodeToDownloadSanitized, AnimeDownloader};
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
    let get_all_episodes_response = args.client.get_all_episodes(&args.anime_id, args.lang).await;

    match get_all_episodes_response {
        Ok(episodes) => {
            let total_episodes = episodes.len();

            args.tx.send(AnimePageEvents::StartDownloadProgress(total_episodes as f64)).ok();

            let download_episode_delay = get_download_delay(total_episodes);

            for episode in episodes {
                let anime_id = args.anime_id.clone();
                let anime_id_safe_for_download = args.anime_id_safe_for_download.clone();
                let anime_title = args.anime_title.clone();
                let client = Arc::clone(&args.client);
                let inner_tx = args.tx.clone();

                sleep(Duration::from_secs(download_episode_delay));
                tokio::spawn(async move {
                    let episode_pages_response = client
                        .get_episode_pages(&episode.id, &anime_id, args.config.image_quality, |_, _| {})
                        .await;
                    match episode_pages_response {
                        Ok(pages) => {
                            let original_episode_title = episode.title.clone();
                            let episode_id = episode.id.clone();
                            let episode_to_download: EpisodeToDownloadSanitized = EpisodeToDownloadSanitized {
                                episode_id: episode.id_safe_for_download,
                                anime_id: anime_id_safe_for_download,
                                anime_title: anime_title.into(),
                                episode_title: episode.title.into(),
                                episode_number: episode.episode_number,
                                installment_number: episode.installment_number,
                                language: args.lang,
                                scanlator: episode.scanlator.unwrap_or_default().into(),
                                download_type: args.config.download_type,
                                pages,
                            };

                            let downloader: &dyn AnimeDownloader = match args.config.download_type {
                                DownloadType::Cbz => &CbzDownloader::new(),
                                DownloadType::Raw => &RawImagesDownloader::new(),
                                DownloadType::Epub => &EpubDownloader::new(),
                                DownloadType::Pdf => &PdfDownloader::new(),
                            };

                            let download_result = downloader
                                .save_episode_in_file_system(&AppDirectories::AnimeDownloads.get_full_path(), episode_to_download);

                            if let Err(e) = download_result {
                                write_to_error_log(
                                    format!("failed to download episode : {original_episode_title}, details about the error : {e}")
                                        .into(),
                                );
                            }

                            inner_tx.send(AnimePageEvents::SetDownloadAllEpisodesProgress).ok();
                            inner_tx
                                .send(AnimePageEvents::SaveEpisodeDownloadStatus(episode_id, original_episode_title))
                                .ok();
                        },
                        Err(e) => {
                            write_to_error_log(
                                format!("failed to download episode : {}, details about the error : {e}", episode.title).into(),
                            );
                            inner_tx.send(AnimePageEvents::SetDownloadAllEpisodesProgress).ok();
                        },
                    }
                });
            }
        },
        Err(e) => {
            args.tx.send(AnimePageEvents::DownloadAllEpisodesError).ok();
            write_to_error_log(
                format!(
                    "could not get all episode for anime {} with id {} more details about the error: \n{e}",
                    args.anime_title, args.anime_id
                )
                .into(),
            );
        },
    }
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
    let sender_report_progress = args.tx.clone();
    let pages_bytes = args
        .client
        .get_episode_pages(&args.episode.id, &args.anime_id, args.config.image_quality, move |percentage, episode_id| {
            sender_report_progress
                .send(AnimePageEvents::SetDownloadProgress(percentage, episode_id.to_string()))
                .ok();
        })
        .await;

    let tx = args.tx;
    match pages_bytes {
        Ok(pages) => {
            let original_episode_title = args.episode.title.clone();
            let episode_id = args.episode.id.clone();
            let episode_number = args.episode.episode_number.clone();
            let installment_number = args.episode.installment_number.clone();
            let anime_title_copy = args.anime_title.clone();
            let episode_to_download: EpisodeToDownloadSanitized = EpisodeToDownloadSanitized {
                episode_id: args.episode.id_safe_for_download,
                anime_id: args.anime_id_safe_for_download,
                anime_title: args.anime_title.into(),
                episode_title: args.episode.title.into(),
                episode_number: args.episode.episode_number,
                installment_number: args.episode.installment_number,
                language: args.episode.language,
                scanlator: args.episode.scanlator.unwrap_or_default().into(),
                download_type: args.config.download_type,
                pages,
            };
            if args.config.track_reading_when_download {
                // clone episode title so that it can be used inside `track_anime` error
                // closure
                let episode_title_error = original_episode_title.clone();
                track_anime(
                    args.anime_tracker,
                    anime_title_copy.clone(),
                    // This conversion is needed so that we take into account episodes
                    // like 1.2, 10.1 etc
                    episode_number.parse::<f64>().unwrap_or(0.0) as u32,
                    installment_number.and_then(|vol| vol.parse().ok()),
                    move |error| {
                        write_to_error_log(
                            format_error_message_tracking_reading_history(
                                episode_title_error.clone(),
                                anime_title_copy.clone(),
                                error,
                            )
                            .into(),
                        );
                    },
                );
            }

            let downloader: &dyn AnimeDownloader = match args.config.download_type {
                DownloadType::Cbz => &CbzDownloader::new(),
                DownloadType::Raw => &RawImagesDownloader::new(),
                DownloadType::Epub => &EpubDownloader::new(),
                DownloadType::Pdf => &PdfDownloader::new(),
            };

            match downloader.save_episode_in_file_system(&AppDirectories::AnimeDownloads.get_full_path(), episode_to_download) {
                Ok(()) => {
                    tx.send(AnimePageEvents::SaveEpisodeDownloadStatus(episode_id.clone(), original_episode_title))
                        .ok();
                    tx.send(AnimePageEvents::EpisodeFinishedDownloading(episode_id)).ok();
                },
                Err(e) => {
                    write_to_error_log(e.into());
                    tx.send(AnimePageEvents::DownloadError(episode_id)).ok();
                },
            };
        },
        Err(e) => {
            write_to_error_log(e.into());
            tx.send(AnimePageEvents::DownloadError(args.episode.id)).ok();
        },
    }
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
