use std::cmp::Ordering;
use std::error::Error;
use std::fmt::Display;
use std::future::Future;
use std::io::Cursor;

use anime_tui::{SearchTerm, SortedVec};
use bytes::Bytes;
use chrono::NaiveDate;
use image::{DynamicImage, GenericImageView, ImageReader};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::Span;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use strum::IntoEnumIterator;
use strum_macros::{Display, EnumIter};

use super::database::EpisodeBookmarked;
use super::tui::Events;
use crate::config::ImageQuality;
use crate::global::PREFERRED_LANGUAGE;
use crate::view::widgets::StatefulWidgetFrame;

pub mod anime_fire;
pub mod animes_online;
pub mod english;
pub mod filters;
pub mod fixture;
pub mod pt_br;

use super::stream::{ProviderCapability, StreamCandidate};

#[derive(Debug, Default, PartialEq, Eq, Clone, Serialize, Deserialize)]
pub enum InstallmentKind {
    #[default]
    TvSeason,
    Movie,
    Ova,
    Ona,
    Special,
    Recap,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpisodeNumber {
    pub raw: String,
    pub sort_key: f64,
}

impl Default for EpisodeNumber {
    fn default() -> Self {
        Self {
            raw: "1".to_string(),
            sort_key: 1.0,
        }
    }
}

impl std::str::FromStr for EpisodeNumber {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let sort_key = s.parse::<f64>().unwrap_or(0.0);
        Ok(Self {
            raw: s.to_string(),
            sort_key,
        })
    }
}

impl std::fmt::Display for EpisodeNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.raw)
    }
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Serialize, Deserialize)]
pub enum Rating {
    #[default]
    Normal,
    Doujinshi,
    Moderate,
    Nsfw,
}

impl Rating {
    pub fn style(&self) -> Style {
        match self {
            Self::Moderate => Style::new().black().bg(Color::Yellow),
            Self::Doujinshi => Style::new().black().bg(Color::Blue),
            Self::Normal => Style::new(),
            Self::Nsfw => Style::new().black().bg(Color::Red),
        }
    }
}

/// Genres of anime, providers like `mangadex` call them "tags" and other data about the anime may
/// be considered a genre, like the content rating ("safe, suggestive") and publication demographic
/// ("shounen, seinen")
/// the genre needs to be categorized by the `Rating`, a genre named `comedy` is considered normal,
/// `ecchi` is moderate, and stuff like `smut` or `gore` are to be considered nsfw
#[derive(Debug, Default, PartialEq, Eq, Clone, Serialize, Deserialize)]
pub struct Genres {
    pub title: String,
    pub rating: Rating,
}

impl Genres {
    pub fn new(title: String, rating: Rating) -> Self {
        Self { title, rating }
    }
}

/// Implementing this trait so that making a list of genres is easier
impl From<Genres> for Span<'_> {
    fn from(value: Genres) -> Self {
        Span::styled(format!(" {} ", value.title), value.rating.style())
    }
}

/// Represents anime which are popular in the week/month like the ones from the homepage of
/// mangadex https://mangadex.org/
/// most anime providers wont provide info such as description, status or genres, like `manganato` its fine to leave
/// them empty to avoid making many requests
#[derive(Debug, Default, PartialEq, Eq, Clone, Serialize, Deserialize)]
pub struct PopularAnime {
    pub id: String,
    pub title: String,
    pub genres: Vec<Genres>,
    pub description: String,
    /// Some anime provider may or may not provide this information from their popular titles
    pub status: Option<AnimeStatus>,
    pub cover_img_url: String,
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Serialize, Deserialize)]
pub struct RecentlyAddedAnime {
    pub id: String,
    pub title: String,
    pub description: String,
    pub cover_img_url: String,
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
pub enum AnimeStatus {
    #[default]
    Ongoing,
    Cancelled,
    Completed,
    Hiatus,
}

impl From<AnimeStatus> for Span<'_> {
    fn from(value: AnimeStatus) -> Self {
        match value {
            AnimeStatus::Hiatus => Span::raw(crate::backend::preferences::text(" 🟡 em hiato", " 🟡 hiatus")),
            AnimeStatus::Ongoing => Span::raw(crate::backend::preferences::text(" 🟢 em lançamento", " 🟢 releasing")),
            AnimeStatus::Cancelled => Span::raw(crate::backend::preferences::text(" 🟠 cancelado", " 🟠 cancelled")),
            AnimeStatus::Completed => Span::raw(crate::backend::preferences::text(" 🔵 completo", " 🔵 completed")),
        }
    }
}

/// NOTE this is very mangadex-specifc since its the only provider that provides a lot of languages
#[derive(Debug, Display, EnumIter, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Languages {
    French,
    #[strum(to_string = "Inglês")]
    English,
    Spanish,
    #[strum(to_string = "Spanish (latam)")]
    SpanishLa,
    Italian,
    Japanese,
    Korean,
    #[default]
    #[strum(to_string = "Português (Brasil)")]
    BrazilianPortuguese,
    #[strum(to_string = "Portuguese")]
    Portuguese,
    #[strum(to_string = "Chinese (traditional)")]
    TraditionalChinese,
    #[strum(to_string = "Chinese (simplified)")]
    SimplifiedChinese,
    Russian,
    German,
    Burmese,
    Arabic,
    Bulgarian,
    Vietnamese,
    Croatian,
    Hungarian,
    Dutch,
    Mongolian,
    Turkish,
    Ukrainian,
    Thai,
    Catalan,
    Indonesian,
    Filipino,
    Hindi,
    Romanian,
    Hebrew,
    Polish,
    Persian,
    // Some language that is missing from this `list`
    Unkown,
}

impl Languages {
    pub fn as_emoji(self) -> &'static str {
        match self {
            Self::Mongolian => "🇲🇳",
            Self::Polish => "🇵🇱",
            Self::Persian => "🇮🇷",
            Self::Romanian => "🇷🇴",
            Self::Hungarian => "🇭🇺",
            Self::Hebrew => "🇮🇱",
            Self::Filipino => "🇵🇭",
            Self::Catalan => "",
            Self::Hindi => "🇮🇳",
            Self::Indonesian => "🇮🇩",
            Self::Thai => "🇹🇭",
            Self::Turkish => "🇹🇷",
            Self::SimplifiedChinese => "🇨🇳",
            Self::TraditionalChinese => "🇨🇳",
            Self::Italian => "🇮🇹",
            Self::Vietnamese => "🇻🇳",
            Self::English => "🇺🇸",
            Self::Dutch => "🇳🇱",
            Self::French => "🇫🇷",
            Self::Korean => "🇰🇷",
            Self::German => "🇩🇪",
            Self::Arabic => "🇸🇦",
            Self::Spanish => "🇪🇸",
            Self::Russian => "🇷🇺",
            Self::Japanese => "🇯🇵",
            Self::Burmese => "🇲🇲",
            Self::Croatian => "🇭🇷",
            Self::SpanishLa => "🇲🇽",
            Self::Bulgarian => "🇧🇬",
            Self::Ukrainian => "🇺🇦",
            Self::BrazilianPortuguese => "🇧🇷",
            Self::Portuguese => "🇵🇹",
            Self::Unkown => unreachable!(),
        }
    }

    /// Returns an iterator which discards the 'Unknown' variant
    pub fn iterate() -> std::iter::Filter<LanguagesIter, impl FnMut(&Languages) -> bool> {
        Self::iter().filter(|lan| *lan != Self::Unkown)
    }

    pub fn get_preferred_lang() -> Languages {
        if let Some(language) = PREFERRED_LANGUAGE.get().copied() {
            return language;
        }
        match crate::backend::preferences::get().audio_preference {
            crate::backend::preferences::AudioPreference::EnglishAutomatic
            | crate::backend::preferences::AudioPreference::EnglishDubbed
            | crate::backend::preferences::AudioPreference::EnglishSubbed => Self::English,
            _ => Self::BrazilianPortuguese,
        }
    }

    pub fn as_human_readable(self) -> String {
        if crate::backend::preferences::get().interface_language == crate::backend::preferences::InterfaceLanguage::English {
            match self {
                Self::BrazilianPortuguese => "Brazilian Portuguese".to_string(),
                Self::Portuguese => "Portuguese".to_string(),
                Self::English => "English".to_string(),
                _ => self.to_string(),
            }
        } else {
            self.to_string()
        }
    }

    pub fn as_iso_code(self) -> &'static str {
        match self {
            Self::Mongolian => "mn",
            Self::Persian => "fa",
            Self::Polish => "pl",
            Self::Romanian => "ro",
            Self::Hungarian => "hu",
            Self::Hebrew => "he",
            Self::Filipino => "fil",
            Self::Catalan => "ca",
            Self::Hindi => "hi",
            Self::Indonesian => "id",
            Self::Turkish => "tr",
            Self::Spanish => "es",
            Self::French => "fr",
            Self::English => "en",
            Self::Japanese => "ja",
            Self::Dutch => "nl",
            Self::Korean => "ko",
            Self::German => "de",
            Self::Arabic => "ar",
            Self::BrazilianPortuguese => "pt-BR",
            Self::Portuguese => "pt",
            Self::Russian => "ru",
            Self::Burmese => "my",
            Self::Croatian => "hr",
            Self::SpanishLa => "es-419",
            Self::Bulgarian => "bg",
            Self::Ukrainian => "uk",
            Self::Vietnamese => "vi",
            Self::TraditionalChinese => "zh-Hant",
            Self::Italian => "it",
            Self::SimplifiedChinese => "zh-Hans",
            Self::Thai => "th",
            Languages::Unkown => "",
        }
    }

    pub fn try_from_iso_code(code: &str) -> Option<Self> {
        Self::iter().find(|lang| lang.as_iso_code().eq_ignore_ascii_case(code))
    }
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Author {
    pub id: String,
    pub name: String,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Artist {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Default, PartialEq, Clone, Serialize, Deserialize)]
pub struct Anime {
    pub id: String,
    /// This is necessary because on mangadex ids are Uuids which are safe to be used in file
    /// names, but when the anime providers is a website the id cannot be a url, like `https://chapmanganato.to/anime-zt1003076/episode-11`
    /// so this is only intended to be used when downloading a anime
    pub id_safe_for_download: String,
    pub title: String,
    pub genres: Vec<Genres>,
    pub description: String,
    pub status: AnimeStatus,
    pub cover_img_url: String,
    pub languages: Vec<Languages>,
    pub rating: String,
    /// Total number of episodes reported by the provider, when available.
    pub episode_count: Option<u32>,
    /// Some anime providers provide the artist of the anime
    pub artist: Option<Artist>,
    /// Some anime providers provide the author of the anime
    pub author: Option<Author>,
}

/// Optional values exist because some anime providers dont include them when using their search
/// functionality
#[derive(Debug, Default, PartialEq, Clone)]
pub struct SearchAnime {
    pub id: String,
    pub title: String,
    pub genres: Vec<Genres>,
    pub description: Option<String>,
    pub status: Option<AnimeStatus>,
    pub cover_img_url: String,
    pub languages: Vec<Languages>,
    /// Some anime providers provide the artist of the anime
    pub artist: Option<Artist>,
    /// Some anime providers provide the author of the anime
    pub author: Option<Author>,
}

pub(crate) fn best_title_match(query: &str, results: Vec<SearchAnime>) -> Option<SearchAnime> {
    fn normalized(value: &str) -> String {
        value
            .chars()
            .filter(|character| character.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    }

    let query = normalized(query);
    if query.is_empty() {
        return None;
    }
    results
        .into_iter()
        .filter_map(|anime| {
            let candidate = normalized(&anime.title);
            let score = if candidate == query {
                3
            } else if candidate.contains(&query) || query.contains(&candidate) {
                2
            } else {
                0
            };
            (score > 0).then_some((score, anime))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, anime)| anime)
}

pub(crate) fn provider_search_slug(value: &str) -> String {
    let mut slug = String::with_capacity(value.len());
    let mut separator = false;
    for character in value.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() {
            slug.push(character);
            separator = false;
        } else if !separator && !slug.is_empty() {
            slug.push('-');
            separator = true;
        }
    }
    slug.trim_end_matches('-').to_string()
}

#[derive(Debug, Default, PartialEq, Clone, Serialize, Deserialize)]
pub struct Episode {
    pub id: String,
    /// This is necessary because on mangadex ids are Uuids which are safe to be used in file
    /// names, but when the anime providers is a website the id cannot be a url, like `https://chapmanganato.to/anime-zt1003076/episode-11`
    /// so this is only intended to be used when downloading a episode
    pub id_safe_for_download: String,
    pub anime_id: String,
    pub title: String,
    pub language: Languages,
    pub episode_number: String,
    pub installment_number: Option<String>,
    pub scanlator: Option<String>,
    pub publication_date: Option<NaiveDate>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub struct LatestEpisode {
    pub id: String,
    pub anime_id: String,
    pub title: String,
    pub language: Languages,
    pub episode_number: String,
    pub installment_number: Option<String>,
    pub publication_date: Option<NaiveDate>,
}

#[derive(Debug, Default, PartialEq, Clone, Copy)]
pub enum EpisodeOrderBy {
    #[default]
    Ascending,
    Descending,
}

impl EpisodeOrderBy {
    pub fn toggle(self) -> Self {
        match self {
            EpisodeOrderBy::Ascending => EpisodeOrderBy::Descending,
            EpisodeOrderBy::Descending => EpisodeOrderBy::Ascending,
        }
    }
}

#[derive(Debug, PartialEq, Clone)]
pub struct Pagination {
    pub current_page: u32,
    pub items_per_page: u32,
    pub total_items: u32,
}

impl Default for Pagination {
    fn default() -> Self {
        Self {
            current_page: 1,
            items_per_page: 16,
            total_items: 100,
        }
    }
}

impl Pagination {
    pub fn new(current_page: u32, total_episodes: u32, items_per_page: u32) -> Self {
        Self {
            current_page,
            items_per_page,
            total_items: total_episodes,
        }
    }

    pub fn from_first_page(items_per_page: u32) -> Self {
        Self {
            current_page: 1,
            items_per_page,
            // Total items should be set later after a search
            total_items: 300,
        }
    }

    pub fn reset(&mut self) {
        self.current_page = 1;
        self.total_items = 100;
    }

    pub fn go_next_page(&mut self) {
        if self.current_page * self.items_per_page < self.total_items {
            self.current_page += 1;
        }
    }

    pub fn go_previous_page(&mut self) {
        if self.current_page != 1 {
            self.current_page -= 1;
        }
    }

    pub fn can_go_next_page(&self) -> bool {
        self.current_page * self.items_per_page < self.total_items
    }

    pub fn can_go_previous_page(&self) -> bool {
        self.current_page != 1
    }

    pub fn get_total_pages(&self) -> u32 {
        self.total_items.div_ceil(self.items_per_page)
    }

    /// Used for client side pagination through a slice
    pub fn index_to_slice_from(&self) -> usize {
        ((self.current_page - 1) * self.items_per_page) as usize
    }

    /// Used for client side pagination through a slice
    pub fn to_index(&self, total: usize) -> usize {
        let to = (self.current_page * self.items_per_page) as usize;
        to.min(total)
    }

    /// Used when searching for the first time
    pub fn from_total_items(total_items: u32) -> Self {
        Self {
            current_page: 1,
            items_per_page: 16,
            total_items,
        }
    }
}

#[derive(Debug, Default, PartialEq, Clone, Serialize, Deserialize)]
pub struct GetEpisodesResponse {
    pub episodes: Vec<Episode>,
    pub total_episodes: u32,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub struct EpisodeFilters {
    pub order: EpisodeOrderBy,
    pub language: Languages,
}

#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
pub struct EpisodeToRead {
    pub id: String,
    pub title: String,
    pub number: EpisodeNumber,
    /// This is string because it could also be "none" for episodes with no installment associated
    pub installment_number: Option<String>,
    pub num_page_bookmarked: Option<u32>,
    pub language: Languages,
    pub pages_url: Vec<Url>,
    /// Quality label reported by the source selected for playback (for example 720p).
    pub video_quality: Option<String>,
    /// Human-readable provider/host used for the resolved direct stream.
    pub video_source: Option<String>,
    /// Ordered candidates already resolved by playback adapters. The first
    /// healthy candidate is preferred and subsequent entries are fallbacks.
    #[serde(default)]
    pub streams: Vec<StreamCandidate>,
}

impl EpisodeToRead {
    pub fn playable_streams(&self) -> Vec<StreamCandidate> {
        if !self.streams.is_empty() {
            return self
                .streams
                .iter()
                .filter(|candidate| candidate.is_directly_playable())
                .cloned()
                .collect();
        }

        self.pages_url
            .iter()
            .filter(|url| {
                matches!(url.scheme(), "http" | "https" | "file")
                    && !url.as_str().contains("blogger.com/video")
                    && !url.path().contains("/episodio/")
            })
            .cloned()
            .map(|url| StreamCandidate {
                provider: self.video_source.clone().unwrap_or_else(|| "legacy".to_string()),
                host: url.host_str().unwrap_or("local").to_string(),
                url,
                quality: self.video_quality.clone(),
                audio: vec![],
                subtitles: vec![],
                headers: vec![],
                expires_at: None,
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SortedEpisodes(SortedVec<EpisodeReader>);

/// Installments will have this order : "0", "1", "2" ... up until "none" which is episode with no
/// installment
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SortedInstallments(SortedVec<Installments>);

impl ListOfEpisodes {
    pub fn get_next_episode(&self, installment: Option<&str>, episode_number: f64) -> Option<EpisodeReader> {
        let installment_number = installment.unwrap_or("none");

        let installment = self.installments.as_slice().iter().find(|vol| vol.installment == installment_number)?;

        let next_episode = installment.episodes.search_next_episode(&episode_number.to_string());

        match next_episode {
            Some(chap) => Some(chap),
            None => {
                let next_installment = self.installments.search_next_installment(installment_number)?;

                next_installment.episodes.search_next_episode(&episode_number.to_string())
            },
        }
    }

    pub fn get_previous_episode_in_previous_installment(&self, installment: &str, episode_number: f64) -> Option<EpisodeReader> {
        let previous_installment = self
            .installments
            .search_previous_installment(installment)
            .filter(|vol| vol.installment != installment)?;

        previous_installment
            .episodes
            .as_slice()
            .last()
            .cloned()
            .filter(|episode| episode.number != episode_number.to_string())
    }

    pub fn get_previous_episode(&self, installment: Option<&str>, episode_number: f64) -> Option<EpisodeReader> {
        let installment_number = installment.unwrap_or("none");

        let installments = self.installments.as_slice().iter().find(|vol| vol.installment == installment_number)?;

        let episodes = installments.episodes.as_slice();

        let current_index = episodes.iter().position(|chap| chap.number == episode_number.to_string());

        match current_index {
            Some(index) => {
                let previous_episode = episodes
                    .get(index.saturating_sub(1))
                    .cloned()
                    .filter(|chap| chap.number != episode_number.to_string());

                previous_episode.or_else(|| self.get_previous_episode_in_previous_installment(installment_number, episode_number))
            },
            None => self.get_previous_episode_in_previous_installment(installment_number, episode_number),
        }
    }
}

impl SortedInstallments {
    pub fn new(installments: Vec<Installments>) -> Self {
        Self(SortedVec::sorted_by(installments, |a, b| {
            if a.installment == "none" && b.installment.parse::<u32>().is_ok() {
                Ordering::Greater
            } else if a.installment.parse::<u32>().is_ok() && b.installment == "none" {
                Ordering::Less
            } else {
                a.installment.parse::<u32>().unwrap_or(0).cmp(&b.installment.parse().unwrap_or(0))
            }
        }))
    }

    pub fn search_next_installment(&self, installment: &str) -> Option<Installments> {
        let installments = self.as_slice();
        let position = installments.iter().position(|vol| vol.installment == installment);

        position.and_then(|index| installments.get(index + 1).cloned())
    }

    pub fn search_previous_installment(&self, installment: &str) -> Option<Installments> {
        let installments = self.as_slice();

        let position = installments.iter().position(|vol| vol.installment == installment);

        position.and_then(|index| installments.get(index.saturating_sub(1)).cloned())
    }

    pub fn as_slice(&self) -> &[Installments] {
        self.0.as_slice()
    }
}

impl SortedEpisodes {
    pub fn new(episodes: Vec<EpisodeReader>) -> Self {
        Self(SortedVec::sorted_by(episodes, |a, b| {
            a.number.parse::<f64>().unwrap_or(0.0).total_cmp(&b.number.parse().unwrap_or(0.0))
        }))
    }

    pub fn search_next_episode(&self, current: &str) -> Option<EpisodeReader> {
        let episodes = self.as_slice();
        let position = episodes.iter().position(|chap| chap.number == current);

        match position {
            Some(index) => episodes.get(index + 1).cloned(),
            None => episodes.iter().next().cloned(),
        }
    }

    pub fn as_slice(&self) -> &[EpisodeReader] {
        self.0.as_slice()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EpisodeReader {
    pub id: String,
    pub number: String,
    pub installment: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Installments {
    pub installment: String,
    pub kind: InstallmentKind,
    pub episodes: SortedEpisodes,
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ListOfEpisodes {
    pub installments: SortedInstallments,
}

impl Display for EpisodeToRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            r#"
     id: {},
     title: {},
     number: {},
     installment: {}
     Page bookmarked: {}
     language: {},
        "#,
            self.id,
            self.title,
            self.number,
            self.installment_number.clone().unwrap_or("none".to_string()),
            self.num_page_bookmarked.unwrap_or(0),
            self.language,
        )
    }
}

impl Default for EpisodeToRead {
    fn default() -> Self {
        Self {
            id: String::default(),
            number: EpisodeNumber::default(),
            title: String::default(),
            installment_number: Some("1".to_string()),
            pages_url: vec![],
            video_quality: None,
            video_source: None,
            streams: vec![],
            language: Languages::default(),
            num_page_bookmarked: None,
        }
    }
}

#[derive(Debug, PartialEq, Clone, Default)]
pub struct AnimePanel {
    pub image_decoded: DynamicImage,
    pub dimensions: (u32, u32),
}

/// Struct mainly used to download a episode, thats why extension is needed
#[derive(Debug, PartialEq, Clone, Default)]
pub struct EpisodePage {
    pub bytes: Bytes,
    pub extension: String,
}

/// Struct mainly used to download a episode, thats why extension is needed
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
pub struct EpisodePageUrl {
    pub url: Url,
    pub extension: String,
}

/// This enum has two purposes:
/// 1. determine which anime provider to use when running anime-tui
/// 2. apply specific configuration for each provider, for example `manganato` provides larger paginations sizes than `mangadex`
///    since `mangadex` has been the first anime provider it is the default
#[derive(Debug, Clone, Copy, Display, Default, clap::ValueEnum, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnimeProviders {
    #[default]
    #[serde(rename = "anime-fire")]
    #[strum(to_string = "anime-fire")]
    AnimeFire,
    #[serde(rename = "animes-online")]
    #[strum(to_string = "animes-online")]
    AnimesOnline,
    #[strum(to_string = "fixture")]
    Fixture,
}

pub trait GetRawImage {
    fn get_raw_image(&self, url: &str) -> impl Future<Output = Result<Bytes, Box<dyn Error>>> + Send;
}

pub trait DecodeBytesToImage: GetRawImage + Clone + Send + Sync {
    fn get_image(&self, cover_img_url: &str) -> impl Future<Output = Result<DynamicImage, Box<dyn Error>>> + Send {
        Box::pin(async {
            let raw_image_bytes = self.get_raw_image(cover_img_url).await?;

            let image =
                tokio::task::spawn_blocking(move || ImageReader::new(Cursor::new(raw_image_bytes)).with_guessed_format()?.decode())
                    .await??;

            Ok(image)
        })
    }
}

pub trait SearchEpisodeById: Send + Clone {
    fn search_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<EpisodeToRead, Box<dyn Error>>> + Send;
}

pub trait FetchEpisodeBookmarked: Send + Clone + Sync {
    fn fetch_episode_bookmarked(
        &self,
        episode: EpisodeBookmarked,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send;
}

pub trait GoToReadEpisode: Send + Clone + 'static + Sync {
    fn read_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send;
}

pub trait SearchAnimePanel: DecodeBytesToImage + Send + Clone {
    fn search_anime_panel(&self, endpoint: Url) -> impl Future<Output = Result<AnimePanel, Box<dyn Error>>> + Send {
        Box::pin(async move {
            let image_decoded = self.get_image(endpoint.as_str()).await?;

            let dimensions = image_decoded.dimensions();

            Ok(AnimePanel {
                image_decoded,
                dimensions,
            })
        })
    }
}

pub trait SearchAnimeById: Clone + Send + Sync {
    fn get_anime_by_id(&self, anime_id: &str) -> impl Future<Output = Result<Anime, Box<dyn Error>>> + Send;
}

pub trait GetEpisodePages: GetRawImage + Send + Sync {
    fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        anime_id: &str,
        image_quality: ImageQuality,
    ) -> impl Future<Output = Result<Vec<EpisodePageUrl>, Box<dyn Error>>> + Send;

    /// Used this method to get the pages with `bytes` and `extension`
    /// `on_progress` is used to indicate how many pages have been fetched
    fn get_episode_pages<F: Fn(f64, &str) + 'static + Send>(
        &self,
        episode_id: &str,
        anime_id: &str,
        image_quality: ImageQuality,
        on_progress: F,
    ) -> impl Future<Output = Result<Vec<EpisodePage>, Box<dyn Error>>> + Send {
        Box::pin(async move {
            let pages_url = self.get_episode_pages_url_with_extension(episode_id, anime_id, image_quality).await?;
            let mut pages: Vec<EpisodePage> = vec![];
            let total_pages = pages_url.len();

            for (index, page) in pages_url.into_iter().enumerate() {
                let maybe_bytes = self.get_raw_image(page.url.as_str()).await;
                if let Ok(bytes) = maybe_bytes {
                    pages.push(EpisodePage {
                        bytes,
                        extension: page.extension,
                    });
                }
                on_progress(index as f64 / total_pages as f64, episode_id);
            }

            Ok(pages)
        })
    }
}

/// Most anime websites have a section where the top 10 animes of the month are on display in their
/// homepage, as well as the recently added animes
pub trait HomePageAnimeProvider: ProviderIdentity + DecodeBytesToImage + SearchAnimeById + Clone + Send + Sync + 'static {
    fn get_popular_animes(&self) -> impl Future<Output = Result<Vec<PopularAnime>, Box<dyn Error>>> + Send;
    fn get_recently_added_animes(&self) -> impl Future<Output = Result<Vec<RecentlyAddedAnime>, Box<dyn Error>>> + Send;
}

pub trait AnimePageProvider:
    DecodeBytesToImage + GoToReadEpisode + ProviderIdentity + GetEpisodePages + FetchEpisodeBookmarked + Clone + Send + Sync
{
    fn get_episodes(
        &self,
        anime_id: &str,
        filters: EpisodeFilters,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetEpisodesResponse, Box<dyn Error>>> + Send;
    fn get_all_episodes(
        &self,
        anime_id: &str,
        language: Languages,
    ) -> impl Future<Output = Result<Vec<Episode>, Box<dyn Error>>> + Send;
}

pub trait ReaderPageProvider: SearchAnimePanel + SearchEpisodeById + ProviderIdentity + Send + Sync + 'static {}

pub trait EventHandler {
    fn handle_events(&mut self, events: Events);
}

pub trait FiltersHandler: EventHandler {
    type InnerState: Send + Clone;

    fn toggle(&mut self);
    fn is_open(&self) -> bool;
    fn is_typing(&self) -> bool;
    fn get_state(&self) -> &Self::InnerState;
}

/// This trait represent the widget used to show the user the filters available for the
/// `anime_provider`, why not just use the `StatefulWidgetFrame`?, maybe in the future the widget
/// may require more methods/functionality
pub trait FiltersWidget: StatefulWidgetFrame<State = Self::FilterState> {
    type FilterState;
}

#[derive(Debug, Default, PartialEq, Clone)]
pub struct GetAnimesResponse {
    pub animes: Vec<SearchAnime>,
    pub total_animes: u32,
    // wheter or not there is a next page available in the search
    pub next_page: bool,
}

pub trait SearchPageProvider: DecodeBytesToImage + SearchAnimeById + ProviderIdentity + Clone + Send + Sync + 'static {
    /// The filter state that will be used in api calls, needs to be `Send` in order to do so
    type InnerState: Send + Clone;
    /// Struct which handles the key events of the user
    type FiltersHandler: FiltersHandler<InnerState = Self::InnerState>;
    /// The widget used to show the filters to the user
    type Widget: FiltersWidget<FilterState = Self::FiltersHandler>;

    fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        filters: Self::InnerState,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetAnimesResponse, Box<dyn Error>>> + Send;
}

pub trait FeedPageProvider: DecodeBytesToImage + SearchAnimeById + ProviderIdentity + Clone + Send + Sync + 'static {
    fn get_latest_episodes(&self, anime_id: &str) -> impl Future<Output = Result<Vec<LatestEpisode>, Box<dyn Error>>> + Send;

    /// Resolve an editorial catalog title to this provider's own anime identifier.
    /// Discovery metadata and playback intentionally remain separate concerns.
    fn find_anime_by_title(&self, title: &str) -> impl Future<Output = Result<Option<Anime>, Box<dyn Error>>> + Send;
}

/// For implementing very specific things for each anime provider
pub trait ProviderIdentity {
    fn name(&self) -> AnimeProviders;

    fn capability(&self) -> ProviderCapability {
        ProviderCapability::Playable
    }
}

/// Preferer anime providers which provide an api like `mangadex`, when scraping from a website
/// prefer ones that are server-side rendered, I should be able to `curl https://example./// >>
/// example.html` and get juicy scrapable html document since client-side rendered website are much
/// harder to scrape
pub trait AnimeProvider:
    HomePageAnimeProvider + AnimePageProvider + SearchPageProvider + ReaderPageProvider + FeedPageProvider + Send + Sync
{
}

#[cfg(test)]
pub mod mock {

    use super::*;

    #[derive(Debug, Clone)]
    pub struct MockAnimePageProvider {
        pub should_fail: bool,
        pub fetch_episode_bookmark_response: (EpisodeToRead, ListOfEpisodes),
        pub latest_episode_response: Vec<LatestEpisode>,
    }

    impl MockAnimePageProvider {
        pub fn new() -> Self {
            Self {
                should_fail: false,
                fetch_episode_bookmark_response: (EpisodeToRead::default(), ListOfEpisodes::default()),
                latest_episode_response: vec![],
            }
        }

        pub fn with_response_fetch_episode_bookmark_response(response: (EpisodeToRead, ListOfEpisodes)) -> Self {
            Self {
                should_fail: false,
                fetch_episode_bookmark_response: response,
                latest_episode_response: vec![],
            }
        }

        pub fn with_latest_episode_response(response: Vec<LatestEpisode>) -> Self {
            Self {
                should_fail: false,
                fetch_episode_bookmark_response: (EpisodeToRead::default(), ListOfEpisodes::default()),
                latest_episode_response: response,
            }
        }

        pub fn with_failing_response() -> Self {
            Self {
                should_fail: true,
                fetch_episode_bookmark_response: (Default::default(), Default::default()),
                latest_episode_response: vec![],
            }
        }
    }

    #[derive(Debug, Clone)]
    pub struct MockFilterState {}

    #[derive(Debug, Clone)]
    pub struct MockFiltersHandler {
        is_open: bool,
        pub state: MockFilterState,
    }

    impl MockFiltersHandler {
        pub fn new(state: MockFilterState) -> Self {
            Self {
                is_open: false,
                state,
            }
        }
    }

    #[derive(Debug, Clone)]
    pub struct MockWidgetFilter {}

    impl EventHandler for MockFiltersHandler {
        fn handle_events(&mut self, _events: Events) {}
    }

    impl FiltersHandler for MockFiltersHandler {
        type InnerState = MockFilterState;

        fn toggle(&mut self) {
            self.is_open = !self.is_open;
        }

        fn is_open(&self) -> bool {
            self.is_open
        }

        fn is_typing(&self) -> bool {
            self.is_open
        }

        fn get_state(&self) -> &Self::InnerState {
            &self.state
        }
    }

    impl StatefulWidgetFrame for MockWidgetFilter {
        type State = MockFiltersHandler;

        fn render(&mut self, _area: ratatui::prelude::Rect, _frame: &mut ratatui::Frame<'_>, _state: &mut Self::State) {}
    }
    impl FiltersWidget for MockWidgetFilter {
        type FilterState = MockFiltersHandler;
    }

    impl HomePageAnimeProvider for MockAnimePageProvider {
        async fn get_popular_animes(&self) -> Result<Vec<PopularAnime>, Box<dyn std::error::Error>> {
            Ok(vec![PopularAnime::default()])
        }

        async fn get_recently_added_animes(&self) -> Result<Vec<RecentlyAddedAnime>, Box<dyn std::error::Error>> {
            Ok(vec![RecentlyAddedAnime::default()])
        }
    }

    impl GetRawImage for MockAnimePageProvider {
        async fn get_raw_image(&self, _url: &str) -> Result<Bytes, Box<dyn Error>> {
            Ok(include_bytes!("../../data_test/images/1.jpg").to_vec().into())
        }
    }

    impl SearchAnimeById for MockAnimePageProvider {
        async fn get_anime_by_id(&self, _anime_id: &str) -> Result<Anime, Box<dyn Error>> {
            Ok(Anime::default())
        }
    }
    impl SearchEpisodeById for MockAnimePageProvider {
        async fn search_episode(&self, _episode_id: &str, _anime_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
            Ok(EpisodeToRead::default())
        }
    }

    impl DecodeBytesToImage for MockAnimePageProvider {}

    impl GoToReadEpisode for MockAnimePageProvider {
        async fn read_episode(
            &self,
            _episode_id: &str,
            _anime_id: &str,
        ) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
            todo!()
        }
    }
    impl GetEpisodePages for MockAnimePageProvider {
        async fn get_episode_pages_url_with_extension(
            &self,
            _episode_id: &str,
            _anime_id: &str,
            _image_quality: ImageQuality,
        ) -> Result<Vec<EpisodePageUrl>, Box<dyn Error>> {
            Ok(vec![])
        }

        async fn get_episode_pages<F: Fn(f64, &str) + 'static + Send>(
            &self,
            _episode_id: &str,
            _anime_id: &str,
            _image_quality: ImageQuality,
            _on_progress: F,
        ) -> Result<Vec<EpisodePage>, Box<dyn Error>> {
            Ok(vec![])
        }
    }

    impl FetchEpisodeBookmarked for MockAnimePageProvider {
        async fn fetch_episode_bookmarked(
            &self,
            _episode: EpisodeBookmarked,
        ) -> Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>> {
            if self.should_fail {
                return Err("should fail".into());
            }
            Ok(self.fetch_episode_bookmark_response.clone())
        }
    }

    impl AnimePageProvider for MockAnimePageProvider {
        async fn get_episodes(
            &self,
            _anime_id: &str,
            _filters: EpisodeFilters,
            _pagination: Pagination,
        ) -> Result<GetEpisodesResponse, Box<dyn Error>> {
            Ok(GetEpisodesResponse {
                episodes: vec![],
                total_episodes: 100,
            })
        }

        async fn get_all_episodes(&self, _anime_id: &str, _language: Languages) -> Result<Vec<Episode>, Box<dyn Error>> {
            Ok(vec![])
        }
    }

    impl SearchPageProvider for MockAnimePageProvider {
        type FiltersHandler = MockFiltersHandler;
        type InnerState = MockFilterState;
        type Widget = MockWidgetFilter;

        async fn search_animes(
            &self,
            _search_term: Option<SearchTerm>,
            _filters: Self::InnerState,
            _pagination: Pagination,
        ) -> Result<GetAnimesResponse, Box<dyn Error>> {
            todo!()
        }
    }

    impl SearchAnimePanel for MockAnimePageProvider {}

    impl ReaderPageProvider for MockAnimePageProvider {}

    impl ProviderIdentity for MockAnimePageProvider {
        fn name(&self) -> AnimeProviders {
            AnimeProviders::Fixture
        }
    }

    impl FeedPageProvider for MockAnimePageProvider {
        async fn get_latest_episodes(&self, _anime_id: &str) -> Result<Vec<LatestEpisode>, Box<dyn Error>> {
            if self.should_fail {
                return Err("must fail".into());
            }
            Ok(self.latest_episode_response.clone())
        }

        async fn find_anime_by_title(&self, title: &str) -> Result<Option<Anime>, Box<dyn Error>> {
            if self.should_fail {
                return Err("must fail".into());
            }
            Ok(Some(Anime {
                title: title.to_string(),
                ..Anime::default()
            }))
        }
    }

    impl AnimeProvider for MockAnimePageProvider {}

    #[derive(Clone)]
    pub struct ReaderPageProvierMock {
        should_fail: bool,
        response: EpisodeToRead,
        panel_response: AnimePanel,
    }

    impl ReaderPageProvierMock {
        pub fn new() -> Self {
            Self {
                should_fail: false,
                response: EpisodeToRead::default(),
                panel_response: AnimePanel::default(),
            }
        }

        pub fn with_response(response: EpisodeToRead) -> Self {
            Self {
                should_fail: false,
                response,
                panel_response: AnimePanel::default(),
            }
        }

        pub fn with_failing_request() -> Self {
            Self {
                should_fail: true,
                response: EpisodeToRead::default(),
                panel_response: AnimePanel::default(),
            }
        }

        pub fn with_page_response(response: AnimePanel) -> Self {
            Self {
                should_fail: true,
                response: EpisodeToRead::default(),
                panel_response: response,
            }
        }
    }

    impl GetRawImage for ReaderPageProvierMock {
        async fn get_raw_image(&self, _url: &str) -> Result<Bytes, Box<dyn Error>> {
            Ok(include_bytes!("../../data_test/images/1.jpg").to_vec().into())
        }
    }

    impl DecodeBytesToImage for ReaderPageProvierMock {}

    impl SearchEpisodeById for ReaderPageProvierMock {
        async fn search_episode(&self, _episode_id: &str, _anime_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
            if self.should_fail { Err("should_fail".into()) } else { Ok(self.response.clone()) }
        }
    }

    impl SearchAnimePanel for ReaderPageProvierMock {
        async fn search_anime_panel(&self, _endpoint: Url) -> Result<AnimePanel, Box<dyn Error>> {
            if self.should_fail { Err("must_failt".into()) } else { Ok(self.panel_response.clone()) }
        }
    }

    impl ProviderIdentity for ReaderPageProvierMock {
        fn name(&self) -> AnimeProviders {
            AnimeProviders::default()
        }
    }

    impl ReaderPageProvider for ReaderPageProvierMock {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_search_terms_are_converted_to_route_slugs() {
        assert_eq!("shingeki-no-kyojin", provider_search_slug("Shingeki no Kyojin"));
        assert_eq!("frieren-beyond-journey-s-end", provider_search_slug("Frieren: Beyond Journey's End"));
    }

    #[test]
    fn pagination_goes_to_next_page() {
        let mut pagination = Pagination::new(1, 10, 5);

        pagination.go_next_page();

        assert_eq!(pagination.current_page, 2);

        pagination.go_next_page();

        assert_eq!(pagination.current_page, 2);

        let mut pagination = Pagination::new(1, 15, 5);

        pagination.go_next_page();
        pagination.go_next_page();
        pagination.go_next_page();

        assert_eq!(pagination.current_page, 3);
    }

    #[test]
    fn pagination_goes_to_previosu_page() {
        let mut pagination = Pagination::new(3, 10, 5);

        pagination.go_previous_page();

        assert_eq!(pagination.current_page, 2);

        pagination.go_previous_page();
        pagination.go_previous_page();
        pagination.go_previous_page();

        assert_eq!(pagination.current_page, 1);
    }

    #[test]
    fn pagination_calculates_amount_of_pages() {
        let pagination = Pagination::new(1, 15, 5);

        assert_eq!(3, pagination.get_total_pages());

        let pagination = Pagination::new(1, 109, 16);

        assert_eq!(7, pagination.get_total_pages())
    }

    #[test]
    fn sorted_episode_searches_next_episode() {
        let episode_to_search: EpisodeReader = EpisodeReader {
            id: "second_episode".to_string(),
            number: "2".to_string(),
            installment: "1".to_string(),
        };

        let episodes = SortedEpisodes::new(vec![
            EpisodeReader {
                id: "some_id".to_string(),
                number: "1".to_string(),
                installment: "1".to_string(),
            },
            episode_to_search.clone(),
        ]);

        let result = episodes.search_next_episode("1").expect("should find next episode");
        let not_found = episodes.search_next_episode("2");

        assert_eq!(episode_to_search, result);
        assert!(not_found.is_none());
    }

    #[test]
    fn sorted_installments_searches_next_installment() {
        let installment_to_search: Installments = Installments {
            kind: InstallmentKind::TvSeason,
            installment: "2".to_string(),
            episodes: SortedEpisodes::new(vec![EpisodeReader::default()]),
        };

        let other: Installments = Installments {
            kind: InstallmentKind::TvSeason,
            installment: "1".to_string(),
            episodes: SortedEpisodes::new(vec![EpisodeReader::default()]),
        };

        let no_installment: Installments = Installments {
            kind: InstallmentKind::TvSeason,
            installment: "none".to_string(),
            episodes: SortedEpisodes::new(vec![EpisodeReader::default()]),
        };

        let installments: Vec<Installments> = vec![installment_to_search.clone(), no_installment, other];

        let installments = dbg!(SortedInstallments::new(installments));

        let result = installments.search_next_installment("1").expect("should search next installment");
        let not_found = installments.search_next_installment("none");

        assert_eq!(installment_to_search, result);
        assert!(not_found.is_none());
    }

    #[test]
    fn sorted_installments_searches_previous_installment() {
        let installment_to_search: Installments = Installments {
            kind: InstallmentKind::TvSeason,
            installment: "1".to_string(),
            episodes: SortedEpisodes::new(vec![EpisodeReader::default()]),
        };

        let other: Installments = Installments {
            kind: InstallmentKind::TvSeason,
            installment: "3".to_string(),
            episodes: SortedEpisodes::new(vec![EpisodeReader::default()]),
        };

        let installments: Vec<Installments> = vec![installment_to_search.clone(), other];

        let installments = SortedInstallments::new(installments);

        let result = installments.search_previous_installment("3").expect("should search previous installment");
        let not_found = installments.search_previous_installment("4");

        assert_eq!(installment_to_search, result);
        assert!(not_found.is_none());
    }

    #[test]
    fn it_searches_next_episode_in_the_list_of_episodes() {
        let mut list_of_installments: Vec<Installments> = vec![];
        let mut list_of_episodes: Vec<EpisodeReader> = vec![];

        let episode_to_search = EpisodeReader {
            id: "".to_string(),
            number: "2".to_string(),
            installment: "1".to_string(),
        };

        list_of_episodes.push(EpisodeReader {
            id: "".to_string(),
            number: "1".to_string(),
            installment: "1".to_string(),
        });

        list_of_episodes.push(episode_to_search.clone());

        list_of_installments.push(Installments {
            kind: InstallmentKind::TvSeason,
            installment: "1".to_string(),
            episodes: SortedEpisodes::new(list_of_episodes),
        });

        let list = ListOfEpisodes {
            installments: SortedInstallments::new(list_of_installments),
        };

        let list = dbg!(list);

        let next_episode = list.get_next_episode(Some("1"), 1.0).expect("should get next episode");
        let not_found = list.get_next_episode(Some("1"), 2.0);

        assert_eq!(episode_to_search, next_episode);
        assert!(not_found.is_none());
    }

    #[test]
    fn it_searches_next_episode_in_the_list_of_episodes_decimal_episode() {
        let mut list_of_installments: Vec<Installments> = vec![];
        let mut list_of_episodes: Vec<EpisodeReader> = vec![];

        let episode_to_search = EpisodeReader {
            id: "".to_string(),
            number: "1.3".to_string(),
            installment: "1".to_string(),
        };

        list_of_episodes.push(episode_to_search.clone());

        list_of_episodes.push(EpisodeReader {
            id: "".to_string(),
            number: "1.1".to_string(),
            installment: "1".to_string(),
        });

        list_of_installments.push(Installments {
            kind: InstallmentKind::TvSeason,
            installment: "1".to_string(),
            episodes: SortedEpisodes::new(list_of_episodes),
        });

        let list = dbg!(ListOfEpisodes {
            installments: SortedInstallments::new(list_of_installments),
        });

        let next_episode = list.get_next_episode(Some("1"), 1.1).expect("should get next episode");
        let not_found = list.get_next_episode(Some("1"), 1.3);

        assert_eq!(episode_to_search, next_episode);
        assert!(not_found.is_none());
    }

    #[test]
    fn list_of_episodes_searches_episode_which_is_in_next_installment() {
        let mut list_of_installments: Vec<Installments> = vec![];
        let mut list_of_episodes: Vec<EpisodeReader> = vec![];

        let episode_to_search = EpisodeReader {
            id: "".to_string(),
            number: "2".to_string(),
            installment: "2".to_string(),
        };

        list_of_episodes.push(EpisodeReader {
            id: "".to_string(),
            number: "1".to_string(),
            installment: "1".to_string(),
        });

        list_of_installments.push(Installments {
            kind: InstallmentKind::TvSeason,
            installment: "1".to_string(),
            episodes: SortedEpisodes::new(list_of_episodes),
        });

        list_of_installments.push(Installments {
            kind: InstallmentKind::TvSeason,
            installment: "2".to_string(),
            episodes: SortedEpisodes::new(vec![episode_to_search.clone()]),
        });

        let list = dbg!(ListOfEpisodes {
            installments: SortedInstallments::new(list_of_installments),
        });

        let next_episode = list.get_next_episode(Some("1"), 1.0).expect("should get next episode");
        let not_found = list.get_next_episode(Some("2"), 2.0);

        assert_eq!(episode_to_search, next_episode);
        assert!(not_found.is_none());
    }

    #[test]
    fn list_of_episodes_searches_previous_episode() {
        let mut list_of_installments: Vec<Installments> = vec![];
        let mut list_of_episodes: Vec<EpisodeReader> = vec![];

        let episode_to_search = EpisodeReader {
            number: "1".to_string(),
            installment: "1".to_string(),
            ..Default::default()
        };

        list_of_episodes.push(EpisodeReader {
            number: "2".to_string(),
            installment: "1".to_string(),
            ..Default::default()
        });

        list_of_episodes.push(episode_to_search.clone());

        list_of_installments.push(Installments {
            kind: InstallmentKind::TvSeason,
            installment: "1".to_string(),
            episodes: SortedEpisodes::new(list_of_episodes),
        });

        let list = ListOfEpisodes {
            installments: SortedInstallments::new(list_of_installments),
        };

        let list = dbg!(list);

        let previous = list.get_previous_episode(Some("1"), 2.0).expect("should get previous episode");
        let from_first_episode = list.get_previous_episode(Some("1"), 1.0);

        assert_eq!(episode_to_search, previous);
        assert!(from_first_episode.is_none());
    }

    #[test]
    fn list_of_episodes_searches_previous_which_is_in_previos_installment() {
        let mut list_of_installments: Vec<Installments> = vec![];
        let mut list_of_episodes: Vec<EpisodeReader> = vec![];

        let episode_to_search_1 = EpisodeReader {
            number: "1".to_string(),
            installment: "1".to_string(),
            ..Default::default()
        };

        let episode_to_search_2 = EpisodeReader {
            number: "2".to_string(),
            installment: "1".to_string(),
            ..Default::default()
        };

        list_of_episodes.push(EpisodeReader {
            number: "3".to_string(),
            installment: "2".to_string(),
            ..Default::default()
        });

        list_of_episodes.push(EpisodeReader {
            number: "3.2".to_string(),
            installment: "2".to_string(),
            ..Default::default()
        });
        list_of_episodes.push(EpisodeReader {
            number: "4".to_string(),
            installment: "2".to_string(),
            ..Default::default()
        });

        list_of_installments.push(Installments {
            kind: InstallmentKind::TvSeason,
            installment: "1".to_string(),
            episodes: SortedEpisodes::new(vec![episode_to_search_1.clone(), episode_to_search_2.clone()]),
        });

        list_of_installments.push(Installments {
            kind: InstallmentKind::TvSeason,
            installment: "2".to_string(),
            episodes: SortedEpisodes::new(list_of_episodes),
        });

        let list = dbg!(ListOfEpisodes {
            installments: SortedInstallments::new(list_of_installments),
        });

        let previous_2 = list
            .get_previous_episode(Some("2"), 3.0)
            .expect("should get previous episode in previous installment");

        let previous_1 = list
            .get_previous_episode(Some("1"), 2.0)
            .expect("should get previous episode in previous installment");

        let not_found = list.get_previous_episode(Some("3"), 1.0);

        assert_eq!(episode_to_search_2, previous_2);
        assert_eq!(episode_to_search_1, previous_1);
        assert!(not_found.is_none());
    }
}
