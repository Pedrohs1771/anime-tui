//! HTML scraping and response models for the AnimePill provider.
//!
//! This module contains small data structures representing pieces of
//! information scraped from AnimePill (popular items, latest items,
//! anime detail pages, episode lists, episode pages and search results)
//! and a set of focused parsers that extract those structures from
//! previously-fetched HTML using the generic `HtmlParser` trait.
//!
//! The parsers here do not perform any network I/O; they only traverse
//! the provided DOM and normalize it into strongly-typed, testable
//! Rust structures that can later be converted into the app's public
//! types (e.g., `Anime`, `ListOfEpisodes`, etc.).
//!
//! Each parser:
//! - Targets one page/section
//! - Uses CSS selectors tailored to AnimePill's markup
//! - Returns a small DTO-like struct with exactly the data needed
//! - Fails gracefully by skipping invalid entries and returning errors with helpful messages when required fields are missing
//!
//! See the tests at the bottom of the file for examples of expected
//! HTML inputs and parsed outputs.
use crate::backend::anime_provider::InstallmentKind;
use std::error::Error;
use std::fmt::Display;
use std::path::Path;

use anime_tui::make_error_ty;
use regex::Regex;
use reqwest::Url;

use crate::backend::html_parser::{HtmlElement, HtmlParser};
use crate::backend::anime_provider::{
    EpisodePageUrl, EpisodeReader, Genres, ListOfEpisodes, AnimeStatus, Rating, SortedEpisodes, SortedInstallments, Installments,
};

make_error_ty!(PopularAnimeParseError, "Failed to parse popular anime from AnimePill, more details about the error: {}");
make_error_ty!(LatestAnimeError, "Failed to parse latest anime from AnimePill, more details about the error: {}");
make_error_ty!(AnimePageError, "Failed to parse anime page from AnimePill, more details about the error: {}");
make_error_ty!(EpisodesError, "Failed to parse episode list from AnimePill, more details about the error: {}");
make_error_ty!(EpisodePagesError, "Failed to parse episode list from AnimePill, more details about the error: {}");
make_error_ty!(EpisodePageDataError, "Failed to parse episode page from AnimePill, more details about the error: {}");
make_error_ty!(SearchPageError, "Failed to parse search page from AnimePill, more details about the error: {}");

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct PopularAnimeItem {
    pub(super) id: String,
    pub(super) page_url: String,
    pub(super) cover_url: String,
    pub(super) title: String,
    pub(super) latest_episode: Option<String>,
}

/// How to scrape the popoular animes from AnimePill:
#[derive(Debug)]
pub(super) struct PopularAnimesAnimePill<T: HtmlParser> {
    parser: T,
}

impl<T: HtmlParser> PopularAnimesAnimePill<T> {
    /// Creates a new parser instance to scrape the "Popular" section from
    /// AnimePill's home page.
    pub(super) fn new(parser: T) -> Self {
        Self { parser }
    }

    /// Extracts one `PopularAnimeItem` from the given container `div`.
    fn parse_popular_anime(&self, div: &HtmlElement) -> Result<PopularAnimeItem, PopularAnimeParseError> {
        let a_tags = self.parser.get_matching_elements_from(div, "a");

        let img = a_tags
            .first()
            .and_then(|a| self.parser.get_element_from(a, "img"))
            .and_then(|img| self.parser.get_element_attr(&img, "data-src"))
            .ok_or("img source not found")?;

        let episode_number = a_tags.get(1).ok_or("Episode number not found")?;

        let episode_number = self.parser.get_element_from(episode_number, "div").ok_or("element not found")?;
        let episode_number = self.parser.get_inner_text(&episode_number);

        let title_and_id = a_tags.last().ok_or("Title not found")?;

        let title = self.parser.get_element_from(title_and_id, "div").ok_or("title not found")?;
        let title = self.parser.get_inner_text(&title);

        let page_url = self
            .parser
            .get_element_attr(title_and_id, "href")
            .ok_or("a tag containing id was not found")?;

        let id = page_url.split("/").nth(2).ok_or("id wasnt succesfully extracted")?;

        Ok(PopularAnimeItem {
            id: id.to_string(),
            page_url: page_url.replacen("/", "", 1),
            title,
            cover_url: img,
            latest_episode: Some(episode_number),
        })
    }

    /// Scrapes the list of popular animes found on the home page.
    pub fn scrape_popular_animes(self) -> Result<Vec<PopularAnimeItem>, PopularAnimeParseError> {
        let selector_popular_animes = ".featured-grid > div";

        let mut res = vec![];

        let div_containing_animes = self.parser.get_matching_elements(selector_popular_animes);

        for el in div_containing_animes.iter() {
            if let Ok(parsed) = self.parse_popular_anime(el) {
                res.push(parsed);
            }
        }

        Ok(res)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct LatestMangItem {
    pub(super) id: String,
    pub(super) page_url: String,
    pub(super) cover_url: String,
    pub(super) title: String,
    pub(super) latest_episode: Option<String>,
}

/// How to scrape the latest animes from AnimePill:
#[derive(Debug, Default)]
pub(super) struct LatestAnimes<T: HtmlParser> {
    parser: T,
}

impl<T: HtmlParser> LatestAnimes<T> {
    /// Creates a new parser instance to scrape the "Latest" section from
    /// AnimePill's home page.
    pub(super) fn new(parser: T) -> Self {
        Self { parser }
    }

    /// Extracts one `LatestMangItem` from the given container `div`.
    fn parse_latest_anime(&self, div: &HtmlElement) -> Result<LatestMangItem, LatestAnimeError> {
        let a_containing_latest_episode = self
            .parser
            .get_element_from(div, "a > div:nth-of-type(1)")
            .map(|el| self.parser.get_inner_text(&el));

        let img = self
            .parser
            .get_element_from(div, "img")
            .and_then(|el| self.parser.get_element_attr(&el, "data-src"))
            .ok_or("img src was not found")?;

        let a_containing_title_and_id = self
            .parser
            .get_element_from(div, ".px-1 > a:nth-of-type(2)")
            .ok_or("title was not found")?;

        let title = self
            .parser
            .get_element_from(&a_containing_title_and_id, "div")
            .ok_or("no title was found")?;

        let title = self.parser.get_inner_text(&title);

        let page_url = self.parser.get_element_attr(&a_containing_title_and_id, "href").ok_or("no id found")?;

        let id = page_url.split("/").nth(2).ok_or("failed to parse id")?;

        Ok(LatestMangItem {
            id: id.to_string(),
            page_url: page_url.replacen("/", "", 1),
            title,
            cover_url: img,
            latest_episode: a_containing_latest_episode,
        })
    }

    /// Scrapes at most the first five items from the latest updates list.
    pub(super) fn scrape_latest_animes(self) -> Result<Vec<LatestMangItem>, LatestAnimeError> {
        let selector_popular_animes = "div.col-span-4:nth-child(1) > div:nth-child(2) > div";

        let mut res = vec![];

        let div_containing_animes = self.parser.get_matching_elements(selector_popular_animes);

        for el in div_containing_animes.iter().take(5) {
            if let Ok(parsed) = self.parse_latest_anime(el) {
                res.push(parsed);
            }
        }

        Ok(res)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct AnimePillStatus {
    pub(super) name: String,
}

impl Default for AnimePillStatus {
    fn default() -> Self {
        Self {
            name: "publishing".to_string(),
        }
    }
}

impl From<AnimePillStatus> for AnimeStatus {
    /// Maps AnimePill status names to the app-wide `AnimeStatus` enum.
    fn from(value: AnimePillStatus) -> Self {
        match value.name.to_lowercase().as_str() {
            "ongoing" | "publishing" => AnimeStatus::Ongoing,
            "finished" => AnimeStatus::Completed,
            "on hiatus" => AnimeStatus::Hiatus,
            "discontinued" => AnimeStatus::Cancelled,
            _ => AnimeStatus::default(),
        }
    }
}
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct AnimePillTag {
    pub(super) name: String,
}

impl From<AnimePillTag> for Genres {
    /// Converts a AnimePill tag into a `Genres` value and infers a content
    /// rating for specific tags where applicable.
    fn from(value: AnimePillTag) -> Self {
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
    pub(super) cover_url: String,
    pub(super) title: String,
    pub(super) description: Option<String>,
    pub(super) tags: Vec<AnimePillTag>,
    pub(super) status: AnimePillStatus,
}

pub(super) struct AnimePageDataParser<T: HtmlParser> {
    scraper: T,
}

impl<T: HtmlParser> AnimePageDataParser<T> {
    /// Creates a new parser for a AnimePill anime detail page.
    pub(super) fn new(scraper: T) -> Self {
        Self { scraper }
    }

    /// Scrapes the anime detail page for basic metadata: cover, title,
    /// optional description, tags and status.
    pub(super) fn scrape_anime_page(self) -> Result<AnimePageData, AnimePageError> {
        let main_page_selector = ".sm\\:flex-row";

        let main_content = self.scraper.get_element(main_page_selector).ok_or("main content not found")?;

        let img = self
            .scraper
            .get_element_from(&main_content, "img")
            .and_then(|img| self.scraper.get_element_attr(&img, "data-src"))
            .ok_or("img src not found")?;

        let title = self.scraper.get_element_from(&main_content, "h1").ok_or("no title was found")?;

        let title = self.scraper.get_inner_text(&title);

        let description = self
            .scraper
            .get_element_from(&main_content, "p")
            .map(|el| self.scraper.get_inner_text(&el));

        let status = self
            .scraper
            .get_element_from(&main_content, "div.grid:nth-child(3) > div:nth-child(2) > div:nth-child(2)")
            .ok_or("No status was found")?;

        let status = self.scraper.get_inner_text(&status);

        let genres: Vec<AnimePillTag> = self
            .scraper
            .get_matching_elements_from(&main_content, "a.text-sm")
            .iter()
            .map(|a| AnimePillTag {
                name: self.scraper.get_inner_text(a),
            })
            .collect();

        Ok(AnimePageData {
            cover_url: img,
            title,
            description,
            status: AnimePillStatus { name: status },
            tags: genres,
        })
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct AnimePillEpisodeListItem {
    pub(super) id: String,
    pub(super) full_url: String,
    pub(super) number: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct AnimePillEpisodes {
    pub(super) episodes: Vec<AnimePillEpisodeListItem>,
}

#[derive(Debug)]
pub(super) struct AnimePillEpisodesParser<T: HtmlParser> {
    scraper: T,
}

impl<T: HtmlParser> AnimePillEpisodesParser<T> {
    /// Creates a new parser for the list of episode links on a anime page.
    pub(super) fn new(scraper: T) -> Self {
        Self { scraper }
    }

    /// Scrapes the episode list section, extracting id, full URL and number
    /// for each episode.
    pub(super) fn scrape_list_of_episodes(self) -> Result<AnimePillEpisodes, EpisodesError> {
        let episodes_selector = "a.border";

        let scrape_a = |a: &HtmlElement| -> Option<AnimePillEpisodeListItem> {
            let url = self.scraper.get_element_attr(a, "href")?;
            let id = url.split("/").nth(2)?.split("-").last()?;

            Some(AnimePillEpisodeListItem {
                id: id.to_string(),
                full_url: url.replacen("/", "", 1),
                number: self.scraper.get_inner_text(a).split(" ").nth(1)?.to_string(),
            })
        };

        let episodes: Vec<AnimePillEpisodeListItem> = self
            .scraper
            .get_matching_elements(episodes_selector)
            .iter()
            .filter_map(scrape_a)
            .collect();

        Ok(AnimePillEpisodes { episodes })
    }
}

/// Anime pill central does not provide installment of animes so they are all grouped in the `none` installment
impl From<AnimePillEpisodes> for ListOfEpisodes {
    /// Groups all episodes into a synthetic single installment named "none" and
    /// converts them to the app's `ListOfEpisodes` representation.
    fn from(value: AnimePillEpisodes) -> Self {
        let episodes: Vec<EpisodeReader> = value
            .episodes
            .into_iter()
            .map(|chap| EpisodeReader {
                id: chap.full_url,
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

#[derive(Debug, Default, PartialEq)]
pub(super) struct EpisodePageData {
    pub(super) anime_title: String,
    pub(super) number: f64,
    pub(super) pages_url: Vec<Url>,
}

#[derive(Debug)]
pub(super) struct EpisodePageDataParser<T: HtmlParser> {
    scraper: T,
}

impl<T: HtmlParser> EpisodePageDataParser<T> {
    /// Creates a new parser for a AnimePill episode reader page.
    pub(super) fn new(scraper: T) -> Self {
        Self { scraper }
    }

    /// Scrapes one episode reader page: extracts the full displayed title,
    /// the parsed numeric episode number and the list of image page URLs.
    pub(super) fn scrape_page(self) -> Result<EpisodePageData, EpisodePageDataError> {
        let pages_selector = ".js-page";

        let title = self
            .scraper
            .get_element("h1")
            .map(|h1| self.scraper.get_inner_text(&h1))
            .unwrap_or("No title".to_string());
        let regex_find_number = Regex::new(r"\d+(\.\d+)?").unwrap();

        let number = regex_find_number
            .find(&title)
            .and_then(|mat| mat.as_str().parse::<f64>().ok())
            .unwrap_or_default();

        let pages_url: Vec<Url> = self
            .scraper
            .get_matching_elements(pages_selector)
            .iter()
            .filter_map(|img| self.scraper.get_element_attr(img, "data-src").and_then(|url| Url::parse(&url).ok()))
            .collect();

        Ok(EpisodePageData {
            anime_title: title,
            number,
            pages_url,
        })
    }
}

#[derive(Debug)]
pub(super) struct EpisodePagesScraper<T: HtmlParser> {
    scraper: T,
}

impl<T: HtmlParser> EpisodePagesScraper<T> {
    /// Creates a new parser for a AnimePill episode reader page.
    pub(super) fn new(scraper: T) -> Self {
        Self { scraper }
    }

    /// Scrapes one episode reader page: extracts the full displayed title,
    /// the parsed numeric episode number and the list of image page URLs.
    pub(super) fn scrape_pages_from_episode(self) -> Result<Vec<EpisodePageUrl>, EpisodePageDataError> {
        let pages_selector = ".js-page";

        let pages_url: Vec<EpisodePageUrl> = self
            .scraper
            .get_matching_elements(pages_selector)
            .iter()
            .filter_map(|img| {
                self.scraper
                    .get_element_attr(img, "data-src")
                    .and_then(|url| Url::parse(&url).ok())
                    .and_then(|url| {
                        let extension = Path::new(url.path()).extension().and_then(|ex| ex.to_str()).map(|ex| ex.to_string())?;
                        Some(EpisodePageUrl { extension, url })
                    })
            })
            .collect();

        Ok(pages_url)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct SearchPageItem {
    pub(super) page_url: String,
    pub(super) cover_url: String,
    pub(super) title: String,
    pub(super) status: AnimePillStatus,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct SearchPageAnimes {
    pub(super) animes: Vec<SearchPageItem>,
    /// Indicated wether or not more animes can be fetched
    pub(super) next_page: Option<ButtonSearchPagination>,
    pub(super) previous_page: Option<ButtonSearchPagination>,
}

#[derive(Debug)]
pub(super) struct SearchPageAnimesParser<T: HtmlParser> {
    scraper: T,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ButtonSearchPagination {
    url: String,
}

impl<T: HtmlParser> SearchPageAnimesParser<T> {
    /// Creates a new parser for AnimePill search result pages.
    pub(super) fn new(scraper: T) -> Self {
        Self { scraper }
    }

    /// Extracts a single `SearchPageItem` (cover, page URL, title, status)
    /// from the grid item `div`.
    fn scrape_search_item(&self, div: &HtmlElement) -> Result<SearchPageItem, SearchPageError> {
        let cover_url = self
            .scraper
            .get_element_from(div, "img")
            .and_then(|img| self.scraper.get_element_attr(&img, "data-src"))
            .ok_or("No img tag found")?;

        let a_containing_url_and_title = self.scraper.get_element_from(div, "a.mb-2").ok_or("a containing most info not found")?;

        let page_url = self
            .scraper
            .get_element_attr(&a_containing_url_and_title, "href")
            .map(|attr| attr.replacen("/", "", 1))
            .ok_or("Page url not found")?;

        let title = self
            .scraper
            .get_element_from(&a_containing_url_and_title, "div")
            .map(|el| self.scraper.get_inner_text(&el))
            .ok_or("No title found")?;

        let status = self
            .scraper
            .get_element_from(div, "div.text-xs.leading-5:last-of-type")
            .map(|di| AnimePillStatus {
                name: self.scraper.get_inner_text(&di),
            })
            .unwrap_or_default();

        Ok(SearchPageItem {
            page_url,
            cover_url,
            title,
            status,
        })
    }

    /// Scrapes the entire search results page including next/previous
    /// pagination button (if present).
    pub(super) fn scrape_search_page(self) -> Result<SearchPageAnimes, SearchPageError> {
        let divs_selector = "div.my-3:nth-child(3) > div";
        let selector_button_next_previous_page = "a.btn";

        let div_containing_search_items = self.scraper.get_matching_elements(divs_selector);
        let mut animes: Vec<_> = vec![];

        for div in div_containing_search_items.iter() {
            if let Ok(scraped) = self.scrape_search_item(div) {
                animes.push(scraped);
            }
        }

        let next_and_previous_buttons = self.scraper.get_matching_elements(selector_button_next_previous_page);

        let next_page = next_and_previous_buttons
            .iter()
            .find(|el| self.scraper.get_inner_text(el).to_lowercase() == "next")
            .and_then(|btn| {
                let url = self.scraper.get_element_attr(btn, "href")?;
                Some(ButtonSearchPagination { url })
            });

        let previous_page = next_and_previous_buttons
            .iter()
            .find(|el| self.scraper.get_inner_text(el).to_lowercase() == "previous")
            .and_then(|btn| {
                let url = self.scraper.get_element_attr(btn, "href")?;
                Some(ButtonSearchPagination { url })
            });

        Ok(SearchPageAnimes {
            animes,
            next_page,
            previous_page,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::backend::html_parser::HtmlElement;
    use crate::backend::html_parser::scraper::Scraper;

    static HOME_PAGE_DOC: &str = include_str!("../../../../data_test/mangapill/home_page.txt");

    static ANIME_PAGE_DOC: &str = include_str!("../../../../data_test/mangapill/anime_page.txt");

    static EPISODE_PAGE: &str = include_str!("../../../../data_test/mangapill/episode-page.txt");

    static SEARCH_PAGE_DOC: &str = include_str!("../../../../data_test/mangapill/search_page.txt");
    static SEARCH_PAGE_DOC_NOT_FOUND: &str = include_str!("../../../../data_test/mangapill/search_page_not_found.txt");

    #[test]
    fn popular_anime_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = HOME_PAGE_DOC;

        let expected: PopularAnimeItem = PopularAnimeItem {
            id: "5281".to_string(),
            page_url: "anime/5281/sakamoto-days".to_string(),
            cover_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/5281.jpeg".to_string(),
            title: "Sakamoto Days".to_string(),
            latest_episode: Some("#234".to_string()),
        };

        let expected2: PopularAnimeItem = PopularAnimeItem {
            id: "2".to_string(),
            page_url: "anime/2/one-piece".to_string(),
            cover_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/2.webp?h=01971742-5d7f-7f32-8d2b-d038279f8a73"
                .to_string(),
            title: "One Piece".to_string(),
            latest_episode: Some("#1163".to_string()),
        };

        let scraper = PopularAnimesAnimePill::new(Scraper::new(HtmlElement::new(html)));

        let result = scraper.scrape_popular_animes().expect("failed to parse html");

        assert_eq!(8, result.len());

        let first = result.iter().find(|man| man.id == expected.id).unwrap();
        let second = result.iter().find(|man| man.id == expected2.id).unwrap();

        assert_eq!(&expected, first);
        assert_eq!(&expected2, second);

        Ok(())
    }

    #[test]
    fn latest_anime_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = HOME_PAGE_DOC;

        let expected: LatestMangItem = LatestMangItem {
            id: "8834".to_string(),
            page_url: "anime/8834/haikyo-no-meshi".to_string(),
            cover_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/8834.jpeg".to_string(),
            title: "Haikyo no Meshi".to_string(),
            latest_episode: Some("#7".to_string()),
        };

        let expected2: LatestMangItem = LatestMangItem {
            id: "2140".to_string(),
            page_url: "anime/2140/kakegurui".to_string(),
            cover_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/2140.jpg".to_string(),
            title: "Kakegurui".to_string(),
            latest_episode: Some("#121".to_string()),
        };

        let scraper = LatestAnimes::new(Scraper::new(HtmlElement::new(html)));

        let result = scraper.scrape_latest_animes().expect("failed to parse html");

        assert_eq!(5, result.len());

        let first = result.iter().find(|man| man.id == expected.id).unwrap();
        let second = result.iter().find(|man| man.id == expected2.id).unwrap();

        assert_eq!(&expected, first);
        assert_eq!(&expected2, second);

        Ok(())
    }

    #[test]
    fn anime_page_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = ANIME_PAGE_DOC;

        let description = r#"Tarou Sakamoto was the ultimate assassin, feared by villains and admired by hitmen. But one day...he fell in love! Retirement, marriage, fatherhood and then... Sakamoto gained weight! The chubby guy who runs the neighborhood store is actually a former legendary hitman! Can he protect his family from danger? Get ready to experience a new kind of action comedy series!"#.to_string();

        let tags = vec![
            AnimePillTag {
                name: "Action".to_string(),
            },
            AnimePillTag {
                name: "Comedy".to_string(),
            },
            AnimePillTag {
                name: "Shounen".to_string(),
            },
            AnimePillTag {
                name: "Supernatural".to_string(),
            },
        ];

        let expected: AnimePageData = AnimePageData {
            cover_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/5281.jpeg".to_string(),
            title: "Sakamoto Days".to_string(),
            description: Some(description),
            tags,
            status: super::AnimePillStatus {
                name: "publishing".to_string(),
            },
        };

        let scraper = AnimePageDataParser::new(Scraper::new(HtmlElement::new(html)));

        let result = scraper.scrape_anime_page().unwrap();

        assert_eq!(expected, result);

        Ok(())
    }

    #[test]
    fn list_of_episodes_if_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = ANIME_PAGE_DOC;

        let expected: AnimePillEpisodeListItem = AnimePillEpisodeListItem {
            id: "10234000".to_string(),
            full_url: "episodes/5281-10234000/sakamoto-days-episode-234".to_string(),
            number: "234".to_string(),
        };

        let expected2: AnimePillEpisodeListItem = AnimePillEpisodeListItem {
            id: "10233000".to_string(),
            full_url: "episodes/5281-10233000/sakamoto-days-episode-233".to_string(),
            number: "233".to_string(),
        };

        let scraper = AnimePillEpisodesParser::new(Scraper::new(HtmlElement::new(html)));

        let result = scraper.scrape_list_of_episodes().unwrap();

        assert_eq!(234, result.episodes.len());

        let chap = result.episodes.iter().find(|chap| chap.id == expected.id).unwrap();
        let chap2 = result.episodes.iter().find(|chap| chap.id == expected2.id).unwrap();

        assert_eq!(expected, *chap);
        assert_eq!(expected2, *chap2);

        Ok(())
    }

    #[test]
    fn episode_page_is_parse_from_html() -> Result<(), Box<dyn Error>> {
        let html = EPISODE_PAGE;

        let expected_pages: Vec<Url> = [
            "https://cdn.readdetectiveconan.com/file/animep/9280/10011100/0199dd6e-24c5-7d07-97e8-6b57345542e3/1.jpeg",
            "https://cdn.readdetectiveconan.com/file/animep/9280/10011100/0199dd6e-24c5-7d07-97e8-6b57345542e3/2.jpeg",
            "https://cdn.readdetectiveconan.com/file/animep/9280/10011100/0199dd6e-24c5-7d07-97e8-6b57345542e3/3.jpeg",
        ]
        .iter()
        .map(|url| url.parse().unwrap())
        .collect();

        let expected: EpisodePageData = EpisodePageData {
            anime_title: "Tada no Murabito no Boku ga, Sanbyakunenmae no Boukun
                Ouji ni Tensei shite Shimaimashita: Zensei no Chishiki de Ansatsu Flag wo Kaihi shite, Odayaka ni
                Ikinokorimasu! Episode 11.1"
                .to_string(),
            number: 11.1,
            pages_url: expected_pages.clone(),
        };

        let scraper = EpisodePageDataParser::new(Scraper::new(HtmlElement::new(html)));

        let result = scraper.scrape_page().unwrap();

        assert_eq!(expected.anime_title, result.anime_title);
        assert_eq!(expected.number, result.number);

        assert_eq!(expected_pages[0], result.pages_url[0]);
        assert_eq!(expected_pages[1], result.pages_url[1]);
        assert_eq!(expected_pages[2], result.pages_url[2]);

        assert_eq!(18, result.pages_url.len());
        Ok(())
    }

    #[test]
    fn pages_are_scraped_from_episode_document() -> Result<(), Box<dyn Error>> {
        let html = include_str!("../../../../data_test/mangapill/episode_page_special.txt");

        let expected_pages: Vec<EpisodePageUrl> = [
            "https://cdn.readdetectiveconan.com/file/animep/5281/10001000/1.jpeg?t=1725134176",
            "https://cdn.readdetectiveconan.com/file/animep/5281/10001000/2.jpeg?t=1725134176",
            "https://cdn.readdetectiveconan.com/file/animep/5281/10001000/3.jpeg?t=1725134176",
            "https://cdn.readdetectiveconan.com/file/animep/5281/10001000/4.jpeg?t=1725134176",
        ]
        .iter()
        .map(|url| EpisodePageUrl {
            url: url.parse().unwrap(),
            extension: "jpeg".to_string(),
        })
        .collect();

        let scraper = EpisodePagesScraper::new(Scraper::new(HtmlElement::new(html)));

        let result = scraper.scrape_pages_from_episode().unwrap();

        for (index, expected) in expected_pages.iter().enumerate() {
            assert_eq!(*expected, result[index]);
        }

        assert_eq!(58, result.len());
        Ok(())
    }

    #[test]
    fn search_page_is_parsed_from_html() -> Result<(), Box<dyn Error>> {
        let html = SEARCH_PAGE_DOC;
        let html_not_found = SEARCH_PAGE_DOC_NOT_FOUND;

        let expected: SearchPageItem = SearchPageItem {
            page_url: "anime/3760/school-days".to_string(),
            cover_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/3760.jpg".to_string(),
            title: "School Days".to_string(),
            status: AnimePillStatus {
                name: "finished".to_string(),
            },
        };

        let expected2: SearchPageItem = SearchPageItem {
            page_url: "anime/3761/school-ningyo".to_string(),
            cover_url: "https://cdn.readdetectiveconan.com/file/mangapill/i/3761.jpg".to_string(),
            title: "School Ningyo".to_string(),
            status: AnimePillStatus {
                name: "finished".to_string(),
            },
        };

        let scraper = SearchPageAnimesParser::new(Scraper::new(HtmlElement::new(html)));

        let result = scraper.scrape_search_page()?;

        assert_eq!(
            Some(ButtonSearchPagination {
                url: "/search?q=school&status=&type=&page=2".to_string()
            }),
            result.next_page
        );
        assert!(result.previous_page.is_none());

        let res1 = result.animes.iter().find(|ma| ma.page_url == expected.page_url).unwrap();
        let res2 = result.animes.iter().find(|ma| ma.page_url == expected2.page_url).unwrap();

        assert_eq!(expected, *res1);
        assert_eq!(expected2, *res2);

        let scraper = SearchPageAnimesParser::new(Scraper::new(HtmlElement::new(html_not_found)));

        let result = scraper.scrape_search_page()?;

        assert_eq!(0, result.animes.len());

        Ok(())
    }
}
