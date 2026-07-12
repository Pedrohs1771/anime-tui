use crate::backend::anime_provider::InstallmentKind;
use std::collections::HashMap;

use reqwest::Url;
use serde::{Deserialize, Deserializer, Serialize};

use crate::backend::anime_provider::{EpisodeReader, Genres, ListOfEpisodes, SortedEpisodes, SortedInstallments, Installments};
use crate::config::ImageQuality;

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchAnimeResponse {
    pub result: String,
    pub response: String,
    pub data: Vec<Data>,
    pub limit: i32,
    pub offset: u32,
    pub total: u32,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    pub id: String,
    pub attributes: Attributes,
    pub relationships: Vec<AnimeSearchRelationship>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attributes {
    pub title: Title,
    pub description: Option<Description>,
    pub status: String,
    pub tags: Vec<Tag>,
    pub content_rating: String,
    pub state: String,
    pub created_at: String,
    pub publication_demographic: Option<String>,
    pub available_translated_languages: Vec<Option<String>>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Title {
    pub en: Option<String>,
    pub ja: Option<String>,
    #[serde(rename = "ja-ro")]
    pub ja_ro: Option<String>,
    pub jp: Option<String>,
    pub es: Option<String>,
    #[serde(rename = "es-la")]
    pub es_la: Option<String>,
    pub zh: Option<String>,
    pub pt: Option<String>,
    #[serde(rename = "pt-br")]
    pub pt_br: Option<String>,
    pub ko: Option<String>,
    #[serde(rename = "zh-ro")]
    pub zh_ro: Option<String>,
    #[serde(rename = "ko-ro")]
    pub ko_ro: Option<String>,
}

impl From<Title> for String {
    #[inline]
    fn from(value: Title) -> Self {
        value
            .en
            .or(value.ja_ro)
            .or(value.ja)
            .or(value.jp)
            .or(value.ko_ro)
            .or(value.ko)
            .or(value.zh_ro)
            .or(value.zh)
            .or(value.pt_br)
            .or(value.pt)
            .or(value.es)
            .or(value.es_la)
            .unwrap_or("No title".to_string())
    }
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Description {
    pub en: Option<String>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeSearchRelationship {
    pub id: String,
    #[serde(rename = "type")]
    pub type_field: String,
    pub attributes: Option<AnimeSearchAttributes>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimeSearchAttributes {
    #[serde(rename = "fileName")]
    pub file_name: Option<String>,
    pub name: Option<String>,
    pub locale: Option<String>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub id: String,
    pub attributes: TagAtributtes,
}

impl From<Tag> for Genres {
    fn from(value: Tag) -> Self {
        let rating = match value.attributes.name.en.to_lowercase().as_str() {
            "sexual violence" | "gore" => crate::backend::anime_provider::Rating::Nsfw,
            "doujinshi" => crate::backend::anime_provider::Rating::Doujinshi,
            _ => crate::backend::anime_provider::Rating::default(),
        };
        Genres::new(value.attributes.name.en, rating)
    }
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagAtributtes {
    pub name: Name,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Name {
    pub en: String,
}

// anime episode structs
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeResponse {
    pub data: Vec<EpisodeData>,
    pub limit: i64,
    pub offset: i64,
    pub total: i64,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeData {
    pub id: String,
    pub attributes: EpisodeAttribute,
    pub relationships: Vec<Relationship>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeAttribute {
    pub installment: Option<String>,
    pub episode: Option<String>,
    pub title: Option<String>,
    pub translated_language: String,
    pub readable_at: String,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Relationship {
    pub id: String,
    #[serde(rename = "type")]
    pub type_field: String,
    pub attributes: Option<EpisodeRelationshipAttribute>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeRelationshipAttribute {
    pub name: String,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodePagesResponse {
    pub result: String,
    pub base_url: String,
    pub episode: EpisodePages,
}

impl EpisodePagesResponse {
    /// According to mangadex api the endpoint to get a episode's panel is built as follows: `base_url`/`data`, data-saver`/`hash`
    pub fn get_image_url_endpoint(&self, quality: ImageQuality) -> String {
        let quality = match quality {
            ImageQuality::Low => "data-saver",
            ImageQuality::High => "data",
        };
        format!("{}/{}/{}", self.base_url, quality, self.episode.hash)
    }

    /// Based on the mangadex api the `data_saver` array is used when image quality is low and
    /// `data` is used when ImageQuality is high
    pub fn get_files_based_on_quality(self, quality: ImageQuality) -> Vec<String> {
        match quality {
            ImageQuality::Low => self.episode.data_saver,
            ImageQuality::High => self.episode.data,
        }
    }

    /// Based on the mangadex api the `data_saver` array is used when image quality is low and
    /// `data` is used when ImageQuality is high
    pub fn get_files_based_on_quality_as_url(self, quality: ImageQuality) -> Vec<Url> {
        let base_endpoint = self.get_image_url_endpoint(quality);

        let endpoint_formatted = |raw_url: String| format!("{base_endpoint}/{raw_url}").parse::<Url>();

        match quality {
            ImageQuality::Low => self
                .episode
                .data_saver
                .into_iter()
                .map(endpoint_formatted)
                .filter_map(|res| res.ok())
                .collect(),
            ImageQuality::High => self.episode.data.into_iter().map(endpoint_formatted).filter_map(|res| res.ok()).collect(),
        }
    }
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodePages {
    pub hash: String,
    pub data: Vec<String>,
    pub data_saver: Vec<String>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeStatisticsResponse {
    pub result: String,
    pub statistics: HashMap<String, Statistics>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Statistics {
    pub rating: Rating,
    pub follows: Option<u64>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    pub average: Option<f64>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AggregateEpisodeResponse {
    pub result: String,
    pub installments: HashMap<String, InstallmentsMangadex>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallmentsMangadex {
    pub installment: String,
    pub count: i32,
    #[serde(deserialize_with = "deserialize_aggregate_episodes")]
    pub episodes: HashMap<String, Episodes>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum VecOrHashMap {
    Hash(HashMap<String, Episodes>),
    Vec(Vec<Episodes>),
}

impl From<AggregateEpisodeResponse> for ListOfEpisodes {
    fn from(value: AggregateEpisodeResponse) -> Self {
        let mut installments: Vec<Installments> = vec![];

        for (vol_key, vol) in value.installments {
            let episodes: Vec<EpisodeReader> = vol
                .episodes
                .into_iter()
                .map(|(number, chap)| EpisodeReader {
                    id: if let Some(first) = chap.others.first() { first.clone() } else { chap.id },
                    number,
                    installment: vol_key.clone(),
                })
                .collect();

            let sorted = SortedEpisodes::new(episodes);

            installments.push(Installments { kind: InstallmentKind::TvSeason,
                episodes: sorted,
                installment: vol_key,
            });
        }

        ListOfEpisodes {
            installments: SortedInstallments::new(installments),
        }
    }
}

/// Sometimes when the anime has installment 0 the field `episodes` is not a `HashMap` but a `Vec<Episodes>`
pub fn deserialize_aggregate_episodes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HashMap<String, Episodes>, D::Error> {
    let mut episodes = HashMap::new();

    let deserialized = VecOrHashMap::deserialize(deserializer)?;

    match deserialized {
        VecOrHashMap::Vec(chap) => {
            for (index, episode) in chap.into_iter().enumerate() {
                episodes.insert(index.to_string(), episode);
            }
        },
        VecOrHashMap::Hash(hash) => episodes = hash,
    }

    Ok(episodes)
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episodes {
    pub episode: String,
    pub id: String,
    pub others: Vec<String>,
    pub count: i32,
}

pub mod feed {
    use serde::{Deserialize, Serialize};

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OneAnimeResponse {
        pub result: String,
        pub response: String,
        pub data: super::Data,
    }
}

pub mod tags {
    use serde::{Deserialize, Serialize};

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct TagsResponse {
        pub result: String,
        pub response: String,
        pub data: Vec<TagsData>,
    }

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct TagsData {
        pub id: String,
        #[serde(rename = "type")]
        pub type_field: String,
        pub attributes: Attributes,
    }

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Attributes {
        pub name: Name,
        pub group: String,
        pub version: i64,
    }

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Name {
        pub en: String,
    }
}

pub mod authors {
    use serde::{Deserialize, Serialize};

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct AuthorsResponse {
        pub result: String,
        pub response: String,
        pub data: Vec<Data>,
    }

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Data {
        pub id: String,
        #[serde(rename = "type")]
        pub type_field: String,
        pub attributes: Attributes,
    }

    #[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Attributes {
        pub name: String,
        pub created_at: String,
        pub updated_at: String,
        pub version: i64,
    }
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OneEpisodeResponse {
    pub data: OneEpisodeData,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OneEpisodeData {
    pub id: String,
    pub attributes: EpisodeAttribute,
}

/* as of v0.5.0 */
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetAnimeByIdResponse {
    pub data: GetAnimeByIdData,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetAnimeByIdData {
    pub id: String,
    pub attributes: GetAnimeByIdAttributes,
    pub relationships: Vec<AnimeRelationship>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetAnimeByIdAttributes {
    pub title: Title,
    pub description: Option<Description>,
    pub publication_demograpchic: Option<String>,
    pub tags: Vec<Tag>,
    pub content_rating: String,
    pub status: String,
    pub available_translated_languages: Vec<Option<String>>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeRelationship {
    pub id: String,
    #[serde(rename = "type")]
    pub type_field: String,
    pub attributes: Option<AnimeRelationshipAttributes>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimeRelationshipAttributes {
    #[serde(rename = "fileName")]
    pub file_name: Option<String>,
    pub name: Option<String>,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn it_constructs_anime_panel_endpoint_based_on_image_quality() {
        let mut response = EpisodePagesResponse::default();

        response.episode.data_saver = vec!["low_quality1.jpg".into(), "low_quality2.jpg".into()];
        response.episode.data = vec!["high_quality1.jpg".into(), "high_quality2.jpg".into()];

        response.episode.hash = "the_hash".to_string();
        response.base_url = "http://localhost".to_string();

        let image_quality = ImageQuality::Low;

        let expected: Url = format!("{}/{}/{}/low_quality1.jpg", response.base_url, "data-saver", response.episode.hash,)
            .parse()
            .unwrap();

        assert_eq!(&expected, response.clone().get_files_based_on_quality_as_url(image_quality).first().unwrap());

        let image_quality = ImageQuality::High;

        let expected: Url = format!("{}/{}/{}/high_quality1.jpg", response.base_url, "data", response.episode.hash)
            .parse()
            .unwrap();

        assert_eq!(&expected, response.clone().get_files_based_on_quality_as_url(image_quality).first().unwrap());
    }

    #[test]
    fn endpoint_to_obtain_a_episode_panel_is_built_correctly() {
        let response = EpisodePagesResponse {
            base_url: "http://some_url".to_string(),
            episode: EpisodePages {
                hash: Uuid::new_v4().to_string(),
                ..Default::default()
            },
            ..Default::default()
        };

        let image_quality = ImageQuality::High;
        assert_eq!(format!("http://some_url/data/{}", response.episode.hash), response.get_image_url_endpoint(image_quality));

        let image_quality = ImageQuality::Low;
        assert_eq!(format!("http://some_url/data-saver/{}", response.episode.hash), response.get_image_url_endpoint(image_quality));
    }

    // These case happens when a anime has installment "0", the `episodes` field is and array instead of
    // a HashMap
    #[test]
    fn aggregate_response_deserializes_anime_with_installment_0() -> Result<(), Box<dyn std::error::Error>> {
        let example = r#"
{
"result": "ok",
  "installments": {
    "0": {
      "installment": "0",
      "count": 1,
      "episodes": [
        {
          "episode": "0",
          "id": "6676ffdf-ed39-4627-8cc2-643f761a79c7",
          "others": [],
          "count": 1
        }
      ]
    },
    "1": {
      "installment": "1",
      "count": 10,
      "episodes": {
        "1": {
          "episode": "1",
          "id": "de7e7d14-6a13-427c-9438-feeec0f9ea96",
          "others": [
            "fa4059e4-3c0d-4d14-8f29-e82db74357d8"
          ],
          "count": 2
        },
        "2": {
          "episode": "2",
          "id": "829e8d36-e243-4a4f-9fed-7a6bbdaa029d",
          "others": [
            "cbcd85a3-6fde-4ce9-8d2f-67041ae7aabf"
          ],
          "count": 2
        }
        
      }
    }
  }
}
        "#;

        let response: AggregateEpisodeResponse = serde_json::from_str(example)?;

        assert!(response.installments.contains_key("0"));
        assert!(response.installments.contains_key("1"));

        Ok(())
    }
}
