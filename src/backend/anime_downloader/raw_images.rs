use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

use super::AnimeDownloader;

#[derive(Debug, Clone)]
pub struct RawImagesDownloader {}

impl RawImagesDownloader {
    pub fn new() -> Self {
        Self {}
    }
}

impl AnimeDownloader for RawImagesDownloader {
    /// Overwriting the default implementation in order to make the episode the `base_directory`
    fn make_anime_base_directory_name(
        &self,
        base_directory: &std::path::Path,
        episode: &super::EpisodeToDownloadSanitized,
    ) -> PathBuf {
        base_directory
            .join(format!("{} {}", episode.anime_title, episode.anime_id))
            .join(episode.language.as_human_readable())
            .join(self.make_episode_name(episode))
    }

    fn save_episode_in_file_system(
        &self,
        base_directory: &std::path::Path,
        episode: super::EpisodeToDownloadSanitized,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let base_directory = self.make_anime_base_directory_name(base_directory, &episode);

        self.create_anime_base_directory(&base_directory)?;

        for (index, chap) in episode.pages.into_iter().enumerate() {
            let file_name = base_directory.join(format!("{}.{}", index + 1, chap.extension));
            let mut maybe_file = File::create(file_name);

            if let Ok(file) = maybe_file.as_mut() {
                file.write_all(&chap.bytes).ok();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use fake::Fake;
    use fake::faker::name::en::Name;
    use uuid::Uuid;

    use super::*;
    use crate::backend::AppDirectories;
    use crate::backend::anime_downloader::EpisodeToDownloadSanitized;
    use crate::backend::anime_provider::{EpisodePage, Languages};
    use crate::config::DownloadType;

    #[test]
    #[ignore]
    fn it_downloads_a_episode() -> Result<(), Box<dyn Error>> {
        let episode: EpisodeToDownloadSanitized = EpisodeToDownloadSanitized {
            episode_id: Uuid::new_v4().to_string(),
            anime_id: Uuid::new_v4().to_string(),
            anime_title: Name().fake::<String>().into(),
            episode_title: Name().fake::<String>().into(),
            episode_number: "2".to_string(),
            installment_number: Some("3".to_string()),
            language: Languages::default(),
            scanlator: Name().fake::<String>().into(),
            download_type: DownloadType::Cbz,
            pages: vec![
                EpisodePage {
                    bytes: include_bytes!("../../../data_test/images/1.jpg").to_vec().into(),
                    extension: "jpg".to_string(),
                },
                EpisodePage {
                    bytes: include_bytes!("../../../data_test/images/2.jpg").to_vec().into(),
                    extension: "jpg".to_string(),
                },
                EpisodePage {
                    bytes: include_bytes!("../../../data_test/images/3.jpg").to_vec().into(),
                    extension: "jpg".to_string(),
                },
            ],
        };

        let downloader = RawImagesDownloader::new();

        let base_path = AppDirectories::AnimeDownloads.get_full_path();

        downloader.save_episode_in_file_system(&base_path, episode)?;

        Ok(())
    }
}
