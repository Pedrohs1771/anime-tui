use std::fmt::Display;

use chrono::NaiveDate;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, StatefulWidget, Widget, WidgetRef, Wrap};
use ratatui_image::Image;
use tui_widget_list::PreRender;

use crate::backend::anilist_catalog::{DiscoveryAnime, DiscoveryKind};
use crate::backend::anime_provider::{Anime, AnimeProviders, AnimeStatus, Genres, Languages, LatestEpisode};
use crate::backend::database::AnimeHistoryResponse;
use crate::backend::preferences::{self, AudioPreference, text};
use crate::common::ImageState;
use crate::global::CURRENT_LIST_ITEM_STYLE;
use crate::utils::display_dates_since_publication;
use crate::view::widgets::ModalBuilder;

pub struct DiscoveryFeedWidget<'a> {
    items: &'a [DiscoveryAnime],
    selected: usize,
    kind: DiscoveryKind,
    can_display_images: bool,
}

impl<'a> DiscoveryFeedWidget<'a> {
    pub fn new(items: &'a [DiscoveryAnime], selected: usize, kind: DiscoveryKind, can_display_images: bool) -> Self {
        Self {
            items,
            selected,
            kind,
            can_display_images,
        }
    }
}

impl StatefulWidget for DiscoveryFeedWidget<'_> {
    type State = ImageState;

    fn render(self, area: Rect, buf: &mut Buffer, images: &mut Self::State) {
        let [navigation_area, card_area] = Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
        Paragraph::new(Line::from(vec![
            format!("{}  •  {}/{}  ", self.kind.label(), self.selected.saturating_add(1), self.items.len()).bold(),
            text("descer ", "down ").into(),
            "<j/↓> ".yellow().bold(),
            text("subir ", "up ").into(),
            "<k/↑> ".yellow().bold(),
            text("assistir ", "watch ").into(),
            "<Enter>".yellow().bold(),
        ]))
        .render(navigation_area, buf);

        let Some(anime) = self.items.get(self.selected) else {
            Block::bordered()
                .title(text("Preparando recomendações…", "Preparing recommendations…"))
                .render(card_area, buf);
            return;
        };

        let accent = anime.cover_color.as_deref().and_then(parse_hex_color).unwrap_or(Color::Cyan);
        Block::bordered()
            .border_style(Style::default().fg(accent))
            .title(Line::from(vec!["  ".into(), format!("#{}  {}", self.selected + 1, anime.title).bold(), "  ".into()]))
            .title_bottom(Line::from(vec![
                text(" AniList • catálogo editorial  ", " AniList • editorial catalog  ").dark_gray(),
                text("Enter verifica episódios disponíveis ", "Enter checks available episodes ").yellow(),
            ]))
            .render(card_area, buf);

        let inner = card_area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });
        let cover_width = if self.can_display_images {
            (inner.height.saturating_mul(3) / 2).clamp(18, inner.width.saturating_div(3).max(18))
        } else {
            0
        };
        let [cover_column, content_area] = Layout::horizontal([Constraint::Length(cover_width), Constraint::Fill(1)]).areas(inner);

        if self.can_display_images {
            let [cover_area, badge_area] = Layout::vertical([Constraint::Fill(1), Constraint::Length(2)]).areas(cover_column);
            images.set_area(cover_area);
            if let Some(image) = images.get_image_state(&anime.anilist_id.to_string()) {
                Widget::render(Image::new(image.as_ref()), cover_area, buf);
            } else {
                Block::bordered()
                    .title(text("Carregando capa…", "Loading cover…"))
                    .render(cover_area, buf);
            }
            let preferences = preferences::get();
            let flag = match preferences.audio_preference {
                AudioPreference::EnglishDubbed | AudioPreference::EnglishSubbed => "🇺🇸",
                _ => "🇧🇷",
            };
            Paragraph::new(Line::from(vec![
                format!(
                    " {flag} {}: {} ",
                    text("Preferência", "Preference"),
                    preferences.audio_preference.label(preferences.interface_language)
                )
                .black()
                .on_green()
                .bold(),
                format!("  🎞 {}", text("melhor disponível", "best available")).into(),
            ]))
            .render(badge_area, buf);
        }

        let [identity_area, metrics_area, synopsis_area, footer_area] =
            Layout::vertical([Constraint::Length(3), Constraint::Length(3), Constraint::Fill(1), Constraint::Length(3)])
                .areas(content_area);

        let genres = anime.genres.iter().take(6).cloned().collect::<Vec<_>>().join("  •  ");
        Paragraph::new(vec![
            Line::from(vec![
                anime.status.clone().green(),
                "  ".into(),
                anime.format.clone().cyan(),
                "  ".into(),
                anime.year.map(|v| v.to_string()).unwrap_or_default().into(),
            ]),
            Line::from(genres),
        ])
        .wrap(Wrap { trim: true })
        .render(identity_area, buf);

        let score = anime
            .score
            .map(|score| format!("⭐ {:.1}", f32::from(score) / 10.0))
            .unwrap_or_else(|| "⭐ —".into());
        let episodes = anime
            .episodes
            .map(|episodes| format!("{episodes} {}", text("episódios", "episodes")))
            .unwrap_or_else(|| text("episódios em atualização", "episode count updating").into());
        Paragraph::new(Line::from(vec![
            score.yellow().bold(),
            "   ".into(),
            format!("👥 {} {}", compact_number(anime.popularity), text("na lista", "on lists")).into(),
            "   ".into(),
            format!("🔥 {}", compact_number(anime.trending)).into(),
            "   ".into(),
            episodes.into(),
        ]))
        .block(Block::default().borders(Borders::TOP))
        .render(metrics_area, buf);

        Paragraph::new(anime.description.as_str())
            .block(Block::default().borders(Borders::TOP).title(text(" Sinopse ", " Synopsis ")))
            .wrap(Wrap { trim: true })
            .render(synopsis_area, buf);

        Paragraph::new(Line::from(vec![
            text("Descoberto pelo AniList  ", "Discovered through AniList  ").dark_gray(),
            text("•  reprodução direta no MPV  ", "•  direct MPV playback  ").into(),
            text("•  fonte verificada ao abrir", "•  source checked when opening").into(),
        ]))
        .block(Block::default().borders(Borders::TOP))
        .render(footer_area, buf);
    }
}

fn compact_number(value: u32) -> String {
    if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{:.1}K", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

fn parse_hex_color(value: &str) -> Option<Color> {
    let value = value.strip_prefix('#')?;
    if value.len() != 6 {
        return None;
    }
    Some(Color::Rgb(
        u8::from_str_radix(&value[0..2], 16).ok()?,
        u8::from_str_radix(&value[2..4], 16).ok()?,
        u8::from_str_radix(&value[4..6], 16).ok()?,
    ))
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum FeedTabs {
    History,
    PlantToRead,
}

impl Display for FeedTabs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::History => write!(f, "Watch history"),
            Self::PlantToRead => write!(f, "Plan to Watch"),
        }
    }
}

impl FeedTabs {
    #[inline]
    pub fn cycle(self) -> Self {
        match self {
            Self::History => Self::PlantToRead,
            Self::PlantToRead => Self::History,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentEpisodes {
    pub id: String,
    pub title: String,
    pub number: String,
    pub translated_language: Languages,
    pub readeable_at: Option<NaiveDate>,
}

impl From<RecentEpisodes> for ListItem<'_> {
    fn from(value: RecentEpisodes) -> Self {
        let mut lines = vec![
            format!("Ep. {} ", value.number).into(),
            value.title.bold(),
            " | ".into(),
            value.translated_language.as_emoji().into(),
            " ".into(),
            value.translated_language.as_human_readable().into(),
        ];

        if let Some(date) = value.readeable_at {
            lines.push(" ".into());
            lines.push(display_dates_since_publication(date).into());
        }

        let line = Line::from(lines);

        ListItem::new(line)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnimesRead {
    pub id: String,
    pub title: String,
    pub style: Style,
    pub recent_episodes: Vec<RecentEpisodes>,
    pub description: String,
    pub genres: Vec<Genres>,
    pub status: Option<AnimeStatus>,
    pub rating: String,
    pub episode_count: Option<u32>,
    pub details_loaded: bool,
}

impl From<LatestEpisode> for RecentEpisodes {
    fn from(value: LatestEpisode) -> Self {
        let id = value.id;

        let translated_language = value.language;

        Self {
            id,
            title: value.title,
            number: value.episode_number,
            readeable_at: value.publication_date,
            translated_language,
        }
    }
}

impl Widget for AnimesRead {
    fn render(self, area: Rect, buf: &mut Buffer)
    where
        Self: Sized,
    {
        let layout = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(2)]);

        let [title_area, recent_episodes_area] = layout.margin(1).areas(area);

        Block::bordered().border_style(self.style).render(area, buf);

        Paragraph::new(self.title)
            .block(Block::default().borders(Borders::RIGHT))
            .wrap(Wrap { trim: true })
            .render(title_area, buf);

        if !self.recent_episodes.is_empty() {
            Widget::render(
                List::new(self.recent_episodes).block(Block::bordered().title("Latest episodes")),
                recent_episodes_area.inner(Margin {
                    horizontal: 1,
                    vertical: 1,
                }),
                buf,
            );
        }
    }
}

impl PreRender for AnimesRead {
    fn pre_render(&mut self, context: &tui_widget_list::PreRenderContext) -> u16 {
        if context.is_selected {
            self.style = *CURRENT_LIST_ITEM_STYLE;
        }
        10
    }
}

impl AnimesRead {
    pub fn set_details(&mut self, anime: Anime) {
        self.title = anime.title;
        self.description = anime.description;
        self.genres = anime.genres;
        self.status = Some(anime.status);
        self.rating = anime.rating;
        self.episode_count = anime.episode_count;
        self.details_loaded = true;
    }
}

#[derive(Clone, Debug, Default)]
pub struct HistoryWidget {
    pub page: u32,
    pub total_results: u32,
    pub animes: Vec<AnimesRead>,
    pub state: tui_widget_list::ListState,
}

impl HistoryWidget {
    #[inline]
    pub fn select_next(&mut self) {
        if !self.animes.is_empty() {
            let next = self.state.selected().unwrap_or(0).saturating_add(1).min(self.animes.len() - 1);
            self.state.select(Some(next));
        }
    }

    #[inline]
    pub fn select_previous(&mut self) {
        if !self.animes.is_empty() {
            self.state.select(Some(self.state.selected().unwrap_or(0).saturating_sub(1)));
        }
    }

    #[inline]
    pub fn get_current_anime_selected(&self) -> Option<&AnimesRead> {
        self.state.selected.and_then(|index| self.animes.get(index))
    }

    #[inline]
    pub fn next_page(&mut self) {
        self.page += 1
    }

    #[inline]
    pub fn previous_page(&mut self) {
        self.page -= 1;
    }

    pub fn set_episode(&mut self, anime_id: String, response: Vec<LatestEpisode>) {
        if let Some(anime) = self.animes.iter_mut().find(|anime| anime.id == anime_id) {
            for episode in response {
                anime.recent_episodes.push(RecentEpisodes::from(episode));
            }
        }
    }

    pub fn set_details(&mut self, anime_id: &str, anime: Anime) {
        if let Some(item) = self.animes.iter_mut().find(|item| item.id == anime_id) {
            item.set_details(anime);
        }
    }

    pub fn can_search_next_page(&self, total_items: f64) -> bool {
        self.page as f64 != (self.total_results as f64 / total_items).ceil() && !self.animes.is_empty()
    }

    pub fn can_search_previous_page(&self) -> bool {
        !self.animes.is_empty() && self.page != 1
    }

    pub fn from_database_response(response: AnimeHistoryResponse) -> Self {
        Self {
            page: response.page,
            total_results: response.total_items,
            animes: response
                .animes
                .iter()
                .map(|history| AnimesRead {
                    id: history.id.clone(),
                    title: history.title.clone(),
                    recent_episodes: vec![],
                    description: String::new(),
                    genres: vec![],
                    status: None,
                    rating: String::new(),
                    episode_count: None,
                    details_loaded: false,
                    style: Style::default(),
                })
                .collect(),
            state: {
                let mut state = tui_widget_list::ListState::default();
                if !response.animes.is_empty() {
                    state.select(Some(0));
                }
                state
            },
        }
    }

    fn render_pagination_data_and_instructions(&mut self, area: Rect, buf: &mut Buffer) {
        let amount_pages = self.total_results as f64 / 5_f64;
        Paragraph::new(Line::from(vec![
            "Total results ".into(),
            self.total_results.to_string().into(),
            format!(" page : {} of {} ", self.page, amount_pages.ceil()).into(),
            " Next page: ".into(),
            " <w> ".bold().fg(Color::Yellow),
            " Previous page: ".into(),
            " <b> ".bold().fg(Color::Yellow),
            " Delete current anime: ".into(),
            " <d> ".bold().fg(Color::Red),
            " Delete all history: ".into(),
            " <D> ".bold().fg(Color::Red),
        ]))
        .render(area, buf);
    }

    pub fn render_feed(&mut self, area: Rect, buf: &mut Buffer, images: &mut ImageState, can_display_images: bool) {
        let [header_area, card_area] = Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
        let selected = self.state.selected().unwrap_or(0).min(self.animes.len().saturating_sub(1));
        if !self.animes.is_empty() {
            self.state.select(Some(selected));
        }

        Paragraph::new(Line::from(vec![
            format!("Post {}/{}  ", selected.saturating_add(1), self.animes.len()).into(),
            "Move ".into(),
            "<j>/<k> ".bold().fg(Color::Yellow),
            "Open ".into(),
            "<Enter> ".bold().fg(Color::Yellow),
            format!("• page {}/{}", self.page, (self.total_results as f64 / 5.0).ceil().max(1.0) as u32).into(),
        ]))
        .render(header_area, buf);

        let Some(anime) = self.animes.get(selected) else {
            Block::bordered().title("Your anime feed is empty").render(card_area, buf);
            return;
        };

        Block::bordered()
            .border_style(Style::default().fg(Color::Blue))
            .title(format!("▶ {}", anime.title))
            .render(card_area, buf);
        let inner = card_area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });
        let cover_width = if can_display_images {
            (inner.height.saturating_mul(3) / 2).clamp(16, inner.width.saturating_div(3).max(16))
        } else {
            0
        };
        let [cover_area, content_area] = Layout::horizontal([Constraint::Length(cover_width), Constraint::Fill(1)]).areas(inner);

        if can_display_images {
            images.set_area(cover_area);
            if let Some(image) = images.get_image_state(&anime.id) {
                Widget::render(Image::new(image.as_ref()), cover_area, buf);
            } else {
                Block::bordered().title("Loading cover…").render(cover_area, buf);
            }
        }

        let [meta_area, synopsis_area, episodes_area] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Fill(1),
            Constraint::Length(if anime.recent_episodes.is_empty() { 1 } else { 4 }),
        ])
        .areas(content_area);
        let metadata = match (anime.episode_count, anime.rating.as_str()) {
            (Some(total), rating) if !rating.is_empty() => format!("⭐ {rating}  •  {total} episodes"),
            (Some(total), _) => format!("{total} episodes"),
            (None, rating) if !rating.is_empty() => format!("⭐ {rating}"),
            (None, _) => String::new(),
        };
        let mut metadata_lines = vec![Line::from(metadata), Line::from_iter(anime.genres.clone())];
        if let Some(status) = anime.status {
            metadata_lines.insert(0, Line::from(Span::from(status)));
        }
        Paragraph::new(metadata_lines).wrap(Wrap { trim: true }).render(meta_area, buf);

        let synopsis = if anime.details_loaded { anime.description.as_str() } else { "Loading synopsis and metadata…" };
        Paragraph::new(synopsis)
            .block(Block::default().borders(Borders::TOP).title("Synopsis"))
            .wrap(Wrap { trim: true })
            .render(synopsis_area, buf);

        let episode_lines = anime.recent_episodes.iter().take(3).cloned().map(ListItem::from).collect::<Vec<_>>();
        if episode_lines.is_empty() {
            Paragraph::new("Open to see episodes").render(episodes_area, buf);
        } else {
            Widget::render(
                List::new(episode_lines).block(Block::default().borders(Borders::TOP).title("Recent episodes")),
                episodes_area,
                buf,
            );
        }
    }
}

impl StatefulWidget for HistoryWidget {
    type State = tui_widget_list::ListState;

    fn render(mut self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        let layout = Layout::vertical([Constraint::Percentage(10), Constraint::Percentage(90)]);
        let [total_results_area, list_area] = layout.areas(area);

        self.render_pagination_data_and_instructions(total_results_area, buf);
        let list = tui_widget_list::List::new(self.animes);
        StatefulWidget::render(list, list_area, buf, state);
    }
}

#[derive(Debug)]
struct AskConfirmationDeleteAllModalBody {
    anime_provider: AnimeProviders,
    tab: FeedTabs,
}

impl WidgetRef for AskConfirmationDeleteAllModalBody {
    fn render_ref(&self, area: Rect, buf: &mut Buffer) {
        Block::bordered().render(area, buf);

        let inner = area.inner(Margin {
            horizontal: 2,
            vertical: 2,
        });

        let [warning_area, options_area] = Layout::vertical([Constraint::Percentage(20), Constraint::Percentage(80)]).areas(inner);

        let warning = format!(
            "Are you sure you want to delete ALL animes from the anime provider: {} in the section {}?",
            self.anime_provider, self.tab
        );

        Paragraph::new(warning).wrap(Wrap { trim: true }).render(warning_area, buf);

        let as_list = List::new(Line::from(vec![
            "Your reading history and download status will still be kept but not from this `Feed` page".into(),
            "Yes: <w>".bold().fg(Color::Red),
            "No: <q>".bold().fg(Color::Green),
        ]));

        Widget::render(as_list, options_area, buf);
    }
}

#[derive(Debug)]
pub struct AskConfirmationDeleteAllModal {
    anime_provider: AnimeProviders,
    tab: FeedTabs,
}

impl AskConfirmationDeleteAllModal {
    pub fn new(tab: FeedTabs, provider: AnimeProviders) -> Self {
        Self {
            anime_provider: provider,
            tab,
        }
    }
}

impl Widget for AskConfirmationDeleteAllModal {
    fn render(self, area: Rect, buf: &mut Buffer)
    where
        Self: Sized,
    {
        let modal = ModalBuilder::new(AskConfirmationDeleteAllModalBody {
            anime_provider: self.anime_provider,
            tab: self.tab,
        })
        .with_dimensions(super::ModalDimensions {
            width: 70,
            height: 60,
        })
        .build();

        modal.render(area, buf);
    }
}
