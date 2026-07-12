use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::text::{Line, ToSpan};
use ratatui::widgets::{Block, List, Paragraph, StatefulWidget, Widget, Wrap};
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;
use ratatui_image::{Resize, StatefulImage};
use throbber_widgets_tui::{Throbber, ThrobberState};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use crate::backend::database::{Bookmark, EpisodeToBookmark, EpisodeToSaveHistory, Database, AnimeReadingHistorySave};
use crate::backend::error_log::{ErrorType, write_to_error_log};
use crate::backend::anime_provider::{EpisodeReader, EpisodeToRead, ListOfEpisodes, AnimePanel, ReaderPageProvider};
use crate::backend::tracker::{AnimeTracker, track_anime};
use crate::backend::tui::Events;
use crate::common::format_error_message_tracking_reading_history;
use crate::config::AnimeTuiConfig;
use crate::global::{ERROR_STYLE, INSTRUCTIONS_STYLE};
use crate::view::widgets::Component;
use crate::view::widgets::reader::{PageItemState, PagesItem, PagesList, PagesListState};

#[derive(Debug, PartialEq, Clone, Default)]
pub enum PageSize {
    #[default]
    Normal,
    Wide,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AnimeReaderActions {
    BookMarkCurrentEpisode,
    SearchNextEpisode,
    SearchPreviousEpisode,
    NextPage,
    PreviousPage,
    ReloadPage,
    ExitReaderPage,
}

#[derive(Debug, PartialEq, Eq, Default)]
pub enum State {
    ManualBookmark,
    ErrorSearchingEpisode,
    DisplayingEpisodeNotFound,
    SearchingEpisode,
    #[default]
    SearchingPages,
}

#[derive(Debug, PartialEq, Clone)]
pub struct PageData {
    pub panel: AnimePanel,
    pub index: usize,
}

#[derive(Debug, PartialEq)]
pub enum AnimeReaderEvents {
    SaveReadingToDatabase,
    ErrorSearchingEpisode,
    EpisodeNotFound,
    LoadEpisode(EpisodeToRead),
    SearchNextEpisode(String),
    SearchPreviousEpisode(String),
    FetchPages,
    LoadPage(PageData),
    FailedPage(usize),
    ErrorTrackingReadingProgress(String),
}

pub struct Page {
    pub image_state: Option<Box<dyn StatefulProtocol>>,
    pub dimensions: Option<(u32, u32)>,
}

impl Page {
    pub fn new() -> Self {
        Self {
            image_state: None,
            dimensions: None,
        }
    }
}

pub struct AnimeReader<T, S>
where
    T: ReaderPageProvider,
    S: AnimeTracker,
{
    anime_title: String,
    anime_id: String,
    pub list_of_episodes: ListOfEpisodes,
    current_episode: EpisodeToRead,
    pages: Vec<Page>,
    pages_list: PagesList,
    current_page_size: PageSize,
    page_list_state: PagesListState,
    state: State,
    image_tasks: JoinSet<()>,
    picker: Picker,
    search_next_episode_loader: ThrobberState,
    api_client: Arc<T>,
    pub anime_tracker: Option<S>,
    pub auto_bookmark: bool,
    pub global_event_tx: Option<UnboundedSender<Events>>,
    pub local_action_tx: UnboundedSender<AnimeReaderActions>,
    pub local_action_rx: UnboundedReceiver<AnimeReaderActions>,
    pub local_event_tx: UnboundedSender<AnimeReaderEvents>,
    pub local_event_rx: UnboundedReceiver<AnimeReaderEvents>,
}

impl<T, S> Component for AnimeReader<T, S>
where
    T: ReaderPageProvider,
    S: AnimeTracker,
{
    type Actions = AnimeReaderActions;

    fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let buf = frame.buffer_mut();

        let layout = match self.current_page_size {
            PageSize::Normal => [Constraint::Percentage(30), Constraint::Percentage(40), Constraint::Percentage(30)],
            PageSize::Wide => [Constraint::Percentage(20), Constraint::Percentage(60), Constraint::Percentage(20)],
        };

        let [left, center, right] = Layout::horizontal(layout).areas(area);

        Block::bordered().render(left, buf);

        let index = self.current_page_index();
        let show_reload = if let Some(page) = self.pages.get_mut(index).filter(|page| page.image_state.is_some()) {
            let image = StatefulImage::new(None).resize(Resize::Fit(None));
            StatefulWidget::render(image, center, buf, page.image_state.as_mut().unwrap());
            let (width, height) = page.dimensions.unwrap();
            self.resize_based_on_image_size(width, height);

            false
        } else {
            let show_failed = self
                .pages_list
                .pages
                .get(index)
                .map(|page| page.state == PageItemState::FailedLoad)
                .unwrap_or(false);

            if show_failed {
                Block::bordered().title("Failed to load page").render(center, buf);
            } else {
                Block::bordered().title("Loading page").render(center, buf);
            }

            show_failed
        };

        self.render_page_list(left, buf);
        self.render_right_panel(buf, right, show_reload);
    }

    fn update(&mut self, action: Self::Actions) {
        match action {
            AnimeReaderActions::ExitReaderPage => self.exit(),
            AnimeReaderActions::BookMarkCurrentEpisode => self.bookmark_current_episode(),
            AnimeReaderActions::SearchPreviousEpisode => self.initiate_search_previous_episode(),
            AnimeReaderActions::SearchNextEpisode => self.initiate_search_next_episode(),
            AnimeReaderActions::NextPage => self.next_page(),
            AnimeReaderActions::PreviousPage => self.previous_page(),
            AnimeReaderActions::ReloadPage => self.reload_page(),
        }
    }

    fn handle_events(&mut self, events: crate::backend::tui::Events) {
        match events {
            Events::Key(key_event) => self.handle_key_events(key_event),
            Events::Mouse(mouse_event) => match mouse_event.kind {
                crossterm::event::MouseEventKind::ScrollUp => {
                    self.local_action_tx.send(AnimeReaderActions::PreviousPage).ok();
                },
                crossterm::event::MouseEventKind::ScrollDown => {
                    self.local_action_tx.send(AnimeReaderActions::NextPage).ok();
                },
                _ => {},
            },
            Events::Tick => self.tick(),
            _ => {},
        }
    }

    fn clean_up(&mut self) {
        self.image_tasks.abort_all();
        self.pages = vec![];
        self.pages_list.pages = vec![];
        self.page_list_state = PagesListState::default();
    }
}

impl<T, S> AnimeReader<T, S>
where
    T: ReaderPageProvider,
    S: AnimeTracker,
{
    pub fn new(episode: EpisodeToRead, anime_id: String, picker: Picker, api_client: Arc<T>) -> Self {
        let set: JoinSet<()> = JoinSet::new();
        let (local_action_tx, local_action_rx) = mpsc::unbounded_channel::<AnimeReaderActions>();
        let (local_event_tx, local_event_rx) = mpsc::unbounded_channel::<AnimeReaderEvents>();

        let num_page_bookmarked = episode.num_page_bookmarked;

        Self {
            global_event_tx: None,
            auto_bookmark: false,
            current_episode: episode,
            anime_title: String::default(),
            pages: vec![],
            anime_id,
            list_of_episodes: ListOfEpisodes::default(),
            page_list_state: PagesListState::new(num_page_bookmarked.map(|num| num as usize)),
            image_tasks: set,
            local_action_tx,
            local_action_rx,
            local_event_tx,
            local_event_rx,
            state: State::default(),
            anime_tracker: None,
            current_page_size: PageSize::default(),
            pages_list: PagesList::default(),
            search_next_episode_loader: ThrobberState::default(),
            picker,
            api_client,
        }
    }

    pub fn with_global_sender(mut self, sender: UnboundedSender<Events>) -> Self {
        self.global_event_tx = Some(sender);
        self
    }

    pub fn set_auto_bookmark(&mut self) {
        self.auto_bookmark = true;
    }

    pub fn with_list_of_episodes(mut self, list: ListOfEpisodes) -> Self {
        self.list_of_episodes = list;
        self
    }

    pub fn with_anime_title(mut self, title: String) -> Self {
        self.anime_title = title;
        self
    }

    pub fn with_anime_tracker(mut self, anime_tracker: Option<S>) -> Self {
        self.anime_tracker = anime_tracker;
        self
    }

    fn next_page(&mut self) {
        self.page_list_state.list_state.next();
        self.fetch_pages();
    }

    fn previous_page(&mut self) {
        self.page_list_state.list_state.previous();
        self.fetch_pages();
    }

    fn reload_page(&mut self) {
        self.fetch_page(self.current_page_index());
    }

    fn render_page_list(&mut self, area: Rect, buf: &mut Buffer) {
        let inner_area = area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });
        StatefulWidget::render(self.pages_list.clone(), inner_area, buf, &mut self.page_list_state);
    }

    fn load_page(&mut self, data: PageData) {
        match self.pages.get_mut(data.index) {
            Some(page) => {
                let protocol = self.picker.new_resize_protocol(data.panel.image_decoded);
                page.image_state = Some(protocol);
                page.dimensions = Some(data.panel.dimensions);
            },
            None => {
                // Todo! indicate that the page couldnot be loaded
            },
        };
        match self.pages_list.pages.get_mut(data.index) {
            Some(page_item) => page_item.state = PageItemState::FinishedLoad,
            None => {
                // Todo! indicate with an x that some page didnt load
            },
        }
    }

    fn resize_based_on_image_size(&mut self, width: u32, height: u32) {
        if width > height && width > 300 {
            self.current_page_size = PageSize::Wide;
        } else {
            self.current_page_size = PageSize::Normal;
        }
    }

    fn load_episode(&mut self, episode: EpisodeToRead) {
        self.clean_up();

        self.current_episode = episode;
        self.state = State::SearchingPages;

        self.init_fetching_pages();
        self.init_save_reading_history();
        self.track_anime_reading_history(self.anime_tracker.clone());
    }

    fn init_save_reading_history(&self) {
        self.local_event_tx.send(AnimeReaderEvents::SaveReadingToDatabase).ok();
    }

    fn current_page_index(&self) -> usize {
        self.page_list_state.list_state.selected.unwrap_or(0)
    }

    fn failed_page(&mut self, index: usize) {
        match self.pages_list.pages.get_mut(index) {
            Some(page_item) => page_item.state = PageItemState::FailedLoad,
            None => {
                // Todo! indicate that the page does not exist?
            },
        }
    }

    fn get_pages_to_fetch(&self) -> Vec<usize> {
        let pages = AnimeTuiConfig::get().amount_pages as usize;

        if self.pages.len() == 1 {
            return vec![0];
        }

        // Collect `pages` pages before and after index that are not yet loaded
        let curr = self.current_page_index();
        let start_index = curr.saturating_sub(pages);
        let end_index = curr.saturating_add(pages).min(self.pages.len().saturating_sub(1));

        if end_index > 0 {
            self.pages[start_index..=end_index]
                .iter()
                .enumerate()
                .filter_map(|(base_index, page)| match page.image_state {
                    Some(_) => None,
                    None => Some(base_index + start_index),
                })
                .collect()
        } else {
            vec![]
        }
    }

    fn fetch_page(&mut self, index: usize) {
        if let Some((url, item)) = self
            .current_episode
            .pages_url
            .get(index)
            .and_then(|page| self.pages_list.pages.get_mut(index).map(|item| (page, item)))
        {
            //NOTE:  This will need to become async atomic if this becomes an async function
            if item.state != PageItemState::Loading && item.state != PageItemState::FinishedLoad {
                let tx = self.local_event_tx.clone();
                let api_client = Arc::clone(&self.api_client);
                let url = url.clone();

                self.image_tasks.spawn(async move {
                    let response = api_client.search_anime_panel(url).await;

                    match response {
                        Ok(panel) => {
                            let page = PageData { panel, index };
                            tx.send(AnimeReaderEvents::LoadPage(page)).ok();
                        },
                        Err(e) => {
                            tx.send(AnimeReaderEvents::FailedPage(index)).ok();
                            write_to_error_log(ErrorType::Error(e));
                        },
                    }
                });

                item.state = PageItemState::Loading;
            }
        }
    }

    fn fetch_pages(&mut self) {
        for index in self.get_pages_to_fetch() {
            self.fetch_page(index);
        }
    }

    fn set_episode_not_found(&mut self) {
        self.state = State::DisplayingEpisodeNotFound;
    }

    fn set_error_searching_episode(&mut self) {
        self.state = State::ErrorSearchingEpisode;
    }

    fn set_current_episode_bookmarked(&mut self, num_page: Option<u32>, database: &mut dyn Bookmark) {
        let episode_to_bookmark = EpisodeToBookmark {
            episode_id: &self.current_episode.id,
            anime_id: &self.anime_id,
            episode_title: &self.current_episode.title,
            anime_title: &self.anime_title,
            anime_cover_url: None,
            translated_language: self.current_episode.language,
            page_number: num_page,
            provider: self.api_client.name(),
        };

        match database.bookmark(episode_to_bookmark) {
            Ok(()) => {
                let page_index = num_page.unwrap_or(0) as usize;
                self.state = State::ManualBookmark;
                self.pages_list.highlight_page_as_bookmarked(page_index);
                self.page_list_state.set_page_bookmarked(page_index);
            },
            Err(e) => {
                write_to_error_log(ErrorType::String(format!("Could not mark episode as bookmarked: more details : {e}").as_str()))
            },
        }
    }

    pub fn bookmark_current_episode(&mut self) {
        let connection = Database::get_connection();
        if let Ok(conn) = connection {
            let mut database = Database::new(&conn);
            self.set_current_episode_bookmarked(self.page_list_state.list_state.selected.map(|index| index as u32), &mut database);
        }
    }

    fn track_anime_reading_history(&self, anime_tracker: Option<S>) {
        let episode_to_track = self.current_episode.clone();
        let tx = self.local_event_tx.clone();

        track_anime(
            anime_tracker,
            self.anime_title.clone(),
            episode_to_track.number.sort_key as u32,
            episode_to_track.installment_number.clone().unwrap_or("0".to_string()).parse().ok(),
            move |error| {
                tx.send(AnimeReaderEvents::ErrorTrackingReadingProgress(error)).ok();
            },
        );
    }

    pub fn exit(&mut self) {
        if self.auto_bookmark {
            self.bookmark_current_episode()
        }
        self.global_event_tx.as_ref().unwrap().send(Events::GoBackAnimePage).ok();
    }

    fn render_right_panel(&mut self, buf: &mut Buffer, area: Rect, show_reload: bool) {
        let [instructions_area, information_era, status_area] =
            Layout::vertical([Constraint::Percentage(20), Constraint::Percentage(20), Constraint::Percentage(20)])
                .margin(2)
                .areas(area);

        let mut instructions = vec![
            Line::from(vec!["Go back: ".into(), "<Backspace>".to_span().style(*INSTRUCTIONS_STYLE)]),
            Line::from(vec!["Next episode: ".into(), "<w>".to_span().style(*INSTRUCTIONS_STYLE)]),
            Line::from(vec!["Previous episode: ".into(), "<b>".to_span().style(*INSTRUCTIONS_STYLE)]),
        ];

        if show_reload {
            instructions.push(Line::from(vec!["Reload: ".into(), "<r>".to_span().style(*INSTRUCTIONS_STYLE)]));
        }

        if !self.auto_bookmark {
            instructions.push(Line::from(vec!["Bookmark: ".into(), "<m>".to_span().style(*INSTRUCTIONS_STYLE)]));
        }

        Widget::render(List::new(instructions).block(Block::bordered()), instructions_area, buf);

        let current_episode_title = format!(
            "Reading : Vol {} Ch. {} {}",
            self.current_episode.installment_number.as_ref().cloned().unwrap_or("none".to_string()),
            self.current_episode.number,
            self.current_episode.title
        );

        Paragraph::new(current_episode_title)
            .wrap(Wrap { trim: true })
            .render(information_era, buf);

        match self.state {
            State::DisplayingEpisodeNotFound => Paragraph::new("There is no more episodes")
                .wrap(Wrap { trim: true })
                .render(status_area, buf),
            State::ErrorSearchingEpisode => {
                Paragraph::new("error searching episode, please try again".to_span().style(*ERROR_STYLE))
                    .wrap(Wrap { trim: true })
                    .render(status_area, buf)
            },
            State::SearchingEpisode => {
                let loader = Throbber::default()
                    .label("Searching episode".to_span().style(*INSTRUCTIONS_STYLE))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                StatefulWidget::render(loader, status_area, buf, &mut self.search_next_episode_loader)
            },
            State::ManualBookmark => {
                let message = format!("Bookmarked at page: {}", self.page_list_state.page_bookmarked.unwrap_or(0));

                Paragraph::new(message.to_span().style(*INSTRUCTIONS_STYLE))
                    .wrap(Wrap { trim: true })
                    .render(status_area, buf)
            },
            _ => {},
        };
    }

    fn tick(&mut self) {
        self.pages_list.on_tick();
        if self.state == State::SearchingEpisode {
            self.search_next_episode_loader.calc_next();
        }

        while let Ok(background_event) = self.local_event_rx.try_recv() {
            match background_event {
                AnimeReaderEvents::SaveReadingToDatabase => {
                    self.save_reading_history();
                },
                AnimeReaderEvents::SearchPreviousEpisode(id_episode) => self.search_episode(id_episode),
                AnimeReaderEvents::ErrorSearchingEpisode => self.set_error_searching_episode(),
                AnimeReaderEvents::EpisodeNotFound => self.set_episode_not_found(),
                AnimeReaderEvents::LoadEpisode(episode_found) => self.load_episode(episode_found),
                AnimeReaderEvents::SearchNextEpisode(id_episode) => self.search_episode(id_episode),
                AnimeReaderEvents::FetchPages => self.fetch_pages(),
                AnimeReaderEvents::LoadPage(maybe_data) => self.load_page(maybe_data),
                AnimeReaderEvents::FailedPage(index) => self.failed_page(index),
                AnimeReaderEvents::ErrorTrackingReadingProgress(error_message) => self.log_anime_tracking_error(error_message),
            }
        }
    }

    fn log_anime_tracking_error(&self, error_message: String) {
        write_to_error_log(
            format_error_message_tracking_reading_history(self.current_episode.clone(), self.anime_title.clone(), error_message)
                .into(),
        );
    }

    fn handle_key_events(&mut self, key_event: KeyEvent) {
        match key_event.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.local_action_tx.send(AnimeReaderActions::NextPage).ok();
            },
            KeyCode::Up | KeyCode::Char('k') => {
                self.local_action_tx.send(AnimeReaderActions::PreviousPage).ok();
            },
            KeyCode::Char('w') => {
                self.local_action_tx.send(AnimeReaderActions::SearchNextEpisode).ok();
            },
            KeyCode::Char('b') => {
                self.local_action_tx.send(AnimeReaderActions::SearchPreviousEpisode).ok();
            },
            KeyCode::Char('r') => {
                self.local_action_tx.send(AnimeReaderActions::ReloadPage).ok();
            },
            KeyCode::Char('m') => {
                if !self.auto_bookmark {
                    self.local_action_tx.send(AnimeReaderActions::BookMarkCurrentEpisode).ok();
                }
            },
            KeyCode::Backspace => {
                self.local_action_tx.send(AnimeReaderActions::ExitReaderPage).ok();
            },
            _ => {},
        }
    }

    pub fn init_fetching_pages(&mut self) {
        let page_count = self.current_episode.pages_url.len();
        for index in 0..page_count {
            self.pages.push(Page::new());
            self.pages_list.pages.push(PagesItem::new(index));
        }

        self.local_event_tx.send(AnimeReaderEvents::FetchPages).ok();
    }

    fn set_searching_episode(&mut self) {
        self.state = State::SearchingEpisode;
    }

    fn initiate_search_next_episode(&mut self) {
        match self.get_next_episode_in_the_list() {
            Some(next_episode) => {
                self.set_searching_episode();
                self.local_event_tx.send(AnimeReaderEvents::SearchNextEpisode(next_episode.id)).ok();
            },
            None => {
                self.set_episode_not_found();
            },
        }
    }

    fn initiate_search_previous_episode(&mut self) {
        match self.get_previous_episode_in_the_list() {
            Some(episode) => {
                self.set_searching_episode();
                self.local_event_tx.send(AnimeReaderEvents::SearchPreviousEpisode(episode.id)).ok();
            },
            None => self.set_episode_not_found(),
        }
    }

    fn get_next_episode_in_the_list(&self) -> Option<EpisodeReader> {
        self.list_of_episodes
            .get_next_episode(self.current_episode.installment_number.as_deref(), self.current_episode.number.sort_key)
    }

    fn get_previous_episode_in_the_list(&self) -> Option<EpisodeReader> {
        self.list_of_episodes
            .get_previous_episode(self.current_episode.installment_number.as_deref(), self.current_episode.number.sort_key)
    }

    fn search_episode(&mut self, episode_id: String) {
        let api_client = self.api_client.clone();
        let sender = self.local_event_tx.clone();
        let anime_id = self.anime_id.clone();
        self.image_tasks.spawn(async move {
            let response = api_client.search_episode(&episode_id, &anime_id).await;
            match response {
                Ok(res) => {
                    sender.send(AnimeReaderEvents::LoadEpisode(res)).ok();
                },
                Err(e) => {
                    write_to_error_log(ErrorType::Error(e));
                    sender.send(AnimeReaderEvents::ErrorSearchingEpisode).ok();
                },
            };
        });
    }

    fn save_reading_history(&self) -> String {
        let connection = Database::get_connection();
        if let Ok(conn) = connection {
            let database = Database::new(&conn);
            database
                .save_history(AnimeReadingHistorySave {
                    id: &self.anime_id,
                    title: &self.anime_title,
                    img_url: None,
                    episode: EpisodeToSaveHistory {
                        id: &self.current_episode.id,
                        title: &self.current_episode.title,
                        translated_language: "en",
                    },
                    provider: self.api_client.name(),
                })
                .unwrap();
            return self.current_episode.id.clone();
        }
        "".to_string()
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
    use crate::backend::database::EpisodeToBookmark;
    use crate::backend::anime_provider::mock::ReaderPageProvierMock;
    use crate::backend::anime_provider::{Languages, SortedEpisodes, SortedInstallments, Installments};
    use crate::global::test_utils::TrackerTest;
    use crate::view::widgets::press_key;

    fn initialize_reader_page<T, S>(api_client: Arc<T>) -> AnimeReader<T, S>
    where
        T: ReaderPageProvider,
        S: AnimeTracker,
    {
        let picker = Picker::new((8, 19));
        let episode_id = "some_id".to_string();
        let url_imgs = vec!["http://localhost".parse().unwrap(), "http://localhost".parse().unwrap()];
        AnimeReader::new(
            EpisodeToRead {
                id: episode_id,
                title: String::default(),
                number: 1.0,
                pages_url: url_imgs,
                language: Languages::default(),
                num_page_bookmarked: None,
                installment_number: Some("2".to_string()),
            },
            "some_anime_id".to_string(),
            picker,
            api_client,
        )
    }

    #[tokio::test]
    async fn trigget_key_events() {
        let mut reader_page: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            initialize_reader_page(ReaderPageProvierMock::new().into());

        press_key(&mut reader_page, KeyCode::Char('j'));
        let action = reader_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimeReaderActions::NextPage, action);

        press_key(&mut reader_page, KeyCode::Char('k'));
        let action = reader_page.local_action_rx.recv().await.unwrap();

        assert_eq!(AnimeReaderActions::PreviousPage, action);
    }

    #[tokio::test]
    async fn handle_key_events() {
        let mut reader_page: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            initialize_reader_page(ReaderPageProvierMock::new().into());

        reader_page.pages_list = PagesList::new(vec![PagesItem::new(0), PagesItem::new(1), PagesItem::new(2)]);

        let area = Rect::new(0, 0, 20, 20);
        let mut buf = Buffer::empty(area);

        reader_page.render_page_list(area, &mut buf);

        let action = AnimeReaderActions::NextPage;
        reader_page.update(action);

        assert_eq!(0, reader_page.page_list_state.list_state.selected.expect("no page is selected"));

        let action = AnimeReaderActions::NextPage;
        reader_page.update(action);

        assert_eq!(1, reader_page.page_list_state.list_state.selected.expect("no page is selected"));

        let action = AnimeReaderActions::PreviousPage;
        reader_page.update(action);

        assert_eq!(0, reader_page.page_list_state.list_state.selected.expect("no page is selected"));
    }

    #[tokio::test]
    async fn init_fetching_and_fetch_pages_should_set_correct_page_count_and_first_page_state_to_loading() {
        let episode: EpisodeToRead = EpisodeToRead {
            pages_url: vec!["http://localhost".parse().unwrap(), "http://localhost".parse().unwrap()],
            ..Default::default()
        };

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(episode, "some_id".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        anime_reader.init_fetching_pages();
        anime_reader.fetch_pages();

        assert_eq!(2, anime_reader.pages.len());
        assert_eq!(2, anime_reader.pages_list.pages.len());

        assert_eq!(PageItemState::Loading, anime_reader.pages_list.pages[0].state);
    }

    #[test]
    fn it_increases_page_size_based_on_anime_panel_dimesions() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> = AnimeReader::new(
            EpisodeToRead::default(),
            "some_id".to_string(),
            Picker::new((8, 8)),
            ReaderPageProvierMock::new().into(),
        );

        anime_reader.resize_based_on_image_size(500, 200);

        assert_eq!(PageSize::Wide, anime_reader.current_page_size);

        anime_reader.resize_based_on_image_size(100, 200);

        assert_eq!(PageSize::Normal, anime_reader.current_page_size);

        // only resize if the image is big enough
        anime_reader.resize_based_on_image_size(300, 200);

        assert_eq!(PageSize::Normal, anime_reader.current_page_size);
    }

    #[test]
    fn it_does_not_initiate_search_next_episode_if_there_is_no_next_episode() {
        let list_of_episodes = ListOfEpisodes::default();
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into())
                .with_list_of_episodes(list_of_episodes);

        anime_reader.initiate_search_next_episode();

        assert_eq!(anime_reader.state, State::DisplayingEpisodeNotFound);
    }

    #[test]
    fn it_does_not_initiate_search_previous_episode_if_there_is_no_previous_episode() {
        let list_of_episodes = ListOfEpisodes::default();
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into())
                .with_list_of_episodes(list_of_episodes);

        anime_reader.initiate_search_previous_episode();

        assert_eq!(anime_reader.state, State::DisplayingEpisodeNotFound);
    }

    #[tokio::test]
    async fn it_initiates_search_next_episode() {
        let list_of_episodes: ListOfEpisodes = ListOfEpisodes {
            installments: SortedInstallments::new(vec![Installments {
                installment: "1".to_string(),
                episodes: SortedEpisodes::new(vec![
                    EpisodeReader {
                        number: "1".to_string(),
                        ..Default::default()
                    },
                    EpisodeReader {
                        id: "id_next_episode".to_string(),
                        number: "2".to_string(),
                        ..Default::default()
                    },
                ]),
            }]),
        };

        let current_episode: EpisodeToRead = EpisodeToRead {
            number: 1.0,
            installment_number: Some("1".to_string()),
            ..Default::default()
        };

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(current_episode, "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into())
                .with_list_of_episodes(list_of_episodes);

        anime_reader.initiate_search_next_episode();

        let expected = AnimeReaderEvents::SearchNextEpisode("id_next_episode".to_string());

        let result = timeout(Duration::from_millis(250), anime_reader.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(expected, result);
        assert_eq!(State::SearchingEpisode, anime_reader.state);
    }
    #[tokio::test]
    async fn it_initiates_search_previous_episode() {
        let list_of_episodes: ListOfEpisodes = ListOfEpisodes {
            installments: SortedInstallments::new(vec![Installments {
                installment: "1".to_string(),
                episodes: SortedEpisodes::new(vec![
                    EpisodeReader {
                        id: "id_previous_episode".to_string(),
                        number: "1".to_string(),
                        ..Default::default()
                    },
                    EpisodeReader {
                        number: "2".to_string(),
                        ..Default::default()
                    },
                ]),
            }]),
        };

        let current_episode: EpisodeToRead = EpisodeToRead {
            number: 2.0,
            installment_number: Some("1".to_string()),
            ..Default::default()
        };

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(current_episode, "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into())
                .with_list_of_episodes(list_of_episodes);

        anime_reader.initiate_search_previous_episode();

        let expected_event = tokio::time::timeout(Duration::from_millis(250), anime_reader.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(expected_event, AnimeReaderEvents::SearchPreviousEpisode("id_previous_episode".to_string()));
        assert_eq!(anime_reader.state, State::SearchingEpisode);
    }

    #[tokio::test]
    async fn it_sends_search_next_episode_action_on_w_key_press() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        press_key(&mut anime_reader, KeyCode::Char('w'));

        let expected_event = timeout(Duration::from_millis(250), anime_reader.local_action_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(expected_event, AnimeReaderActions::SearchNextEpisode);
    }

    #[tokio::test]
    async fn it_sends_search_previous_episode_event_on_b_key_press() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        press_key(&mut anime_reader, KeyCode::Char('b'));

        let expected_event = timeout(Duration::from_millis(250), anime_reader.local_action_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(AnimeReaderActions::SearchPreviousEpisode, expected_event);
    }

    #[tokio::test]
    async fn it_searches_episode_and_sends_successful_result() {
        let expected = EpisodeToRead {
            id: "next_episode_id".to_string(),
            title: "some_title".to_string(),
            number: 2.0,
            language: Languages::default(),
            installment_number: Some("1".to_string()),
            num_page_bookmarked: None,
            pages_url: vec!["http://localhost".parse().unwrap()],
        };

        let api_client = ReaderPageProvierMock::with_response(expected.clone());

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "some_id".to_string(), Picker::new((8, 8)), api_client.into());

        anime_reader.search_episode("some_id".to_string());

        let result = timeout(Duration::from_millis(250), anime_reader.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(result, AnimeReaderEvents::LoadEpisode(expected));
    }

    #[tokio::test]
    async fn it_searches_episode_and_sends_error_event() {
        let api_client = ReaderPageProvierMock::with_failing_request();

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "some_id".to_string(), Picker::new((8, 8)), api_client.into());

        anime_reader.search_episode("some_id".to_string());

        let result = timeout(Duration::from_millis(250), anime_reader.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(result, AnimeReaderEvents::ErrorSearchingEpisode);
    }

    #[test]
    fn it_loads_episode_found_and_sets_state_as_default() {
        let expected = EpisodeToRead {
            id: "id_before".to_string(),
            title: "some_title".to_string(),
            language: Languages::default(),
            number: 1.0,
            num_page_bookmarked: None,
            installment_number: Some("1".to_string()),
            pages_url: vec![],
        };

        let api_client = ReaderPageProvierMock::with_response(expected.clone());

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "some_id".to_string(), Picker::new((8, 8)), api_client.into());

        anime_reader.state = State::SearchingEpisode;

        anime_reader.load_episode(expected.clone());

        assert_eq!(expected, anime_reader.current_episode);
        assert_eq!(anime_reader.state, State::default());
    }

    #[test]
    fn it_resets_pages_after_episode_was_found() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> = AnimeReader::new(
            EpisodeToRead::default(),
            "some_id".to_string(),
            Picker::new((8, 8)),
            ReaderPageProvierMock::new().into(),
        );

        anime_reader.pages = vec![Page::new(), Page::new()];
        anime_reader.pages_list.pages = vec![PagesItem::new(1), PagesItem::new(1)];
        anime_reader.page_list_state.list_state.select(Some(1));

        anime_reader.load_episode(EpisodeToRead::default());

        assert!(anime_reader.pages.is_empty());
        assert!(anime_reader.pages_list.pages.is_empty());
        assert!(anime_reader.page_list_state.list_state.selected.is_none());
    }

    #[tokio::test]
    async fn it_send_event_to_search_pages_after_episode_was_loaded() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        anime_reader.load_episode(EpisodeToRead::default());

        let expected = AnimeReaderEvents::FetchPages;

        let result = timeout(Duration::from_millis(250), anime_reader.local_event_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(expected, result)
    }

    #[tokio::test]
    async fn it_send_event_to_save_reading_status_to_database_after_episode_was_loaded() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        let new_episode: EpisodeToRead = EpisodeToRead {
            id: "episode_to_save".to_string(),
            ..Default::default()
        };

        anime_reader.load_episode(new_episode);

        let expected = AnimeReaderEvents::SaveReadingToDatabase;

        let mut events: Vec<AnimeReaderEvents> = vec![];

        anime_reader.local_event_rx.recv_many(&mut events, 3).await;

        events.iter().find(|result| **result == expected).expect("expected event was not sent");
    }

    ///// This test should use a mock database instead
    //#[test]
    //fn it_save_reading_history() -> Result<(), rusqlite::Error> {
    //    let mut conn = Connection::open_in_memory()?;
    //
    //    let test_database = Database::new(&conn);
    //
    //    test_database.setup()?;
    //
    //    let episode: EpisodeToRead = EpisodeToRead {
    //        id: "episode_to_save".to_string(),
    //        ..Default::default()
    //    };
    //
    //    let anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
    //        AnimeReader::new(episode, "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());
    //
    //    let id_episode_saved = anime_reader.save_reading_history(&mut conn)?;
    //
    //    let has_been_saved: bool =
    //        conn.query_row("SELECT is_read FROM episodes WHERE id = ?1", [id_episode_saved], |row| row.get(0))?;
    //
    //    assert!(has_been_saved);
    //
    //    Ok(())
    //}

    /// Internally database is used which should be mocked
    //#[test]
    //fn it_loads_episode_on_event() {
    //    let episode_to_load = EpisodeToRead {
    //        id: "new_episode_id".to_string(),
    //        ..Default::default()
    //    };
    //
    //    let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> = AnimeReader::new(
    //        EpisodeToRead::default(),
    //        "some_id".to_string(),
    //        Picker::new((8, 8)),
    //        ReaderPageProvierMock::new().into(),
    //    );
    //
    //    anime_reader
    //        .local_event_tx
    //        .send(AnimeReaderEvents::LoadEpisode(episode_to_load.clone()))
    //        .ok();
    //
    //    anime_reader.tick();
    //
    //    assert_eq!(anime_reader.current_episode.id, episode_to_load.id);
    //}

    #[test]
    fn it_is_set_as_error_searching_episode_on_event() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> = AnimeReader::new(
            EpisodeToRead::default(),
            "some_id".to_string(),
            Picker::new((8, 8)),
            ReaderPageProvierMock::new().into(),
        );

        anime_reader.local_event_tx.send(AnimeReaderEvents::ErrorSearchingEpisode).ok();

        anime_reader.tick();

        assert_eq!(anime_reader.state, State::ErrorSearchingEpisode);
    }

    #[derive(Default, Debug)]
    struct TestDatabase {
        should_fail: bool,
        bookmarked: bool,
    }

    impl TestDatabase {
        pub fn new() -> Self {
            Self {
                should_fail: false,
                bookmarked: false,
            }
        }

        pub fn was_bookmarked(self) -> bool {
            self.bookmarked
        }
    }

    impl Bookmark for TestDatabase {
        fn bookmark(&mut self, _episode_to_bookmark: EpisodeToBookmark<'_>) -> Result<(), Box<dyn std::error::Error>> {
            if self.should_fail {
                return Err("cannot bookmark episode".into());
            }
            self.bookmarked = true;
            Ok(())
        }
    }

    #[test]
    fn it_sets_current_episode_as_bookmarked_and_sets_state_as_bookmarked() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        let mut database = TestDatabase::new();

        anime_reader.set_current_episode_bookmarked(Some(2), &mut database);

        assert!(database.was_bookmarked());
        assert_eq!(Some(2), anime_reader.page_list_state.page_bookmarked);
        assert_eq!(State::ManualBookmark, anime_reader.state)
    }

    #[test]
    fn when_pages_list_is_rendered_it_selects_page_with_num_page_bookmarked_and_highlights_it() {
        let episode_to_read: EpisodeToRead = EpisodeToRead {
            num_page_bookmarked: Some(1),
            ..Default::default()
        };

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(episode_to_read, "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        anime_reader.pages_list = PagesList::new(vec![PagesItem::new(0), PagesItem::new(1)]);

        let area = Rect::new(0, 0, 10, 10);
        let mut buf = Buffer::empty(area);

        StatefulWidget::render(anime_reader.pages_list.clone(), area, &mut buf, &mut anime_reader.page_list_state);

        assert_eq!(1, anime_reader.page_list_state.list_state.selected.expect("should not be none"));
    }

    #[tokio::test]
    async fn it_does_not_send_event_to_bookmark_episode_on_m_key_press_if_autobookmarking_is_true() {
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into());

        anime_reader.set_auto_bookmark();

        press_key(&mut anime_reader, KeyCode::Char('m'));

        assert!(anime_reader.local_action_rx.is_empty());
    }

    #[tokio::test]
    async fn it_sends_event_go_anime_page_on_exit() {
        let (tx, mut rx) = unbounded_channel::<Events>();
        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(EpisodeToRead::default(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into())
                .with_global_sender(tx);

        anime_reader.exit();

        let expected = Events::GoBackAnimePage;

        let result = timeout(Duration::from_millis(250), rx.recv()).await.unwrap().unwrap();

        assert_eq!(expected, result)
    }

    #[tokio::test]
    async fn it_sends_event_to_log_anime_tracking_error() -> Result<(), Box<dyn Error>> {
        let episode: EpisodeToRead = EpisodeToRead {
            id: "some_id".to_string(),
            title: "some_title".to_string(),
            number: 1.0,
            installment_number: Some(2.to_string()),
            ..Default::default()
        };

        let mut anime_reader: AnimeReader<ReaderPageProvierMock, TrackerTest> =
            AnimeReader::new(episode.clone(), "".to_string(), Picker::new((8, 8)), ReaderPageProvierMock::new().into())
                .with_anime_title("some_title".to_string());

        let expected_error_message = "some_error_message";

        let tracker = TrackerTest::failing_with_error_message(expected_error_message);

        anime_reader.track_anime_reading_history(Some(tracker));

        let expected = AnimeReaderEvents::ErrorTrackingReadingProgress(expected_error_message.to_string());

        let result = timeout(Duration::from_millis(500), anime_reader.local_event_rx.recv())
            .await?
            .expect("should send event");

        assert_eq!(expected, result);

        Ok(())
    }
}
