use std::error::Error;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures::StreamExt;
use reqwest::{Client, Url};
use scraper::{ElementRef, Html, Selector};
use tokio::sync::Mutex;

use super::{
    Anime, AnimePageProvider, AnimeProvider, AnimeProviders, AnimeStatus, DecodeBytesToImage, Episode, EpisodeBookmarked,
    EpisodeFilters, EpisodeNumber, EpisodePageUrl, EpisodeReader, EpisodeToRead, EventHandler, Events, FeedPageProvider,
    FetchEpisodeBookmarked, FiltersHandler, FiltersWidget, Genres, GetAnimesResponse, GetEpisodePages, GetEpisodesResponse,
    GetRawImage, GoToReadEpisode, HomePageAnimeProvider, InstallmentKind, Installments, Languages, LatestEpisode, ListOfEpisodes,
    Pagination, PopularAnime, ProviderIdentity, Rating, ReaderPageProvider, RecentlyAddedAnime, SearchAnime, SearchAnimeById,
    SearchAnimePanel, SearchEpisodeById, SearchPageProvider, SearchTerm, SortedEpisodes, SortedInstallments, StatefulWidgetFrame,
    best_title_match,
};
use crate::config::ImageQuality;
use crate::global::APP_USER_AGENT;

const BASE_URL: &str = "https://animesonlinecc.to/";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct AnimesOnline {
    client: Client,
    home_cache: Arc<Mutex<Option<HomeSnapshot>>>,
}

#[derive(Clone)]
struct HomeSnapshot {
    loaded_at: Instant,
    popular: Vec<PopularAnime>,
    recent: Vec<RecentlyAddedAnime>,
}

impl AnimesOnline {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent(APP_USER_AGENT.as_str())
                .connect_timeout(Duration::from_secs(5))
                .timeout(REQUEST_TIMEOUT)
                .build()
                .expect("provider HTTP client configuration must be valid"),
            home_cache: Arc::new(Mutex::new(None)),
        }
    }

    async fn home_catalog(&self) -> Result<(Vec<PopularAnime>, Vec<RecentlyAddedAnime>), Box<dyn Error>> {
        let mut cache = self.home_cache.lock().await;
        if let Some(snapshot) = cache.as_ref()
            && snapshot.loaded_at.elapsed() < Duration::from_secs(300)
        {
            return Ok((snapshot.popular.clone(), snapshot.recent.clone()));
        }

        let html = self.client.get(BASE_URL).send().await?.error_for_status()?.text().await?;
        let (popular, recent) = parse_home_animes(&html)?;
        *cache = Some(HomeSnapshot {
            loaded_at: Instant::now(),
            popular: popular.clone(),
            recent: recent.clone(),
        });
        Ok((popular, recent))
    }

    async fn enriched_popular(&self) -> Result<Vec<PopularAnime>, Box<dyn Error>> {
        let (popular, _) = self.home_catalog().await?;
        let client = self.client.clone();
        let items = futures::stream::iter(popular)
            .map(|fallback| {
                let client = client.clone();
                async move {
                    let url = format!("{BASE_URL}anime/{}/", fallback.id);
                    match client.get(url).send().await {
                        Ok(response) => match response.error_for_status() {
                            Ok(response) => match response.text().await {
                                Ok(html) => match parse_anime_details(&html, &fallback.id) {
                                    Ok(details) => PopularAnime {
                                        id: details.id,
                                        title: details.title,
                                        genres: details.genres,
                                        description: details.description,
                                        status: Some(details.status),
                                        cover_img_url: details.cover_img_url,
                                    },
                                    Err(_) => fallback,
                                },
                                Err(_) => fallback,
                            },
                            Err(_) => fallback,
                        },
                        Err(_) => fallback,
                    }
                }
            })
            .buffered(4)
            .collect::<Vec<_>>()
            .await;
        Ok(items)
    }
}

impl Default for AnimesOnline {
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
    let absolute = Url::parse(BASE_URL)?.join(href)?;
    absolute
        .path_segments()
        .and_then(|segments| segments.rev().find(|segment| !segment.is_empty()))
        .map(str::to_string)
        .ok_or_else(|| format!("anime URL has no identifier: {href}").into())
}

fn clean_catalog_title(value: String) -> String {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    [" Todos os Episodios Online", " Todos os Episódios Online"]
        .iter()
        .find_map(|suffix| normalized.strip_suffix(suffix))
        .unwrap_or(&normalized)
        .trim()
        .to_string()
}

fn card_data(card: ElementRef<'_>) -> Result<(String, String, String), Box<dyn Error>> {
    let link_selector = selector("h3 a");
    let image_selector = selector(".poster img");
    let link = card.select(&link_selector).next().ok_or("anime card is missing its title link")?;
    let image = card.select(&image_selector).next().ok_or("anime card is missing its cover")?;
    let href = link.value().attr("href").ok_or("anime card link has no href")?;
    let cover = image.value().attr("src").ok_or("anime card image has no src")?;
    let title = clean_catalog_title(link.text().collect::<String>());

    Ok((id_from_href(href)?, title, resolve_url(cover)?))
}

fn parse_home_animes(html: &str) -> Result<(Vec<PopularAnime>, Vec<RecentlyAddedAnime>), Box<dyn Error>> {
    let document = Html::parse_document(html);
    let popular_selector = selector("#dt-seasons article.item");
    let recent_selector = selector("#dt-tvshows article.item");

    let popular = document
        .select(&popular_selector)
        .filter_map(|card| card_data(card).ok())
        .map(|(id, title, cover_img_url)| PopularAnime {
            id,
            title,
            genres: vec![],
            description: String::new(),
            status: Some(AnimeStatus::Ongoing),
            cover_img_url,
        })
        .collect();

    let recent = document
        .select(&recent_selector)
        .filter_map(|card| card_data(card).ok())
        .map(|(id, title, cover_img_url)| RecentlyAddedAnime {
            id,
            title,
            description: String::new(),
            cover_img_url,
        })
        .collect();

    Ok((popular, recent))
}

fn parse_search_results(html: &str) -> Result<Vec<SearchAnime>, Box<dyn Error>> {
    let document = Html::parse_document(html);
    Ok(document
        .select(&selector("article.item"))
        .filter_map(|card| card_data(card).ok())
        .map(|(id, title, cover_img_url)| SearchAnime {
            id,
            title,
            genres: vec![],
            description: None,
            status: Some(AnimeStatus::Ongoing),
            cover_img_url,
            languages: vec![Languages::BrazilianPortuguese],
            artist: None,
            author: None,
        })
        .collect())
}

fn text_from(document: &Html, css: &str) -> String {
    document
        .select(&selector(css))
        .next()
        .map(|element| element.text().collect::<Vec<_>>().join(" "))
        .map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn parse_anime_details(html: &str, anime_id: &str) -> Result<Anime, Box<dyn Error>> {
    let document = Html::parse_document(html);
    let title = clean_catalog_title(text_from(&document, ".sheader h1"));
    if title.is_empty() {
        return Err(format!("anime details not found for {anime_id}").into());
    }

    let cover = document
        .select(&selector(".sheader .poster img"))
        .next()
        .and_then(|image| image.value().attr("src"))
        .ok_or("anime details are missing the cover")?;
    let genres = document
        .select(&selector(".sheader .sgeneros a"))
        .map(|genre| Genres::new(genre.text().collect::<String>().trim().to_string(), Rating::Normal))
        .filter(|genre| !genre.title.is_empty())
        .collect();

    Ok(Anime {
        id: anime_id.to_string(),
        id_safe_for_download: anime_id.to_string(),
        title,
        description: text_from(&document, ".wp-content p"),
        cover_img_url: resolve_url(cover)?,
        status: AnimeStatus::Ongoing,
        genres,
        languages: vec![Languages::BrazilianPortuguese],
        rating: text_from(&document, ".dt_rating_vgs"),
        episode_count: None,
        artist: None,
        author: None,
    })
}

fn episode_number_from_slug(episode_id: &str) -> Result<String, Box<dyn Error>> {
    episode_id
        .rsplit_once("-episodio-")
        .map(|(_, number)| number)
        .filter(|number| !number.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("episode URL has no episode number: {episode_id}").into())
}

fn episode_to_read(episode_id: &str) -> Result<EpisodeToRead, Box<dyn Error>> {
    let raw = episode_number_from_slug(episode_id)?;
    let sort_key = raw.parse::<f64>().unwrap_or_default();
    let page_url = Url::parse(BASE_URL)?.join(&format!("episodio/{episode_id}/"))?;

    Ok(EpisodeToRead {
        id: episode_id.to_string(),
        title: format!("Episódio {raw}"),
        number: EpisodeNumber { raw, sort_key },
        installment_number: Some("1".to_string()),
        language: Languages::BrazilianPortuguese,
        num_page_bookmarked: None,
        pages_url: vec![page_url],
        video_quality: None,
        video_source: Some("AnimesOnlineCC".to_string()),
    })
}

fn parse_episodes(html: &str, anime_id: &str) -> Result<Vec<Episode>, Box<dyn Error>> {
    let document = Html::parse_document(html);
    let mut episodes = document
        .select(&selector("ul.episodios .episodiotitle a"))
        .filter_map(|link| {
            let id = id_from_href(link.value().attr("href")?).ok()?;
            let number = episode_number_from_slug(&id).ok()?;
            Some(Episode {
                id: id.clone(),
                id_safe_for_download: id,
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
    episodes.dedup_by(|a, b| a.id == b.id);
    Ok(episodes)
}

fn list_of_episodes(episodes: &[Episode]) -> ListOfEpisodes {
    let episodes = episodes
        .iter()
        .map(|episode| EpisodeReader {
            id: episode.id.clone(),
            number: episode.episode_number.clone(),
            installment: episode.installment_number.clone().unwrap_or_else(|| "1".to_string()),
        })
        .collect();
    ListOfEpisodes {
        installments: SortedInstallments::new(vec![Installments {
            installment: "1".to_string(),
            kind: InstallmentKind::TvSeason,
            episodes: SortedEpisodes::new(episodes),
        }]),
    }
}

async fn fetch_episode_catalog(client: Client, anime_id: &str) -> Result<Vec<Episode>, Box<dyn Error>> {
    let url = format!("{BASE_URL}anime/{anime_id}/");
    let html = client.get(url).send().await?.error_for_status()?.text().await?;
    parse_episodes(&html, anime_id)
}

impl ProviderIdentity for AnimesOnline {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::AnimesOnline
    }
}

impl GetRawImage for AnimesOnline {
    fn get_raw_image(&self, url: &str) -> impl Future<Output = Result<Bytes, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let url = url.to_string();
        Box::pin(async move {
            let res = client.get(url).send().await?.error_for_status()?.bytes().await?;
            Ok(res)
        })
    }
}

impl DecodeBytesToImage for AnimesOnline {}

impl SearchAnimeById for AnimesOnline {
    fn get_anime_by_id(&self, anime_id: &str) -> impl Future<Output = Result<Anime, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let url = format!("{BASE_URL}anime/{anime_id}/");
        let anime_id = anime_id.to_string();
        Box::pin(async move {
            let html = client.get(url).send().await?.error_for_status()?.text().await?;
            parse_anime_details(&html, &anime_id)
        })
    }
}

impl SearchEpisodeById for AnimesOnline {
    fn search_episode(
        &self,
        episode_id: &str,
        _anime_id: &str,
    ) -> impl Future<Output = Result<EpisodeToRead, Box<dyn Error>>> + Send {
        let episode_id = episode_id.to_string();
        Box::pin(async move { episode_to_read(&episode_id) })
    }
}

impl GetEpisodePages for AnimesOnline {
    fn get_episode_pages_url_with_extension(
        &self,
        episode_id: &str,
        _anime_id: &str,
        _image_quality: ImageQuality,
    ) -> impl Future<Output = Result<Vec<EpisodePageUrl>, Box<dyn Error>>> + Send {
        let episode_id = episode_id.to_string();
        Box::pin(async move {
            Ok(episode_to_read(&episode_id)?
                .pages_url
                .into_iter()
                .map(|url| EpisodePageUrl {
                    url,
                    extension: "html".to_string(),
                })
                .collect())
        })
    }
}

impl HomePageAnimeProvider for AnimesOnline {
    fn get_popular_animes(&self) -> impl Future<Output = Result<Vec<PopularAnime>, Box<dyn Error>>> + Send {
        Box::pin(async move { self.enriched_popular().await })
    }

    fn get_recently_added_animes(&self) -> impl Future<Output = Result<Vec<RecentlyAddedAnime>, Box<dyn Error>>> + Send {
        Box::pin(async move {
            let (_, recent) = self.home_catalog().await?;
            Ok(recent)
        })
    }
}

impl FetchEpisodeBookmarked for AnimesOnline {
    fn fetch_episode_bookmarked(
        &self,
        episode: EpisodeBookmarked,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let client = self.client.clone();
        Box::pin(async move {
            let episodes = fetch_episode_catalog(client, &episode.anime_id).await?;
            let mut selected = episode_to_read(&episode.id)?;
            selected.num_page_bookmarked = episode.number_page_bookmarked;
            Ok((selected, list_of_episodes(&episodes)))
        })
    }
}

impl GoToReadEpisode for AnimesOnline {
    fn read_episode(
        &self,
        episode_id: &str,
        anime_id: &str,
    ) -> impl Future<Output = Result<(EpisodeToRead, ListOfEpisodes), Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let episode_id = episode_id.to_string();
        let anime_id = anime_id.to_string();
        Box::pin(async move {
            let episodes = fetch_episode_catalog(client, &anime_id).await?;
            Ok((episode_to_read(&episode_id)?, list_of_episodes(&episodes)))
        })
    }
}

impl AnimePageProvider for AnimesOnline {
    fn get_episodes(
        &self,
        anime_id: &str,
        filters: EpisodeFilters,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetEpisodesResponse, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let anime_id = anime_id.to_string();
        Box::pin(async move {
            let mut all_episodes = fetch_episode_catalog(client, &anime_id).await?;
            if matches!(filters.order, super::EpisodeOrderBy::Descending) {
                all_episodes.reverse();
            }
            let total = all_episodes.len() as u32;
            let from = pagination.index_to_slice_from().min(all_episodes.len());
            let to = pagination.to_index(all_episodes.len());
            let episodes = all_episodes[from..to].to_vec();
            Ok(GetEpisodesResponse {
                episodes,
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

impl SearchAnimePanel for AnimesOnline {}
impl ReaderPageProvider for AnimesOnline {}

#[derive(Default)]
pub struct AnimesOnlineFilterProvider {
    pub is_open: bool,
}

impl EventHandler for AnimesOnlineFilterProvider {
    fn handle_events(&mut self, _events: Events) {}
}

static STATE: () = ();

impl FiltersHandler for AnimesOnlineFilterProvider {
    type InnerState = ();

    fn toggle(&mut self) {
        self.is_open = !self.is_open;
    }

    fn is_open(&self) -> bool {
        self.is_open
    }

    fn get_state(&self) -> &Self::InnerState {
        &STATE
    }

    fn is_typing(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub struct AnimesOnlineFilterWidget;

impl StatefulWidgetFrame for AnimesOnlineFilterWidget {
    type State = AnimesOnlineFilterProvider;

    fn render(&mut self, _area: ratatui::layout::Rect, _frame: &mut ratatui::Frame<'_>, _state: &mut Self::State) {}
}
impl FiltersWidget for AnimesOnlineFilterWidget {
    type FilterState = AnimesOnlineFilterProvider;
}

impl SearchPageProvider for AnimesOnline {
    type FiltersHandler = AnimesOnlineFilterProvider;
    type InnerState = ();
    type Widget = AnimesOnlineFilterWidget;

    fn search_animes(
        &self,
        search_term: Option<SearchTerm>,
        _filters: Self::InnerState,
        pagination: Pagination,
    ) -> impl Future<Output = Result<GetAnimesResponse, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        Box::pin(async move {
            if let Some(term) = search_term {
                let mut url = Url::parse(BASE_URL)?;
                url.query_pairs_mut().append_pair("s", &term.to_string());
                let html = client.get(url).send().await?.error_for_status()?.text().await?;
                let all_animes = parse_search_results(&html)?;
                let total = all_animes.len() as u32;
                let from = pagination.index_to_slice_from().min(all_animes.len());
                let to = pagination.to_index(all_animes.len());
                Ok(GetAnimesResponse {
                    animes: all_animes[from..to].to_vec(),
                    total_animes: total,
                    next_page: to < total as usize,
                })
            } else {
                Ok(GetAnimesResponse {
                    animes: vec![],
                    total_animes: 0,
                    next_page: false,
                })
            }
        })
    }
}

impl FeedPageProvider for AnimesOnline {
    fn get_latest_episodes(&self, _anime_id: &str) -> impl Future<Output = Result<Vec<LatestEpisode>, Box<dyn Error>>> + Send {
        Box::pin(async { Ok(vec![]) })
    }

    fn find_anime_by_title(&self, title: &str) -> impl Future<Output = Result<Option<Anime>, Box<dyn Error>>> + Send {
        let client = self.client.clone();
        let title = title.to_string();
        Box::pin(async move {
            let mut url = Url::parse(BASE_URL)?;
            url.query_pairs_mut().append_pair("s", &title);
            let html = client.get(url).send().await?.error_for_status()?.text().await?;
            let Some(best) = best_title_match(&title, parse_search_results(&html)?) else {
                return Ok(None);
            };
            let details_url = format!("{BASE_URL}anime/{}/", best.id);
            let details = client.get(details_url).send().await?.error_for_status()?.text().await?;
            parse_anime_details(&details, &best.id).map(Some)
        })
    }
}

impl AnimeProvider for AnimesOnline {}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME_FIXTURE: &str = r#"
        <div id="dt-seasons">
          <article class="item se tvshows">
            <div class="poster"><a href="anime/cowboy-bebop/"><img src="covers/cowboy.jpg"></a></div>
            <div class="data"><h3><a href="anime/cowboy-bebop/">Cowboy Bebop Todos os Episodios Online</a></h3></div>
          </article>
        </div>
        <div id="dt-tvshows">
          <article class="item tvshows">
            <div class="poster"><a href="https://animesonlinecc.to/anime/frieren/"><img src="https://cdn.example/frieren.jpg"></a></div>
            <div class="data"><h3><a href="https://animesonlinecc.to/anime/frieren/">Sousou no Frieren</a></h3></div>
          </article>
        </div>
    "#;

    const DETAIL_FIXTURE: &str = r#"
        <div id="single">
          <div class="sheader">
            <div class="poster"><img src="covers/naruto.jpg"></div>
            <div class="data">
              <h1>Naruto Clássico Dublado Todos os Episodios Online</h1>
              <div class="sgeneros"><a>Ação</a><a>Dublado</a></div>
            </div>
          </div>
          <div class="wp-content"><p>Uma história sobre ninjas.</p></div>
          <ul class="episodios">
            <li>
              <div class="episodiotitle"><a href="https://animesonlinecc.to/episodio/naruto-classico-episodio-2/">Episodio 2</a></div>
            </li>
            <li>
              <div class="episodiotitle"><a href="https://animesonlinecc.to/episodio/naruto-classico-episodio-1/">Episodio 1</a></div>
            </li>
          </ul>
        </div>
    "#;

    #[test]
    fn parses_home_sections_and_resolves_relative_urls() {
        let (popular, recent) = parse_home_animes(HOME_FIXTURE).expect("valid home fixture");

        assert_eq!(1, popular.len());
        assert_eq!("cowboy-bebop", popular[0].id);
        assert_eq!("Cowboy Bebop", popular[0].title);
        assert_eq!("https://animesonlinecc.to/covers/cowboy.jpg", popular[0].cover_img_url);

        assert_eq!(1, recent.len());
        assert_eq!("frieren", recent[0].id);
        assert_eq!("Sousou no Frieren", recent[0].title);
    }

    #[test]
    fn provider_identity_is_stable() {
        assert_eq!(AnimeProviders::AnimesOnline, AnimesOnline::new().name());
    }

    #[test]
    fn parses_anime_metadata_and_unique_sorted_episodes() {
        let anime = parse_anime_details(DETAIL_FIXTURE, "naruto").expect("valid anime details");
        let episodes = parse_episodes(DETAIL_FIXTURE, "naruto").expect("valid episode list");

        assert_eq!("Naruto Clássico Dublado", anime.title);
        assert_eq!("Uma história sobre ninjas.", anime.description);
        assert_eq!("https://animesonlinecc.to/covers/naruto.jpg", anime.cover_img_url);
        assert_eq!(vec!["Ação", "Dublado"], anime.genres.iter().map(|genre| genre.title.as_str()).collect::<Vec<_>>());

        assert_eq!(2, episodes.len());
        assert_eq!("1", episodes[0].episode_number);
        assert_eq!("naruto-classico-episodio-1", episodes[0].id);
        assert_eq!("2", episodes[1].episode_number);
    }

    #[test]
    fn episode_playback_uses_the_real_episode_page() {
        let episode = episode_to_read("naruto-classico-episodio-12").expect("valid episode slug");

        assert_eq!(12.0, episode.number.sort_key);
        assert_eq!("12", episode.number.raw);
        assert_eq!(1, episode.pages_url.len());
        assert_eq!("https://animesonlinecc.to/episodio/naruto-classico-episodio-12/", episode.pages_url[0].as_str());
    }

    #[test]
    fn parses_search_results_with_normalized_titles_and_covers() {
        let results = parse_search_results(
            r#"
              <article class="item se tvshows">
                <div class="poster"><a href="/anime/fullmetal-alchemist/"><img src="/covers/fma.jpg"></a></div>
                <div class="data"><h3><a href="/anime/fullmetal-alchemist/">Fullmetal Alchemist Todos os Episodios Online</a></h3></div>
              </article>
            "#,
        )
        .expect("valid search results");

        assert_eq!(1, results.len());
        assert_eq!("fullmetal-alchemist", results[0].id);
        assert_eq!("Fullmetal Alchemist", results[0].title);
        assert_eq!("https://animesonlinecc.to/covers/fma.jpg", results[0].cover_img_url);
    }
}
