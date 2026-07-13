//! Resolves Blogger's embedded player into signed GoogleVideo media URLs.
//!
//! Blogger stopped exposing `play_url` in the page HTML.  The current player
//! obtains the formats through the `WcwnYd` batched RPC, so providers should
//! share this adapter instead of shipping their own brittle regex.

use std::time::Duration;

use regex::Regex;
use reqwest::{Client, Url};
use serde_json::json;

use super::{SourceError, http_client, source_error};
use crate::backend::stream::{HttpHeader, StreamCandidate};
use crate::global::APP_USER_AGENT;

const RPC_URL: &str = "https://www.blogger.com/_/BloggerVideoPlayerUi/data/batchexecute";

#[derive(Clone)]
pub struct BloggerResolver {
    client: Client,
}

impl BloggerResolver {
    pub fn new() -> Self {
        Self {
            client: http_client(Duration::from_secs(8)),
        }
    }

    pub async fn resolve(&self, embed_url: &str, provider: &str) -> Result<Vec<StreamCandidate>, SourceError> {
        let embed = Url::parse(embed_url)?;
        if embed.domain() != Some("www.blogger.com") && embed.domain() != Some("blogger.com") {
            return Err(source_error("Blogger resolver received a foreign embed"));
        }
        let token = embed
            .query_pairs()
            .find_map(|(name, value)| (name == "token").then(|| value.into_owned()))
            .filter(|value| !value.is_empty())
            .ok_or_else(|| source_error("Blogger embed has no token"))?;

        let inner = serde_json::to_string(&json!([token, null, 0]))?;
        let request = json!([[["WcwnYd", inner, null, "generic"]]]);
        let response = self
            .client
            .post(RPC_URL)
            .query(&[("rpcids", "WcwnYd"), ("source-path", "/video.g"), ("hl", "pt-BR"), ("rt", "c")])
            .header("Origin", "https://www.blogger.com")
            .header("Referer", "https://www.blogger.com/")
            .header("X-Same-Domain", "1")
            .form(&[("f.req", request.to_string())])
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;

        parse_rpc_formats(&response, provider)
    }
}

impl Default for BloggerResolver {
    fn default() -> Self {
        Self::new()
    }
}

pub fn find_blogger_embed(html: &str) -> Option<String> {
    let regex = Regex::new(r#"https?://(?:www\.)?blogger\.com/video\.g\?[^"'<>\\ ]+"#).expect("static Blogger regex");
    let html = decode_escaped(html);
    regex.find(&html).map(|value| decode_escaped(value.as_str()).replace("&amp;", "&"))
}

fn parse_rpc_formats(response: &str, provider: &str) -> Result<Vec<StreamCandidate>, SourceError> {
    let regex = Regex::new(r#"https?://[^" ]+googlevideo\.com/videoplayback\?[^" ]+"#)?;
    let referer = HttpHeader::new("Referer", "https://www.blogger.com/").map_err(source_error)?;
    let user_agent = HttpHeader::new("User-Agent", APP_USER_AGENT.as_str()).map_err(source_error)?;
    let mut candidates = regex
        .find_iter(response)
        .filter_map(|capture| {
            let decoded = decode_escaped(capture.as_str());
            let url = Url::parse(decoded.trim_end_matches(['\\', ','])).ok()?;
            let itag = url.query_pairs().find_map(|(name, value)| (name == "itag").then(|| value.into_owned()));
            Some((itag_rank(itag.as_deref()), StreamCandidate {
                provider: provider.to_string(),
                host: "Blogger / GoogleVideo".to_string(),
                quality: itag.as_deref().map(itag_quality).map(str::to_string),
                url,
                audio: vec![],
                subtitles: vec![],
                headers: vec![referer.clone(), user_agent.clone()],
                expires_at: None,
            }))
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(rank, _)| *rank);
    candidates.dedup_by(|left, right| left.1.url == right.1.url);
    if candidates.is_empty() {
        return Err(source_error("Blogger RPC returned no playable GoogleVideo formats"));
    }
    Ok(candidates.into_iter().map(|(_, candidate)| candidate).collect())
}

fn decode_escaped(value: &str) -> String {
    value
        .replace(r"\\u003d", "=")
        .replace(r"\\u0026", "&")
        .replace(r"\\u0025", "%")
        .replace(r"\u003d", "=")
        .replace(r"\u0026", "&")
        .replace(r"\u0025", "%")
        .replace(r"\/", "/")
        .replace(r"\\", r"\")
}

fn itag_rank(itag: Option<&str>) -> u8 {
    match itag {
        Some("35") => 0,
        Some("34") => 1,
        Some("18") => 2,
        Some("5") => 3,
        Some("13") => 4,
        _ => 10,
    }
}

fn itag_quality(itag: &str) -> &'static str {
    match itag {
        "35" => "480p",
        "34" | "18" => "360p",
        "5" => "240p",
        "13" => "144p",
        _ => "auto",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_orders_current_blogger_rpc_formats() {
        let response = r#"[[\"https://rr.googlevideo.com/videoplayback?itag\\u003d18\\u0026x\\u003d1\",[18]],[\"https://rr.googlevideo.com/videoplayback?itag\\u003d35\\u0026x\\u003d2\",[35]]]"#;
        let formats = parse_rpc_formats(response, "test").unwrap();

        assert_eq!(Some("480p"), formats[0].quality.as_deref());
        assert_eq!(
            Some("35"),
            formats[0]
                .url
                .query_pairs()
                .find_map(|(key, value)| (key == "itag").then(|| value.into_owned()))
                .as_deref()
        );
    }

    #[test]
    fn extracts_embed_from_episode_html() {
        let html = r#"<iframe src=\"https://www.blogger.com/video.g?token=abc-123\"></iframe>"#;
        assert_eq!(Some("https://www.blogger.com/video.g?token=abc-123".to_string()), find_blogger_embed(html));
    }

    #[tokio::test]
    #[ignore = "live Blogger RPC and headless MPV probe"]
    async fn live_animes_online_blogger_stream_opens_in_mpv() {
        let html = http_client(Duration::from_secs(10))
            .get("https://animesonlinecc.to/episodio/made-in-abyss-episodio-1/")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap();
        let embed = find_blogger_embed(&html).expect("episode should expose a Blogger embed");
        let candidate = BloggerResolver::new().resolve(&embed, "animes-online").await.unwrap().remove(0);
        let status = tokio::process::Command::new("mpv")
            .args([
                "--no-config",
                "--vo=null",
                "--ao=null",
                "--frames=1",
                "--network-timeout=10",
                &format!("--user-agent={}", APP_USER_AGENT.as_str()),
                "--http-header-fields=Referer: https://www.blogger.com/",
                "--",
                candidate.url.as_str(),
            ])
            .status()
            .await
            .unwrap();

        assert!(status.success(), "MPV rejected the Blogger/GoogleVideo stream");
    }
}
