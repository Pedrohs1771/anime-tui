use std::error::Error;
use std::future::Future;
use std::time::Duration;

use bytes::Bytes;
use reqwest::{Client, Url};
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;

use super::{
    Anime, AnimePageProvider, AnimeProvider, AnimeProviders, AnimeStatus, DecodeBytesToImage, Episode, EpisodeBookmarked,
    EpisodeFilters, EpisodeNumber, EpisodePageUrl, EpisodeReader, EpisodeToRead, EventHandler, Events, FeedPageProvider,
    FetchEpisodeBookmarked, FiltersHandler, FiltersWidget, Genres, GetAnimesResponse, GetEpisodePages, GetEpisodesResponse,
    GetRawImage, GoToReadEpisode, HomePageAnimeProvider, InstallmentKind, Installments, Languages, LatestEpisode, ListOfEpisodes,
    Pagination, PopularAnime, ProviderIdentity, Rating, ReaderPageProvider, RecentlyAddedAnime, SearchAnime, SearchAnimeById,
    SearchAnimePanel, SearchEpisodeById, SearchPageProvider, SearchTerm, SortedEpisodes, SortedInstallments, StatefulWidgetFrame,
    best_title_match, provider_search_slug,
};
use crate::backend::stream::{HttpHeader, StreamCandidate};
use crate::config::ImageQuality;
use crate::global::APP_USER_AGENT;

const BASE_URL: &str = "https://animefire.io/";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone)]
pub struct AnimeFire {
    client: Client,
}

impl AnimeFire {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent(APP_USER_AGENT.as_str())
                .connect_timeout(Duration::from_secs(4))
                .timeout(REQUEST_TIMEOUT)
                .pool_max_idle_per_host(16)
                .build()
                .expect("provider HTTP client configuration must be valid"),
        }
    }

    async fn get_text(&self, path: &str) -> Result<String, Box<dyn Error>> {
        Ok(self
            .client
            .get(Url::parse(BASE_URL)?.join(path)?)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?)
    }
}

impl Default for AnimeFire {
    fn default() -> Self {
        Self::new()
    }
}

fn selector(value: &str) -> Selector {
    Selector::parse(value).expect("provider selector must be valid")
}

fn resolve_url(value: &str) -> Result<String, Box<dyn Error>> {
    Ok(Url::parse(BASE_URL)?.join(value)?.to_string())
}

fn id_from_href(href: &str) -> Result<String, Box<dyn Error>> {
    let url = Url::parse(BASE_URL)?.join(href)?;
    let segments: Vec<_> = url
        .path_segments()
        .ok_or_else(|| format!("anime URL has no path: {href}"))?
        .filter(|segment| !segment.is_empty())
        .collect();

    if segments.len() >= 2 && segments[0] == "animes" {
        let slug = segments[1];
        if !slug.ends_with("-todos-os-episodios") { Ok(format!("{slug}-todos-os-episodios")) } else { Ok(slug.to_string()) }
    } else {
        segments
            .last()
            .map(|s| s.to_string())
            .ok_or_else(|| format!("anime URL has no identifier: {href}").into())
    }
}

fn clean_text(element: ElementRef<'_>) -> String {
    element
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn card_data(card: ElementRef<'_>) -> Result<(String, String, String), Box<dyn Error>> {
    let link = card
        .select(&selector("a[href*='/animes/']"))
        .next()
        .ok_or("anime card is missing its link")?;
    let image = card.select(&selector("img")).next().ok_or("anime card is missing its cover")?;
    let title = card
        .select(&selector(".animeTitle, h3"))
        .next()
        .map(clean_text)
        .filter(|value| !value.is_empty())
        .or_else(|| image.value().attr("alt").map(str::to_string))
        .ok_or("anime card is missing its title")?;
    let href = link.value().attr("href").ok_or("anime card link has no href")?;
    let cover = image
        .value()
        .attr("data-src")
        .or_else(|| image.value().attr("src"))
        .filter(|value| !value.is_empty())
        .ok_or("anime card image has no source")?;

    Ok((id_from_href(href)?, title, resolve_url(cover)?))
}

fn unique_cards(document: &Html, css: &str) -> Vec<(String, String, String)> {
    let mut cards = document
        .select(&selector(css))
        .filter_map(|card| card_data(card).ok())
        .collect::<Vec<_>>();
    cards.dedup_by(|left, right| left.0 == right.0);
    cards
}

fn parse_home(html: &str) -> (Vec<PopularAnime>, Vec<RecentlyAddedAnime>) {
    let document = Html::parse_document(html);
    let popular_cards = unique_cards(&document, ".divArticleLancamentos article.containerAnimes");
    let mut recent_cards = unique_cards(&document, "article.cardUltimosEps");
    if recent_cards.is_empty() {
        recent_cards = unique_cards(&document, "article.containerAnimes");
    }

    let popular = popular_cards
        .into_iter()
        .take(10)
        .map(|(id, title, cover_img_url)| PopularAnime {
            id,
            title,
            genres: vec![],
            description: String::new(),
            status: Some(AnimeStatus::Ongoing),
            cover_img_url,
        })
        .collect();
    let recent = recent_cards
        .into_iter()
        .take(20)
        .map(|(id, title, cover_img_url)| RecentlyAddedAnime {
            id,
            title,
            description: String::new(),
            cover_img_url,
        })
        .collect();
    (popular, recent)
}

fn parse_search_results(html: &str) -> Vec<SearchAnime> {
    let document = Html::parse_document(html);
    unique_cards(&document, "article")
        .into_iter()
        .map(|(id, title, cover_img_url)| SearchAnime {
            id,
            title,
            genres: vec![],
            description: None,
            status: None,
            cover_img_url,
            languages: vec![Languages::BrazilianPortuguese],
            artist: None,
            author: None,
        })
        .collect()
}

fn text_from(document: &Html, css: &str) -> String {
    document.select(&selector(css)).next().map(clean_text).unwrap_or_default()
}

fn parse_status(document: &Html) -> AnimeStatus {
    let information = document
        .select(&selector(".animeInfo"))
        .map(clean_text)
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if information.contains("completo") {
        AnimeStatus::Completed
    } else if information.contains("cancelado") {
        AnimeStatus::Cancelled
    } else if information.contains("hiato") {
        AnimeStatus::Hiatus
    } else {
        AnimeStatus::Ongoing
    }
}

fn parse_episode_count(document: &Html) -> Option<u32> {
    let declared = document
        .select(&selector(".animeInfo"))
        .map(clean_text)
        .find(|text| text.to_lowercase().starts_with("episódios:"))
        .and_then(|text| text.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok());
    declared.or_else(|| {
        let listed = document.select(&selector(".div_video_list a[href*='/animes/']")).count();
        (listed > 0).then_some(listed as u32)
    })
}

fn parse_anime_details(html: &str, anime_id: &str) -> Result<Anime, Box<dyn Error>> {
    let document = Html::parse_document(html);
    let title = text_from(&document, ".div_anime_names h1, .main_div_anime_info h1");
    if title.is_empty() {
        return Err(format!("anime details not found for {anime_id}").into());
    }
    let cover = document
        .select(&selector(".sub_animepage_img img"))
        .next()
        .and_then(|image| image.value().attr("data-src").or_else(|| image.value().attr("src")))
        .filter(|value| !value.is_empty())
        .ok_or("anime details are missing the cover")?;
    let genres = document
        .select(&selector(".animeInfo a[href*='/genero/']"))
        .map(clean_text)
        .filter(|genre| !genre.is_empty())
        .map(|genre| Genres::new(genre, Rating::Normal))
        .collect();

    Ok(Anime {
        id: anime_id.to_string(),
        id_safe_for_download: anime_id.to_string(),
        title,
        description: text_from(&document, ".divSinopse .spanAnimeInfo"),
        cover_img_url: resolve_url(cover)?,
        status: parse_status(&document),
        genres,
        languages: vec![Languages::BrazilianPortuguese],
        rating: text_from(&document, "#anime_score"),
        episode_count: parse_episode_count(&document),
        artist: None,
        author: None,
    })
}

fn parse_episode_parts(href: &str) -> Result<(String, String), Box<dyn Error>> {
    let url = Url::parse(BASE_URL)?.join(href)?;
    let parts = url.path_segments().ok_or("episode URL has no path")?.collect::<Vec<_>>();
    match parts.as_slice() {
        ["animes", stream_slug, number] if !stream_slug.is_empty() && !number.is_empty() => {
            Ok((stream_slug.to_string(), number.to_string()))
        },
        _ => Err(format!("invalid episode URL: {href}").into()),
    }
}

fn episode_id(stream_slug: &str, number: &str) -> String {
    format!("{stream_slug}::{number}")
}

fn split_episode_id(id: &str) -> Result<(&str, &str), Box<dyn Error>> {
    id.split_once("::")
        .filter(|(slug, number)| !slug.is_empty() && !number.is_empty())
        .ok_or_else(|| format!("invalid episode identifier: {id}").into())
}

fn parse_episodes(html: &str, anime_id: &str) -> Result<Vec<Episode>, Box<dyn Error>> {
    let document = Html::parse_document(html);
    let mut episodes = document
        .select(&selector(".div_video_list a[href*='/animes/']"))
        .filter_map(|link| {
            let (slug, number) = parse_episode_parts(link.value().attr("href")?).ok()?;
            Some(Episode {
                id: episode_id(&slug, &number),
                id_safe_for_download: format!("{slug}-{number}"),
                anime_id: anime_id.to_string(),
                title: format!("Episódio {number}"),
                language: Languages::BrazilianPortuguese,
                episode_number: number,
                installment_number: Some("1".to_string()),
                scanlator: None,
                publication_date: None,
            })
        })
        .collect::<Vec<_>>();
    episodes.sort_by(|a, b| {
        a.episode_number
            .parse::<f64>()
            .unwrap_or_default()
            .total_cmp(&b.episode_number.parse::<f64>().unwrap_or_default())
    });
    episodes.dedup_by(|left, right| left.id == right.id);
    Ok(episodes)
}

#[derive(Debug, Deserialize)]
struct StreamResponse {
    data: Vec<StreamSource>,
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StreamSource {
    src: String,
    label: String,
}

struct StreamSelection {
    url: Url,
    quality: String,
}

fn quality_number(label: &str) -> u32 {
    label.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or_default()
}

fn best_stream(body: &str) -> Result<StreamSelection, Box<dyn Error>> {
    let response: StreamResponse = serde_json::from_str(body)?;

    if let Some(source) = response.data.into_iter().max_by_key(|source| quality_number(&source.label)) {
        return Ok(StreamSelection {
            url: Url::parse(&source.src)?,
            quality: source.label,
        });
    }

    let reason = if response.token.is_some() {
        "the source only exposed an embedded player, not a direct MPV stream"
    } else {
        "stream response did not contain video sources"
    };
    Err(reason.into())
}

async fn resolve_episode(client: Client, id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
    let (slug, raw) = split_episode_id(id)?;
    let endpoint = Url::parse(BASE_URL)?.join(&format!("video/{slug}/{raw}"))?;
    let body = client.get(endpoint).send().await?.error_for_status()?.text().await?;
    let stream = best_stream(&body)?;
    let headers = vec![
        HttpHeader::new("Referer", BASE_URL).map_err(|error| -> Box<dyn Error> { error.into() })?,
        HttpHeader::new("Origin", BASE_URL.trim_end_matches('/')).map_err(|error| -> Box<dyn Error> { error.into() })?,
    ];
    let candidate = StreamCandidate {
        provider: "anime-fire".to_string(),
        host: stream.url.host_str().unwrap_or("unknown").to_string(),
        url: stream.url.clone(),
        quality: Some(stream.quality.clone()),
        audio: vec![],
        subtitles: vec![],
        headers,
        expires_at: None,
    };
    Ok(EpisodeToRead {
        id: id.to_string(),
        title: format!("Episódio {raw}"),
        number: EpisodeNumber {
            raw: raw.to_string(),
            sort_key: raw.parse().unwrap_or_default(),
        },
        installment_number: Some("1".to_string()),
        language: Languages::BrazilianPortuguese,
        num_page_bookmarked: None,
        pages_url: vec![stream.url],
        video_quality: Some(stream.quality),
        video_source: Some("AnimeFire PT-BR".to_string()),
        streams: vec![candidate],
    })
}

fn list_of_episodes(episodes: &[Episode]) -> ListOfEpisodes {
    ListOfEpisodes {
        installments: SortedInstallments::new(vec![Installments {
            installment: "1".to_string(),
            kind: InstallmentKind::TvSeason,
            episodes: SortedEpisodes::new(
                episodes
                    .iter()
                    .map(|episode| EpisodeReader {
                        id: episode.id.clone(),
                        number: episode.episode_number.clone(),
                        installment: "1".to_string(),
                    })
                    .collect(),
            ),
        }]),
    }
}

async fn fetch_episode_catalog(client: Client, anime_id: &str) -> Result<Vec<Episode>, Box<dyn Error>> {
    let url = Url::parse(BASE_URL)?.join(&format!("animes/{anime_id}"))?;
    let html = client.get(url).send().await?.error_for_status()?.text().await?;
    parse_episodes(&html, anime_id)
}

impl ProviderIdentity for AnimeFire {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::AnimeFire
    }
}

impl GetRawImage for AnimeFire {
    fn get_raw_image(&self, url: &str) -> impl Future<Output = Result<Bytes, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let url = url.to_string();
        Box::pin(async move { Ok(client.get(url).send().await?.error_for_status()?.bytes().await?) })
    }
}

impl DecodeBytesToImage for AnimeFire {}

impl SearchAnimeById for AnimeFire {
    fn get_anime_by_id(&self, anime_id: &str) -> impl Future<Output = Result<Anime, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let anime_id = anime_id.to_string();
        Box::pin(async move { parse_anime_details(&provider.get_text(&format!("animes/{anime_id}")).await?, &anime_id) })
    }
}

impl SearchEpisodeById for AnimeFire {
    fn search_episode(
        &self,
        episode_id: &str,
        _anime_id: &str,
    ) -> impl Future<Output = Result<EpisodeToRead, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let episode_id = episode_id.to_string();
        Box::pin(async move { resolve_episode(client, &episode_id).await })
    }
}

impl GetEpisodePages for AnimeFire {
    fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        _anime_id: &str,
        _image_quality: ImageQuality,
    ) -> impl Future<Output = Result<Vec<EpisodePageUrl>, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let episode_id = episode_id.to_string();
        Box::pin(async move {
            Ok(resolve_episode(client, &episode_id)
                .await?
                .pages_url
                .into_iter()
                .map(|url| EpisodePageUrl {
                    url,
                    extension: "mp4".to_string(),
                })
                .collect())
        })
    }
}

impl HomePageAnimeProvider for AnimeFire {
    fn get_popular_animes(&self) -> impl Future<Output = Result<Vec<PopularAnime>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        Box::pin(async move { Ok(parse_home(&provider.get_text("").await?).0) })
    }

    fn get_recently_added_animes(&self) -> impl Future<Output = Result<Vec<RecentlyAddedAnime>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        Box::pin(async move { Ok(parse_home(&provider.get_text("").await?).1) })
    }
}

impl FetchEpisodeBookmarked for AnimeFire {
    fn fetch_episode_bookmarked(
        &self,
        episode: EpisodeBookmarked,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let client = self.client.clone();
        Box::pin(async move {
            let episodes = fetch_episode_catalog(client.clone(), &episode.anime_id).await?;
            let mut selected = resolve_episode(client, &episode.id).await?;
            selected.num_page_bookmarked = episode.number_page_bookmarked;
            Ok((selected, list_of_episodes(&episodes)))
        })
    }
}

impl GoToReadEpisode for AnimeFire {
    fn read_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        Box::pin(async move {
            let episodes = fetch_episode_catalog(client.clone(), &anime_id).await?;
            Ok((resolve_episode(client, &episode_id).await?, list_of_episodes(&episodes)))
        })
    }
}

impl AnimePageProvider for AnimeFire {
    fn get_episodes(
        &self,
        anime_id: &str,
        filters: EpisodeFilters,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetEpisodesResponse, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let anime_id = anime_id.to_string();
        Box::pin(async move {
            let mut all = fetch_episode_catalog(client, &anime_id).await?;
            if matches!(filters.order, super::EpisodeOrderBy::Descending) {
                all.reverse();
            }
            let total = all.len() as u32;
            let from = pagination.index_to_slice_from().min(all.len());
            let to = pagination.to_index(all.len());
            Ok(GetEpisodesResponse {
                episodes: all[from..to].to_vec(),
                total_episodes: total,
            })
        })
    }

    fn get_all_episodes(
        &self,
        anime_id: &str,
        _language: Languages,
    ) -> impl Future<Output = Result<Vec<Episode>, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let anime_id = anime_id.to_string();
        Box::pin(async move { fetch_episode_catalog(client, &anime_id).await })
    }
}

impl SearchAnimePanel for AnimeFire {}
impl ReaderPageProvider for AnimeFire {}

#[derive(Default)]
pub struct AnimeFireFilterProvider {
    is_open: bool,
}

impl EventHandler for AnimeFireFilterProvider {
    fn handle_events(&mut self, _events: Events) {}
}

static FILTER_STATE: () = ();

impl FiltersHandler for AnimeFireFilterProvider {
    type InnerState = ();

    fn toggle(&mut self) {
        self.is_open = !self.is_open;
    }

    fn is_open(&self) -> bool {
        self.is_open
    }

    fn get_state(&self) -> &Self::InnerState {
        &FILTER_STATE
    }

    fn is_typing(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub struct AnimeFireFilterWidget;

impl StatefulWidgetFrame for AnimeFireFilterWidget {
    type State = AnimeFireFilterProvider;

    fn render(&mut self, _area: ratatui::layout::Rect, _frame: &mut ratatui::Frame<'_>, _state: &mut Self::State) {}
}

impl FiltersWidget for AnimeFireFilterWidget {
    type FilterState = AnimeFireFilterProvider;
}

impl SearchPageProvider for AnimeFire {
    type FiltersHandler = AnimeFireFilterProvider;
    type InnerState = ();
    type Widget = AnimeFireFilterWidget;

    fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        _filters: Self::InnerState,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetAnimesResponse, Box<dyn Error>>> + Send {
        let provider = self.clone();
        Box::pin(async move {
            let Some(term) = search_term else {
                return Ok(GetAnimesResponse::default());
            };
            let slug = provider_search_slug(term.get());
            let all = parse_search_results(&provider.get_text(&format!("pesquisar/{slug}")).await?);
            let total = all.len() as u32;
            let from = pagination.index_to_slice_from().min(all.len());
            let to = pagination.to_index(all.len());
            Ok(GetAnimesResponse {
                animes: all[from..to].to_vec(),
                total_animes: total,
                next_page: to < total as usize,
            })
        })
    }
}

impl FeedPageProvider for AnimeFire {
    fn get_latest_episodes(&self, _anime_id: &str) -> impl Future<Output = Result<Vec<LatestEpisode>, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(vec![]) })
    }

    fn find_anime_by_title(&self, title: &str) -> impl Future<Output = Result<Option<Anime>, Box<dyn Error>>> + Send {
        let provider = self.clone();
        let title = title.to_string();
        Box::pin(async move {
            let mut search_url = Url::parse(BASE_URL)?.join("pesquisar/")?;
            search_url
                .path_segments_mut()
                .map_err(|_| "invalid AnimeFire search URL")?
                .push(&provider_search_slug(&title));
            let html = provider.client.get(search_url).send().await?.error_for_status()?.text().await?;
            let results = parse_search_results(&html);
            let Some(best) = best_title_match(&title, results) else {
                return Ok(None);
            };
            provider.get_anime_by_id(&best.id).await.map(Some)
        })
    }
}

impl AnimeProvider for AnimeFire {}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = r#"
      <article class="containerAnimes">
        <a class="item" href="https://animefire.io/animes/naruto-dublado-todos-os-episodios">
          <img data-src="https://animefire.io/img/animes/naruto.webp">
          <h3 class="animeTitle">Naruto</h3>
        </a>
      </article>
    "#;

    const DETAILS: &str = r#"
      <div class="sub_animepage_img"><img data-src="https://animefire.io/img/animes/naruto-large.webp"></div>
      <div class="main_div_anime_info">
        <div class="div_anime_names"><h1>Naruto</h1></div>
        <div class="animeInfo"><a href="/genero/acao">Ação</a></div>
        <div class="animeInfo"><b>Episódios:</b><span>220</span></div>
        <div class="animeInfo"><b>Status do Anime:</b><span>Completo</span></div>
        <div id="anime_score">7.88</div>
      </div>
      <div class="divSinopse"><span class="spanAnimeInfo">Uma história sobre ninjas.</span></div>
      <div class="div_video_list">
        <a href="https://animefire.io/animes/naruto-dublado/2">Episódio 2</a>
        <a href="https://animefire.io/animes/naruto-dublado/1">Episódio 1</a>
      </div>
    "#;

    #[test]
    fn parses_catalog_cards_and_details() {
        let search = parse_search_results(CARD);
        let details = parse_anime_details(DETAILS, &search[0].id).expect("valid details");

        assert_eq!("naruto-dublado-todos-os-episodios", search[0].id);
        assert_eq!("Naruto", details.title);
        assert_eq!("Uma história sobre ninjas.", details.description);
        assert_eq!(AnimeStatus::Completed, details.status);
        assert_eq!(Some(220), details.episode_count);
        assert_eq!("Ação", details.genres[0].title);
    }

    #[test]
    fn parses_sorted_episode_ids() {
        let episodes = parse_episodes(DETAILS, "naruto").expect("valid episodes");

        assert_eq!(2, episodes.len());
        assert_eq!("naruto-dublado::1", episodes[0].id);
        assert_eq!("naruto-dublado::2", episodes[1].id);
    }

    #[test]
    fn chooses_the_highest_quality_direct_stream() {
        let url = best_stream(
            r#"{"data":[{"src":"https://cdn.example/360.mp4?token=one","label":"360p"},{"src":"https://cdn.example/720.mp4?token=two","label":"720p"}]}"#,
        )
        .expect("valid stream response");

        assert_eq!("https://cdn.example/720.mp4?token=two", url.url.as_str());
        assert_eq!("720p", url.quality);
    }

    #[test]
    fn rejects_browser_only_embedded_players() {
        let error = best_stream(r#"{"data":[],"token":"https://blogger.com/video.g?token=abc"}"#)
            .err()
            .expect("browser-only response must be rejected");

        assert!(error.to_string().contains("not a direct MPV stream"));
    }

    #[test]
    fn anime_fire_is_the_runtime_default() {
        assert_eq!(AnimeProviders::AnimeFire, AnimeProviders::default());
    }
}
