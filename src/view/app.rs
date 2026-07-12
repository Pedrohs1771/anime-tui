use std::sync::Arc;

use ::crossterm::event::KeyCode;
use crossterm::event::{KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::widgets::{Block, Borders, Tabs, Widget};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use self::feed::Feed;
use self::home::Home;
use self::anime::AnimePage;
use self::reader::AnimeReader;
use self::search::{InputMode, SearchPage};
use super::widgets::Component;
use crate::backend::anime_provider::{EpisodeToRead, ListOfEpisodes, Anime, AnimeProvider, AnimeProviders, Pagination};
use crate::backend::tracker::AnimeTracker;
use crate::backend::tui::{Action, Events};
use crate::config::AnimeTuiConfig;
use crate::global::INSTRUCTIONS_STYLE;
use crate::view::pages::*;
use crate::view::widgets::ErrorModal;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub enum AppState {
    Runnning,
    Done,
}

#[derive(PartialEq, Eq, Debug, Clone, Default)]
pub struct AnimeToRead {
    pub title: String,
    pub anime_id: String,
    pub list: ListOfEpisodes,
}

/// The application which owns every `page` or section in anime-tui
/// its job mainly consists of displaying the selected page, passing the `anime_provider` to each
/// page handling when to quit and switching between pages based on user inputs
pub struct App<T, S>
where
    T: AnimeProvider,
    S: AnimeTracker,
{
    pub global_action_tx: UnboundedSender<Action>,
    pub global_action_rx: UnboundedReceiver<Action>,
    pub global_event_tx: UnboundedSender<Events>,
    pub global_event_rx: UnboundedReceiver<Events>,
    pub state: AppState,
    pub current_tab: SelectedPage,
    pub anime_page: Option<AnimePage<T, S>>,
    pub anime_reader_page: Option<AnimeReader<T, S>>,
    pub search_page: SearchPage<T, S>,
    pub home_page: Home<T>,
    pub feed_page: Feed<T>,
    anime_provider: Arc<T>,
    anime_tracker: Option<S>,
    error_message: Option<String>,
    // The picker is what decides how big a image needs to be rendered depending on the user's
    // terminal font size and the graphics it supports
    // if the terminal doesn't support any graphics protocol the picker is `None`
    picker: Option<Picker>,
}

impl<T, S> Component for App<T, S>
where
    T: AnimeProvider,
    S: AnimeTracker,
{
    type Actions = Action;

    fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        if self.anime_reader_page.is_some() && self.current_tab == SelectedPage::ReaderTab {
            self.anime_reader_page.as_mut().unwrap().render(area, frame);
        } else {
            let main_layout = Layout::vertical([Constraint::Percentage(6), Constraint::Percentage(94)]);

            let [top_tabs_area, page_area] = main_layout.areas(area);

            self.render_top_tabs(top_tabs_area, frame.buffer_mut());

            self.render_pages(page_area, frame);
        }

        if let Some(message) = self.error_message.as_ref().cloned() {
            self.render_modal_error_message(area, frame.buffer_mut(), &message);
        }
    }

    fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key_event) => self.handle_key_events(key_event),
            Events::GoToAnimePage(anime) => self.go_to_anime_page(anime),
            Events::ReadEpisode(episode_response, anime_to_read) => {
                self.go_to_read_episode(episode_response, anime_to_read, self.anime_tracker.clone())
            },
            Events::GoSearchPage => {
                self.go_search_page();
            },
            Events::GoToHome => self.go_to_home(),
            Events::GoFeedPage => self.go_feed_page(),

            Events::Error(message) => self.display_error_message(message),

            Events::GoBackAnimePage => {
                if self.current_tab == SelectedPage::ReaderTab && self.anime_reader_page.is_some() {
                    self.anime_reader_page.as_mut().unwrap().clean_up();
                    self.current_tab = SelectedPage::AnimeTab;
                }
            },
            _ => {},
        }
    }

    fn update(&mut self, action: Action) {
        match action {
            Action::Quit => {
                self.state = AppState::Done;
            },
        }
    }

    fn clean_up(&mut self) {}
}

impl<T, S> App<T, S>
where
    T: AnimeProvider,
    S: AnimeTracker,
{
    pub fn new(
        api_client: T,
        anime_tracker: Option<S>,
        picker: Option<Picker>,
        filters_state: T::FiltersHandler,
        filter_widget: T::Widget,
    ) -> Self {
        let (global_action_tx, global_action_rx) = unbounded_channel::<Action>();
        let (global_event_tx, global_event_rx) = unbounded_channel::<Events>();

        global_event_tx.send(Events::GoToHome).ok();

        let which_provider = api_client.name();

        let provider = Arc::new(api_client);

        App {
            picker,
            current_tab: SelectedPage::default(),
            search_page: SearchPage::new(
                picker,
                Arc::clone(&provider),
                anime_tracker.clone(),
                filters_state,
                filter_widget,
                Pagination::from_first_page(match which_provider {
                    AnimeProviders::Mangadex => 10,
                    AnimeProviders::Weebcentral => 24,
                    AnimeProviders::Mangapill => 50,
                }),
            )
            .with_global_sender(global_event_tx.clone()),
            feed_page: Feed::new()
                .with_global_sender(global_event_tx.clone())
                .with_api_client(Arc::clone(&provider)),
            home_page: Home::new(picker, Arc::clone(&provider)).with_global_sender(global_event_tx.clone()),
            anime_page: None,
            anime_reader_page: None,
            global_action_tx,
            global_action_rx,
            global_event_tx,
            global_event_rx,
            anime_tracker,
            state: AppState::Runnning,
            error_message: None,
            anime_provider: Arc::clone(&provider),
        }
    }

    pub fn render_top_tabs(&self, area: Rect, buf: &mut Buffer) {
        let mut titles: Vec<&str> = vec!["Home <F1>/<u>", "Search <F2>/<i>", "Feed <F3>/<o>"];

        let tabs_block = Block::default().borders(Borders::BOTTOM);

        let index_current_tab = match self.current_tab {
            SelectedPage::Home => 0,
            SelectedPage::Search => 1,
            SelectedPage::Feed => 2,
            SelectedPage::AnimeTab => {
                titles.push(" 📖 Anime page");
                3
            },
            _ => 0,
        };

        Tabs::new(titles)
            .block(tabs_block)
            .highlight_style(*INSTRUCTIONS_STYLE)
            .select(index_current_tab)
            .padding("", "")
            .divider(" | ")
            .render(area, buf);
    }

    fn render_modal_error_message(&self, area: Rect, buf: &mut Buffer, message: &str) {
        ErrorModal::new(message).render(area, buf);
    }

    fn display_error_message(&mut self, error_message: String) {
        self.error_message = Some(error_message);
    }

    fn close_error_mesagge(&mut self) {
        self.error_message = None;
    }

    fn is_displaying_error_message(&self) -> bool {
        self.error_message.is_some()
    }

    pub fn render_pages(&mut self, area: Rect, frame: &mut Frame<'_>) {
        match self.current_tab {
            SelectedPage::Search => self.render_search_page(area, frame),
            SelectedPage::AnimeTab => self.render_anime_page(area, frame),
            SelectedPage::Home => self.render_home_page(area, frame),
            SelectedPage::Feed => self.render_feed_page(area, frame),
            // Reader tab should be on full screen
            SelectedPage::ReaderTab => {},
        }
    }

    fn render_feed_page(&mut self, area: Rect, frame: &mut Frame<'_>) {
        self.feed_page.render(area, frame);
    }

    pub fn render_search_page(&mut self, area: Rect, frame: &mut Frame<'_>) {
        self.search_page.render(area, frame);
    }

    pub fn render_anime_page(&mut self, area: Rect, frame: &mut Frame<'_>) {
        if let Some(page) = self.anime_page.as_mut() {
            page.render(area, frame);
        }
    }

    pub fn render_home_page(&mut self, area: Rect, frame: &mut Frame<'_>) {
        self.home_page.render(area, frame);
    }

    /// This method ensures a episode is bookmarked on quit as well
    /// only if auto_bookmark = true
    fn auto_bookmark_on_quit(&mut self) {
        if let Some(reader_page) = self.anime_reader_page.as_mut()
            && reader_page.auto_bookmark
        {
            reader_page.bookmark_current_episode();
        }
    }

    fn quit(&mut self) {
        self.auto_bookmark_on_quit();
        self.global_action_tx.send(Action::Quit).ok();
    }

    fn key_events_error_message(&mut self, key_event: KeyEvent) {
        match key_event.code {
            KeyCode::Char('q') => self.close_error_mesagge(),
            KeyCode::Char('c') if key_event.modifiers == KeyModifiers::CONTROL => self.quit(),
            _ => {},
        }
    }

    fn handle_key_events(&mut self, key_event: KeyEvent) {
        if self.anime_page.as_ref().is_some_and(|page| page.is_downloading_all_episodes()) {
            return;
        }

        if self.search_page.input_mode != InputMode::Typing && !self.search_page.is_typing_filter() && !self.feed_page.is_typing() {
            match key_event.code {
                KeyCode::Char('c') if key_event.modifiers == KeyModifiers::CONTROL => self.quit(),
                KeyCode::Char('u') | KeyCode::F(1) => {
                    if self.current_tab != SelectedPage::ReaderTab {
                        self.global_event_tx.send(Events::GoToHome).ok();
                    }
                },
                KeyCode::Char('i') | KeyCode::F(2) => {
                    if self.current_tab != SelectedPage::ReaderTab {
                        self.global_event_tx.send(Events::GoSearchPage).ok();
                    }
                },
                KeyCode::Char('o') | KeyCode::F(3) => {
                    if self.current_tab != SelectedPage::ReaderTab {
                        self.global_event_tx.send(Events::GoFeedPage).ok();
                    }
                },

                _ => {},
            }
        }
    }

    fn go_search_page(&mut self) {
        if self.anime_page.is_some() {
            self.anime_page.as_mut().unwrap().clean_up();
            self.anime_page = None;
        }
        self.feed_page.clean_up();
        self.current_tab = SelectedPage::Search;
    }

    fn go_to_anime_page(&mut self, anime: Anime) {
        if self.anime_reader_page.is_some() {
            self.anime_reader_page.as_mut().unwrap().clean_up();
            self.anime_reader_page = None;
        }

        self.feed_page.clean_up();

        self.current_tab = SelectedPage::AnimeTab;

        let config = AnimeTuiConfig::get();

        let anime_page = AnimePage::new(anime, self.picker, Arc::clone(&self.anime_provider))
            .with_global_sender(self.global_event_tx.clone())
            .auto_bookmark(config.auto_bookmark)
            .with_anime_tracker(self.anime_tracker.clone());

        self.anime_page = Some(anime_page);
    }

    fn go_to_read_episode(&mut self, episode_to_read: EpisodeToRead, anime_to_read: AnimeToRead, anime_tracker: Option<S>) {
        self.home_page.clean_up();
        self.feed_page.clean_up();
        self.current_tab = SelectedPage::ReaderTab;

        let mut anime_reader = AnimeReader::new(
            episode_to_read,
            anime_to_read.anime_id,
            self.picker.as_ref().cloned().unwrap(),
            Arc::clone(&self.anime_provider),
        )
        .with_global_sender(self.global_event_tx.clone())
        .with_list_of_episodes(anime_to_read.list)
        .with_anime_title(anime_to_read.title)
        .with_anime_tracker(anime_tracker);

        let config = AnimeTuiConfig::get();

        if config.auto_bookmark {
            anime_reader.set_auto_bookmark();
        }

        anime_reader.init_fetching_pages();

        self.anime_reader_page = Some(anime_reader);
    }

    fn go_to_home(&mut self) {
        if self.anime_page.is_some() {
            self.anime_page.as_mut().unwrap().clean_up();
            self.anime_page = None;
        }

        self.feed_page.clean_up();

        if self.home_page.require_search() {
            self.home_page.init_search();
        }

        self.current_tab = SelectedPage::Home;
    }

    fn go_feed_page(&mut self) {
        if self.anime_page.is_some() {
            self.anime_page.as_mut().unwrap().clean_up();
            self.anime_page = None;
        }
        self.feed_page.init_search();
        self.current_tab = SelectedPage::Feed;
    }

    pub async fn listen_to_event(&mut self) {
        if let Some(event) = self.global_event_rx.recv().await {
            self.handle_events(event.clone());

            // If the app is displaying an error message then the user can only close the app or
            // the error message popup
            if self.is_displaying_error_message()
                && let Events::Key(key_event) = event
            {
                self.key_events_error_message(key_event);
                return;
            }

            match self.current_tab {
                SelectedPage::Search => {
                    self.search_page.handle_events(event);
                },
                SelectedPage::AnimeTab => {
                    self.anime_page.as_mut().unwrap().handle_events(event);
                },
                SelectedPage::ReaderTab => {
                    self.anime_reader_page.as_mut().unwrap().handle_events(event);
                },
                SelectedPage::Home => {
                    self.home_page.handle_events(event);
                },
                SelectedPage::Feed => {
                    self.feed_page.handle_events(event);
                },
            };
        }
    }

    pub fn update_based_on_action(&mut self) {
        if let Ok(app_action) = self.global_action_rx.try_recv() {
            self.update(app_action);
        }

        match self.current_tab {
            SelectedPage::Search => {
                if let Ok(search_page_action) = self.search_page.local_action_rx.try_recv() {
                    self.search_page.update(search_page_action);
                }
            },
            SelectedPage::AnimeTab => {
                if let Some(anime_page) = self.anime_page.as_mut()
                    && let Ok(action) = anime_page.local_action_rx.try_recv()
                {
                    anime_page.update(action);
                }
            },
            SelectedPage::ReaderTab => {
                if let Some(reader_page) = self.anime_reader_page.as_mut()
                    && let Ok(reader_action) = reader_page.local_action_rx.try_recv()
                {
                    reader_page.update(reader_action);
                }
            },
            SelectedPage::Home => {
                if let Ok(home_action) = self.home_page.local_action_rx.try_recv() {
                    self.home_page.update(home_action);
                }
            },
            SelectedPage::Feed => {
                if let Ok(feed_event) = self.feed_page.local_action_rx.try_recv() {
                    self.feed_page.update(feed_event);
                }
            },
        };
    }

    #[cfg(test)]
    fn with_anime_page(mut self) -> Self {
        self.anime_page =
            Some(AnimePage::new(crate::backend::anime_provider::Anime::default(), None, Arc::clone(&self.anime_provider)));

        self
    }
}

#[cfg(test)]
mod tests {

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::backend::anime_provider::mock::{MockFilterState, MockFiltersHandler, MockAnimePageProvider, MockWidgetFilter};
    use crate::backend::anime_provider::{Languages, SortedInstallments, Installments};
    use crate::backend::tracker::AnimeTracker;
    use crate::global::test_utils::TrackerTest;
    use crate::view::widgets::press_key;

    fn tick<T: AnimeProvider, S: AnimeTracker>(app: &mut App<T, S>) {
        let max_amoun_ticks = 10;
        let mut count = 0;

        loop {
            if let Ok(event) = app.global_event_rx.try_recv() {
                app.handle_events(event);
            }

            if count > max_amoun_ticks {
                break;
            }
            count += 1;
        }
    }

    #[test]
    fn goes_to_home_page() {
        let mut app: App<MockAnimePageProvider, TrackerTest> =
            App::new(MockAnimePageProvider::new(), None, None, MockFiltersHandler::new(MockFilterState {}), MockWidgetFilter {});

        let first_event = app.global_event_rx.blocking_recv().expect("no event was sent");

        assert_eq!(Events::GoToHome, first_event);
        assert_eq!(app.current_tab, SelectedPage::Home);
    }

    #[test]
    fn can_go_to_search_page_by_pressing_i() {
        let mut app: App<MockAnimePageProvider, TrackerTest> =
            App::new(MockAnimePageProvider::new(), None, None, MockFiltersHandler::new(MockFilterState {}), MockWidgetFilter {});

        press_key(&mut app, KeyCode::Char('i'));

        tick(&mut app);

        assert_eq!(app.current_tab, SelectedPage::Search);
    }

    #[test]
    fn can_go_to_home_by_pressing_u() {
        let mut app: App<MockAnimePageProvider, TrackerTest> =
            App::new(MockAnimePageProvider::new(), None, None, MockFiltersHandler::new(MockFilterState {}), MockWidgetFilter {});

        app.go_search_page();

        press_key(&mut app, KeyCode::Char('u'));

        tick(&mut app);

        assert_eq!(app.current_tab, SelectedPage::Home);
    }

    #[test]
    fn can_go_to_feed_by_pressing_o() {
        let mut app: App<MockAnimePageProvider, TrackerTest> =
            App::new(MockAnimePageProvider::new(), None, None, MockFiltersHandler::new(MockFilterState {}), MockWidgetFilter {});

        press_key(&mut app, KeyCode::Char('o'));

        tick(&mut app);

        assert_eq!(app.current_tab, SelectedPage::Feed);
    }

    #[test]
    fn doesnt_listen_to_key_events_if_it_is_downloading_all_episodes() {
        let mut app: App<MockAnimePageProvider, TrackerTest> =
            App::new(MockAnimePageProvider::new(), None, None, MockFiltersHandler::new(MockFilterState {}), MockWidgetFilter {})
                .with_anime_page();

        app.anime_page.as_mut().unwrap().start_downloading_all_episodes();

        press_key(&mut app, KeyCode::Char('o'));
        press_key(&mut app, KeyCode::Char('i'));
        press_key(&mut app, KeyCode::F(2));

        tick(&mut app);

        assert_eq!(app.current_tab, SelectedPage::Home)
    }

    #[test]
    fn reader_page_is_initialized_corectly() {
        let mut app: App<MockAnimePageProvider, TrackerTest> = App::new(
            MockAnimePageProvider::new(),
            None,
            Some(Picker::new((8, 8))),
            MockFiltersHandler::new(MockFilterState {}),
            MockWidgetFilter {},
        )
        .with_anime_page();

        let episode_to_read = EpisodeToRead {
            id: "some_id".to_string(),
            title: "some_title".to_string(),
            number: 1.0,
            installment_number: Some("1".to_string()),
            num_page_bookmarked: None,
            language: Languages::default(),
            pages_url: vec!["http://localhost:3000".parse().unwrap()],
        };

        let list_of_episode: ListOfEpisodes = ListOfEpisodes {
            installments: SortedInstallments::new(vec![Installments {
                installment: "1".to_string(),
                ..Default::default()
            }]),
        };

        let anime_tracker = TrackerTest::new();

        app.go_to_read_episode(
            episode_to_read,
            AnimeToRead {
                title: "some_title".to_string(),
                anime_id: "some_anime_id".to_string(),
                list: list_of_episode.clone(),
            },
            Some(anime_tracker),
        );

        let reader_page = app.anime_reader_page.unwrap();

        assert!(reader_page.global_event_tx.is_some());
        assert_eq!(reader_page.list_of_episodes, list_of_episode);
        assert_eq!(SelectedPage::ReaderTab, app.current_tab);
        assert!(reader_page.anime_tracker.is_some());
    }
}
