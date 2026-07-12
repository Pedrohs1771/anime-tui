use crate::backend::anime_provider::InstallmentKind;
use std::error::Error;
use std::fmt::{Display, Write};
use std::path::Path;

use chrono::NaiveDate;
use scraper::selectable::Selectable;
use scraper::{ElementRef, html};

use crate::backend::html_parser::scraper::AsSelector;
use crate::backend::html_parser::{HtmlElement, ParseHtml};
use crate::backend::anime_provider::{
    Author, EpisodePageUrl, EpisodeReader, Genres, GetAnimesResponse, Languages, ListOfEpisodes, Anime, AnimeStatus, PopularAnime,
    Rating, RecentlyAddedAnime, SearchAnime, SortedEpisodes, SortedInstallments, Installments,
};

#[derive(Debug)]
pub(super) struct PopularAnimeParseError {
    reason: String,
}

impl Display for PopularAnimeParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Failed to parse popular anime from weebcentral, more details about the error: {}", self.reason)
    }
}

impl<T: Into<String>> From<T> for PopularAnimeParseError {
    fn from(value: T) -> Self {
        let reason: String = value.into();
        Self { reason }
    }
}

impl Error for PopularAnimeParseError {}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct PopularAnimeItem {
    pub(super) id: String,
    pub(super) cover_url: String,
    pub(super) title: String,
    pub(super) latest_episode: Option<String>,
}

impl From<PopularAnimeItem> for PopularAnime {
    fn from(anime: PopularAnimeItem) -> Self {
        Self {
            id: anime.id,
            title: anime.title,
            genres: vec![],
            description: format!("Latest episode: {}", anime.latest_episode.unwrap_or_default()),
            status: None,
            cover_img_url: anime.cover_url,
        }
    }
}

/// How to scrape the popoular animes from weebcentral:
/// - The `section` which contains the animes is the first one
#[derive(Debug)]
pub(super) struct PopularAnimesWeebCentral {
    pub(super) animes: Vec<PopularAnimeItem>,
}

impl ParseHtml for PopularAnimeItem {
    type ParseError = PopularAnimeParseError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let div = html::Html::parse_fragment(html.as_str());

        let img = div.select(&"img".as_selector()).next().ok_or("No image found")?;

        let article = div
            .select(&"article".as_selector())
            .next()
            .ok_or("The tag article containing most info was not found")?;

        let cover_url = img.attr("src").ok_or("no source of image found")?.to_string();

        let page_url = article.select(&"a".as_selector()).next().ok_or("no tag containing page url found")?;
        let page_url = page_url.attr("href").ok_or("no href found")?;

        let title_selector = ".truncate".as_selector();

        let title = article.select(&title_selector).next().ok_or("no title was found")?.inner_html();

        let latest_episode = article.select(&"span".as_selector()).last().map(|tag| tag.inner_html());

        Ok(Self {
            id: extract_anime_id_from_url(page_url),
            cover_url,
            title,
            latest_episode,
        })
    }
}

impl ParseHtml for PopularAnimesWeebCentral {
    type ParseError = PopularAnimeParseError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let doc = html::Html::parse_document(html.as_str());
        let section_containing_animes_selector = ".md\\:grid-cols-3".as_selector();

        let mut animes: Vec<Result<PopularAnimeItem, <PopularAnimeItem as ParseHtml>::ParseError>> = vec![];

        let section_containing_animes = doc
            .select(&section_containing_animes_selector)
            .next()
            .ok_or("The section containing animes was not found")?;

        let animes_selector = "article.md\\:hidden".as_selector();

        for div in section_containing_animes.select(&animes_selector) {
            animes.push(PopularAnimeItem::parse_html(HtmlElement::new(div.html())));
        }

        Ok(Self {
            animes: animes.into_iter().flatten().collect(),
        })
    }
}

#[derive(Debug)]
pub(super) struct LatestAnimeError {
    reason: String,
}

impl Display for LatestAnimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Failed to parse latest anime from weebcentral, more details about the error: {}", self.reason)
    }
}

impl<T: Into<String>> From<T> for LatestAnimeError {
    fn from(value: T) -> Self {
        let reason: String = value.into();
        Self { reason }
    }
}

impl Error for LatestAnimeError {}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct LatestMangItem {
    pub(super) id: String,
    pub(super) cover_url: String,
    pub(super) title: String,
    pub(super) latest_episode: Option<String>,
}

impl From<LatestMangItem> for RecentlyAddedAnime {
    fn from(anime: LatestMangItem) -> Self {
        Self {
            id: anime.id,
            title: anime.title,
            description: anime.latest_episode.unwrap_or_default(),
            cover_img_url: anime.cover_url,
        }
    }
}

/// How to scrape the latest animes from weebcentral:
/// - The `section` which contains the animes is the second one
#[derive(Debug, Default)]
pub(super) struct LatestAnimes {
    pub(super) animes: Vec<LatestMangItem>,
}

impl ParseHtml for LatestMangItem {
    type ParseError = LatestAnimeError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let div = html::Html::parse_fragment(html.as_str());

        let img = div.select(&"img".as_selector()).next().ok_or("No image found")?;

        let article = div
            .select(&"article".as_selector())
            .next()
            .ok_or("The tag article containing most info was not found")?;

        let cover_url = img.attr("src").ok_or("no source of image found")?.to_string();

        let page_url = article.select(&"a".as_selector()).next().ok_or("no tag containing page url found")?;
        let page_url = page_url.attr("href").ok_or("no href found")?;

        let title_selector = ".truncate".as_selector();

        let title = article
            .select(&title_selector)
            .next()
            .ok_or("no title was found")?
            .inner_html()
            .trim()
            .to_string();

        let latest_episode = "span".as_selector();

        let latest_episode = article.select(&latest_episode).next().map(|tag| tag.inner_html());

        Ok(Self {
            id: extract_anime_id_from_url(page_url),
            cover_url,
            title,
            latest_episode,
        })
    }
}

impl ParseHtml for LatestAnimes {
    type ParseError = LatestAnimeError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let doc = html::Html::parse_document(html.as_str());
        let section_containing_animes_selector = ".cols-span-1 > section:nth-child(2)".as_selector();

        let mut animes: Vec<Result<LatestMangItem, <LatestMangItem as ParseHtml>::ParseError>> = vec![];

        let section_containing_animes = doc
            .select(&section_containing_animes_selector)
            .next()
            .ok_or("The section containing animes was not found")?;

        let animes_selector = "article".as_selector();

        for div in section_containing_animes.select(&animes_selector) {
            animes.push(LatestMangItem::parse_html(HtmlElement::new(div.html())));
        }

        Ok(Self {
            animes: animes.into_iter().flatten().collect(),
        })
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct WeebcentralStatus {
    pub(super) name: String,
}

impl From<WeebcentralStatus> for AnimeStatus {
    fn from(value: WeebcentralStatus) -> Self {
        match value.name.to_lowercase().as_str() {
            "ongoing" => AnimeStatus::Ongoing,
            _ => AnimeStatus::default(),
        }
    }
}
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct WeebcentralTag {
    pub(super) name: String,
}

impl From<WeebcentralTag> for Genres {
    fn from(value: WeebcentralTag) -> Self {
        let rating = match value.name.to_lowercase().as_str() {
            "ecchi" => Rating::Moderate,
            "adult" => Rating::Nsfw,
            _ => Rating::default(),
        };

        Genres::new(value.name, rating)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct AnimePageData {
    pub(super) id: String,
    pub(super) cover_url: String,
    pub(super) title: String,
    pub(super) description: Option<String>,
    pub(super) authors: Vec<String>,
    pub(super) tags: Vec<WeebcentralTag>,
    pub(super) status: WeebcentralStatus,
}

impl From<AnimePageData> for Anime {
    fn from(anime: AnimePageData) -> Self {
        let author = if anime.authors.is_empty() {
            None
        } else {
            Some(Author {
                id: "".to_string(),
                name: anime.authors.into_iter().fold(String::new(), |mut init, auth| {
                    let _ = write!(init, "{auth},");
                    init
                }),
            })
        };

        Self {
            id: anime.id.clone(),
            id_safe_for_download: anime.id,
            title: anime.title,
            genres: anime.tags.into_iter().map(Genres::from).collect(),
            description: anime.description.unwrap_or("No description".to_string()),
            status: anime.status.into(),
            cover_img_url: anime.cover_url,
            languages: vec![Languages::English],
            rating: "".to_string(),
            artist: None,
            author,
        }
    }
}

/// Extracts the id from the anime page
/// # Examples
/// https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/Tengoku-Daimakyou
/// returns : 01J76XYCT4JVR13RN6NT1480MD
pub(super) fn extract_anime_id_from_url(url: &str) -> String {
    let mut parts: Vec<&str> = url.split("/").collect();

    parts.reverse();

    parts.get(1).map(|id| id.to_string()).unwrap_or_default()
}

/// From a url replaces the last part after `/` with `full-episode-list`
/// # Examples
/// https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/Tengoku-Daimakyou
/// returns : https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/full-episode-list
pub(super) fn replace_last_segment_url(url: &str) -> String {
    let parts: Vec<&str> = url.rsplitn(2, '/').collect();
    if parts.len() > 1 {
        format!("{}/full-episode-list", parts[1])
    } else {
        url.to_string() // If there's no "/", return the original URL
    }
}

#[derive(Debug)]
pub(super) struct AnimePageError {
    reason: String,
}

impl Display for AnimePageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Failed to parse anime page from weebcentral, more details about the error: {}", self.reason)
    }
}

impl<T: Into<String>> From<T> for AnimePageError {
    fn from(value: T) -> Self {
        let reason: String = value.into();
        Self { reason }
    }
}

impl Error for AnimePageError {}

impl ParseHtml for AnimePageData {
    type ParseError = AnimePageError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let doc = html::Html::parse_document(html.as_str());
        let page_url_selector = r#"link[rel="canonical"]"#.as_selector();
        let page_url = doc
            .select(&page_url_selector)
            .next()
            .ok_or("Page url tag was not found")?
            .attr("href")
            .ok_or("No href found for link")?
            .to_string();

        let cover_url = doc.select(&"picture > source".as_selector()).next().ok_or("No cover tag was found")?;
        let cover_url = cover_url
            .attr("srcset")
            .ok_or("No attribute which contains cover url was found")?
            .to_string();

        let title = doc.select(&"h1".as_selector()).next().ok_or("No title was found")?.inner_html();

        let description = doc
            .select(&"p.whitespace-pre-wrap.break-words".as_selector())
            .next()
            .map(|el| el.inner_html());

        let binding = "li".as_selector();

        let more_data_list = doc
            .select(&"ul.flex.flex-col.gap-4".as_selector())
            .next()
            .ok_or("section which contains authors was not found")?
            .select(&binding);

        let mut authors: Vec<String> = vec![];
        let mut tags: Vec<WeebcentralTag> = vec![];
        let mut status = WeebcentralStatus::default();

        let selector = "span > a".as_selector();
        for list_item in more_data_list {
            let which_type = list_item
                .select(&"strong".as_selector())
                .next()
                .map(|el| el.inner_html())
                .unwrap_or_default();

            let which_type = which_type.trim();

            if which_type == "Author(s):" {
                list_item.select(&selector).for_each(|a| authors.push(a.inner_html()));
            } else if which_type == "Status:" {
                status = WeebcentralStatus {
                    name: list_item.select(&"a".as_selector()).next().ok_or("status was not found")?.inner_html(),
                };
            } else if which_type == "Tags(s):" {
                list_item.select(&selector).for_each(|a| {
                    tags.push(WeebcentralTag {
                        name: a.inner_html(),
                    })
                });
            }
        }

        Ok(Self {
            id: extract_anime_id_from_url(&page_url),
            cover_url,
            title,
            description,
            authors,
            status,
            tags,
        })
    }
}

#[derive(Debug)]
pub(super) struct EpisodesError {
    reason: String,
}

impl Display for EpisodesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Failed to parse episode list from weebcentral, more details about the error: {}", self.reason)
    }
}

impl<T: Into<String>> From<T> for EpisodesError {
    fn from(value: T) -> Self {
        let reason: String = value.into();
        Self { reason }
    }
}

impl Error for EpisodesError {}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct WeebcentralEpisode {
    pub(super) id: String,
    pub(super) number: String,
    pub(super) datetime: NaiveDate,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct WeebcentralEpisodes {
    pub(super) episodes: Vec<WeebcentralEpisode>,
}

fn parse_episode_from_tag(a: ElementRef<'_>) -> Result<WeebcentralEpisode, EpisodesError> {
    let page_url = a.attr("href").ok_or("No href found")?.to_string();
    let id = page_url.split("/").last().ok_or("No episode id found")?.to_string();

    let span_with_episode = a
        .select(&"span.grow.flex.items-center.gap-2".as_selector())
        .next()
        .ok_or("No tag which contains chap number found")?;

    let episode = span_with_episode
        .select(&"span".as_selector())
        .next()
        .ok_or("No tag with episode title")?;

    let number = episode.inner_html();
    let number = number.split(" ").last().ok_or("No number found")?;

    let datetime = a.select(&"time".as_selector()).next().ok_or("No datetime found")?;
    let datetime = datetime.attr("datetime").ok_or("No datetime attribute found")?.to_string();

    let episode: WeebcentralEpisode = WeebcentralEpisode {
        id,
        number: number.to_string(),
        datetime: chrono::DateTime::parse_from_rfc3339(&datetime).unwrap_or_default().date_naive(),
    };
    Ok(episode)
}

impl ParseHtml for WeebcentralEpisodes {
    type ParseError = EpisodesError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let doc = html::Html::parse_document(html.as_str());
        let episode_selector = "div > a".as_selector();

        let mut episodes: Vec<Result<WeebcentralEpisode, EpisodesError>> = vec![];

        for a in doc.select(&episode_selector) {
            episodes.push(parse_episode_from_tag(a));
        }

        Ok(Self {
            episodes: episodes.into_iter().flatten().collect(),
        })
    }
}

#[derive(Debug)]
pub(super) struct EpisodePagesError {
    reason: String,
}

impl Display for EpisodePagesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Failed to parse episode list from weebcentral, more details about the error: {}", self.reason)
    }
}

impl<T: Into<String>> From<T> for EpisodePagesError {
    fn from(value: T) -> Self {
        let reason: String = value.into();
        Self { reason }
    }
}

impl Error for EpisodePagesError {}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct WeebcentralPage {
    pub(super) url: String,
    pub(super) extension: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct EpisodePagesLinks {
    pub(super) pages: Vec<WeebcentralPage>,
}

impl From<WeebcentralPage> for EpisodePageUrl {
    fn from(value: WeebcentralPage) -> Self {
        Self {
            url: value.url.parse().unwrap(),
            extension: value.extension,
        }
    }
}

impl ParseHtml for EpisodePagesLinks {
    type ParseError = EpisodePagesError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let section = html::Html::parse_fragment(html.as_str());

        let mut pages: Vec<WeebcentralPage> = vec![];

        for img in section.select(&"img".as_selector()) {
            let src = img.attr("src").map(|src| src.to_string());
            if let Some(sr) = src {
                /// Safe unwrapping because the src is always a valid url and thus has a extension
                let extension = Path::new(&sr).extension().unwrap().to_str().unwrap().to_string();
                pages.push(WeebcentralPage { url: sr, extension });
            }
        }

        Ok(Self { pages })
    }
}

/// Weeb central does not provide installment of animes so they are all grouped in the `none` installment
impl From<WeebcentralEpisodes> for ListOfEpisodes {
    fn from(value: WeebcentralEpisodes) -> Self {
        let episodes: Vec<EpisodeReader> = value
            .episodes
            .into_iter()
            .map(|chap| EpisodeReader {
                id: chap.id,
                number: chap.number,
                installment: "none".to_string(),
            })
            .collect();

        Self {
            installments: SortedInstallments::new(vec![Installments { kind: InstallmentKind::TvSeason,
                installment: "none".to_string(),
                episodes: SortedEpisodes::new(episodes),
            }]),
        }
    }
}

#[derive(Debug)]
pub(super) struct EpisodePageDataError {
    reason: String,
}

impl Display for EpisodePageDataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Failed to parse episode page from weebcentral, more details about the error: {}", self.reason)
    }
}

impl<T: Into<String>> From<T> for EpisodePageDataError {
    fn from(value: T) -> Self {
        let reason: String = value.into();
        Self { reason }
    }
}

impl Error for EpisodePageDataError {}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct EpisodePageData {
    pub(super) number: String,
}

impl ParseHtml for EpisodePageData {
    type ParseError = EpisodePageDataError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let html = html::Html::parse_document(html.as_str());
        let number = html
            .select(&"#nav-top > div:nth-child(1) > div:nth-child(1) > button:nth-child(2)".as_selector())
            .next()
            .ok_or("Button with episode number was not found")?;

        let number = number
            .select(&"span".as_selector())
            .next()
            .ok_or("No span containing episode number was found")?
            .inner_html();

        let number = number.split(" ").last().ok_or("No number found")?;

        Ok(Self {
            number: number.to_string(),
        })
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct SearchPageItem {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) cover_url: String,
    pub(super) status: WeebcentralStatus,
    pub(super) authors: Vec<String>,
    pub(super) tags: Vec<WeebcentralTag>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct SearchPageAnimes {
    pub(super) animes: Vec<SearchPageItem>,
    /// Indicated wether or not more animes can be fetched
    pub(super) more_result: bool,
}

#[derive(Debug)]
pub(super) struct SearchPageError {
    reason: String,
}

impl Display for SearchPageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Failed to parse search page from weebcentral, more details about the error: {}", self.reason)
    }
}

impl<T: Into<String>> From<T> for SearchPageError {
    fn from(value: T) -> Self {
        let reason: String = value.into();
        Self { reason }
    }
}

impl Error for SearchPageError {}

impl ParseHtml for SearchPageItem {
    type ParseError = SearchPageError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let article = html::Html::parse_fragment(html.as_str());

        let a_selector = "span.tooltip.tooltip-bottom a".as_selector();

        let anime_url = article
            .select(&a_selector)
            .next()
            .ok_or(format!("No a tag containing id was found in {}", html.as_str()))?
            .attr("href")
            .ok_or("No href found")?;

        let img_selector = "source".as_selector();

        let cover_url = article
            .select(&img_selector)
            .next()
            .ok_or("No cover url tag found")?
            .attr("srcset")
            .ok_or("No srcset attribute found")?
            .to_string();

        let title_selector = ".line-clamp-1".as_selector();

        let title = article.select(&title_selector).next().ok_or("No title found")?.inner_html();

        let authors_selector =
            "article.bg-base-300:nth-child(1) > section:nth-child(2) > div:nth-child(5) > span > a".as_selector();

        let authors = article.select(&authors_selector).map(|a| a.inner_html().trim().to_string()).collect();

        let status_selector =
            "article.bg-base-300:nth-child(1) > section:nth-child(2) > div:nth-child(3) > span:nth-child(2)".as_selector();

        let status = WeebcentralStatus {
            name: article.select(&status_selector).next().ok_or("No status tag found")?.inner_html(),
        };

        let tags_selector = "article.bg-base-300:nth-child(1) > section:nth-child(2) > div:nth-child(6) > span".as_selector();

        let tags = article
            .select(&tags_selector)
            .map(|tag| WeebcentralTag {
                name: tag.inner_html().replace(",", ""),
            })
            .collect();

        Ok(Self {
            cover_url,
            id: extract_anime_id_from_url(anime_url),
            title,
            authors,
            status,
            tags,
        })
    }
}

impl ParseHtml for SearchPageAnimes {
    type ParseError = SearchPageError;

    fn parse_html(html: HtmlElement) -> Result<Self, Self::ParseError> {
        let doc = html::Html::parse_fragment(html.as_str());
        let article_selector = "article.bg-base-300".as_selector();
        let more_animes_button = "button.col-span-2".as_selector();

        let mut animes: Vec<Result<SearchPageItem, <SearchPageItem as ParseHtml>::ParseError>> = vec![];

        for article in doc.select(&article_selector) {
            animes.push(SearchPageItem::parse_html(HtmlElement::new(article.html())).inspect_err(|e| println!("{e}")));
        }

        let more_result = doc.select(&more_animes_button).next().is_some();

        Ok(Self {
            animes: animes.into_iter().flatten().take(24).collect(),
            more_result,
        })
    }
}

/// Weebcentral does not provide the description of the anime and the artist
impl From<SearchPageItem> for SearchAnime {
    fn from(anime: SearchPageItem) -> Self {
        Self {
            id: anime.id,
            title: anime.title,
            genres: anime.tags.into_iter().map(Genres::from).collect(),
            description: None,
            status: Some(anime.status.into()),
            cover_img_url: anime.cover_url,
            languages: vec![Languages::English],
            artist: None,
            author: None,
        }
    }
}

/// There is no way of knowing the total animes of the search
impl From<SearchPageAnimes> for GetAnimesResponse {
    fn from(value: SearchPageAnimes) -> Self {
        let amount_animes = value.animes.len();
        Self {
            animes: value.animes.into_iter().map(SearchAnime::from).collect(),
            /// Since v0.7.0 weebcentral does not provide the total animes and the pagination
            /// implementation requires it so that it knows it can query more animes, so for now we
            /// put a ver large number as total animes
            total_animes: if value.more_result { 1000000 } else { amount_animes as u32 },
            next_page: value.more_result,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::backend::html_parser::{HtmlElement, ParseHtml};

    /// Obtained via: curl https://weebcentral.com/
    /// Due to https://github.com/josueBarretogit/anime-tui/issues/163 this one is outdated
    static HOME_PAGE_DOC: &str = include_str!("../../../../data_test/weebcentral/home_page.txt");

    /// Obtained via: curl https://weebcentral.com/
    /// Due to https://github.com/josueBarretogit/anime-tui/issues/163 the logic had to be changed
    static HOME_PAGE_DOC_V2: &str = include_str!("../../../../data_test/weebcentral/home_page_v2.txt");

    /// Obtained via: curl https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/Tengoku-Daimakyou
    static ANIME_PAGE_DOC: &str = include_str!("../../../../data_test/weebcentral/anime_page.txt");

    /// Obtained via: curl https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/full-episode-list
    static EPISODE_LIST: &str = include_str!("../../../../data_test/weebcentral/full_episodes.txt");

    /// Obtained via: curl https://weebcentral.com/episodes/01JJB9BP43FHYCHAAZDVXKPSEW/images?is_prev=False&current_page=1&reading_style=long_strip
    static EPISODE_PAGE_IMAGES_LIST: &str = include_str!("../../../../data_test/weebcentral/episode_page_images.txt");

    /// Obtained via: curl https://weebcentral.com/search/data?limit=32&offset=0&sort=Best%20Match&order=Descending&official=Any&anime=Any&adult=Any&display_mode=Full%20Display
    static SEARCH_PAGE_DOC: &str = include_str!("../../../../data_test/weebcentral/search_page_paginated.txt");
    static SEARCH_PAGE_DOC_NOT_PAGINATED: &str = include_str!("../../../../data_test/weebcentral/search_page_no_more_result.txt");

    #[test]
    fn popular_anime_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = HOME_PAGE_DOC_V2;

        let expected: PopularAnimeItem = PopularAnimeItem {
            id: "01J76XYCMB1GPHFV1SCDE4KHB2".to_string(),
            cover_url: "https://temp.compsci88.com/cover/fallback/01J76XYCMB1GPHFV1SCDE4KHB2.jpg".to_string(),
            title: "Martial Peak".to_string(),
            latest_episode: Some("Episode 3835".to_string()),
        };

        let result = PopularAnimesWeebCentral::parse_html(HtmlElement::new(html))?;

        assert!(result.animes.len() > 1);

        let anime = result.animes.iter().find(|man| man.id == expected.id).unwrap();

        assert_eq!(expected, *anime);

        Ok(())
    }

    #[test]
    fn latest_anime_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = HOME_PAGE_DOC_V2;

        let expected: LatestMangItem = LatestMangItem {
            id: "01JJ89VG5KD6FFA5S0NHHZCC9C".to_string(),
            cover_url: "https://temp.compsci88.com/cover/fallback/01JJ89VG5KD6FFA5S0NHHZCC9C.jpg".to_string(),
            title: "Mr. Magic Man".to_string(),
            latest_episode: Some("Episode 93".to_string()),
        };
        let result = LatestAnimes::parse_html(HtmlElement::new(html))?;

        assert!(result.animes.len() > 1);

        let anime = result
            .animes
            .iter()
            .find(|man| man.id == expected.id)
            .ok_or("Expected latest anime was not found")?;

        assert_eq!(expected, *anime);

        Ok(())
    }

    #[test]
    fn it_extract_anime_id_from_url() {
        let url = "https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/Tengoku-Daimakyou";
        assert_eq!("01J76XYCT4JVR13RN6NT1480MD", extract_anime_id_from_url(url));

        let url = "https://weebcentral.com/series/01J76XYHHK0E7Y3JP4ZWKVVN5Q/Anata-tachi-Soredemo-Sensei-Desu-ka";
        assert_eq!("01J76XYHHK0E7Y3JP4ZWKVVN5Q", extract_anime_id_from_url(url));
    }

    #[test]
    fn it_extracts_id_from_episode_url() {
        let url = "https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/Tengoku-Daimakyou";
        assert_eq!("01J76XYCT4JVR13RN6NT1480MD", extract_anime_id_from_url(url));

        let url = "https://weebcentral.com/series/01J76XYHHK0E7Y3JP4ZWKVVN5Q/Anata-tachi-Soredemo-Sensei-Desu-ka";
        assert_eq!("01J76XYHHK0E7Y3JP4ZWKVVN5Q", extract_anime_id_from_url(url));
    }

    #[test]
    fn it_replaces_title_with_full_episode_list() {
        let url = "https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/Tengoku-Daimakyou";
        assert_eq!("https://weebcentral.com/series/01J76XYCT4JVR13RN6NT1480MD/full-episode-list", replace_last_segment_url(url));

        let url = "https://weebcentral.com/series/01J76XYHHK0E7Y3JP4ZWKVVN5Q/Anata-tachi-Soredemo-Sensei-Desu-ka";
        assert_eq!("https://weebcentral.com/series/01J76XYHHK0E7Y3JP4ZWKVVN5Q/full-episode-list", replace_last_segment_url(url));
    }

    #[test]
    fn anime_page_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = ANIME_PAGE_DOC;

        let description = r#"The story is set in two distinct worlds. Tokio lives with other children inside a world surrounded by a beautiful wall, but one day he receives a message that reads, "Do you want to go outside?" Meanwhile, a boy named Maru travels with an older woman, eking out a meager existence in a ruined world as they search for "paradise.""#.to_string();

        let tags = vec![
            WeebcentralTag {
                name: "Adventure".to_string(),
            },
            WeebcentralTag {
                name: "Mystery".to_string(),
            },
            WeebcentralTag {
                name: "Romance".to_string(),
            },
            WeebcentralTag {
                name: "Sci-fi".to_string(),
            },
            WeebcentralTag {
                name: "Seinen".to_string(),
            },
            WeebcentralTag {
                name: "Tragedy".to_string(),
            },
        ];

        let expected: AnimePageData = AnimePageData {
            id: "01J76XYCT4JVR13RN6NT1480MD".to_string(),
            cover_url: "https://temp.compsci88.com/cover/normal/01J76XYCT4JVR13RN6NT1480MD.webp".to_string(),
            title: "Heavenly Delusion".to_string(),
            description: Some(description),
            authors: vec!["ISHIGURO Masakazu".to_string()],
            tags,
            status: super::WeebcentralStatus {
                name: "Ongoing".to_string(),
            },
        };

        let result = AnimePageData::parse_html(HtmlElement::new(html))?;

        assert_eq!(expected, result);

        Ok(())
    }

    #[test]
    fn list_of_episodes_if_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = EPISODE_LIST;

        let expected: WeebcentralEpisode = WeebcentralEpisode {
            id: "01JQ5N6QKKBWVX427RT44K14WV".to_string(),
            number: "71".to_string(),
            datetime: chrono::DateTime::parse_from_rfc3339("2025-03-25T03:23:13.393Z")
                .unwrap_or_default()
                .date_naive(),
        };

        let result = WeebcentralEpisodes::parse_html(HtmlElement::new(html))?;
        assert!(result.episodes.len() > 70);

        let chap = result.episodes.iter().find(|chap| chap.id == expected.id).unwrap();

        assert_eq!(expected, *chap);

        Ok(())
    }

    #[test]
    fn episode_pages_are_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = EPISODE_PAGE_IMAGES_LIST;

        let expected = WeebcentralPage {
            url: "https://scans.lastation.us/anime/Tengoku-Daimakyou/0070-001.png".to_string(),
            extension: "png".to_string(),
        };

        let result = EpisodePagesLinks::parse_html(HtmlElement::new(html))?;

        assert!(!result.pages.is_empty());

        let page = result.pages.iter().find(|page| page.url == expected.url).unwrap();

        assert_eq!(expected, *page);

        Ok(())
    }

    #[test]
    fn search_page_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = SEARCH_PAGE_DOC;
        let html2 = SEARCH_PAGE_DOC_NOT_PAGINATED;

        let tags = vec![
            WeebcentralTag {
                name: "Comedy".to_string(),
            },
            WeebcentralTag {
                name: "Drama".to_string(),
            },
            WeebcentralTag {
                name: "Fantasy".to_string(),
            },
            WeebcentralTag {
                name: "Romance".to_string(),
            },
        ];

        let expected: SearchPageItem = SearchPageItem {
            id: "01J76XY7E2VCSR0ZCC21KGXS1K".to_string(),
            cover_url: "https://temp.compsci88.com/cover/normal/01J76XY7E2VCSR0ZCC21KGXS1K.webp".to_string(),
            title: "Kobato.".to_string(),
            status: WeebcentralStatus {
                name: "Complete".to_string(),
            },
            authors: vec!["APAPA Mokona".to_string(), "CLAMP".to_string(), "OHKAWA Ageha".to_string()],
            tags,
        };

        let result = SearchPageAnimes::parse_html(HtmlElement::new(html))?;
        let result2 = SearchPageAnimes::parse_html(HtmlElement::new(html2))?;

        assert!(result.more_result);
        assert!(!result.animes.is_empty());

        let page = result.animes.iter().find(|page| page.id == expected.id).unwrap();

        assert_eq!(expected, *page);

        assert!(!result2.more_result);

        Ok(())
    }
}
