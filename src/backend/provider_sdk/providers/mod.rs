//! Provider adapters used by the source mesh.
//!
//! Each site lives in its own module.  The TUI only talks to `SourceRegistry`,
//! so adding a provider does not require editing page or player code.

use std::error::Error;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use reqwest::{Client, Url};
use scraper::{ElementRef, Html, Selector};

use crate::backend::stream::{ProviderCapability, StreamCandidate};
use crate::global::APP_USER_AGENT;

pub mod anime_fire;
pub mod anime_world;
pub mod animes_online;
pub mod anitube;
pub mod anroll;
pub mod betterflix;
pub mod blogger;
pub mod example;
pub mod gogoanime;
pub mod goyabu;
pub mod registry;

pub use registry::{MESH_ANIME_PREFIX, MESH_EPISODE_PREFIX, SourceRegistry, UnifiedAnime, UnifiedDetails, UnifiedEpisode};

pub type SourceError = Box<dyn Error + Send + Sync>;
pub type SourceFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SourceError>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub languages: &'static [&'static str],
    pub capability: ProviderCapability,
    pub priority: u16,
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAnime {
    pub provider: String,
    pub id: String,
    pub title: String,
    pub cover: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceEpisode {
    pub provider: String,
    pub id: String,
    pub anime_id: String,
    pub anime_title: String,
    pub number: String,
    pub season: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceDetails {
    pub anime: SourceAnime,
    pub episodes: Vec<SourceEpisode>,
}

pub trait CatalogSource: Send + Sync {
    fn manifest(&self) -> SourceManifest;
    fn search<'a>(&'a self, query: &'a str) -> SourceFuture<'a, Vec<SourceAnime>>;
    fn details<'a>(&'a self, anime: &'a SourceAnime) -> SourceFuture<'a, SourceDetails>;

    fn resolve<'a>(&'a self, _episode: &'a SourceEpisode) -> SourceFuture<'a, Vec<StreamCandidate>> {
        Box::pin(async { Err(source_error("provider is catalog-only")) })
    }
}

pub(crate) fn http_client(timeout: Duration) -> Client {
    Client::builder()
        .user_agent(APP_USER_AGENT.as_str())
        .connect_timeout(Duration::from_secs(4))
        .timeout(timeout)
        .pool_max_idle_per_host(8)
        .build()
        .expect("provider HTTP configuration must be valid")
}

pub(crate) fn selector(value: &str) -> Selector {
    Selector::parse(value).expect("static provider selector must be valid")
}

pub(crate) fn text(element: ElementRef<'_>) -> String {
    element
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn first_text(document: &Html, css: &str) -> String {
    document.select(&selector(css)).next().map(text).unwrap_or_default()
}

pub(crate) fn absolute(base: &str, value: &str) -> Result<String, SourceError> {
    Ok(Url::parse(base)?.join(value)?.to_string())
}

pub(crate) fn source_error(message: impl Into<String>) -> SourceError {
    std::io::Error::other(message.into()).into()
}

pub(crate) fn convert_error(error: impl std::fmt::Display) -> SourceError {
    source_error(error.to_string())
}

pub(crate) fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn title_matches(query: &str, candidate: &str) -> bool {
    let query = normalized(query);
    let candidate = normalized(candidate);
    !query.is_empty() && (candidate.contains(&query) || query.contains(&candidate))
}

pub(crate) fn number_from(value: &str) -> Option<String> {
    value
        .split(|character: char| !character.is_ascii_digit() && character != '.')
        .rfind(|part| !part.is_empty())
        .map(str::to_string)
}
