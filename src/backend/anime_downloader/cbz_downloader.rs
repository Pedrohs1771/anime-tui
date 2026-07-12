use std::fs::File;
use std::io::Write;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::AnimeDownloader;

#[derive(Debug, Clone)]
pub struct CbzDownloader {}

impl CbzDownloader {
    pub fn new() -> Self {
        Self {}
    }
}

impl AnimeDownloader for CbzDownloader {
    fn save_episode_in_file_system(
        &self,
        base_directory: &std::path::Path,
        episode: super::EpisodeToDownloadSanitized,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let base_directory = self.make_anime_base_directory_name(base_directory, &episode);

        self.create_anime_base_directory(&base_directory)?;

        let cbz_filename = format!("{}.cbz", self.make_episode_name(&episode).display());

        let cbz_path = base_directory.join(&cbz_filename);

        let cbz_file = File::create(&cbz_path)?;

        let mut zip = ZipWriter::new(cbz_file);

        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o755);

        for (index, chap) in episode.pages.into_iter().enumerate() {
            let file_name = format!("{}.{}", index + 1, chap.extension);

            zip.start_file(file_name, options).ok();

            zip.write_all(&chap.bytes).ok();
        }
        zip.finish()?;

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

        let downloader = CbzDownloader::new();

        downloader.save_episode_in_file_system(&AppDirectories::AnimeDownloads.get_full_path(), episode)?;

        Ok(())
    }
}
