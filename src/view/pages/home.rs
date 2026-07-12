use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use image::DynamicImage;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span, ToSpan};
use ratatui::widgets::{Block, List, StatefulWidget, Widget};
use ratatui_image::Resize;
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use crate::backend::anime_provider::{HomePageAnimeProvider, PopularAnime, RecentlyAddedAnime};
use crate::backend::error_log::{ErrorType, write_to_error_log};
use crate::backend::tui::Events;
use crate::common::ImageState;
use crate::global::INSTRUCTIONS_STYLE;
use crate::view::widgets::Component;
use crate::view::widgets::home::{CarrouselItemPopularAnime, CarrouselState, PopularAnimeCarrousel, RecentlyAddedCarrousel};

#[derive(PartialEq, Eq)]
pub enum HomeState {
    Unused,
}

#[derive(Debug, PartialEq)]
pub enum HomeEvents {
    SearchPopularNewAnimes,
    SearchPopularAnimesCover,
    SearchRecentlyAddedAnimes,
    SearchRecentlyCover,
    LoadPopularAnimes(Option<Vec<PopularAnime>>),
    LoadRecentlyAddedAnimes(Option<Vec<RecentlyAddedAnime>>),
    LoadCover(Option<DynamicImage>, String),
    LoadRecentlyAddedAnimesCover(Option<DynamicImage>, String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum HomeActions {
    SelectNextPopularAnime,
    SelectPreviousPopularAnime,
    GoToPopularAnimePage,
    GoToRecentlyAddedAnimePage,
    SelectNextRecentlyAddedAnime,
    SelectPreviousRecentlyAddedAnime,
    SupportProject,
}

pub struct Home<T>
where
    T: HomePageAnimeProvider + Sync + Send,
{
    carrousel_popular_animes: PopularAnimeCarrousel,
    carrousel_recently_added: RecentlyAddedCarrousel,
    state: HomeState,
    pub global_event_tx: Option<UnboundedSender<Events>>,
    pub local_action_tx: UnboundedSender<HomeActions>,
    pub local_action_rx: UnboundedReceiver<HomeActions>,
    pub local_event_tx: UnboundedSender<HomeEvents>,
    pub local_event_rx: UnboundedReceiver<HomeEvents>,
    popular_anime_carrousel_state: ImageState,
    recently_added_anime_state: ImageState,
    picker: Option<Picker>,
    tasks: JoinSet<()>,
    anime_provider: Arc<T>,
}

impl<T> Component for Home<T>
where
    T: HomePageAnimeProvider + Sync + Send,
{
    type Actions = HomeActions;

    fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let layout = Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).margin(1);
        let buf = frame.buffer_mut();

        let [carrousel_popular_animes_area, latest_updates_area] = layout.areas(area);

        self.render_popular_animes_carrousel(carrousel_popular_animes_area, buf);

        self.render_recently_added_animes_area(latest_updates_area, buf);
    }

    fn update(&mut self, action: Self::Actions) {
        match action {
            HomeActions::SelectNextPopularAnime => {
                self.carrousel_popular_animes.next_item();
            },
            HomeActions::SelectPreviousPopularAnime => self.carrousel_popular_animes.previous_item(),
            HomeActions::GoToPopularAnimePage => self.go_to_anime_page_popular(),
            HomeActions::SelectNextRecentlyAddedAnime => self.carrousel_recently_added.select_next(),
            HomeActions::SelectPreviousRecentlyAddedAnime => self.carrousel_recently_added.select_previous(),

            HomeActions::GoToRecentlyAddedAnimePage => {
                self.go_to_anime_page_recently_added();
            },
            HomeActions::SupportProject => self.support_project(),
        }
    }

    fn clean_up(&mut self) {
        self.tasks.abort_all();
        self.carrousel_popular_animes.items = vec![];
        self.carrousel_recently_added.items = vec![];
        self.state = HomeState::Unused;
        self.recently_added_anime_state = ImageState::default();
        self.popular_anime_carrousel_state = ImageState::default();
    }

    fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key_event) => self.handle_key_events(key_event),
            Events::Tick => self.tick(),
            _ => {},
        }
    }
}

impl<T> Home<T>
where
    T: HomePageAnimeProvider + Sync + Send,
{
    pub fn new(picker: Option<Picker>, anime_provider: Arc<T>) -> Self {
        let (local_action_tx, local_action_rx) = mpsc::unbounded_channel::<HomeActions>();
        let (local_event_tx, local_event_rx) = mpsc::unbounded_channel::<HomeEvents>();

        Self {
            carrousel_popular_animes: PopularAnimeCarrousel::default(),
            carrousel_recently_added: RecentlyAddedCarrousel::new(picker.is_some()),
            state: HomeState::Unused,
            global_event_tx: None,
            local_event_tx,
            local_event_rx,
            local_action_tx,
            local_action_rx,
            picker,
            popular_anime_carrousel_state: ImageState::default(),
            recently_added_anime_state: ImageState::default(),
            tasks: JoinSet::new(),
            anime_provider,
        }
    }

    pub fn with_global_sender(mut self, tx: UnboundedSender<Events>) -> Self {
        self.global_event_tx = Some(tx);
        self
    }

    pub fn render_popular_animes_carrousel(&mut self, area: Rect, buf: &mut Buffer) {
        let inner = area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });

        let instructions = if area.width < 100 {
            Line::from(vec![
                Span::raw("<w>/<b>").style(*INSTRUCTIONS_STYLE),
                " move  ".into(),
                Span::raw("<r>").style(*INSTRUCTIONS_STYLE),
                " open  ".into(),
                format!(
                    "{}/{}",
                    self.carrousel_popular_animes.current_item_visible_index.saturating_add(1),
                    self.carrousel_popular_animes.items.len()
                )
                .into(),
            ])
        } else {
            Line::from(vec![
                "Next ".into(),
                Span::raw("<w>").style(*INSTRUCTIONS_STYLE),
                " previous ".into(),
                Span::raw("<b>").style(*INSTRUCTIONS_STYLE),
                " open ".into(),
                Span::raw("<r>").style(*INSTRUCTIONS_STYLE),
                format!(
                    " No.{} Total: {}",
                    self.carrousel_popular_animes.current_item_visible_index.saturating_add(1),
                    self.carrousel_popular_animes.items.len()
                )
                .into(),
            ])
        };

        Block::bordered()
            .title(Line::from(vec!["Popular anime".bold()]))
            .title_bottom(instructions)
            .render(area, buf);

        StatefulWidget::render(self.carrousel_popular_animes.clone(), inner, buf, &mut self.popular_anime_carrousel_state);
    }

    fn go_to_anime_page(&self, anime_id: String) {
        let client = Arc::clone(&self.anime_provider);
        let tx = self.global_event_tx.as_ref().unwrap().clone();
        tokio::spawn(async move {
            let response = client.get_anime_by_id(&anime_id).await;
            match response {
                Ok(res) => {
                    tx.send(Events::GoToAnimePage(res)).ok();
                },
                Err(e) => {
                    tx.send(Events::Error(e.to_string())).ok();
                    write_to_error_log(e.into());
                },
            }
        });
    }

    fn go_to_anime_page_popular(&self) {
        if let Some(item) = self.get_current_popular_anime() {
            self.go_to_anime_page(item.anime.id.clone());
        }
    }

    fn go_to_anime_page_recently_added(&self) {
        if let Some(item) = self.carrousel_recently_added.get_current_selected_anime() {
            self.go_to_anime_page(item.anime.id.clone());
        }
    }

    fn get_current_popular_anime(&self) -> Option<&CarrouselItemPopularAnime> {
        self.carrousel_popular_animes.get_current_item()
    }

    pub fn require_search(&mut self) -> bool {
        self.carrousel_popular_animes.items.is_empty() || self.carrousel_recently_added.items.is_empty()
    }

    pub fn init_search(&mut self) {
        self.local_event_tx.send(HomeEvents::SearchPopularNewAnimes).ok();

        self.local_event_tx.send(HomeEvents::SearchRecentlyAddedAnimes).ok();
    }

    pub fn init_search_popular_animes_cover(&self) {
        if self.picker.is_some() {
            self.local_event_tx.send(HomeEvents::SearchPopularAnimesCover).ok();
        }
    }

    pub fn init_search_recently_added_animes_cover(&self) {
        if self.picker.is_some() {
            self.local_event_tx.send(HomeEvents::SearchRecentlyCover).ok();
        }
    }

    pub fn tick(&mut self) {
        self.carrousel_popular_animes.tick();
        self.carrousel_recently_added.tick();
        if let Ok(local_event) = self.local_event_rx.try_recv() {
            match local_event {
                HomeEvents::SearchPopularAnimesCover => self.search_popular_animes_cover(),
                HomeEvents::SearchPopularNewAnimes => self.search_popular_animes(),
                HomeEvents::LoadPopularAnimes(maybe_response) => {
                    self.load_popular_animes(maybe_response);
                },
                HomeEvents::LoadCover(maybe_cover, index) => self.load_popular_anime_cover(maybe_cover, index),
                HomeEvents::SearchRecentlyAddedAnimes => {
                    self.search_recently_added_animes();
                },
                HomeEvents::LoadRecentlyAddedAnimes(maybe_response) => {
                    self.load_recently_added_animes(maybe_response);
                },
                HomeEvents::SearchRecentlyCover => {
                    self.search_recently_added_animes_cover();
                },
                HomeEvents::LoadRecentlyAddedAnimesCover(maybe_image, id) => {
                    self.load_recently_added_animes_cover(maybe_image, id);
                },
            }
        }
    }

    fn load_popular_animes(&mut self, maybe_response: Option<Vec<PopularAnime>>) {
        match maybe_response {
            Some(response) => {
                self.carrousel_popular_animes = PopularAnimeCarrousel::from_response(response, self.picker.is_some());
                self.init_search_popular_animes_cover();
            },
            None => {
                self.carrousel_popular_animes.state = CarrouselState::NotFound;
            },
        }
    }

    fn load_popular_anime_cover(&mut self, maybe_cover: Option<DynamicImage>, id: String) {
        if let Some(cover) = maybe_cover
            && let Some(picker) = self.picker.as_mut()
        {
            let fixed_protocol = picker.new_protocol(cover, self.popular_anime_carrousel_state.get_img_area(), Resize::Fit(None));
            if let Ok(protocol) = fixed_protocol {
                self.popular_anime_carrousel_state.insert_anime(protocol, id);
            }
        }
    }

    fn search_popular_animes(&mut self) {
        let tx = self.local_event_tx.clone();
        self.carrousel_popular_animes.state = CarrouselState::Searching;
        let anime_provider = self.anime_provider.clone();
        self.tasks.spawn(async move {
            let response = anime_provider.get_popular_animes().await;
            match response {
                Ok(res) => {
                    if res.is_empty() {
                        tx.send(HomeEvents::LoadPopularAnimes(None)).ok();
                    } else {
                        tx.send(HomeEvents::LoadPopularAnimes(Some(res))).ok();
                    }
                },
                Err(e) => {
                    write_to_error_log(ErrorType::Error(e));
                    tx.send(HomeEvents::LoadPopularAnimes(None)).ok();
                },
            }
        });
    }

    fn search_popular_animes_cover(&mut self) {
        let animes = self.carrousel_popular_animes.items.clone();

        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);
        for item in animes {
            let tx = tx.clone();
            let client = Arc::clone(&client);
            self.tasks.spawn(async move {
                let response = client.get_image(&item.anime.cover_img_url).await;
                if let Ok(res) = response {
                    tx.send(HomeEvents::LoadCover(Some(res), item.anime.id)).ok();
                }
            });
        }
    }

    fn search_recently_added_animes(&mut self) {
        let tx = self.local_event_tx.clone();
        self.carrousel_recently_added.state = CarrouselState::Searching;
        let client = Arc::clone(&self.anime_provider);
        self.tasks.spawn(async move {
            let response = client.get_recently_added_animes().await;
            match response {
                Ok(animes) => {
                    tx.send(HomeEvents::LoadRecentlyAddedAnimes(Some(animes))).ok();
                },
                Err(e) => {
                    write_to_error_log(e.into());
                    tx.send(HomeEvents::LoadRecentlyAddedAnimes(None)).ok();
                },
            }
        });
    }

    fn load_recently_added_animes(&mut self, maybe_response: Option<Vec<RecentlyAddedAnime>>) {
        match maybe_response {
            Some(response) => {
                self.carrousel_recently_added = RecentlyAddedCarrousel::from_response(response, self.picker.is_some());
                self.init_search_recently_added_animes_cover();
            },
            None => {
                self.carrousel_recently_added.state = CarrouselState::NotFound;
            },
        }
    }

    fn search_recently_added_animes_cover(&mut self) {
        let animes = self.carrousel_recently_added.items.clone();
        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);
        for item in animes {
            let tx = tx.clone();
            let client = Arc::clone(&client);
            self.tasks.spawn(async move {
                let response = client.get_image(&item.anime.cover_img_url).await;
                if let Ok(res) = response {
                    tx.send(HomeEvents::LoadRecentlyAddedAnimesCover(Some(res), item.anime.id)).ok();
                } else {
                    tx.send(HomeEvents::LoadRecentlyAddedAnimesCover(None, item.anime.id)).ok();
                }
            });
        }
    }

    fn load_recently_added_animes_cover(&mut self, maybe_cover: Option<DynamicImage>, id: String) {
        if let Some(cover) = maybe_cover
            && let Some(picker) = self.picker.as_mut()
        {
            let fixed_protocol = picker.new_protocol(cover, self.recently_added_anime_state.get_img_area(), Resize::Fit(None));

            if let Ok(protocol) = fixed_protocol {
                self.recently_added_anime_state.insert_anime(protocol, id);
            }
        }
    }

    fn support_project(&mut self) {
        open::that("https://github.com/josueBarretogit/anime-tui").ok();
    }

    fn render_recently_added_animes_area(&mut self, area: Rect, buf: &mut Buffer) {
        let layout = Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(70)]);
        let [app_info_area, recently_added_animes_area] = layout.areas(area);

        self.render_app_information(app_info_area, buf);

        let inner_area = recently_added_animes_area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });

        let instructions = if recently_added_animes_area.width < 100 {
            Line::from(vec![
                "Recently added | ".into(),
                Span::raw("<h>/<l>").style(*INSTRUCTIONS_STYLE),
                " move  ".into(),
                Span::raw("<Enter>").style(*INSTRUCTIONS_STYLE),
                " open".into(),
            ])
        } else {
            Line::from(vec![
                "Recently added anime | ".into(),
                "Move right ".into(),
                Span::raw("<l>").style(*INSTRUCTIONS_STYLE),
                " Move left ".into(),
                Span::raw(" <h> ").style(*INSTRUCTIONS_STYLE),
                " Open ".into(),
                Span::raw("<Enter>").style(*INSTRUCTIONS_STYLE),
            ])
        };

        Block::bordered().title(instructions).render(recently_added_animes_area, buf);

        StatefulWidget::render(self.carrousel_recently_added.clone(), inner_area, buf, &mut self.recently_added_anime_state);
    }

    fn render_app_information(&mut self, area: Rect, buf: &mut Buffer) {
        let inner = area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });

        Block::bordered().render(area, buf);

        Widget::render(
            List::new([
                Line::from(vec![format!("Anime-tui V{}", env!("CARGO_PKG_VERSION")).into()]),
                Line::from(vec![format!("Using: {}", self.anime_provider.name()).into()]),
                Line::from(vec!["Support this project ".into(), "<g>".to_span().style(*INSTRUCTIONS_STYLE)]),
            ]),
            inner,
            buf,
        )
    }

    pub fn handle_key_events(&mut self, key_event: KeyEvent) {
        match key_event.code {
            KeyCode::Char('w') => {
                self.local_action_tx.send(HomeActions::SelectNextPopularAnime).ok();
            },

            KeyCode::Char('b') => {
                self.local_action_tx.send(HomeActions::SelectPreviousPopularAnime).ok();
            },
            KeyCode::Char('r') => {
                self.local_action_tx.send(HomeActions::GoToPopularAnimePage).ok();
            },
            KeyCode::Char('l') | KeyCode::Right => {
                self.local_action_tx.send(HomeActions::SelectNextRecentlyAddedAnime).ok();
            },
            KeyCode::Char('h') | KeyCode::Left => {
                self.local_action_tx.send(HomeActions::SelectPreviousRecentlyAddedAnime).ok();
            },
            KeyCode::Enter => {
                self.local_action_tx.send(HomeActions::GoToRecentlyAddedAnimePage).ok();
            },
            KeyCode::Char('g') => {
                self.local_action_tx.send(HomeActions::SupportProject).ok();
            },
            _ => {},
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::backend::anime_provider::mock::MockAnimePageProvider;

    #[test]
    fn searches_popular_anime_cover_after_animes_are_loaded_if_picker_is_some() {
        let mut home: Home<MockAnimePageProvider> = Home::new(Some(Picker::new((8, 8))), MockAnimePageProvider::new().into());

        home.load_popular_animes(Some(vec![PopularAnime::default()]));

        let event = home.local_event_rx.blocking_recv().expect("no event was");

        assert_eq!(event, HomeEvents::SearchPopularAnimesCover)
    }
    #[test]
    fn searches_recently_added_anime_cover_after_animes_are_loaded_if_picker_is_some() {
        let mut home: Home<MockAnimePageProvider> = Home::new(Some(Picker::new((8, 8))), MockAnimePageProvider::new().into());

        home.load_recently_added_animes(Some(vec![RecentlyAddedAnime::default()]));

        let event = home.local_event_rx.blocking_recv().expect("no event was");

        assert_eq!(event, HomeEvents::SearchRecentlyCover)
    }

    #[test]
    fn doesnt_search_anime_cover_if_picker_is_none() {
        let mut home: Home<MockAnimePageProvider> = Home::new(None, MockAnimePageProvider::new().into());

        home.load_popular_animes(Some(vec![PopularAnime::default()]));

        assert!(home.local_event_rx.is_empty());

        home.load_recently_added_animes(Some(vec![RecentlyAddedAnime::default()]));

        assert!(home.local_event_rx.is_empty());
    }
}
