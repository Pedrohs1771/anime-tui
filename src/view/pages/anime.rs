use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use image::DynamicImage;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span, ToSpan};
use ratatui::widgets::{Block, Clear, List, ListState, Paragraph, StatefulWidget, Widget, Wrap};
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;
use ratatui_image::{Image, Resize};
use strum_macros::EnumIs;
use throbber_widgets_tui::{Throbber, ThrobberState};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use crate::backend::AppDirectories;
use crate::backend::anime_provider::{
    Anime, AnimePageProvider, EpisodeFilters, EpisodeOrderBy, EpisodeToRead, GetEpisodesResponse, Languages, ListOfEpisodes,
    Pagination,
};
use crate::backend::database::{Bookmark, Database, EpisodeBookmarked, EpisodeToBookmark, RetrieveBookmark, SetEpisodeDownloaded};
use crate::backend::error_log::{self, ErrorType, write_to_error_log};
use crate::backend::tracker::{AnimeTracker, track_anime};
use crate::backend::tui::Events;
use crate::common::format_error_message_tracking_reading_history;
use crate::config::AnimeTuiConfig;
use crate::global::{ERROR_STYLE, INSTRUCTIONS_STYLE};
use crate::view::app::AnimeToRead;
use crate::view::tasks::anime::{DownloadAllEpisodes, DownloadSingleEpisode, download_all_episodes, download_single_episode};
use crate::view::widgets::Component;
use crate::view::widgets::anime::{
    DownloadAllEpisodesState, DownloadAllEpisodesWidget, DownloadPhase, EpisodeItem, EpisodesListWidget,
};

#[derive(Debug, PartialEq, Eq, Default)]
pub enum BookmarkPhase {
    SearchingFromApi,
    FailedToFetch,
    NotFoundDatabase,
    Found,
    #[default]
    NotSearching,
}

#[derive(Debug, Default)]
pub struct BookMarkState {
    auto_bookmark: bool,
    phase: BookmarkPhase,
    loader: ThrobberState,
}

#[derive(PartialEq, Eq, Debug)]
pub enum PageState {
    DownloadingEpisodes,
    SearchingEpisodes,
    SearchingEpisodeData,
    DisplayingEpisodes,
    EpisodesNotFound,
}

fn episode_number_matches(value: &str, target: &str) -> bool {
    match (value.parse::<f64>(), target.parse::<f64>()) {
        (Ok(value), Ok(target)) => (value - target).abs() < f64::EPSILON,
        _ => value == target,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum AnimePageActions {
    GoToReadBookmarkedEpisode,
    /// This event starts the process of downloading a single episode which is split into two
    /// steps: 1 get the episode pages and 2 save those pages in the user's filesystem
    DownloadEpisode,
    ConfirmDownloadAll,
    CancelDownloadAll,
    AskDownloadAllEpisodes,
    AskAbortProcces,
    AbortDownloadAllEpisodes,
    ScrollEpisodeDown,
    ScrollEpisodeUp,
    ToggleOrder,
    ReadEpisode,
    ToggleAvailableLanguagesList,
    ScrollDownAvailbleLanguages,
    ScrollUpAvailbleLanguages,
    SearchByLanguage,
    SearchNextEpisodePage,
    SearchPreviousEpisodePage,
    BookMarkEpisodeSelected,
    JumpToEpisode(char),
}

#[derive(Debug, PartialEq, EnumIs)]
pub enum AnimePageEvents {
    ReadEpisodeBookmarked(EpisodeToRead, ListOfEpisodes),
    FetchBookmarkFailed,
    SearchEpisodes,
    SearchCover,
    FetchEpisodeBookmarked(EpisodeBookmarked),
    LoadCover(DynamicImage),
    CheckEpisodeStatus,
    EpisodeFinishedDownloading(String),
    DownloadAllEpisodesError,
    /// Percentage, id episode
    SetDownloadProgress(f64, String),
    StartDownloadProgress(f64),
    SetDownloadAllEpisodesProgress,
    FinishedDownloadingAllEpisodes,
    /// id_episode, episode_title
    SaveEpisodeDownloadStatus(String, String),
    /// id_episode
    DownloadError(String),
    ReadError(String),

    ReadSuccesful(EpisodeToRead, ListOfEpisodes),
    LoadEpisodes(Option<GetEpisodesResponse>),
    TrackingFailed(String),
}

pub struct AnimePage<T, S>
where
    T: AnimePageProvider,
    S: AnimeTracker,
{
    pub anime: Anime,
    image_state: Option<Box<dyn Protocol>>,
    cover_area: Rect,
    global_event_tx: Option<UnboundedSender<Events>>,
    local_action_tx: UnboundedSender<AnimePageActions>,
    pub local_action_rx: UnboundedReceiver<AnimePageActions>,
    local_event_tx: UnboundedSender<AnimePageEvents>,
    local_event_rx: UnboundedReceiver<AnimePageEvents>,
    episodes: Option<EpisodesData>,
    episode_filters: EpisodeFilters,
    state: PageState,
    bookmark_state: BookMarkState,
    tasks: JoinSet<()>,
    picker: Option<Picker>,
    available_languages_state: ListState,
    is_list_languages_open: bool,
    download_all_episodes_state: DownloadAllEpisodesState,
    anime_tracker: Option<S>,
    anime_provider: Arc<T>,
    episode_jump_buffer: String,
    last_episode_jump_at: Option<Instant>,
    pending_episode_selection: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct EpisodesData {
    state: tui_widget_list::ListState,
    widget: EpisodesListWidget,
    pagination: Pagination,
}

impl<T, S> AnimePage<T, S>
where
    T: AnimePageProvider,
    S: AnimeTracker,
{
    pub fn new(anime: Anime, picker: Option<Picker>, provider: Arc<T>) -> Self {
        let (local_action_tx, local_action_rx) = mpsc::unbounded_channel::<AnimePageActions>();
        let (local_event_tx, local_event_rx) = mpsc::unbounded_channel::<AnimePageEvents>();

        local_event_tx.send(AnimePageEvents::SearchEpisodes).ok();
        local_event_tx.send(AnimePageEvents::SearchCover).ok();

        let cover_area = Rect::default();

        let episode_language = anime
            .languages
            .iter()
            .find(|lang| *lang == Languages::get_preferred_lang())
            .or_else(|| anime.languages.first())
            .cloned();

        Self {
            anime,
            image_state: None,
            picker,
            global_event_tx: None,
            local_action_tx,
            local_action_rx,
            local_event_tx: local_event_tx.clone(),
            local_event_rx,
            episodes: None,
            state: PageState::SearchingEpisodes,
            bookmark_state: BookMarkState::default(),
            tasks: JoinSet::new(),
            available_languages_state: ListState::default(),
            is_list_languages_open: false,
            download_all_episodes_state: DownloadAllEpisodesState::new(local_event_tx),
            cover_area,
            anime_tracker: None,
            anime_provider: provider,
            episode_filters: EpisodeFilters {
                order: EpisodeOrderBy::default(),
                language: episode_language.unwrap_or_default(),
            },
            episode_jump_buffer: String::new(),
            last_episode_jump_at: None,
            pending_episode_selection: None,
        }
    }

    pub fn with_global_sender(mut self, sender: UnboundedSender<Events>) -> Self {
        self.global_event_tx = Some(sender);
        self
    }

    pub fn auto_bookmark(mut self, auto_bookmark: bool) -> Self {
        self.bookmark_state.auto_bookmark = auto_bookmark;
        self
    }

    pub fn with_anime_tracker(mut self, tracker: Option<S>) -> Self {
        self.anime_tracker = tracker;
        self
    }

    fn render_cover(&mut self, area: Rect, buf: &mut Buffer) {
        let [cover_area, more_details_area] =
            Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);

        match self.bookmark_state.phase {
            BookmarkPhase::Found => {},
            BookmarkPhase::NotSearching => {},
            BookmarkPhase::SearchingFromApi => {
                let loader = Throbber::default()
                    .label("Buscando episódio salvo".to_span().style(*INSTRUCTIONS_STYLE))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                StatefulWidget::render(loader, more_details_area, buf, &mut self.bookmark_state.loader);
            },
            BookmarkPhase::FailedToFetch => {
                Paragraph::new("Falha ao carregar episódio; tente novamente".to_span().style(*ERROR_STYLE))
                    .wrap(Wrap { trim: true })
                    .render(more_details_area, buf);
            },
            BookmarkPhase::NotFoundDatabase => {
                Paragraph::new("Nenhum episódio salvo".to_span().style(Style::new().underlined()))
                    .wrap(Wrap { trim: true })
                    .render(more_details_area, buf);
            },
        };

        match self.image_state.as_ref() {
            Some(state) => {
                let image = Image::new(state.as_ref());
                Widget::render(image, cover_area, buf);
            },
            None => {
                self.cover_area = cover_area;
                Block::bordered().render(area, buf);
            },
        }
    }

    fn render_anime_information(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let buf = frame.buffer_mut();

        let layout = Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]);

        let [anime_information_area, anime_episodes_area] = layout.areas(area);

        let statistics = Span::raw(format!("Nota ⭐ {} ", self.anime.rating));

        let authors = match &self.anime.author {
            Some(author) => format!("Autor: {} ", author.name),
            None => String::new(),
        };
        let artist = match &self.anime.artist {
            Some(artist) => format!("Artista: {} ", artist.name),
            None => String::new(),
        };

        Block::bordered()
            .title_top(self.anime.title.clone())
            .title_bottom(Line::from(vec![statistics, " ".into(), Span::raw(authors), Span::raw(artist)]))
            .render(anime_information_area, buf);

        self.render_details(anime_information_area, frame.buffer_mut());

        self.render_episodes_area(anime_episodes_area, frame.buffer_mut());
    }

    fn render_details(&mut self, area: Rect, buf: &mut Buffer) {
        let layout = Layout::vertical([Constraint::Percentage(20), Constraint::Percentage(80)]).margin(1);
        let [tags_area, description_area] = layout.areas(area);

        let [tags_area, status_area] =
            Layout::horizontal([Constraint::Percentage(80), Constraint::Percentage(20)]).areas(tags_area);

        Paragraph::new(Line::from_iter(self.anime.genres.clone()))
            .wrap(Wrap { trim: true })
            .render(tags_area, buf);

        Paragraph::new(Line::from(Span::from(self.anime.status)))
            .wrap(Wrap { trim: true })
            .render(status_area, buf);

        Paragraph::new(self.anime.description.clone())
            .wrap(Wrap { trim: true })
            .render(description_area, buf);
    }

    fn render_episodes_area(&mut self, area: Rect, buf: &mut Buffer) {
        let layout = Layout::vertical([Constraint::Percentage(10), Constraint::Percentage(90)]).margin(2);

        let [sorting_buttons_area, episodes_area] = layout.areas(area);

        if self.download_process_started() {
            self.render_download_all_episodes_area(area, buf);
            return;
        }

        match self.episodes.as_mut() {
            Some(episodes) => {
                let tota_pages = episodes.pagination.get_total_pages();
                let page = format!("Página {}/{}", episodes.pagination.current_page, tota_pages);
                let total = format!("{} episódios", episodes.pagination.total_items);

                let mut episode_instructions = vec![
                    "Mover ".into(),
                    Span::raw(" <j>/<k> ").style(*INSTRUCTIONS_STYLE),
                    " Reproduzir ".into(),
                    Span::raw(" <Enter> ").style(*INSTRUCTIONS_STYLE),
                    " Continuar ".into(),
                    Span::raw(" <Tab> ").style(*INSTRUCTIONS_STYLE),
                ];
                if area.width >= 105 {
                    episode_instructions.push(" Alterar ordem ".into());
                    episode_instructions.push(Span::raw(" <t> ").style(*INSTRUCTIONS_STYLE));
                }

                let mut bottom_instructions: Vec<Span<'_>> = vec![
                    page.into(),
                    " | ".into(),
                    total.into(),
                    " Próxima ".into(),
                    "<w>".to_span().style(*INSTRUCTIONS_STYLE),
                    " Anterior ".into(),
                    "<b>".to_span().style(*INSTRUCTIONS_STYLE),
                ];
                if !self.bookmark_state.auto_bookmark && area.width >= 100 {
                    bottom_instructions.push(" Salvar progresso ".into());
                    bottom_instructions.push("<m>".to_span().style(*INSTRUCTIONS_STYLE));
                }

                Block::bordered()
                    .title_top(Line::from(episode_instructions))
                    .title_bottom(Line::from(bottom_instructions))
                    .render(area, buf);

                StatefulWidget::render(episodes.widget.clone(), episodes_area, buf, &mut episodes.state);

                self.render_sorting_buttons(sorting_buttons_area, buf);
            },

            None => {
                let title: Span<'_> = if self.state == PageState::EpisodesNotFound {
                    "Não foi possível carregar os episódios; tente novamente".to_span().style(*ERROR_STYLE)
                } else {
                    "Buscando episódios".to_span()
                };

                Block::bordered().title(title).render(area, buf);
            },
        }
    }

    fn render_download_all_episodes_area(&mut self, area: Rect, buf: &mut Buffer) {
        StatefulWidget::render(DownloadAllEpisodesWidget::new(&self.anime.title), area, buf, &mut self.download_all_episodes_state);
    }

    fn render_sorting_buttons(&mut self, area: Rect, buf: &mut Buffer) {
        let layout = Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]);
        let [sorting_area, language_area] = layout.areas(area);

        let order_title = format!("Ordem: {} ", match (self.episode_filters.order, area.width < 100) {
            (EpisodeOrderBy::Descending, true) => "Desc",
            (EpisodeOrderBy::Ascending, true) => "Asc",
            (EpisodeOrderBy::Descending, false) => "Decrescente",
            (EpisodeOrderBy::Ascending, false) => "Crescente",
        });

        let mut order_line = vec![order_title.into(), Span::raw("<t>").style(*INSTRUCTIONS_STYLE)];
        if area.width >= 100 {
            order_line.insert(1, " Alterar: ".into());
        }
        Paragraph::new(Line::from(order_line)).render(sorting_area, buf);

        let languages_list_area = Rect::new(language_area.x, language_area.y, language_area.width, language_area.height + 10);

        if self.is_list_languages_open {
            Clear.render(languages_list_area, buf);
            let instructions = Line::from(vec![
                "Fechar".into(),
                Span::raw(" <Esc> ").style(*INSTRUCTIONS_STYLE),
                "Subir/Descer".into(),
                Span::raw(" <k><j> ").style(*INSTRUCTIONS_STYLE),
                "Buscar ".into(),
                Span::raw("<s>").style(*INSTRUCTIONS_STYLE),
            ]);

            let available_language_list = List::new(
                self.anime
                    .languages
                    .iter()
                    .map(|lang| format!("{} {}", lang.as_emoji(), lang.as_human_readable())),
            )
            .block(Block::bordered().title(instructions))
            .highlight_style(Style::default().on_blue());

            StatefulWidget::render(available_language_list, languages_list_area, buf, &mut self.available_languages_state);
        } else {
            let label = if area.width < 100 { "Áudio: " } else { "Idioma: " };
            let mut language_line =
                vec![label.into(), self.episode_filters.language.as_emoji().into(), " ".into(), "<l>".bold().yellow()];
            if area.width >= 100 {
                language_line.insert(3, "Disponíveis: ".into());
            }
            Paragraph::new(Line::from(language_line)).render(language_area, buf);
        }
    }

    fn download_process_started(&self) -> bool {
        self.download_all_episodes_state.process_started()
    }

    fn search_by_language(&mut self) {
        self.episodes = None;
        self.episode_filters.language = self.get_current_selected_language();
        self.search_episodes();
    }

    fn handle_key_events(&mut self, key_event: KeyEvent) {
        if self.is_list_languages_open {
            match key_event.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    self.local_action_tx.send(AnimePageActions::ScrollDownAvailbleLanguages).ok();
                },
                KeyCode::Char('k') | KeyCode::Up => {
                    self.local_action_tx.send(AnimePageActions::ScrollUpAvailbleLanguages).ok();
                },
                KeyCode::Enter | KeyCode::Char('s') => {
                    self.local_action_tx.send(AnimePageActions::SearchByLanguage).ok();
                },
                KeyCode::Char('l') | KeyCode::Esc => {
                    self.local_action_tx.send(AnimePageActions::ToggleAvailableLanguagesList).ok();
                },
                _ => {},
            }
        } else if self.state != PageState::SearchingEpisodeData {
            if self.download_process_started() {
                match key_event.code {
                    KeyCode::Esc => {
                        if self.download_all_episodes_state.phase == DownloadPhase::DownloadingEpisodes {
                            self.local_action_tx.send(AnimePageActions::AskAbortProcces).ok();
                        } else if self.download_all_episodes_state.phase == DownloadPhase::AskAbortProcess {
                            self.download_all_episodes_state.continue_download();
                        } else {
                            self.local_action_tx.send(AnimePageActions::CancelDownloadAll).ok();
                        }
                    },

                    KeyCode::Enter => {
                        if self.download_all_episodes_state.phase == DownloadPhase::AskAbortProcess {
                            self.local_action_tx.send(AnimePageActions::AbortDownloadAllEpisodes).ok();
                        } else {
                            self.local_action_tx.send(AnimePageActions::ConfirmDownloadAll).ok();
                        }
                    },

                    _ => {},
                }
            } else {
                match key_event.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        self.local_action_tx.send(AnimePageActions::ScrollEpisodeDown).ok();
                    },
                    KeyCode::Char('k') | KeyCode::Up => {
                        self.local_action_tx.send(AnimePageActions::ScrollEpisodeUp).ok();
                    },
                    KeyCode::Char('t') => {
                        self.local_action_tx.send(AnimePageActions::ToggleOrder).ok();
                    },
                    KeyCode::Char('r') | KeyCode::Enter => {
                        self.local_action_tx.send(AnimePageActions::ReadEpisode).ok();
                    },
                    KeyCode::Char('d') => {
                        self.local_action_tx.send(AnimePageActions::DownloadEpisode).ok();
                    },
                    KeyCode::Char('a') => {
                        self.local_action_tx.send(AnimePageActions::AskDownloadAllEpisodes).ok();
                    },
                    KeyCode::Char('l') => {
                        self.local_action_tx.send(AnimePageActions::ToggleAvailableLanguagesList).ok();
                    },
                    KeyCode::Char('w') => {
                        self.local_action_tx.send(AnimePageActions::SearchNextEpisodePage).ok();
                    },
                    KeyCode::Char('b') => {
                        self.local_action_tx.send(AnimePageActions::SearchPreviousEpisodePage).ok();
                    },
                    KeyCode::Char('m') => {
                        if !self.bookmark_state.auto_bookmark {
                            self.local_action_tx.send(AnimePageActions::BookMarkEpisodeSelected).ok();
                        }
                    },
                    KeyCode::Tab => {
                        self.local_action_tx.send(AnimePageActions::GoToReadBookmarkedEpisode).ok();
                    },
                    KeyCode::Char(digit) if digit.is_ascii_digit() => {
                        self.local_action_tx.send(AnimePageActions::JumpToEpisode(digit)).ok();
                    },

                    _ => {},
                }
            }
        }
    }

    fn abort_tasks(&mut self) {
        self.tasks.abort_all();
    }

    fn scroll_episode_down(&mut self) {
        self.clear_episode_jump();
        if let Some(episodes) = self.episodes.as_mut() {
            episodes.state.next();
        }
    }

    fn scroll_episode_up(&mut self) {
        self.clear_episode_jump();
        if let Some(episodes) = self.episodes.as_mut() {
            episodes.state.previous();
        }
    }

    fn toggle_episode_order(&mut self) {
        self.clear_episode_jump();
        self.episode_filters.order = self.episode_filters.order.toggle();
        self.search_episodes();
    }

    fn clear_episode_jump(&mut self) {
        self.episode_jump_buffer.clear();
        self.last_episode_jump_at = None;
        self.pending_episode_selection = None;
    }

    fn queue_episode_jump(&mut self, digit: char) {
        const INPUT_TIMEOUT: Duration = Duration::from_millis(900);
        if self.last_episode_jump_at.is_none_or(|last| last.elapsed() > INPUT_TIMEOUT) {
            self.episode_jump_buffer.clear();
        }
        self.episode_jump_buffer.push(digit);
        self.last_episode_jump_at = Some(Instant::now());

        let target = self.episode_jump_buffer.clone();
        if let Some(episodes) = self.episodes.as_mut() {
            if let Some(index) = episodes
                .widget
                .episodes
                .iter()
                .position(|item| episode_number_matches(&item.episode.episode_number, &target))
            {
                episodes.state.select(Some(index));
                self.pending_episode_selection = None;
                return;
            }

            let Ok(number) = target.parse::<u32>() else {
                return;
            };
            if number == 0 || number > episodes.pagination.total_items {
                return;
            }
            let index = match self.episode_filters.order {
                EpisodeOrderBy::Ascending => number.saturating_sub(1),
                EpisodeOrderBy::Descending => episodes.pagination.total_items.saturating_sub(number),
            };
            let target_page = index / episodes.pagination.items_per_page + 1;
            if target_page != episodes.pagination.current_page {
                episodes.pagination.current_page = target_page;
                self.pending_episode_selection = Some(target);
                self.search_episodes();
            }
        }
    }

    fn scroll_language_down(&mut self) {
        self.available_languages_state.select_next();
    }

    fn scroll_language_up(&mut self) {
        self.available_languages_state.select_previous();
    }

    fn toggle_available_languages_list(&mut self) {
        self.is_list_languages_open = !self.is_list_languages_open;
    }

    fn get_current_selected_episode_mut(&mut self) -> Option<&mut EpisodeItem> {
        match self.episodes.as_mut() {
            Some(episodes_data) => match episodes_data.state.selected {
                Some(selected_episode_index) => episodes_data.widget.episodes.get_mut(selected_episode_index),
                None => None,
            },
            None => None,
        }
    }

    fn _get_current_selected_episode(&self) -> Option<&EpisodeItem> {
        match self.episodes.as_ref() {
            Some(episodes_data) => match episodes_data.state.selected {
                Some(selected_episode_index) => episodes_data.widget.episodes.get(selected_episode_index),
                None => None,
            },
            None => None,
        }
    }

    fn read_episode(&mut self) {
        self.state = PageState::SearchingEpisodeData;
        match self.get_current_selected_episode_mut() {
            Some(episode_selected) => {
                episode_selected.set_normal_state();
                let id_episode = episode_selected.episode.id.clone();
                let anime_id = self.anime.id.clone();
                let local_tx = self.local_event_tx.clone();
                let client = Arc::clone(&self.anime_provider);

                tokio::spawn(async move {
                    let search_episode_response = client.read_episode(&id_episode, &anime_id).await;

                    match search_episode_response {
                        Ok((episode, anime_to_read)) => {
                            local_tx.send(AnimePageEvents::ReadSuccesful(episode, anime_to_read)).ok();
                        },
                        Err(e) => {
                            write_to_error_log(error_log::ErrorType::Error(
                                format!("cannot read episode with id {id_episode} of anime with id {anime_id}, more details : {e}")
                                    .into(),
                            ));
                            local_tx.send(AnimePageEvents::ReadError(id_episode)).ok();
                        },
                    }
                });
            },
            None => self.state = PageState::DisplayingEpisodes,
        }
    }

    fn get_current_selected_language(&self) -> Languages {
        match self.available_languages_state.selected() {
            Some(index) => self.anime.languages[index],
            None => self.episode_filters.language,
        }
    }

    fn search_next_episodes(&mut self) {
        if let Some(episodes) = self.episodes.as_mut()
            && episodes.pagination.can_go_next_page()
        {
            episodes.pagination.go_next_page();
            self.search_episodes();
        }
    }

    fn search_previous_episodes(&mut self) {
        if let Some(episodes) = self.episodes.as_mut()
            && episodes.pagination.can_go_previous_page()
        {
            episodes.pagination.go_previous_page();
            self.search_episodes();
        }
    }

    fn search_episodes(&mut self) {
        self.state = PageState::SearchingEpisodes;
        let anime_id = self.anime.id.clone();
        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);

        let pagination =
            if let Some(episodes) = self.episodes.as_ref() { episodes.pagination.clone() } else { Pagination::default() };
        let filters = self.episode_filters.clone();

        self.tasks.spawn(async move {
            let response = client.get_episodes(&anime_id, filters, pagination).await;

            match response {
                Ok(res) => {
                    tx.send(AnimePageEvents::LoadEpisodes(Some(res))).ok();
                },
                Err(e) => {
                    write_to_error_log(e.into());
                },
            }
        });
    }

    fn check_episodes_read(&mut self) {
        let conn = Database::get_connection().unwrap();
        let database = Database::new(&conn);
        let history = database.get_episodes_history_status(&self.anime.id);
        match history {
            Ok(his) => {
                if let Some(episodes) = self.episodes.as_mut() {
                    for item in episodes.widget.episodes.iter_mut() {
                        let episode_found = his.iter().find(|chap| chap.id == item.episode.id);
                        if let Some(chapt) = episode_found {
                            item.is_read = chapt.is_read;
                            item.is_downloaded = chapt.is_downloaded
                        }
                    }
                }
            },
            Err(e) => {
                write_to_error_log(error_log::ErrorType::Error(Box::new(e)));
            },
        }
    }

    fn clear_episodes_as_bookmarked(&mut self) {
        if let Some(episodes) = self.episodes.as_mut() {
            episodes.widget.episodes.iter_mut().for_each(|chap| chap.is_bookmarked = false);
        }
    }

    fn bookmark_current_episode_selected(&mut self, database: &mut dyn Bookmark) {
        self.clear_episodes_as_bookmarked();
        let anime_id = self.anime.id.clone();
        let anime_title = self.anime.title.clone();
        let cover_img_url = self.anime.cover_img_url.clone();
        let provider = self.anime_provider.name();
        let episode_language = self.get_current_selected_language();
        if let Some(episode_selected) = self.get_current_selected_episode_mut() {
            let episode_to_bookmark: EpisodeToBookmark = EpisodeToBookmark {
                episode_id: &episode_selected.episode.id,
                anime_id: &anime_id,
                episode_title: &episode_selected.episode.title,
                anime_title: &anime_title,
                anime_cover_url: Some(&cover_img_url),
                translated_language: episode_language,
                page_number: None,
                provider,
            };

            match database.bookmark(episode_to_bookmark) {
                Ok(()) => episode_selected.is_bookmarked = true,
                Err(e) => write_to_error_log(ErrorType::Error(e)),
            }
        }
    }

    fn get_episode_bookmarked_from_db(&mut self, datatabase: impl RetrieveBookmark) {
        match datatabase.get_bookmarked(&self.anime.id) {
            Ok(maybe_episode) => match maybe_episode {
                Some(episode) => {
                    self.local_event_tx.send(AnimePageEvents::FetchEpisodeBookmarked(episode)).ok();
                },
                None => {
                    self.bookmark_state.phase = BookmarkPhase::NotFoundDatabase;
                },
            },
            Err(e) => write_to_error_log(ErrorType::Error(e)),
        };
    }

    fn fetch_episode_bookmarked(&mut self, bookmarked_episode: EpisodeBookmarked) {
        let sender = self.local_event_tx.clone();
        self.bookmark_state.phase = BookmarkPhase::SearchingFromApi;
        let client = Arc::clone(&self.anime_provider);

        self.tasks.spawn(async move {
            let response = client.fetch_episode_bookmarked(bookmarked_episode).await;

            match response {
                Ok(response) => {
                    sender.send(AnimePageEvents::ReadEpisodeBookmarked(response.0, response.1)).ok();
                },
                Err(e) => {
                    #[cfg(not(test))]
                    {
                        write_to_error_log(ErrorType::Error(e));
                    }
                    sender.send(AnimePageEvents::FetchBookmarkFailed).ok();
                },
            }
        });
    }

    fn download_episode_selected(&mut self) {
        let anime_id = self.anime.id.clone();
        let id_safe_for_download = self.anime.id_safe_for_download.clone();
        let anime_title = self.anime.title.clone();
        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);
        let anime_tracker = self.anime_tracker.clone();

        self.state = PageState::DownloadingEpisodes;
        if let Some(item) = self.get_current_selected_episode_mut() {
            if item.download_loading_state.is_some() {
                return;
            }
            item.set_normal_state();
            item.download_loading_state = Some(0.001);
            let config = AnimeTuiConfig::get();

            tokio::spawn(download_single_episode(DownloadSingleEpisode {
                client,
                anime_tracker,
                anime_id,
                anime_id_safe_for_download: id_safe_for_download,
                anime_title,
                episode: item.episode.clone(),
                config: config.clone(),
                tx,
            }));
        }
    }

    fn set_episode_finished_downloading(&mut self, episode_id: String) {
        if let Some(episodes) = self.episodes.as_mut()
            && let Some(chap) = episodes.widget.episodes.iter_mut().find(|chap| chap.episode.id == episode_id)
        {
            chap.download_loading_state = None;
            self.local_event_tx.send(AnimePageEvents::CheckEpisodeStatus).ok();
        }
    }

    fn save_download_status(&mut self, id_episode: String, title: String) {
        let conn = Database::get_connection().unwrap();
        let database = Database::new(&conn);

        let save_download_operation = database.set_episode_downloaded(SetEpisodeDownloaded {
            id: &id_episode,
            title: &title,
            anime_id: &self.anime.id,
            anime_title: &self.anime.title,
            img_url: Some(&self.anime.cover_img_url),
            provider: self.anime_provider.name(),
        });

        if let Err(e) = save_download_operation {
            write_to_error_log(error_log::ErrorType::Error(Box::new(e)));
        }
    }

    fn set_download_progress_for_episode(&mut self, progress: f64, id_episode: String) {
        if let Some(episodes) = self.episodes.as_mut()
            && let Some(chap) = episodes.widget.episodes.iter_mut().find(|chap| chap.episode.id == id_episode)
        {
            chap.download_loading_state = Some(progress);
        }
    }

    fn set_episode_download_error(&mut self, episode_id: String) {
        if let Some(episodes) = self.episodes.as_mut()
            && let Some(episode) = episodes.widget.episodes.iter_mut().find(|chap| chap.episode.id == episode_id)
        {
            episode.set_download_error();
        }
    }

    fn set_episode_read_error(&mut self, episode_id: String) {
        self.state = PageState::DisplayingEpisodes;
        if let Some(episodes) = self.episodes.as_mut()
            && let Some(episode) = episodes.widget.episodes.iter_mut().find(|chap| chap.episode.id == episode_id)
        {
            episode.set_read_error();
        }
    }

    fn load_episodes(&mut self, response: Option<GetEpisodesResponse>) {
        self.state = PageState::DisplayingEpisodes;
        match response {
            Some(response) => {
                let mut list_state = tui_widget_list::ListState::default();

                let episode_widget = EpisodesListWidget::from_response(response.episodes);
                let selected = self
                    .pending_episode_selection
                    .take()
                    .and_then(|target| {
                        episode_widget
                            .episodes
                            .iter()
                            .position(|item| episode_number_matches(&item.episode.episode_number, &target))
                    })
                    .unwrap_or(0);
                list_state.select((!episode_widget.episodes.is_empty()).then_some(selected));

                let episodes = match &self.episodes {
                    Some(episodes) => Some(EpisodesData {
                        state: list_state,
                        widget: episode_widget,
                        pagination: episodes.pagination.clone(),
                    }),
                    None => Some(EpisodesData {
                        state: list_state,
                        widget: episode_widget,
                        pagination: Pagination::from_total_items(response.total_episodes),
                    }),
                };

                self.episodes = episodes;
                self.local_event_tx.send(AnimePageEvents::CheckEpisodeStatus).ok();
            },
            None => {
                self.state = PageState::EpisodesNotFound;
                self.episodes = None;
            },
        }
    }

    fn set_anime_download_progress(&mut self) {
        self.download_all_episodes_state.set_download_progress();
    }

    fn ask_download_all_episodes(&mut self) {
        self.download_all_episodes_state.ask_for_confirmation();
    }

    fn confirm_download_all_episodes(&mut self) {
        self.download_all_episodes_state.fetch_episodes_data();
        let anime_id = self.anime.id.clone();
        let anime_id_safe_for_download = self.anime.id_safe_for_download.clone();
        let anime_title = self.anime.title.clone();
        let lang = self.get_current_selected_language();
        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);
        let config = AnimeTuiConfig::get();
        self.tasks.spawn(download_all_episodes(DownloadAllEpisodes {
            client,
            anime_id,
            anime_id_safe_for_download,
            anime_title,
            lang,
            config: config.clone(),
            tx,
        }));
    }

    fn cancel_download_all_episodes(&mut self) {
        if !self.download_all_episodes_state.is_downloading() {
            self.state = PageState::DisplayingEpisodes;
            self.download_all_episodes_state.cancel();
        }
    }

    fn start_download_all_episodes(&mut self, total_episodes: f64) {
        self.download_all_episodes_state.start_download();
        self.download_all_episodes_state.set_total_episodes(total_episodes);
        self.download_all_episodes_state
            .set_download_location(AppDirectories::AnimeDownloads.get_full_path().join(&self.anime.title));
    }

    pub fn is_downloading_all_episodes(&self) -> bool {
        self.download_all_episodes_state.is_downloading()
    }

    fn finish_download_all_episodes(&mut self) {
        self.download_all_episodes_state.reset();
        self.state = PageState::DisplayingEpisodes;
        self.local_event_tx.send(AnimePageEvents::CheckEpisodeStatus).ok();
    }

    fn ask_abort_download_episodes(&mut self) {
        self.download_all_episodes_state.ask_abort_proccess();
    }

    fn abort_download_all_episodes(&mut self) {
        self.download_all_episodes_state.abort_proccess();
        self.tasks.abort_all();
        self.local_event_tx.send(AnimePageEvents::CheckEpisodeStatus).ok();
    }

    fn set_download_all_episodes_error(&mut self) {
        self.download_all_episodes_state.set_download_error();
    }

    fn search_cover(&mut self) {
        if self.picker.is_none() {
            return;
        }
        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);
        let url = self.anime.cover_img_url.clone();

        self.tasks.spawn(async move {
            let response = client.get_image(&url).await;
            match response {
                Ok(res) => {
                    tx.send(AnimePageEvents::LoadCover(res)).ok();
                },
                Err(e) => {
                    write_to_error_log(e.into());
                },
            }
        });
    }

    fn load_cover(&mut self, img: DynamicImage) {
        let fixed_protocol = self.picker.as_mut().unwrap().new_protocol(img, self.cover_area, Resize::Fit(None));
        if let Ok(protocol) = fixed_protocol {
            self.image_state = Some(protocol);
        }
    }

    fn handle_mouse_events(&mut self, mouse_event: MouseEvent) {
        if self.is_list_languages_open {
            match mouse_event.kind {
                MouseEventKind::ScrollUp => {
                    self.local_action_tx.send(AnimePageActions::ScrollUpAvailbleLanguages).ok();
                },
                MouseEventKind::ScrollDown => {
                    self.local_action_tx.send(AnimePageActions::ScrollDownAvailbleLanguages).ok();
                },
                _ => {},
            }
        } else {
            match mouse_event.kind {
                MouseEventKind::ScrollUp => {
                    self.local_action_tx.send(AnimePageActions::ScrollEpisodeUp).ok();
                },
                MouseEventKind::ScrollDown => {
                    self.local_action_tx.send(AnimePageActions::ScrollEpisodeDown).ok();
                },
                _ => {},
            }
        }
    }

    fn fetch_bookmarked_episode_failed(&mut self) {
        self.bookmark_state.phase = BookmarkPhase::FailedToFetch;
    }

    fn read_episode_bookmarked(&mut self, episode: EpisodeToRead, list_of_episodes: ListOfEpisodes) {
        self.bookmark_state.phase = BookmarkPhase::default();

        self.global_event_tx
            .as_ref()
            .unwrap()
            .send(Events::ReadEpisode(episode, AnimeToRead {
                title: self.anime.title.clone(),
                anime_id: self.anime.id.clone(),
                cover_img_url: self.anime.cover_img_url.clone(),
                provider: self.anime_provider.name(),
                list: list_of_episodes,
            }))
            .ok();
    }

    fn track_anime(&self, tracker: Option<S>, anime_title: String, episode_number: u32, installment_number: Option<u32>) {
        let tx = self.local_event_tx.clone();
        track_anime(tracker, anime_title, episode_number, installment_number, move |error| {
            tx.send(AnimePageEvents::TrackingFailed(error)).ok();
        });
    }

    fn log_tracking_anime_error(&self, message: String) {
        write_to_error_log(format_error_message_tracking_reading_history("", self.anime.title.clone(), message).into());
    }

    fn tick(&mut self) {
        if self.download_process_started() {
            self.download_all_episodes_state.tick();
        } else if self.bookmark_state.phase == BookmarkPhase::SearchingFromApi {
            self.bookmark_state.loader.calc_next();
        }

        while let Ok(background_event) = self.local_event_rx.try_recv() {
            match background_event {
                AnimePageEvents::TrackingFailed(error_message) => self.log_tracking_anime_error(error_message),
                AnimePageEvents::ReadEpisodeBookmarked(episode, list) => self.read_episode_bookmarked(episode, list),
                AnimePageEvents::FetchBookmarkFailed => self.fetch_bookmarked_episode_failed(),
                AnimePageEvents::FetchEpisodeBookmarked(episode_bookmarked) => {
                    self.fetch_episode_bookmarked(episode_bookmarked);
                },
                AnimePageEvents::LoadCover(img) => self.load_cover(img),
                AnimePageEvents::SearchCover => self.search_cover(),
                AnimePageEvents::FinishedDownloadingAllEpisodes => self.finish_download_all_episodes(),
                AnimePageEvents::DownloadAllEpisodesError => self.set_download_all_episodes_error(),
                AnimePageEvents::StartDownloadProgress(total_episodes) => self.start_download_all_episodes(total_episodes),
                AnimePageEvents::SetDownloadAllEpisodesProgress => self.set_anime_download_progress(),
                AnimePageEvents::ReadError(episode_id) => {
                    self.set_episode_read_error(episode_id);
                },
                AnimePageEvents::DownloadError(episode_id) => self.set_episode_download_error(episode_id),
                AnimePageEvents::SetDownloadProgress(progress, id_episode) => {
                    self.set_download_progress_for_episode(progress, id_episode)
                },
                AnimePageEvents::SaveEpisodeDownloadStatus(id_episode, title) => self.save_download_status(id_episode, title),
                AnimePageEvents::EpisodeFinishedDownloading(id_episode) => self.set_episode_finished_downloading(id_episode),
                AnimePageEvents::SearchEpisodes => self.search_episodes(),
                AnimePageEvents::LoadEpisodes(response) => self.load_episodes(response),
                AnimePageEvents::CheckEpisodeStatus => {
                    self.check_episodes_read();
                },

                AnimePageEvents::ReadSuccesful(episode_to_read, list) => {
                    self.state = PageState::DisplayingEpisodes;

                    self.global_event_tx
                        .as_ref()
                        .unwrap()
                        .send(Events::ReadEpisode(episode_to_read, AnimeToRead {
                            title: self.anime.title.clone(),
                            anime_id: self.anime.id.clone(),
                            cover_img_url: self.anime.cover_img_url.clone(),
                            provider: self.anime_provider.name(),
                            list,
                        }))
                        .ok();
                },
            }
        }
        while self.tasks.try_join_next().is_some() {}
    }

    pub fn needs_redraw_on_tick(&self) -> bool {
        // Image and episode completion events already request a redraw when they arrive.
        // Keeping the screen hot while a cover is unavailable (or unsupported by the
        // terminal) made the whole TUI redraw forever at the tick rate.
        !self.local_event_rx.is_empty() || self.episodes.is_none()
    }

    #[cfg(test)]
    fn get_index_episode_selected(&self) -> usize {
        self.episodes.as_ref().unwrap().state.selected.unwrap()
    }

    #[cfg(test)]
    fn get_episode_data(&self) -> EpisodesData {
        self.episodes.as_ref().cloned().unwrap()
    }

    #[cfg(test)]
    pub fn start_downloading_all_episodes(&mut self) {
        self.start_download_all_episodes(10.0);
    }
}

impl<T, S> Component for AnimePage<T, S>
where
    T: AnimePageProvider,
    S: AnimeTracker,
{
    type Actions = AnimePageActions;

    fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let layout = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(15), Constraint::Percentage(85)]);

        let [cover_area, information_area] = layout.areas(area);

        self.render_cover(cover_area, frame.buffer_mut());
        self.render_anime_information(information_area, frame);
    }

    fn update(&mut self, action: Self::Actions) {
        match action {
            AnimePageActions::GoToReadBookmarkedEpisode => {
                let connection = Database::get_connection();
                if let Ok(conn) = connection {
                    let database = Database::new(&conn);

                    self.get_episode_bookmarked_from_db(database);
                }
            },
            AnimePageActions::BookMarkEpisodeSelected => {
                let connection = Database::get_connection();

                if let Ok(conn) = connection {
                    let mut database = Database::new(&conn);

                    self.bookmark_current_episode_selected(&mut database);
                }
            },
            AnimePageActions::AbortDownloadAllEpisodes => self.abort_download_all_episodes(),
            AnimePageActions::AskAbortProcces => self.ask_abort_download_episodes(),
            AnimePageActions::SearchByLanguage => self.search_by_language(),
            AnimePageActions::CancelDownloadAll => self.cancel_download_all_episodes(),
            AnimePageActions::AskDownloadAllEpisodes => self.ask_download_all_episodes(),
            AnimePageActions::ConfirmDownloadAll => self.confirm_download_all_episodes(),
            AnimePageActions::SearchPreviousEpisodePage => self.search_previous_episodes(),
            AnimePageActions::SearchNextEpisodePage => self.search_next_episodes(),
            AnimePageActions::ScrollDownAvailbleLanguages => self.scroll_language_down(),
            AnimePageActions::ScrollUpAvailbleLanguages => self.scroll_language_up(),
            AnimePageActions::ToggleAvailableLanguagesList => self.toggle_available_languages_list(),
            AnimePageActions::ScrollEpisodeUp => self.scroll_episode_up(),
            AnimePageActions::ScrollEpisodeDown => self.scroll_episode_down(),
            AnimePageActions::ToggleOrder => {
                if self.state != PageState::SearchingEpisodes {
                    self.toggle_episode_order()
                }
            },
            AnimePageActions::ReadEpisode => {
                if self.state != PageState::SearchingEpisodeData {
                    self.read_episode();
                }
            },

            AnimePageActions::DownloadEpisode => self.download_episode_selected(),
            AnimePageActions::JumpToEpisode(digit) => self.queue_episode_jump(digit),
        }
    }

    fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key_event) => self.handle_key_events(key_event),
            Events::Mouse(mouse_event) => self.handle_mouse_events(mouse_event),
            Events::Resize(_, _) => {
                self.image_state = None;
                self.cover_area = Rect::default();
                self.local_event_tx.send(AnimePageEvents::SearchCover).ok();
            },
            Events::Tick => self.tick(),
            _ => {},
        }
    }

    fn clean_up(&mut self) {
        self.abort_tasks();
        self.anime.genres = vec![];
        self.anime.description = String::new();
    }
}

#[cfg(test)]
mod test {
    use std::error::Error;
    use std::time::Duration;

    use pretty_assertions::assert_eq;
    use tokio::time::timeout;

    use self::mpsc::unbounded_channel;
    use super::*;
    use crate::backend::anime_provider::Episode;
    use crate::backend::anime_provider::mock::MockAnimePageProvider;
    use crate::backend::database::EpisodeBookmarked;
    use crate::backend::tracker::AnimeTracker;
    use crate::global::test_utils::TrackerTest;
    use crate::view::widgets::press_key;

    fn get_episodes_response() -> GetEpisodesResponse {
        GetEpisodesResponse {
            episodes: vec![Episode::default(), Episode::default()],
            total_episodes: 30,
        }
    }

    fn render_episodes<T: AnimePageProvider, S: AnimeTracker>(anime_page: &mut AnimePage<T, S>) {
        let area = Rect::new(0, 0, 50, 50);
        let mut buf = Buffer::empty(area);
        let episodes = anime_page.episodes.as_mut().unwrap();
        StatefulWidget::render(episodes.widget.clone(), area, &mut buf, &mut episodes.state);
    }

    fn render_available_languages_list<T: AnimePageProvider, S: AnimeTracker>(anime_page: &mut AnimePage<T, S>) {
        let area = Rect::new(0, 0, 50, 50);
        let mut buf = Buffer::empty(area);
        let languages: Vec<String> = anime_page.anime.languages.iter().map(|lang| lang.as_human_readable()).collect();
        let list = List::new(languages);

        StatefulWidget::render(list, area, &mut buf, &mut anime_page.available_languages_state);
    }

    #[tokio::test]
    async fn key_events_trigger_expected_actions() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        // Scroll down episodes list
        press_key(&mut anime_page, KeyCode::Char('j'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ScrollEpisodeDown, action);

        // Scroll up episodes list
        press_key(&mut anime_page, KeyCode::Char('k'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ScrollEpisodeUp, action);

        // toggle episode order
        press_key(&mut anime_page, KeyCode::Char('t'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ToggleOrder, action);

        // Go next episode page
        press_key(&mut anime_page, KeyCode::Char('w'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::SearchNextEpisodePage, action);

        // Go previous episode page
        press_key(&mut anime_page, KeyCode::Char('b'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::SearchPreviousEpisodePage, action);

        // Open available_languages list
        press_key(&mut anime_page, KeyCode::Char('l'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ToggleAvailableLanguagesList, action);

        anime_page.toggle_available_languages_list();

        // scroll down available languages list
        press_key(&mut anime_page, KeyCode::Char('j'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ScrollDownAvailbleLanguages, action);

        // scroll down available languages list
        press_key(&mut anime_page, KeyCode::Char('k'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ScrollUpAvailbleLanguages, action);

        // search by a language selected
        press_key(&mut anime_page, KeyCode::Char('s'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::SearchByLanguage, action);

        // close available languages list
        press_key(&mut anime_page, KeyCode::Esc);
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ToggleAvailableLanguagesList, action);

        anime_page.toggle_available_languages_list();

        // download episode
        press_key(&mut anime_page, KeyCode::Char('d'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::DownloadEpisode, action);

        // start download all episode proccess
        press_key(&mut anime_page, KeyCode::Char('a'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::AskDownloadAllEpisodes, action);

        anime_page.ask_download_all_episodes();

        // confirm download all episodes
        press_key(&mut anime_page, KeyCode::Enter);
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ConfirmDownloadAll, action);

        anime_page.confirm_download_all_episodes();

        // cancel download all episodes operation
        press_key(&mut anime_page, KeyCode::Esc);
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::CancelDownloadAll, action);

        anime_page.cancel_download_all_episodes();

        // read a episode
        press_key(&mut anime_page, KeyCode::Char('r'));
        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ReadEpisode, action);
    }

    #[tokio::test]
    async fn typing_an_episode_number_selects_it_and_opens_its_page() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());
        let first_page = (1..=16)
            .map(|number| Episode {
                episode_number: number.to_string(),
                ..Episode::default()
            })
            .collect();
        anime_page.load_episodes(Some(GetEpisodesResponse {
            episodes: first_page,
            total_episodes: 40,
        }));

        anime_page.queue_episode_jump('3');
        assert_eq!(2, anime_page.get_index_episode_selected());

        anime_page.queue_episode_jump('3');
        assert_eq!(3, anime_page.get_episode_data().pagination.current_page);

        let third_page = (33..=40)
            .map(|number| Episode {
                episode_number: number.to_string(),
                ..Episode::default()
            })
            .collect();
        anime_page.load_episodes(Some(GetEpisodesResponse {
            episodes: third_page,
            total_episodes: 40,
        }));

        assert_eq!(0, anime_page.get_index_episode_selected());
        assert_eq!("33", anime_page._get_current_selected_episode().unwrap().episode.episode_number);
    }

    #[tokio::test]
    async fn listen_to_key_events_based_on_conditions() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        assert!(!anime_page.is_list_languages_open);
        anime_page.handle_events(Events::Key(KeyCode::Char('j').into()));

        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ScrollEpisodeDown, action);

        anime_page.toggle_available_languages_list();
        anime_page.handle_events(Events::Key(KeyCode::Char('j').into()));

        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ScrollDownAvailbleLanguages, action);

        anime_page.toggle_available_languages_list();
        anime_page.ask_download_all_episodes();

        anime_page.handle_events(Events::Key(KeyCode::Enter.into()));

        let action = anime_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimePageActions::ConfirmDownloadAll, action);
    }

    async fn anime_page_initialized_correctly<T: AnimePageProvider, S: AnimeTracker>(anime_page: &mut AnimePage<T, S>) {
        assert_eq!(anime_page.episode_filters.language, Languages::default());

        assert_eq!(EpisodeOrderBy::default(), anime_page.episode_filters.order);

        assert_eq!(PageState::SearchingEpisodes, anime_page.state);

        assert!(!anime_page.is_list_languages_open);

        let first_event = anime_page.local_event_rx.recv().await.unwrap();

        assert!(first_event == AnimePageEvents::SearchEpisodes);
    }

    #[tokio::test]
    async fn handle_events() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        anime_page_initialized_correctly(&mut anime_page).await;
    }

    #[tokio::test]
    async fn handle_key_events() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());
        anime_page.state = PageState::SearchingEpisodes;

        anime_page.anime.languages = vec![Languages::default(), Languages::Spanish, Languages::German, Languages::Japanese];

        let action = AnimePageActions::ToggleOrder;
        anime_page.update(action);

        // when searching episodes avoid triggering another search by toggling order
        assert_eq!(EpisodeOrderBy::Ascending, anime_page.episode_filters.order);

        anime_page.state = PageState::DisplayingEpisodes;
        anime_page.load_episodes(Some(get_episodes_response()));
        render_episodes(&mut anime_page);

        let action = AnimePageActions::ToggleOrder;
        anime_page.update(action);

        assert_eq!(EpisodeOrderBy::Descending, anime_page.episode_filters.order);

        let action = AnimePageActions::ScrollEpisodeDown;
        anime_page.update(action);

        assert_eq!(1, anime_page.get_index_episode_selected());

        let action = AnimePageActions::ScrollEpisodeUp;
        anime_page.update(action);

        assert_eq!(0, anime_page.get_index_episode_selected());

        let action = AnimePageActions::SearchNextEpisodePage;
        anime_page.update(action);

        assert_eq!(2, anime_page.get_episode_data().pagination.current_page);

        let action = AnimePageActions::SearchPreviousEpisodePage;
        anime_page.update(action);

        assert_eq!(1, anime_page.get_episode_data().pagination.current_page);

        let action = AnimePageActions::ToggleAvailableLanguagesList;
        anime_page.update(action);

        assert!(anime_page.is_list_languages_open);

        let action = AnimePageActions::ScrollUpAvailbleLanguages;
        anime_page.update(action);

        render_available_languages_list(&mut anime_page);

        assert_eq!(3, anime_page.available_languages_state.selected().unwrap());

        anime_page.available_languages_state.select(Some(1));

        let action = AnimePageActions::ScrollDownAvailbleLanguages;
        anime_page.update(action);

        assert_eq!(2, anime_page.available_languages_state.selected().unwrap());

        let action = AnimePageActions::SearchByLanguage;
        anime_page.update(action);

        assert_eq!(PageState::SearchingEpisodes, anime_page.state);
        assert!(anime_page.episodes.is_none());

        let action = AnimePageActions::ToggleAvailableLanguagesList;
        anime_page.update(action);

        assert!(!anime_page.is_list_languages_open);

        let action = AnimePageActions::AskDownloadAllEpisodes;
        anime_page.update(action);

        assert!(anime_page.download_process_started());

        let action = AnimePageActions::ConfirmDownloadAll;
        anime_page.update(action);

        assert_eq!(DownloadPhase::FetchingEpisodesData, anime_page.download_all_episodes_state.phase);

        let action = AnimePageActions::CancelDownloadAll;
        anime_page.update(action);

        assert!(!anime_page.download_process_started());
    }

    #[tokio::test]
    async fn starts_episode_playback_without_terminal_image_support() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        anime_page.load_episodes(Some(get_episodes_response()));

        render_episodes(&mut anime_page);

        anime_page.scroll_episode_down();

        anime_page.read_episode();

        assert_eq!(PageState::SearchingEpisodeData, anime_page.state);
    }

    #[test]
    fn doesnt_search_anime_cover_if_picker_is_none() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        anime_page.search_cover();
    }

    #[derive(Default, Clone)]
    struct EpisodeTest {
        id: String,
        was_bookmarked: bool,
    }

    #[derive(Default, Clone)]
    struct TestDatabase {
        should_fail: bool,
        episode: EpisodeTest,
        episode_bookmarked: Option<EpisodeBookmarked>,
    }

    impl TestDatabase {
        fn new() -> Self {
            Self {
                should_fail: false,
                episode: EpisodeTest::default(),
                episode_bookmarked: None,
            }
        }

        fn with_bookmarked_episode(episode: EpisodeBookmarked) -> Self {
            Self {
                should_fail: false,
                episode: EpisodeTest::default(),
                episode_bookmarked: Some(episode),
            }
        }

        fn was_bookmarked(&self) -> bool {
            self.episode.was_bookmarked
        }
    }

    impl Bookmark for TestDatabase {
        fn bookmark(&mut self, _episode_to_bookmark: EpisodeToBookmark) -> Result<(), Box<dyn std::error::Error>> {
            self.episode.was_bookmarked = true;
            Ok(())
        }
    }

    impl RetrieveBookmark for TestDatabase {
        fn get_bookmarked(&self, _anime_id: &str) -> Result<Option<EpisodeBookmarked>, Box<dyn std::error::Error>> {
            Ok(self.episode_bookmarked.clone())
        }
    }

    #[tokio::test]
    async fn it_sends_event_to_bookmark_currently_selected_episode_on_key_press_if_auto_bookmark_is_false() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());
        anime_page.handle_events(Events::Key(KeyCode::Char('m').into()));

        let result = timeout(Duration::from_millis(250), anime_page.local_action_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(AnimePageActions::BookMarkEpisodeSelected, result)
    }

    #[tokio::test]
    async fn it_does_not_send_event_bookmark_episode_selected_if_auto_bookmark_is_true() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into()).auto_bookmark(true);
        anime_page.handle_events(Events::Key(KeyCode::Char('m').into()));

        assert!(anime_page.local_action_rx.is_empty());
    }

    #[test]
    fn it_bookmarks_currently_selected_episode() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        let episode_to_bookmark: EpisodeItem = EpisodeItem {
            episode: Episode {
                id: "id_episode_bookmarked".to_string(),
                ..Default::default()
            },
            ..Default::default()
        };

        let mut list_state = tui_widget_list::ListState::default();

        list_state.select(Some(0));

        anime_page.episodes = Some(EpisodesData {
            widget: EpisodesListWidget {
                episodes: vec![episode_to_bookmark, EpisodeItem::default()],
            },
            state: list_state,
            ..Default::default()
        });

        let mut test_database = TestDatabase::new();

        anime_page.bookmark_current_episode_selected(&mut test_database);

        let bookmarked_episode = anime_page
            .episodes
            .as_ref()
            .unwrap()
            .widget
            .episodes
            .iter()
            .find(|chap| chap.episode.id == "id_episode_bookmarked")
            .unwrap();

        assert!(bookmarked_episode.is_bookmarked);
    }

    #[test]
    fn it_only_bookmarks_one_episode_at_a_time() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        let mut list_state = tui_widget_list::ListState::default();

        list_state.select(Some(0));

        anime_page.episodes = Some(EpisodesData {
            widget: EpisodesListWidget {
                episodes: vec![
                    EpisodeItem {
                        is_bookmarked: true,
                        ..Default::default()
                    },
                    EpisodeItem {
                        is_bookmarked: true,
                        ..Default::default()
                    },
                ],
            },
            state: list_state,
            ..Default::default()
        });

        let mut test_database = TestDatabase::new();

        anime_page.bookmark_current_episode_selected(&mut test_database);

        let episodes = anime_page.get_episode_data();

        assert!(episodes.widget.episodes[0].is_bookmarked);
        assert!(!episodes.widget.episodes[1].is_bookmarked);
    }

    // clear all the events from initialization
    fn flush_events<T: AnimePageProvider, S: AnimeTracker>(anime_page: &mut AnimePage<T, S>) {
        while anime_page.local_event_rx.try_recv().is_ok() {}
    }

    #[test]
    fn it_does_not_redraw_forever_when_the_terminal_has_no_image_protocol() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        flush_events(&mut anime_page);
        anime_page.episodes = Some(EpisodesData::default());

        assert!(!anime_page.needs_redraw_on_tick());
    }

    #[tokio::test]
    async fn it_sends_event_to_fetch_episode_bookmarked_if_there_is_any() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        flush_events(&mut anime_page);

        let expected = EpisodeBookmarked {
            id: "episode_bookmarked".to_string(),
            ..Default::default()
        };

        let test_database = TestDatabase::with_bookmarked_episode(expected.clone());

        let expected = AnimePageEvents::FetchEpisodeBookmarked(expected);

        anime_page.get_episode_bookmarked_from_db(test_database);

        let result = timeout(Duration::from_millis(250), anime_page.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(expected, result);
    }

    #[test]
    fn it_is_set_as_bookmark_not_found_when_no_episode_is_bookmarked() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());

        flush_events(&mut anime_page);

        let test_database = TestDatabase::new();

        anime_page.get_episode_bookmarked_from_db(test_database);

        assert_eq!(anime_page.bookmark_state.phase, BookmarkPhase::NotFoundDatabase);
    }

    #[tokio::test]
    async fn it_send_event_to_read_bookmark_episode_by_pressing_tab() {
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::new().into());
        anime_page.handle_events(Events::Key(KeyCode::Tab.into()));

        let expected = AnimePageActions::GoToReadBookmarkedEpisode;

        let result = timeout(Duration::from_millis(250), anime_page.local_action_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(expected, result)
    }

    #[tokio::test]
    async fn it_sends_event_to_go_reader_page_from_bookmarked_episode() {
        let (tx, _) = unbounded_channel();

        let response = (
            EpisodeToRead {
                id: "bookmarked".to_string(),
                ..Default::default()
            },
            ListOfEpisodes::default(),
        );
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> = AnimePage::new(
            Anime::default(),
            None,
            MockAnimePageProvider::with_response_fetch_episode_bookmark_response(response.clone()).into(),
        )
        .with_global_sender(tx);

        flush_events(&mut anime_page);
        let episode_bookmarked: EpisodeBookmarked = EpisodeBookmarked {
            id: "bookmarked".to_string(),
            ..Default::default()
        };

        let expected = AnimePageEvents::ReadEpisodeBookmarked(response.0.clone(), response.1.clone());

        anime_page.fetch_episode_bookmarked(episode_bookmarked);

        let result = timeout(Duration::from_millis(250), anime_page.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(anime_page.bookmark_state.phase, BookmarkPhase::SearchingFromApi);
        assert_eq!(expected, result)
    }

    #[tokio::test]
    async fn it_sends_event_episode_bookmarked_failed_to_fetch() {
        let (tx, _) = unbounded_channel();
        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), None, MockAnimePageProvider::with_failing_response().into()).with_global_sender(tx);

        flush_events(&mut anime_page);

        anime_page.fetch_episode_bookmarked(EpisodeBookmarked::default());

        let expected = AnimePageEvents::FetchBookmarkFailed;

        let result = timeout(Duration::from_millis(250), anime_page.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(expected, result);
    }

    #[tokio::test]
    async fn if_anime_tracking_fails_it_sends_event_to_write_error_to_error_log_file() -> Result<(), Box<dyn Error>> {
        let expected_error_message = "some_error_message";
        let failing_tracker = TrackerTest::failing_with_error_message(expected_error_message);

        let mut anime_page: AnimePage<MockAnimePageProvider, TrackerTest> =
            AnimePage::new(Anime::default(), Some(Picker::new((1, 2))), MockAnimePageProvider::new().into());

        flush_events(&mut anime_page);

        anime_page.track_anime(Some(failing_tracker), "anime-test".to_string(), 1, Some(3));

        let expected = AnimePageEvents::TrackingFailed(expected_error_message.to_string());

        let result = timeout(Duration::from_millis(500), anime_page.local_event_rx.recv()).await?.unwrap();

        assert_eq!(expected, result);

        Ok(())
    }
}
