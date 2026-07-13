use std::collections::HashSet;
use std::error::Error;
use std::time::Duration;

use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use ctr::cipher::{KeyIvInit, StreamCipher};
use futures::stream::{FuturesUnordered, StreamExt};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::process::Command;

use super::{PlaybackProvider, ProviderManifest, ResolveFuture, ResolveRequest};
use crate::backend::stream::{HttpHeader, LanguageTag, ProviderCapability, StreamCandidate};
use crate::global::APP_USER_AGENT;

const API_URL: &str = "https://api.allanime.day/api";
const REFERER: &str = "https://allmanga.to";
const PERSISTED_QUERY_ORIGIN: &str = "https://youtu-chan.com";
const PERSISTED_QUERY_HASH: &str = "d405d0edd690624b66baba3068e0edc3ac90f1597d898a1ec8db4e5c43c00fec";
const KEY_PHRASE: &str = "Xot36i3lK3:v1";

#[derive(Clone)]
pub struct AllAnimeProvider {
    client: Client,
    manifest: ProviderManifest,
}

#[derive(Debug, Clone, Deserialize)]
struct SearchEdge {
    #[serde(rename = "_id")]
    id: String,
    name: String,
    #[serde(rename = "englishName")]
    english_name: Option<String>,
}

#[derive(Debug, Clone)]
struct SourceEntry {
    url: Url,
    name: String,
}

#[derive(Debug, Clone)]
struct ResolvedLink {
    url: Url,
    quality: String,
    referer: String,
}

#[derive(Debug, Clone)]
pub struct AllAnimeCatalog {
    pub show_id: String,
    pub title: String,
    pub mode: String,
    pub episodes: Vec<String>,
}

impl AllAnimeProvider {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent(APP_USER_AGENT.as_str())
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .build()
                .expect("AllAnime HTTP client configuration must be valid"),
            manifest: ProviderManifest {
                id: "all-anime",
                name: "AllAnime",
                capability: ProviderCapability::Playable,
                languages: vec![LanguageTag::parse("en").expect("static language tag is valid")],
                priority: 100,
                timeout: Duration::from_secs(12),
                allowed_media_hosts: vec![
                    "wixmp.com",
                    "sharepoint.com",
                    "dropbox.com",
                    "wetransfer.com",
                    "allanime.day",
                    "fast4speed.rsvp",
                    "mp4upload.com",
                    "okcdn.ru",
                ],
            },
        }
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value, Box<dyn Error + Send + Sync>> {
        let response = self
            .client
            .post(API_URL)
            .header("Referer", REFERER)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;
        if let Some(errors) = response.get("errors") {
            return Err(format!("AllAnime GraphQL error: {errors}").into());
        }
        Ok(response)
    }

    async fn search(&self, title: &str, mode: &str) -> Result<Vec<SearchEdge>, Box<dyn Error + Send + Sync>> {
        let query = r#"query($search: SearchInput, $limit: Int, $page: Int, $translationType: VaildTranslationTypeEnumType, $countryOrigin: VaildCountryOriginEnumType) {
            shows(search: $search, limit: $limit, page: $page, translationType: $translationType, countryOrigin: $countryOrigin) {
                edges { _id name englishName }
            }
        }"#;
        let response = self
            .graphql(
                query,
                json!({
                    "search": { "allowAdult": false, "allowUnknown": false, "query": title },
                    "limit": 40,
                    "page": 1,
                    "translationType": mode,
                    "countryOrigin": "ALL"
                }),
            )
            .await?;
        Ok(serde_json::from_value(response["data"]["shows"]["edges"].clone())?)
    }

    async fn episodes(&self, show_id: &str, mode: &str) -> Result<Vec<String>, Box<dyn Error + Send + Sync>> {
        let query = "query ($showId: String!) { show(_id: $showId) { availableEpisodesDetail } }";
        let response = self.graphql(query, json!({ "showId": show_id })).await?;
        let mut episodes = response["data"]["show"]["availableEpisodesDetail"][mode]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(value_as_episode)
            .collect::<Vec<_>>();
        episodes.sort_by(|left, right| episode_sort_key(left).total_cmp(&episode_sort_key(right)));
        episodes.dedup();
        Ok(episodes)
    }

    pub async fn catalog_for(
        &self,
        title: &str,
        prefer_dub: Option<bool>,
    ) -> Result<AllAnimeCatalog, Box<dyn Error + Send + Sync>> {
        self.catalog_for_titles(&[title.to_string()], prefer_dub).await
    }

    /// Resolves an AniList title and its aliases to one canonical AllAnime
    /// show. Aliases are attempted progressively to respect AllAnime's strict
    /// burst limit; the normal path costs one search and fallbacks are used
    /// only when the primary title does not match.
    pub async fn catalog_for_titles(
        &self,
        titles: &[String],
        prefer_dub: Option<bool>,
    ) -> Result<AllAnimeCatalog, Box<dyn Error + Send + Sync>> {
        let titles = unique_titles(titles);
        if titles.is_empty() {
            return Err("AllAnime catalog resolution requires at least one title".into());
        }
        let mut failures = Vec::new();
        for mode in mode_order(prefer_dub, true) {
            for title in &titles {
                let results = match self.search(title, mode).await {
                    Ok(results) => results,
                    Err(error) => {
                        if error.to_string().to_ascii_lowercase().contains("too many requests") {
                            return Err(format!("AllAnime rate limited the catalog lookup: {error}").into());
                        }
                        failures.push(format!("{mode}/{title}: {error}"));
                        continue;
                    },
                };
                let Some(selected) = select_title(title, &results) else {
                    failures.push(format!("{mode}/{title}: title not found"));
                    continue;
                };
                match self.episodes(&selected.id, mode).await {
                    Ok(episodes) if !episodes.is_empty() => {
                        return Ok(AllAnimeCatalog {
                            show_id: selected.id.clone(),
                            title: selected.english_name.clone().unwrap_or_else(|| selected.name.clone()),
                            mode: mode.to_string(),
                            episodes,
                        });
                    },
                    Ok(_) => failures.push(format!("{mode}/{title}: no episodes")),
                    Err(error) => failures.push(format!("{mode}/{title}: {error}")),
                }
            }
        }
        Err(format!("AllAnime catalog resolution failed: {}", failures.join("; ")).into())
    }

    async fn episode_entries(
        &self,
        show_id: &str,
        episode: &str,
        mode: &str,
    ) -> Result<Vec<SourceEntry>, Box<dyn Error + Send + Sync>> {
        let variables = json!({
            "showId": show_id,
            "translationType": mode,
            "episodeString": episode
        });
        let extensions = json!({
            "persistedQuery": { "version": 1, "sha256Hash": PERSISTED_QUERY_HASH }
        });
        let response = self
            .client
            .get(API_URL)
            .header("Referer", REFERER)
            .header("Origin", PERSISTED_QUERY_ORIGIN)
            .query(&[("variables", variables.to_string()), ("extensions", extensions.to_string())])
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;

        let payload = if let Some(blob) = find_string_field(&response, "tobeparsed") { decrypt_payload(blob)? } else { response };
        parse_source_entries(&payload)
    }

    async fn source_links(&self, source: SourceEntry) -> Result<Vec<ResolvedLink>, Box<dyn Error + Send + Sync>> {
        if is_media_path(source.url.path()) {
            return Ok(vec![ResolvedLink {
                url: source.url,
                quality: source.name,
                referer: REFERER.to_string(),
            }]);
        }
        if source.url.host_str().is_some_and(|host| domain_matches(host, "mp4upload.com"))
            && let Ok(link) = self.resolve_mp4upload(&source).await
        {
            return Ok(vec![link]);
        }
        if source.url.host_str().is_some_and(|host| domain_matches(host, "ok.ru")) {
            let links = self.resolve_okru(&source).await?;
            if !links.is_empty() {
                return Ok(links);
            }
        }
        if is_supported_embed(&source.url) {
            return resolve_embed_with_ytdlp(source).await;
        }
        let response = self
            .client
            .get(source.url)
            .header("Referer", REFERER)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;
        let mut links = response["links"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|link| {
                let url = Url::parse(link["link"].as_str()?).ok()?;
                let quality = link["resolutionStr"]
                    .as_str()
                    .filter(|quality| !quality.is_empty())
                    .unwrap_or(if link["hls"].as_bool() == Some(true) { "HLS" } else { "auto" });
                Some(ResolvedLink {
                    url,
                    quality: quality.to_string(),
                    referer: REFERER.to_string(),
                })
            })
            .collect::<Vec<_>>();
        links.sort_by_key(|link| std::cmp::Reverse(quality_number(&link.quality)));
        Ok(links)
    }

    async fn resolve_mp4upload(&self, source: &SourceEntry) -> Result<ResolvedLink, Box<dyn Error + Send + Sync>> {
        let page = self
            .client
            .get(source.url.clone())
            .header("Referer", REFERER)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let url = extract_mp4upload_source(&page).ok_or("MP4Upload page has no direct video source")?;
        Ok(ResolvedLink {
            url,
            quality: source.name.clone(),
            referer: "https://mp4upload.com/".to_string(),
        })
    }

    async fn resolve_okru(&self, source: &SourceEntry) -> Result<Vec<ResolvedLink>, Box<dyn Error + Send + Sync>> {
        let page = self
            .client
            .get(source.url.clone())
            .header("Referer", REFERER)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let links = extract_okru_sources(&page);
        if links.is_empty() {
            return Err("OK.ru page has no direct video sources".into());
        }
        Ok(links)
    }

    pub async fn resolve_catalog_episode(
        &self,
        catalog: &AllAnimeCatalog,
        episode: &str,
    ) -> Result<Vec<StreamCandidate>, Box<dyn Error + Send + Sync>> {
        if !catalog.episodes.iter().any(|available| same_episode(available, episode)) {
            return Err(format!("AllAnime does not list episode {episode} in {} mode", catalog.mode).into());
        }

        let entries = self
            .episode_entries(&catalog.show_id, episode, &catalog.mode)
            .await?
            .into_iter()
            .take(8)
            .collect::<Vec<_>>();

        // Resolve each health tier concurrently, but do not let a quick,
        // unreliable embed beat a verified direct/MP4Upload source.
        for priority in 0..=2 {
            let mut attempts = FuturesUnordered::new();
            for entry in entries.iter().filter(|entry| source_priority(entry) == priority).cloned() {
                attempts.push(async move { tokio::time::timeout(Duration::from_secs(5), self.source_links(entry)).await });
            }
            while let Some(result) = attempts.next().await {
                let Ok(Ok(links)) = result else {
                    continue;
                };
                let candidates = self.candidates_from_links(links, &catalog.mode);
                if !candidates.is_empty() {
                    return Ok(candidates);
                }
            }
        }

        Err("AllAnime returned no direct HTTPS media candidates".into())
    }

    fn candidates_from_links(&self, links: Vec<ResolvedLink>, mode: &str) -> Vec<StreamCandidate> {
        let audio = LanguageTag::parse("en").expect("static language tag is valid");
        let mut seen = HashSet::new();
        let mut candidates = links
            .into_iter()
            .filter_map(|link| {
                let host = link.url.host_str()?.to_string();
                let headers = vec![HttpHeader::new("Referer", link.referer).ok()?];
                seen.insert(link.url.to_string()).then_some(StreamCandidate {
                    provider: self.manifest.id.to_string(),
                    host,
                    url: link.url,
                    quality: Some(link.quality),
                    audio: vec![crate::backend::stream::AudioTrack {
                        language: audio.clone(),
                        title: Some(if mode == "dub" { "English dub" } else { "Japanese audio" }.to_string()),
                        url: None,
                        headers: vec![],
                    }],
                    subtitles: vec![],
                    headers,
                    expires_at: None,
                })
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.quality.as_deref().map(quality_number).unwrap_or(0)));
        candidates
    }

    async fn resolve_mode(
        &self,
        request: &ResolveRequest,
        mode: &str,
    ) -> Result<Vec<StreamCandidate>, Box<dyn Error + Send + Sync>> {
        let catalog = self.catalog_for(&request.title, Some(mode == "dub")).await?;
        self.resolve_catalog_episode(&catalog, &request.episode).await
    }
}

impl Default for AllAnimeProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackProvider for AllAnimeProvider {
    fn manifest(&self) -> &ProviderManifest {
        &self.manifest
    }

    fn resolve<'a>(&'a self, request: &'a ResolveRequest) -> ResolveFuture<'a> {
        Box::pin(async move {
            let modes = mode_order(request.prefer_dub, request.preferred_audio.as_str().starts_with("en"));
            let mut failures = Vec::new();
            for mode in modes {
                match self.resolve_mode(request, mode).await {
                    Ok(candidates) => return Ok(candidates),
                    Err(error) => failures.push(format!("{mode}: {error}")),
                }
            }
            Err(format!("AllAnime resolution failed: {}", failures.join("; ")).into())
        })
    }
}

fn value_as_episode(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

fn episode_sort_key(value: &str) -> f64 {
    value.parse().unwrap_or(f64::MAX)
}

fn same_episode(left: &str, right: &str) -> bool {
    match (left.parse::<f64>(), right.parse::<f64>()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn normalize_title(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn unique_titles(titles: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    titles
        .iter()
        .map(|title| title.trim())
        .filter(|title| !title.is_empty())
        .filter(|title| title.chars().any(|character| character.is_ascii_alphabetic()))
        .filter(|title| seen.insert(normalize_title(title)))
        .take(4)
        .map(str::to_string)
        .collect()
}

fn select_title<'a>(query: &str, results: &'a [SearchEdge]) -> Option<&'a SearchEdge> {
    let query = normalize_title(query);
    results
        .iter()
        .filter_map(|result| {
            let names = [Some(result.name.as_str()), result.english_name.as_deref()];
            let score = names
                .into_iter()
                .flatten()
                .map(normalize_title)
                .map(|name| {
                    if name == query {
                        3
                    } else if name.contains(&query) || query.contains(&name) {
                        2
                    } else {
                        0
                    }
                })
                .max()
                .unwrap_or(0);
            (score > 0).then_some((score, result))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, result)| result)
}

fn mode_order(prefer_dub: Option<bool>, prefers_english: bool) -> [&'static str; 2] {
    match prefer_dub {
        Some(true) => ["dub", "sub"],
        Some(false) => ["sub", "dub"],
        None if prefers_english => ["dub", "sub"],
        None => ["sub", "dub"],
    }
}

fn find_string_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    match value {
        Value::Object(object) => object
            .get(field)
            .and_then(Value::as_str)
            .or_else(|| object.values().find_map(|value| find_string_field(value, field))),
        Value::Array(values) => values.iter().find_map(|value| find_string_field(value, field)),
        _ => None,
    }
}

fn decrypt_payload(blob: &str) -> Result<Value, Box<dyn Error + Send + Sync>> {
    let data = STANDARD
        .decode(blob)
        .or_else(|_| URL_SAFE.decode(blob))
        .or_else(|_| URL_SAFE_NO_PAD.decode(blob))?;
    if data.len() < 30 {
        return Err("AllAnime encrypted payload is too short".into());
    }
    let key = Sha256::digest(KEY_PHRASE.as_bytes());
    let mut iv = [0_u8; 16];
    iv[..12].copy_from_slice(&data[1..13]);
    iv[15] = 2;
    let mut plaintext = data[13..data.len() - 16].to_vec();
    let mut cipher = ctr::Ctr128BE::<Aes256>::new(key.as_slice().into(), (&iv).into());
    cipher.apply_keystream(&mut plaintext);
    Ok(serde_json::from_slice(&plaintext)?)
}

fn parse_source_entries(payload: &Value) -> Result<Vec<SourceEntry>, Box<dyn Error + Send + Sync>> {
    let arrays = find_array_field(payload, "sourceUrls").ok_or("AllAnime payload has no sourceUrls")?;
    let entries = arrays
        .iter()
        .filter_map(|entry| {
            let raw = entry["sourceUrl"].as_str()?;
            let name = entry["sourceName"].as_str().unwrap_or("AllAnime").to_string();
            let decoded = raw.strip_prefix("--").map(decode_source_url).unwrap_or_else(|| raw.to_string());
            Url::parse(&decoded).ok().map(|url| SourceEntry { url, name })
        })
        .collect::<Vec<_>>();
    if entries.is_empty() { Err("AllAnime returned no valid source URLs".into()) } else { Ok(entries) }
}

fn find_array_field<'a>(value: &'a Value, field: &str) -> Option<&'a Vec<Value>> {
    match value {
        Value::Object(object) => object
            .get(field)
            .and_then(Value::as_array)
            .or_else(|| object.values().find_map(|value| find_array_field(value, field))),
        Value::Array(values) => values.iter().find_map(|value| find_array_field(value, field)),
        _ => None,
    }
}

fn decode_source_url(encoded: &str) -> String {
    let mut output = String::with_capacity(encoded.len() / 2);
    for offset in (0..encoded.len().saturating_sub(1)).step_by(2) {
        let pair = encoded.get(offset..offset + 2).unwrap_or_default();
        output.push_str(decode_pair(pair).unwrap_or(pair));
    }
    let output = output.replace("/clock", "/clock.json");
    if output.starts_with('/') { format!("https://allanime.day{output}") } else { output }
}

fn decode_pair(pair: &str) -> Option<&'static str> {
    const DECODED: &[(&str, &str)] = &[
        ("79", "A"),
        ("7a", "B"),
        ("7b", "C"),
        ("7c", "D"),
        ("7d", "E"),
        ("7e", "F"),
        ("7f", "G"),
        ("70", "H"),
        ("71", "I"),
        ("72", "J"),
        ("73", "K"),
        ("74", "L"),
        ("75", "M"),
        ("76", "N"),
        ("77", "O"),
        ("68", "P"),
        ("69", "Q"),
        ("6a", "R"),
        ("6b", "S"),
        ("6c", "T"),
        ("6d", "U"),
        ("6e", "V"),
        ("6f", "W"),
        ("60", "X"),
        ("61", "Y"),
        ("62", "Z"),
        ("59", "a"),
        ("5a", "b"),
        ("5b", "c"),
        ("5c", "d"),
        ("5d", "e"),
        ("5e", "f"),
        ("5f", "g"),
        ("50", "h"),
        ("51", "i"),
        ("52", "j"),
        ("53", "k"),
        ("54", "l"),
        ("55", "m"),
        ("56", "n"),
        ("57", "o"),
        ("48", "p"),
        ("49", "q"),
        ("4a", "r"),
        ("4b", "s"),
        ("4c", "t"),
        ("4d", "u"),
        ("4e", "v"),
        ("4f", "w"),
        ("40", "x"),
        ("41", "y"),
        ("42", "z"),
        ("08", "0"),
        ("09", "1"),
        ("0a", "2"),
        ("0b", "3"),
        ("0c", "4"),
        ("0d", "5"),
        ("0e", "6"),
        ("0f", "7"),
        ("00", "8"),
        ("01", "9"),
        ("15", "-"),
        ("16", "."),
        ("67", "_"),
        ("46", "~"),
        ("02", ":"),
        ("17", "/"),
        ("07", "?"),
        ("1b", "#"),
        ("63", "["),
        ("65", "]"),
        ("78", "@"),
        ("19", "!"),
        ("1c", "$"),
        ("1e", "&"),
        ("10", "("),
        ("11", ")"),
        ("12", "*"),
        ("13", "+"),
        ("14", ","),
        ("03", ";"),
        ("05", "="),
        ("1d", "%"),
    ];
    DECODED.iter().find_map(|(encoded, decoded)| (*encoded == pair).then_some(*decoded))
}

fn is_media_path(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains(".m3u8") || path.contains(".mp4") || path.contains(".mkv")
}

fn is_supported_embed(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        domain_matches(host, "ok.ru") || domain_matches(host, "mp4upload.com") || domain_matches(host, "filemoon.sx")
    })
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|prefix| prefix.ends_with('.'))
}

fn extract_mp4upload_source(page: &str) -> Option<Url> {
    let player = page.split_once("player.src")?.1;
    let source = player.split_once("src:")?.1.trim_start();
    let quote = source.chars().next().filter(|quote| matches!(quote, '\'' | '"'))?;
    let value = source.get(quote.len_utf8()..)?.split_once(quote)?.0;
    Url::parse(value).ok().filter(|url| is_media_path(url.path()))
}

fn source_priority(source: &SourceEntry) -> u8 {
    let Some(host) = source.url.host_str() else {
        return 2;
    };
    if is_media_path(source.url.path())
        || domain_matches(host, "allanime.day")
        || domain_matches(host, "wixmp.com")
        || domain_matches(host, "fast4speed.rsvp")
        || domain_matches(host, "ok.ru")
    {
        0
    } else if domain_matches(host, "mp4upload.com") {
        1
    } else {
        2
    }
}

fn extract_okru_sources(page: &str) -> Vec<ResolvedLink> {
    [("full", "1080p"), ("hd", "720p"), ("sd", "480p"), ("low", "360p"), ("lowest", "240p"), ("mobile", "mobile")]
        .into_iter()
        .filter_map(|(name, quality)| {
            let marker = format!(r#"\&quot;name\&quot;:\&quot;{name}\&quot;,\&quot;url\&quot;:\&quot;"#);
            let encoded = page.split_once(&marker)?.1.split_once(r#"\&quot;"#)?.0;
            let decoded = encoded.replace("\\\\u0026", "&").replace("\\u0026", "&").replace("\\&", "&");
            let url = Url::parse(&decoded).ok()?;
            Some(ResolvedLink {
                url,
                quality: quality.to_string(),
                referer: "https://ok.ru/".to_string(),
            })
        })
        .collect()
}

async fn resolve_embed_with_ytdlp(source: SourceEntry) -> Result<Vec<ResolvedLink>, Box<dyn Error + Send + Sync>> {
    let host = source.url.host_str().ok_or("embed URL has no host")?;
    let referer = format!("{}://{host}/", source.url.scheme());
    let output = Command::new("yt-dlp")
        .args(["--no-warnings", "--no-playlist", "--format", "best", "--get-url", source.url.as_str()])
        .output()
        .await
        .map_err(|error| format!("yt-dlp is required to resolve {host}: {error}"))?;
    if !output.status.success() {
        return Err(format!("yt-dlp could not resolve {host}: {}", String::from_utf8_lossy(&output.stderr).trim()).into());
    }
    let links = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|value| Url::parse(value.trim()).ok())
        .map(|url| ResolvedLink {
            url,
            quality: source.name.clone(),
            referer: referer.clone(),
        })
        .collect::<Vec<_>>();
    if links.is_empty() { Err(format!("yt-dlp returned no direct media for {host}").into()) } else { Ok(links) }
}

fn quality_number(value: &str) -> u32 {
    value.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::backend::provider_sdk::ProviderRegistry;

    #[test]
    fn source_cipher_decodes_known_https_prefix() {
        assert_eq!("https://", decode_source_url("504c4c484b021717"));
    }

    #[test]
    fn manifest_passes_provider_gate() {
        let mut registry = ProviderRegistry::default();
        assert!(registry.register(Arc::new(AllAnimeProvider::new())).is_ok());
    }

    #[test]
    fn extracts_direct_mp4upload_source_without_external_process() {
        let page = r#"player.src({ type: "video/mp4", src: "https://cdn.mp4upload.com/video.mp4" });"#;
        assert_eq!("https://cdn.mp4upload.com/video.mp4", extract_mp4upload_source(page).unwrap().as_str());
    }

    #[test]
    fn extracts_sorted_okru_direct_sources_without_external_process() {
        let page = r#"{\&quot;name\&quot;:\&quot;hd\&quot;,\&quot;url\&quot;:\&quot;https://video.okcdn.ru/hd?one=1\\u0026two=2\&quot;},{\&quot;name\&quot;:\&quot;full\&quot;,\&quot;url\&quot;:\&quot;https://video.okcdn.ru/full\&quot;}"#;
        let links = extract_okru_sources(page);
        assert_eq!("1080p", links[0].quality);
        assert_eq!("https://video.okcdn.ru/full", links[0].url.as_str());
        assert_eq!("https://video.okcdn.ru/hd?one=1&two=2", links[1].url.as_str());
    }

    #[tokio::test]
    #[ignore = "live provider and MPV probe; run explicitly"]
    async fn live_resolution_returns_direct_https_media() {
        let provider = AllAnimeProvider::new();
        let request = ResolveRequest {
            title: "Naruto Shippuden".to_string(),
            season: None,
            episode: "1".to_string(),
            preferred_audio: LanguageTag::parse("en").unwrap(),
            prefer_dub: Some(false),
        };
        let candidates = provider.resolve(&request).await.unwrap();
        let candidate = candidates
            .iter()
            .find(|candidate| provider.manifest().validate_candidate(candidate).is_ok())
            .expect("provider gate must accept at least one candidate");
        let mut command = tokio::process::Command::new("mpv");
        command.args(["--no-config", "--vo=null", "--ao=null", "--frames=1", "--tls-verify=yes", "--ytdl=no"]);
        for header in &candidate.headers {
            command.arg(format!("--http-header-fields-append={}", header.as_mpv_value()));
        }
        let output = tokio::time::timeout(Duration::from_secs(20), command.arg("--").arg(candidate.url.as_str()).output())
            .await
            .expect("MPV probe timed out")
            .expect("MPV could not be started");
        assert!(output.status.success(), "MPV rejected the candidate: {}", String::from_utf8_lossy(&output.stderr));
    }

    #[tokio::test]
    #[ignore = "live provider diagnostic for a current-season feed title"]
    async fn live_current_feed_title_reports_each_source_host() {
        let provider = AllAnimeProvider::new();
        let catalog = provider
            .catalog_for("Sekai Saikyou no Kouei: Meikyuukoku no Shinjin Tansakusha", Some(false))
            .await
            .expect("current feed title should resolve to an AllAnime catalog");
        let episode = catalog.episodes.first().expect("current title should expose an episode");
        let entries = provider
            .episode_entries(&catalog.show_id, episode, &catalog.mode)
            .await
            .expect("AllAnime should expose episode sources");
        for entry in entries {
            let label = format!("{} {}", entry.name, entry.url);
            match provider.source_links(entry).await {
                Ok(links) => eprintln!("{label}: {links:?}"),
                Err(error) => eprintln!("{label}: ERROR {error}"),
            }
        }
    }
}
