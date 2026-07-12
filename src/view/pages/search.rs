use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use anime_tui::SearchTerm;
use crossterm::event::{self, KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use image::DynamicImage;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span, ToSpan};
use ratatui::widgets::{Block, Clear, Paragraph, StatefulWidget, StatefulWidgetRef, Widget, Wrap};
use ratatui_image::Resize;
use ratatui_image::picker::Picker;
use throbber_widgets_tui::{Throbber, ThrobberState};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;
use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;
use tui_widget_list::ListState;

use crate::backend::anime_provider::{
    Anime, EventHandler as FilterEventHandler, FiltersHandler, GetAnimesResponse, Pagination, SearchPageProvider,
};
use crate::backend::database::{AnimePlanToReadSave, Database};
use crate::backend::error_log::{ErrorType, write_to_error_log};
use crate::backend::tracker::{AnimeTracker, track_anime_plan_to_read};
use crate::backend::tui::Events;
use crate::common::ImageState;
use crate::global::{ERROR_STYLE, INSTRUCTIONS_STYLE};
use crate::utils::{centered_rect, render_search_bar};
use crate::view::widgets::search::*;
use crate::view::widgets::{Component, StatefulWidgetFrame};

/// The state in which `search` page is currently in
#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum PageState {
    SearchingAnimes,
    DisplayingAnimesFound,
    NotFound,
    ErrorOcurredSearchingAnimes,
    #[default]
    Normal,
}

/// These are events that do not require user input, like mouse or key events
#[derive(Debug, PartialEq)]
pub enum SearchPageEvents {
    /// Indicate to search anime covers, if the terminal supports it
    SearchCovers,
    LoadCover(Option<DynamicImage>, String),
    LoadAnimesFound(Option<GetAnimesResponse>),
    FailedGoToAnimePage(String),
    /// This is a `Box` because of `[clippy::large_enum_variant](clippy::large_enum_variant)`
    GoToAnimePage(Box<Anime>),
}

/// These are actions that the user actively via key events or mouse events
#[derive(Debug, PartialEq)]
pub enum SearchPageActions {
    StartTyping,
    StopTyping,
    Search,
    ScrollUp,
    ScrollDown,
    ToggleFilters,
    NextPage,
    PreviousPage,
    SearchAnimePage,
    PlanToRead,
}

#[derive(Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum InputMode {
    Typing,
    #[default]
    Idle,
}

pub struct SearchPage<T, S>
where
    T: SearchPageProvider,
    S: AnimeTracker,
{
    /// This tx "talks" to the app
    global_event_tx: Option<UnboundedSender<Events>>,
    local_action_tx: UnboundedSender<SearchPageActions>,
    pub local_action_rx: UnboundedReceiver<SearchPageActions>,
    local_event_tx: UnboundedSender<SearchPageEvents>,
    pub local_event_rx: UnboundedReceiver<SearchPageEvents>,
    pub input_mode: InputMode,
    search_bar: Input,
    state: PageState,
    loader_state: ThrobberState,
    animes_found_list: AnimesFoundList,
    filter_state: T::FiltersHandler,
    filter_widget: T::Widget,
    anime_added_to_plan_to_read: Option<String>,
    picker: Option<Picker>,
    anime_cover_state: ImageState,
    tasks: JoinSet<()>,
    anime_provider: Arc<T>,
    anime_tracker: Option<S>,
}

/// This contains the data the application gets when doing a search
#[derive(Debug)]
struct AnimesFoundList {
    widget: ListAnimesFoundWidget,
    state: tui_widget_list::ListState,
    pagination: Pagination,
    next_page: bool,
}

impl AnimesFoundList {
    fn new(pagination: Pagination) -> Self {
        Self {
            widget: ListAnimesFoundWidget::default(),
            state: tui_widget_list::ListState::default(),
            pagination,
            next_page: false,
        }
    }
}

impl<T, S> Component for SearchPage<T, S>
where
    T: SearchPageProvider,
    S: AnimeTracker,
{
    type Actions = SearchPageActions;

    fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let search_page_layout = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Max(4), Constraint::Fill(1)]);

        let [input_area, anime_area] = search_page_layout.areas(area);

        self.render_input_area(input_area, frame);

        self.render_anime_found_area(anime_area, frame);
    }

    fn update(&mut self, action: SearchPageActions) {
        match action {
            SearchPageActions::ToggleFilters => self.open_advanced_filters(),
            SearchPageActions::StartTyping => self.focus_search_bar(),
            SearchPageActions::StopTyping => self.input_mode = InputMode::Idle,
            SearchPageActions::Search => {
                self.reset_search();
                self.search_animes();
            },
            SearchPageActions::ScrollUp => self.scroll_up(),
            SearchPageActions::ScrollDown => self.scroll_down(),
            SearchPageActions::NextPage => self.search_next_page(),
            SearchPageActions::PreviousPage => self.search_previous_page(),
            SearchPageActions::SearchAnimePage => self.search_anime_page(),
            SearchPageActions::PlanToRead => self.plan_to_read(),
        }
    }

    fn handle_events(&mut self, events: Events) {
        if self.filter_state.is_open() {
            self.filter_state.handle_events(events);
        } else {
            match events {
                Events::Key(key_event) => {
                    self.handle_key_events(key_event);
                },
                Events::Mouse(mouse_event) => self.handle_mouse_events(mouse_event),
                Events::Tick => self.tick(),
                _ => {},
            }
        }
    }

    fn clean_up(&mut self) {
        self.abort_tasks();
        self.anime_cover_state = ImageState::default();
        self.state = PageState::default();
        self.anime_added_to_plan_to_read = None;
        self.input_mode = InputMode::Idle;
        self.animes_found_list.state = ListState::default();
        if !self.animes_found_list.widget.animes.is_empty() {
            self.animes_found_list.widget.animes = vec![];
        }
    }
}

impl<T, S> SearchPage<T, S>
where
    T: SearchPageProvider,
    S: AnimeTracker,
{
    pub fn new(
        picker: Option<Picker>,
        api_client: Arc<T>,
        anime_tracker: Option<S>,
        filter_state: T::FiltersHandler,
        filter_widget: T::Widget,
        pagination: Pagination,
    ) -> Self {
        let (action_tx, action_rx) = mpsc::unbounded_channel::<SearchPageActions>();
        let (local_event_tx, local_event) = mpsc::unbounded_channel::<SearchPageEvents>();

        Self {
            global_event_tx: None,
            local_action_tx: action_tx,
            local_action_rx: action_rx,
            local_event_tx,
            local_event_rx: local_event,
            input_mode: InputMode::default(),
            search_bar: Input::default(),
            state: PageState::default(),
            animes_found_list: AnimesFoundList::new(pagination),
            tasks: JoinSet::new(),
            filter_state,
            filter_widget,
            loader_state: ThrobberState::default(),
            anime_added_to_plan_to_read: None,
            picker,
            anime_cover_state: ImageState::default(),
            anime_provider: api_client,
            anime_tracker,
        }
    }

    pub fn with_global_sender(mut self, sender: UnboundedSender<Events>) -> Self {
        self.global_event_tx = Some(sender);
        self
    }

    fn render_input_area(&self, area: Rect, frame: &mut Frame<'_>) {
        let [input_area, information_area] = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)]).areas(area);

        let input_help = match self.input_mode {
            InputMode::Idle => Line::from(vec![
                "Press ".into(),
                "<s>".to_span().style(*INSTRUCTIONS_STYLE),
                " to search animes ".into(),
                "<f>".to_span().style(*INSTRUCTIONS_STYLE),
                " to open advanced filters".into(),
            ]),
            InputMode::Typing => Line::from(vec![
                "Press ".into(),
                "<Enter>".to_span().style(*INSTRUCTIONS_STYLE),
                " to search ".into(),
                "<Esc>".to_span().style(*INSTRUCTIONS_STYLE),
                " to stop typing".into(),
            ]),
        };

        render_search_bar(self.input_mode == InputMode::Typing, input_help, &self.search_bar, frame, input_area);

        if let Some(name) = self.anime_added_to_plan_to_read.as_ref() {
            Paragraph::new(format!("Added: {name} to plan to read 📖").to_span().underlined())
                .wrap(Wrap { trim: true })
                .render(
                    information_area.inner(Margin {
                        horizontal: 1,
                        vertical: 1,
                    }),
                    frame.buffer_mut(),
                );
        }
    }

    fn render_anime_found_area(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let buf = frame.buffer_mut();
        let [anime_list_area, preview_area] =
            Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(area);

        match self.state {
            PageState::Normal => {
                Block::bordered().render(area, buf);
            },
            PageState::SearchingAnimes => {
                let loader = Throbber::default()
                    .label("Searching animes")
                    .style(Style::default().fg(Color::Yellow))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                StatefulWidget::render(loader, area, buf, &mut self.loader_state);
            },
            PageState::NotFound => {
                Block::bordered().title("No animes were found").render(area, buf);
            },
            PageState::ErrorOcurredSearchingAnimes => {
                Block::bordered()
                    .title("An error ocurred when searching animes, please try again".to_span().style(*ERROR_STYLE))
                    .render(area, buf);
            },
            PageState::DisplayingAnimesFound => {
                let total_pages = self.animes_found_list.pagination.get_total_pages();

                let list_instructions = Line::from(vec![
                    "Go down ".into(),
                    Span::raw("<j>").style(*INSTRUCTIONS_STYLE),
                    " Go up ".into(),
                    Span::raw("<k>").style(*INSTRUCTIONS_STYLE),
                    " Plan to read ".into(),
                    Span::raw("<p>").style(*INSTRUCTIONS_STYLE),
                    " Read ".into(),
                    Span::raw("<r>").style(*INSTRUCTIONS_STYLE),
                ]);

                let pagination_instructions = Line::from(vec![
                    format!(
                        "Page : {} of {}, total : {} ",
                        self.animes_found_list.pagination.current_page, total_pages, self.animes_found_list.pagination.total_items
                    )
                    .into(),
                    "Next ".into(),
                    Span::raw("<w>").style(*INSTRUCTIONS_STYLE),
                    " Previous ".into(),
                    Span::raw("<b>").style(*INSTRUCTIONS_STYLE),
                ]);

                Block::bordered()
                    .title_top(list_instructions)
                    .title_bottom(pagination_instructions)
                    .render(anime_list_area, buf);

                let inner_list_area = anime_list_area.inner(Margin {
                    horizontal: 1,
                    vertical: 1,
                });

                if !self.filter_state.is_open() {
                    StatefulWidgetRef::render_ref(
                        &self.animes_found_list.widget,
                        inner_list_area,
                        buf,
                        &mut self.animes_found_list.state,
                    );

                    let loader_state = self.loader_state.clone();
                    if let Some(index) = self.animes_found_list.state.selected {
                        let anime_selected = &self.animes_found_list.widget.animes[index];
                        StatefulWidget::render(
                            AnimePreview::new(
                                &anime_selected.anime.id,
                                &anime_selected.anime.title,
                                anime_selected.anime.description.as_ref().unwrap_or(&"No description".to_string()),
                                &anime_selected.anime.genres,
                                anime_selected.anime.status,
                                self.picker.is_some(),
                                loader_state,
                            ),
                            preview_area,
                            buf,
                            &mut self.anime_cover_state,
                        )
                    }
                }
            },
        }
        if self.filter_state.is_open() {
            self.render_filters(area, frame);
        }
    }

    fn render_filters(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let buf = frame.buffer_mut();
        let popup_area = centered_rect(area, 80, 70);

        Clear.render(popup_area, buf);

        let filter_instructions = Line::from(vec![
            "Close ".into(),
            Span::raw("<f>").style(*INSTRUCTIONS_STYLE),
            " Reset filters ".into(),
            Span::raw("<r>").style(*INSTRUCTIONS_STYLE),
        ]);

        Block::bordered().title(filter_instructions).render(popup_area, buf);

        self.filter_widget.render(popup_area, frame, &mut self.filter_state);
    }

    fn focus_search_bar(&mut self) {
        self.input_mode = InputMode::Typing;
    }

    fn scroll_down(&mut self) {
        self.animes_found_list.state.next();
    }

    fn scroll_up(&mut self) {
        self.animes_found_list.state.previous();
    }

    fn open_advanced_filters(&mut self) {
        self.filter_state.toggle();
    }

    #[inline]
    fn reset_search(&mut self) {
        self.animes_found_list.pagination.reset();
        self.animes_found_list.next_page = false;
    }

    fn get_current_anime_selected_mut(&mut self) -> Option<&mut AnimeItem> {
        if let Some(index) = self.animes_found_list.state.selected {
            return self.animes_found_list.widget.animes.get_mut(index);
        }
        None
    }

    fn get_current_anime_selected(&self) -> Option<&AnimeItem> {
        if let Some(index) = self.animes_found_list.state.selected {
            return self.animes_found_list.widget.animes.get(index);
        }
        None
    }

    fn plan_to_read(&mut self) {
        if let Some(item) = self.get_current_anime_selected() {
            let anime_selected = item.clone();
            track_anime_plan_to_read(self.anime_tracker.clone(), anime_selected.anime.title.clone(), move |error| {
                write_to_error_log(
                    format!(
                        "Could not add anime {} as plan to read, more details about the error : \n {}",
                        anime_selected.anime.title.clone(),
                        error
                    )
                    .into(),
                );
            });

            let conn = Database::get_connection().unwrap();
            let database = Database::new(&conn);
            let plan_to_read_operation = database.save_plan_to_read(AnimePlanToReadSave {
                id: &item.anime.id,
                title: &item.anime.title,
                img_url: Some(&item.anime.cover_img_url),
                provider: self.anime_provider.name(),
            });

            match plan_to_read_operation {
                Ok(()) => {
                    self.anime_added_to_plan_to_read = Some(item.anime.title.clone());
                },
                Err(e) => write_to_error_log(ErrorType::Error(Box::new(e))),
            }
        }
    }

    fn search_anime_page(&mut self) {
        let anime_selected = self.get_current_anime_selected();
        if let Some(anime) = anime_selected {
            let client = Arc::clone(&self.anime_provider);
            let id = anime.anime.id.clone();
            let tx = self.local_event_tx.clone();
            self.tasks.spawn(async move {
                let response = client.get_anime_by_id(&id).await;
                match response {
                    Ok(res) => {
                        tx.send(SearchPageEvents::GoToAnimePage(Box::new(res))).ok();
                    },
                    Err(e) => {
                        tx.send(SearchPageEvents::FailedGoToAnimePage(e.to_string())).ok();
                        write_to_error_log(e.into());
                    },
                }
            });
        }
    }

    fn abort_tasks(&mut self) {
        self.tasks.abort_all();
    }

    fn handle_key_events(&mut self, key_event: KeyEvent) {
        match self.input_mode {
            InputMode::Idle => match key_event.code {
                KeyCode::Char('s') => {
                    self.local_action_tx.send(SearchPageActions::StartTyping).ok();
                },
                KeyCode::Char('j') | KeyCode::Down => {
                    self.local_action_tx.send(SearchPageActions::ScrollDown).ok();
                },

                KeyCode::Char('k') | KeyCode::Up => {
                    self.local_action_tx.send(SearchPageActions::ScrollUp).ok();
                },
                KeyCode::Char('w') => {
                    self.local_action_tx.send(SearchPageActions::NextPage).ok();
                },
                KeyCode::Char('p') => {
                    self.local_action_tx.send(SearchPageActions::PlanToRead).ok();
                },
                KeyCode::Char('b') => {
                    self.local_action_tx.send(SearchPageActions::PreviousPage).ok();
                },
                KeyCode::Char('f') => {
                    self.local_action_tx.send(SearchPageActions::ToggleFilters).ok();
                },
                KeyCode::Char('r') | KeyCode::Enter => {
                    self.local_action_tx.send(SearchPageActions::SearchAnimePage).ok();
                },

                _ => {},
            },
            InputMode::Typing => match key_event.code {
                KeyCode::Enter => {
                    if self.state != PageState::SearchingAnimes {
                        self.local_action_tx.send(SearchPageActions::Search).ok();
                    }
                },
                KeyCode::Esc => {
                    self.local_action_tx.send(SearchPageActions::StopTyping).ok();
                },
                _ => {
                    self.search_bar.handle_event(&event::Event::Key(key_event));
                },
            },
        }
    }

    fn handle_mouse_events(&mut self, mouse_event: MouseEvent) {
        match mouse_event.kind {
            MouseEventKind::ScrollDown => {
                self.local_action_tx.send(SearchPageActions::ScrollDown).ok();
            },
            MouseEventKind::ScrollUp => {
                self.local_action_tx.send(SearchPageActions::ScrollUp).ok();
            },
            MouseEventKind::Down(MouseButton::Left) => {
                self.local_action_tx.send(SearchPageActions::SearchAnimePage).ok();
            },
            _ => {},
        }
    }

    pub fn is_typing_filter(&mut self) -> bool {
        self.filter_state.is_typing()
    }

    fn search_animes(&mut self) {
        self.clean_up();

        self.state = PageState::SearchingAnimes;

        let page = self.animes_found_list.pagination.clone();
        let tx = self.local_event_tx.clone();
        let search_term = SearchTerm::trimmed_lowercased(self.search_bar.value());
        let filters = self.filter_state.get_state().clone();
        let client = Arc::clone(&self.anime_provider);

        self.tasks.spawn(async move {
            let response = client.search_animes(search_term, filters, page).await;
            match response {
                Ok(res) => {
                    tx.send(SearchPageEvents::LoadAnimesFound(Some(res))).ok();
                },
                Err(e) => {
                    write_to_error_log(e.into());
                    tx.send(SearchPageEvents::LoadAnimesFound(None)).ok();
                },
            }
        });
    }

    fn search_next_page(&mut self) {
        if self.state == PageState::DisplayingAnimesFound
            && self.state != PageState::SearchingAnimes
            && self.animes_found_list.pagination.can_go_next_page()
            && self.animes_found_list.next_page
        {
            self.animes_found_list.pagination.go_next_page();
            self.search_animes();
        }
    }

    fn search_previous_page(&mut self) {
        if self.state == PageState::DisplayingAnimesFound
            && self.state != PageState::SearchingAnimes
            && self.animes_found_list.pagination.can_go_previous_page()
        {
            self.animes_found_list.pagination.go_previous_page();
            self.search_animes();
        }
    }

    fn go_to_anime_page(&self, anime: Anime) {
        self.global_event_tx.as_ref().unwrap().send(Events::GoToAnimePage(anime)).ok();
    }

    fn load_animes_found(&mut self, response: Option<GetAnimesResponse>) {
        match response {
            Some(response) => {
                if response.animes.is_empty() {
                    self.state = PageState::NotFound;
                    self.animes_found_list.pagination.total_items = 0;
                    return;
                }
                self.animes_found_list.pagination.total_items = response.total_animes;
                self.animes_found_list.state.select(Some(0));
                self.animes_found_list.widget = ListAnimesFoundWidget::from_response(response.animes);
                self.animes_found_list.next_page = response.next_page;
                self.state = PageState::DisplayingAnimesFound;
                self.init_search_anime_covers();
            },
            None => {
                self.state = PageState::ErrorOcurredSearchingAnimes;
                self.animes_found_list.pagination.total_items = 0;
            },
        }
    }

    fn init_search_anime_covers(&self) {
        if self.picker.is_some() {
            self.local_event_tx.send(SearchPageEvents::SearchCovers).ok();
        }
    }

    fn search_covers(&mut self) {
        let cover_urls_and_anime_ids: Vec<(String, String)> = self
            .animes_found_list
            .widget
            .animes
            .iter()
            .map(|item| (item.anime.cover_img_url.clone(), item.anime.id.clone()))
            .collect();

        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);

        for (cover, id) in cover_urls_and_anime_ids {
            let tx = tx.clone();
            let client = Arc::clone(&client);
            self.tasks.spawn(async move {
                let response = client.get_image(&cover).await;
                if let Ok(res) = response {
                    tx.send(SearchPageEvents::LoadCover(Some(res), id)).ok();
                }
            });
        }
    }

    fn display_error_message(&self, error_message: String) {
        self.global_event_tx.as_ref().unwrap().send(Events::Error(error_message)).ok();
    }

    fn load_cover(&mut self, maybe_cover: Option<DynamicImage>, anime_id: String) {
        if let Some(cover) = maybe_cover
            && let Some(picker) = self.picker.as_mut()
            && let Ok(protocol) = picker.new_protocol(cover, self.anime_cover_state.get_img_area(), Resize::Fit(None))
        {
            self.anime_cover_state.insert_anime(protocol, anime_id);
        }
    }

    pub fn tick(&mut self) {
        self.loader_state.calc_next();
        if let Ok(event) = self.local_event_rx.try_recv() {
            match event {
                SearchPageEvents::LoadAnimesFound(response) => self.load_animes_found(response),
                SearchPageEvents::SearchCovers => {
                    if self.picker.is_some() {
                        // wait a bit so that `img_area` is set to the area for covers
                        sleep(Duration::from_millis(500));
                        self.search_covers();
                    }
                },
                SearchPageEvents::LoadCover(maybe_image, anime_id) => self.load_cover(maybe_image, anime_id),
                SearchPageEvents::FailedGoToAnimePage(error_message) => self.display_error_message(error_message),
                SearchPageEvents::GoToAnimePage(anime) => self.go_to_anime_page(*anime),
            }
        }
    }
}

#[cfg(test)]
mod test {
    //use ratatui::buffer::Buffer;
    //
    //use super::*;
    //use crate::backend::anime_provider::mock::{MockFilterState, MockFiltersHandler, MockAnimePageProvider, MockWidgetFilter};
    //use crate::backend::anime_provider::SearchAnime;
    //use crate::global::test_utils::TrackerTest;
    //use crate::view::widgets::press_key;
    //
    //#[tokio::test]
    //async fn search_page_events() {
    //    let mut search_page: SearchPage<MockAnimePageProvider, TrackerTest> = SearchPage::new(
    //        Some(Picker::new((8, 9))),
    //        MockAnimePageProvider::new().into(),
    //        None,
    //        MockFiltersHandler::new(MockFilterState {}),
    //        MockWidgetFilter {},
    //    );
    //
    //    let mock_search_result = GetAnimesResponse {
    //        animes: vec![SearchAnime {
    //            id: "anime_id_2".to_string(),
    //            ..Default::default()
    //        }],
    //        total_animes: 3,
    //    };
    //    // assuming a search was made
    //    search_page
    //        .local_event_tx
    //        .send(SearchPageEvents::LoadAnimesFound(Some(mock_search_result)))
    //        .ok();
    //
    //    search_page.tick();
    //
    //    // On first tick page should receive the SearchCovers event
    //    search_page.tick();
    //
    //    tokio::time::sleep(Duration::from_millis(100)).await;
    //    // load first anime cover
    //    search_page.tick();
    //
    //    // load second anime cover
    //    tokio::time::sleep(Duration::from_millis(100)).await;
    //    search_page.tick();
    //
    //    assert!(!search_page.anime_cover_state.is_empty());
    //    assert!(search_page.anime_cover_state.get_image_state("anime_id_2").is_some())
    //}
    //
    //#[tokio::test]
    //async fn search_page_key_events() {
    //    let mut search_page: SearchPage<MockAnimePageProvider, TrackerTest> = SearchPage::new(
    //        Some(Picker::new((8, 9))),
    //        MockAnimePageProvider::new().into(),
    //        None,
    //        MockFiltersHandler::new(MockFilterState {}),
    //        MockWidgetFilter {},
    //    );
    //
    //    assert!(search_page.state == PageState::Normal);
    //    assert!(!search_page.filter_state.is_open());
    //
    //    // focus search_bar
    //    press_key(&mut search_page, KeyCode::Char('s'));
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        search_page.update(action)
    //    }
    //
    //    assert!(search_page.input_mode == InputMode::Typing);
    //
    //    // user is typing in the search_bar
    //    press_key(&mut search_page, KeyCode::Char('t'));
    //    press_key(&mut search_page, KeyCode::Char('e'));
    //
    //    assert_eq!("te", search_page.search_bar.value());
    //
    //    // unfocus search_bar
    //    press_key(&mut search_page, KeyCode::Esc);
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        search_page.update(action)
    //    }
    //
    //    assert!(search_page.input_mode == InputMode::Idle);
    //
    //    // Assuming a search was made and some animes were found
    //    search_page.state = PageState::DisplayingAnimesFound;
    //    search_page.animes_found_list.widget.animes = vec![AnimeItem::default(), AnimeItem::default()];
    //    search_page.animes_found_list.pagination.total_items = 20;
    //    search_page.animes_found_list.pagination.current_page = 1;
    //
    //    let area = Rect::new(0, 0, 50, 50);
    //    let mut buf = Buffer::empty(area);
    //
    //    // Render the list of animes found
    //    StatefulWidgetRef::render_ref(
    //        &search_page.animes_found_list.widget,
    //        area,
    //        &mut buf,
    //        &mut search_page.animes_found_list.state,
    //    );
    //
    //    // scroll down the list
    //    press_key(&mut search_page, KeyCode::Char('j'));
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        search_page.update(action)
    //    }
    //
    //    assert!(search_page.animes_found_list.state.selected.is_some());
    //
    //    // open filters
    //    press_key(&mut search_page, KeyCode::Char('f'));
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        search_page.update(action)
    //    }
    //
    //    assert!(search_page.filter_state.is_open());
    //
    //    search_page.filter_state.toggle();
    //
    //    // // Add a anime to plan to read
    //    // To test the actual funcionality it's necessary the database, so let's assert the right
    //    // event is called in the meantime
    //    // press_key(&mut search_page, KeyCode::Char('p'));
    //    //
    //    // if let Some(action) = search_page.local_action_rx.recv().await {
    //    //     search_page.update(action)
    //    // }
    //    //
    //    // assert!(search_page.anime_added_to_plan_to_read.is_some());
    //
    //    // Add a anime to plan to read
    //
    //    press_key(&mut search_page, KeyCode::Char('p'));
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        assert_eq!(SearchPageActions::PlanToRead, action);
    //    } else {
    //        panic!("Add plan to read functionality is not being called");
    //    }
    //
    //    // Go next page
    //    press_key(&mut search_page, KeyCode::Char('w'));
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        search_page.update(action)
    //    }
    //
    //    assert_eq!(2, search_page.animes_found_list.pagination.current_page);
    //
    //    search_page.state = PageState::DisplayingAnimesFound;
    //
    //    // Go previous page
    //    press_key(&mut search_page, KeyCode::Char('b'));
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        search_page.update(action)
    //    }
    //    assert_eq!(1, search_page.animes_found_list.pagination.current_page);
    //
    //    // Go to anime page
    //    press_key(&mut search_page, KeyCode::Char('r'));
    //
    //    if let Some(action) = search_page.local_action_rx.recv().await {
    //        assert_eq!(SearchPageActions::SearchAnimePage, action);
    //    } else {
    //        panic!("The action `go to anime page` is not working");
    //    }
    //}
    //
    //#[test]
    //fn search_anime_cover_if_picker_is_some_after_animes_were_found() {
    //    let mut search_page: SearchPage<MockAnimePageProvider, TrackerTest> = SearchPage::new(
    //        Some(Picker::new((8, 9))),
    //        MockAnimePageProvider::new().into(),
    //        None,
    //        MockFiltersHandler::new(MockFilterState {}),
    //        MockWidgetFilter {},
    //    );
    //
    //    search_page.load_animes_found(Some(GetAnimesResponse {
    //        animes: vec![SearchAnime::default()],
    //        total_animes: 3,
    //    }));
    //
    //    let event = search_page.local_event_rx.blocking_recv().expect("no event was sent");
    //
    //    assert_eq!(event, SearchPageEvents::SearchCovers);
    //}
    //
    //#[test]
    //fn doesnt_search_cover_if_picker_is_none_after_animes_were_found() {
    //    let mut search_page: SearchPage<MockAnimePageProvider, TrackerTest> = SearchPage::new(
    //        None,
    //        MockAnimePageProvider::new().into(),
    //        None,
    //        MockFiltersHandler::new(MockFilterState {}),
    //        MockWidgetFilter {},
    //    );
    //
    //    search_page.load_animes_found(Some(GetAnimesResponse {
    //        animes: vec![SearchAnime::default()],
    //        total_animes: 3,
    //    }));
    //
    //    assert!(search_page.local_event_rx.is_empty());
    //}
}
