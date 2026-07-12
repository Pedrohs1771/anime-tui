use std::error::Error;
use std::fs::create_dir_all;
use std::path::{Path, PathBuf};

use anime_tui::{SanitizedFilename, exists};

use super::anime_provider::{EpisodePage, Languages};
use crate::config::DownloadType;

pub mod cbz_downloader;
pub mod epub_downloader;
pub mod pdf_downloader;
pub mod raw_images;

/// This struct represents a episode with its data not having characteres that may throw errors
/// when creating files such as `/` or `\`
#[derive(Debug, PartialEq, Clone, Default)]
pub struct EpisodeToDownloadSanitized {
    pub episode_id: String,
    pub anime_id: String,
    pub anime_title: SanitizedFilename,
    pub episode_title: SanitizedFilename,
    pub episode_number: String,
    pub installment_number: Option<String>,
    pub language: Languages,
    pub scanlator: SanitizedFilename,
    pub download_type: DownloadType,
    pub pages: Vec<EpisodePage>,
}

pub trait AnimeDownloader {
    /// The `base_directory` where the pages will be saved, for `raw_images`
    fn make_anime_base_directory_name(&self, base_directory: &Path, episode: &EpisodeToDownloadSanitized) -> PathBuf {
        base_directory
            .join(format!("{} {}", episode.anime_title, episode.anime_id))
            .join(episode.language.as_human_readable())
    }
    fn create_anime_base_directory(&self, base_directory: &Path) -> Result<(), Box<dyn Error>> {
        if !exists!(base_directory) {
            create_dir_all(base_directory)?
        }
        Ok(())
    }

    fn make_episode_name(&self, episode: &EpisodeToDownloadSanitized) -> PathBuf {
        PathBuf::from(format!(
            "Ch {} Vol {} {} {} {}",
            episode.episode_number,
            episode.installment_number.as_ref().cloned().unwrap_or("none".to_string()),
            episode.episode_title,
            episode.scanlator,
            episode.episode_id
        ))
    }

    fn save_episode_in_file_system(&self, base_directory: &Path, episode: EpisodeToDownloadSanitized)
    -> Result<(), Box<dyn Error>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct MockAnimeDownloader {}

    impl AnimeDownloader for MockAnimeDownloader {
        fn save_episode_in_file_system(
            &self,
            _base_directory: &Path,
            _episode: EpisodeToDownloadSanitized,
        ) -> Result<(), Box<dyn Error>> {
            Ok(())
        }
    }

    #[test]
    fn default_implementation_makes_anime_directory_name() {
        let downloader = MockAnimeDownloader {};

        let test_episode: EpisodeToDownloadSanitized = EpisodeToDownloadSanitized {
            episode_id: "episode id".to_string(),
            anime_id: "anime id".to_string(),
            anime_title: "some anime title".to_string().into(),
            episode_title: "some episode title".to_string().into(),
            episode_number: "3".to_string(),
            installment_number: None,
            language: Languages::default(),
            scanlator: "".to_string().into(),
            download_type: crate::config::DownloadType::Cbz,
            pages: vec![],
        };

        let expected = Path::new("./test/some anime title anime id/English");
        let result = downloader.make_anime_base_directory_name(Path::new("./test"), &test_episode);

        assert_eq!(expected, result);
    }

    #[test]
    fn default_implementation_make_episode_name() {
        let downloader = MockAnimeDownloader {};

        let test_episode: EpisodeToDownloadSanitized = EpisodeToDownloadSanitized {
            episode_id: "episode id".to_string(),
            anime_id: "anime id".to_string(),
            anime_title: "some anime title".to_string().into(),
            episode_title: "some episode title".to_string().into(),
            episode_number: "3".to_string(),
            installment_number: Some(3.to_string()),
            language: Languages::default(),
            scanlator: "some scanlator".to_string().into(),
            download_type: crate::config::DownloadType::Cbz,
            pages: vec![],
        };

        let expected = Path::new("Ch 3 Vol 3 some episode title some scanlator episode id");
        let result = downloader.make_episode_name(&test_episode);

        assert_eq!(expected, result);
    }
}
