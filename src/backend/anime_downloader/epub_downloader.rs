use std::fs::File;

use epub_builder::{EpubBuilder, EpubContent, ZipLibrary};

use super::AnimeDownloader;
/// xml template to build epub files
static EPUB_FILE_TEMPLATE: &str = r#"
                            <?xml version='1.0' encoding='utf-8'?>
                            <!DOCTYPE html>
                            <html xmlns="http://www.w3.org/1999/xhtml">
                              <head>
                                <title>Panel</title>
                                <meta http-equiv="Content-Type" content="text/html; charset=utf-8"/>
                              </head>
                              <body>
                                <div class="centered_image">
                                    <img src="REPLACE_IMAGE_SOURCE" alt="Panel" />
                                </div>
                              </body>
                            </html>
"#;

#[derive(Debug, Clone)]
pub struct EpubDownloader {}

impl EpubDownloader {
    pub fn new() -> Self {
        Self {}
    }
}

impl AnimeDownloader for EpubDownloader {
    fn save_episode_in_file_system(
        &self,
        base_directory: &std::path::Path,
        episode: super::EpisodeToDownloadSanitized,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let base_directory = self.make_anime_base_directory_name(base_directory, &episode);

        self.create_anime_base_directory(&base_directory)?;

        let epub_path = base_directory.join(format!("{}.epub", self.make_episode_name(&episode).display()));

        let mut epub_file = File::create(&epub_path)?;

        let mut epub_builder = EpubBuilder::new(ZipLibrary::new()?)?;

        epub_builder.epub_version(epub_builder::EpubVersion::V30);

        epub_builder.metadata("title", episode.anime_title.to_string()).ok();

        for (index, chap) in episode.pages.into_iter().enumerate() {
            let file_name = format!("{}.{}", index + 1, chap.extension);
            let image_path = format!("data/{file_name}");

            let mime_type = format!("image/{}", chap.extension);

            if index == 0 {
                epub_builder.add_cover_image(&image_path, chap.bytes.as_ref(), &mime_type).ok();
            }

            epub_builder.add_resource(&image_path, chap.bytes.as_ref(), &mime_type).ok();

            let xml_file_path = format!("{index}.xhtml");

            epub_builder
                .add_content(
                    EpubContent::new(xml_file_path, EPUB_FILE_TEMPLATE.replace("REPLACE_IMAGE_SOURCE", &image_path).as_bytes())
                        .title(&file_name),
                )
                .ok();
        }

        epub_builder.generate(&mut epub_file)?;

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

        let downloader = EpubDownloader::new();

        downloader.save_episode_in_file_system(&AppDirectories::AnimeDownloads.get_full_path(), episode)?;

        Ok(())
    }
}
