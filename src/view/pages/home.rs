use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use image::DynamicImage;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span, ToSpan};
use ratatui::widgets::{Block, List, StatefulWidgetRef, Widget};
use ratatui_image::Resize;
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use crate::backend::anime_provider::{Anime, HomePageAnimeProvider, PopularAnime, RecentlyAddedAnime};
use crate::backend::error_log::{ErrorType, write_to_error_log};
use crate::backend::preferences::text;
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
    LoadPopularDetails(Box<Anime>),
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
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
    requested_popular_covers: HashSet<String>,
    requested_recent_covers: HashSet<String>,
    decoded_popular_covers: HashMap<String, DynamicImage>,
    decoded_recent_covers: HashMap<String, DynamicImage>,
    pending_popular_protocols: VecDeque<(String, DynamicImage)>,
    pending_recent_protocols: VecDeque<(String, DynamicImage)>,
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
                self.fetch_current_popular_details();
            },
            HomeActions::SelectPreviousPopularAnime => {
                self.carrousel_popular_animes.previous_item();
                self.fetch_current_popular_details();
            },
            HomeActions::GoToPopularAnimePage => self.go_to_anime_page_popular(),
            HomeActions::SelectNextRecentlyAddedAnime => self.carrousel_recently_added.select_next(),
            HomeActions::SelectPreviousRecentlyAddedAnime => self.carrousel_recently_added.select_previous(),

            HomeActions::GoToRecentlyAddedAnimePage => {
                self.go_to_anime_page_recently_added();
            },
            HomeActions::SupportProject => self.support_project(),
        }
        if matches!(action, HomeActions::SelectNextRecentlyAddedAnime | HomeActions::SelectPreviousRecentlyAddedAnime) {
            self.preview_selected_recent_anime();
        }
    }

    fn clean_up(&mut self) {
        self.tasks.abort_all();
        self.carrousel_popular_animes.items = vec![];
        self.carrousel_recently_added.items = vec![];
        self.state = HomeState::Unused;
        self.recently_added_anime_state = ImageState::default();
        self.popular_anime_carrousel_state = ImageState::default();
        self.requested_popular_covers.clear();
        self.requested_recent_covers.clear();
        self.decoded_popular_covers.clear();
        self.decoded_recent_covers.clear();
        self.pending_popular_protocols.clear();
        self.pending_recent_protocols.clear();
    }

    fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key_event) => self.handle_key_events(key_event),
            Events::Resize(_, _) => self.handle_resize(),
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
            requested_popular_covers: HashSet::new(),
            requested_recent_covers: HashSet::new(),
            decoded_popular_covers: HashMap::new(),
            decoded_recent_covers: HashMap::new(),
            pending_popular_protocols: VecDeque::new(),
            pending_recent_protocols: VecDeque::new(),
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
                text(" mover  ", " move  ").into(),
                Span::raw("<r>").style(*INSTRUCTIONS_STYLE),
                text(" abrir  ", " open  ").into(),
                format!(
                    "{}/{}",
                    self.carrousel_popular_animes.current_item_visible_index.saturating_add(1),
                    self.carrousel_popular_animes.items.len()
                )
                .into(),
            ])
        } else {
            Line::from(vec![
                text("Próximo ", "Next ").into(),
                Span::raw("<w>").style(*INSTRUCTIONS_STYLE),
                text(" anterior ", " previous ").into(),
                Span::raw("<b>").style(*INSTRUCTIONS_STYLE),
                text(" abrir ", " open ").into(),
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
            .title(Line::from(vec![text("Anime em destaque", "Featured anime").bold()]))
            .title_bottom(instructions)
            .render(area, buf);

        StatefulWidgetRef::render_ref(&self.carrousel_popular_animes, inner, buf, &mut self.popular_anime_carrousel_state);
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

    pub fn refresh_for_provider_change(&mut self) {
        self.clean_up();
        self.init_search();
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
        if self.needs_redraw_on_tick() {
            self.carrousel_popular_animes.tick();
            self.carrousel_recently_added.tick();
        }
        while let Ok(local_event) = self.local_event_rx.try_recv() {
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
                HomeEvents::LoadPopularDetails(anime) => self.load_popular_details(*anime),
            }
        }
        self.prepare_next_cover_protocol();
        while self.tasks.try_join_next().is_some() {}
    }

    pub fn needs_redraw_on_tick(&self) -> bool {
        !self.local_event_rx.is_empty()
            || !self.pending_popular_protocols.is_empty()
            || !self.pending_recent_protocols.is_empty()
            || self.carrousel_popular_animes.state == CarrouselState::Searching
            || self.carrousel_recently_added.state == CarrouselState::Searching
    }

    fn load_popular_animes(&mut self, maybe_response: Option<Vec<PopularAnime>>) {
        match maybe_response {
            Some(response) => {
                self.carrousel_popular_animes = PopularAnimeCarrousel::from_response(response, self.picker.is_some());
                self.fetch_current_popular_details();
            },
            None => {
                self.carrousel_popular_animes.state = CarrouselState::NotFound;
            },
        }
    }

    fn fetch_current_popular_details(&mut self) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let Some(item) = self.get_current_popular_anime() else {
            return;
        };
        if !item.rating.is_empty() && !item.anime.description.is_empty() {
            return;
        }
        let id = item.anime.id.clone();
        let client = Arc::clone(&self.anime_provider);
        let tx = self.local_event_tx.clone();
        self.tasks.spawn(async move {
            match client.get_anime_by_id(&id).await {
                Ok(anime) => {
                    tx.send(HomeEvents::LoadPopularDetails(Box::new(anime))).ok();
                },
                Err(error) => write_to_error_log(error.into()),
            }
        });
    }

    fn preview_selected_recent_anime(&mut self) {
        let Some(recent) = self.carrousel_recently_added.get_current_selected_anime().map(|item| item.anime.clone()) else {
            return;
        };

        let target_index = self
            .carrousel_popular_animes
            .items
            .iter()
            .position(|item| item.anime.id == recent.id)
            .unwrap_or_else(|| {
                self.carrousel_popular_animes
                    .items
                    .push(CarrouselItemPopularAnime::from_response(PopularAnime {
                        id: recent.id.clone(),
                        title: recent.title.clone(),
                        genres: vec![],
                        description: if recent.description.is_empty() {
                            text("Carregando sinopse completa…", "Loading full synopsis…").to_string()
                        } else {
                            recent.description.clone()
                        },
                        status: None,
                        cover_img_url: recent.cover_img_url.clone(),
                    }));
                self.carrousel_popular_animes.items.len() - 1
            });
        self.carrousel_popular_animes.current_item_visible_index = target_index;
        self.carrousel_popular_animes.state = CarrouselState::Displaying;
        if self.picker.is_some() && !self.recently_added_anime_state.contains(&recent.id) {
            self.request_recent_window_covers();
        }
        if let Some(image) = self.decoded_recent_covers.get(&recent.id).cloned()
            && !self.popular_anime_carrousel_state.contains(&recent.id)
        {
            self.pending_popular_protocols.push_front((recent.id.clone(), image));
        }
        self.fetch_current_popular_details();
    }

    fn request_popular_cover(&mut self, id: String, cover_url: String) {
        if !self.requested_popular_covers.insert(id.clone()) {
            return;
        }
        let client = Arc::clone(&self.anime_provider);
        let tx = self.local_event_tx.clone();
        self.tasks.spawn(async move {
            tx.send(HomeEvents::LoadCover(client.get_image(&cover_url).await.ok(), id)).ok();
        });
    }

    fn request_recent_cover(&mut self, id: String, cover_url: String) {
        if !self.requested_recent_covers.insert(id.clone()) {
            return;
        }
        let client = Arc::clone(&self.anime_provider);
        let tx = self.local_event_tx.clone();
        self.tasks.spawn(async move {
            tx.send(HomeEvents::LoadRecentlyAddedAnimesCover(client.get_image(&cover_url).await.ok(), id))
                .ok();
        });
    }

    fn load_popular_details(&mut self, anime: Anime) {
        let id = anime.id.clone();
        let cover_url = anime.cover_img_url.clone();
        if let Some(item) = self.carrousel_popular_animes.items.iter_mut().find(|item| item.anime.id == id) {
            item.anime.title = anime.title;
            item.anime.description = anime.description;
            item.anime.genres = anime.genres;
            item.anime.status = Some(anime.status);
            item.anime.cover_img_url = cover_url.clone();
            item.rating = anime.rating;
            item.episode_count = anime.episode_count;
        }

        if self.picker.is_some() && !self.popular_anime_carrousel_state.contains(&id) {
            self.requested_popular_covers.remove(&id);
            self.request_popular_cover(id, cover_url);
        }
    }

    fn load_popular_anime_cover(&mut self, maybe_cover: Option<DynamicImage>, id: String) {
        if let Some(cover) = maybe_cover {
            self.decoded_popular_covers.insert(id.clone(), cover.clone());
            self.pending_popular_protocols.push_back((id, cover));
        }
    }

    fn prepare_next_cover_protocol(&mut self) {
        let Some(picker) = self.picker.as_mut() else {
            self.pending_popular_protocols.clear();
            self.pending_recent_protocols.clear();
            return;
        };
        if let Some((id, cover)) = self.pending_popular_protocols.pop_front() {
            if let Ok(protocol) = picker.new_protocol(cover, self.popular_anime_carrousel_state.get_img_area(), Resize::Fit(None)) {
                self.popular_anime_carrousel_state.insert_anime(protocol, id);
            }
            return;
        }
        if let Some((id, cover)) = self.pending_recent_protocols.pop_front()
            && let Ok(protocol) = picker.new_protocol(cover, self.recently_added_anime_state.get_img_area(), Resize::Fit(None))
        {
            self.recently_added_anime_state.insert_anime(protocol, id);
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
        if let Some(item) = self.get_current_popular_anime() {
            self.request_popular_cover(item.anime.id.clone(), item.anime.cover_img_url.clone());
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
        self.request_recent_window_covers();
    }

    fn request_recent_window_covers(&mut self) {
        const VISIBLE_COVERS: usize = 5;
        let first = (self.carrousel_recently_added.selected_item_index / VISIBLE_COVERS) * VISIBLE_COVERS;
        let animes = self.carrousel_recently_added.items
            [first..self.carrousel_recently_added.items.len().min(first + VISIBLE_COVERS)]
            .iter()
            .map(|item| item.anime.clone())
            .collect::<Vec<_>>();
        let tx = self.local_event_tx.clone();
        let client = Arc::clone(&self.anime_provider);
        for anime in animes {
            if !self.requested_recent_covers.insert(anime.id.clone()) {
                continue;
            }
            let tx = tx.clone();
            let client = Arc::clone(&client);
            self.tasks.spawn(async move {
                let cover_url = match client.get_anime_by_id(&anime.id).await {
                    Ok(details) => details.cover_img_url,
                    Err(_) => anime.cover_img_url,
                };
                let response = client.get_image(&cover_url).await;
                if let Ok(res) = response {
                    tx.send(HomeEvents::LoadRecentlyAddedAnimesCover(Some(res), anime.id)).ok();
                } else {
                    tx.send(HomeEvents::LoadRecentlyAddedAnimesCover(None, anime.id)).ok();
                }
            });
        }
    }

    fn load_recently_added_animes_cover(&mut self, maybe_cover: Option<DynamicImage>, id: String) {
        if let Some(cover) = maybe_cover {
            self.decoded_recent_covers.insert(id.clone(), cover.clone());
            self.pending_recent_protocols.push_back((id.clone(), cover.clone()));
            if self.get_current_popular_anime().is_some_and(|item| item.anime.id == id) {
                self.pending_popular_protocols.push_front((id, cover));
            }
        }
    }

    pub fn handle_resize(&mut self) {
        self.popular_anime_carrousel_state = ImageState::default();
        self.recently_added_anime_state = ImageState::default();
        self.pending_popular_protocols.clear();
        self.pending_recent_protocols.clear();
        if let Some((id, cover_url)) = self
            .get_current_popular_anime()
            .map(|item| (item.anime.id.clone(), item.anime.cover_img_url.clone()))
        {
            if let Some(image) = self.decoded_popular_covers.get(&id).cloned() {
                self.pending_popular_protocols.push_back((id, image));
            } else if let Some(image) = self.decoded_recent_covers.get(&id).cloned() {
                self.pending_popular_protocols.push_back((id, image));
            } else {
                self.requested_popular_covers.remove(&id);
                self.request_popular_cover(id, cover_url);
            }
        }
        const VISIBLE_COVERS: usize = 5;
        let first = (self.carrousel_recently_added.selected_item_index / VISIBLE_COVERS) * VISIBLE_COVERS;
        for item in self.carrousel_recently_added.items.iter().skip(first).take(VISIBLE_COVERS) {
            if let Some(image) = self.decoded_recent_covers.get(&item.anime.id).cloned() {
                self.pending_recent_protocols.push_back((item.anime.id.clone(), image));
            }
        }
    }

    fn support_project(&mut self) {
        open::that("https://github.com/Pedrohs1771/anime-tui").ok();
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
                text("Recentes | ", "Recent | ").into(),
                Span::raw("<h>/<l>").style(*INSTRUCTIONS_STYLE),
                text(" mover  ", " move  ").into(),
                Span::raw("<Enter>").style(*INSTRUCTIONS_STYLE),
                text(" abrir", " open").into(),
            ])
        } else {
            Line::from(vec![
                text("Animes adicionados recentemente | ", "Recently added anime | ").into(),
                text("Direita ", "Right ").into(),
                Span::raw("<l>").style(*INSTRUCTIONS_STYLE),
                text(" Esquerda ", " Left ").into(),
                Span::raw(" <h> ").style(*INSTRUCTIONS_STYLE),
                text(" Abrir ", " Open ").into(),
                Span::raw("<Enter>").style(*INSTRUCTIONS_STYLE),
            ])
        };

        Block::bordered().title(instructions).render(recently_added_animes_area, buf);

        StatefulWidgetRef::render_ref(&self.carrousel_recently_added, inner_area, buf, &mut self.recently_added_anime_state);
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
                Line::from(vec![format!("{}: {}", text("Fonte", "Source"), self.anime_provider.name()).into()]),
                Line::from(vec![text("Apoiar ", "Support ").into(), "<g>".to_span().style(*INSTRUCTIONS_STYLE)]),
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

    #[tokio::test]
    async fn requests_popular_cover_after_selected_anime_details_are_loaded() {
        let mut home: Home<MockAnimePageProvider> = Home::new(Some(Picker::new((8, 8))), MockAnimePageProvider::new().into());

        home.load_popular_animes(Some(vec![PopularAnime {
            id: "selected".to_string(),
            ..Default::default()
        }]));
        home.load_popular_details(Anime {
            id: "selected".to_string(),
            cover_img_url: "https://example.com/cover.jpg".to_string(),
            ..Default::default()
        });

        assert!(home.requested_popular_covers.contains("selected"));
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

    #[test]
    fn selected_feature_receives_full_metadata() {
        let mut home: Home<MockAnimePageProvider> = Home::new(None, MockAnimePageProvider::new().into());
        home.carrousel_popular_animes = PopularAnimeCarrousel::from_response(
            vec![PopularAnime {
                id: "featured".to_string(),
                title: "Summary".to_string(),
                ..Default::default()
            }],
            false,
        );

        home.load_popular_details(Anime {
            id: "featured".to_string(),
            title: "Full title".to_string(),
            description: "Complete synopsis".to_string(),
            rating: "8.9".to_string(),
            episode_count: Some(24),
            ..Default::default()
        });

        let selected = home.get_current_popular_anime().expect("featured anime");
        assert_eq!("Complete synopsis", selected.anime.description);
        assert_eq!("8.9", selected.rating);
        assert_eq!(Some(24), selected.episode_count);
    }

    #[test]
    fn lower_carousel_selection_immediately_becomes_the_feature() {
        let mut home: Home<MockAnimePageProvider> = Home::new(None, MockAnimePageProvider::new().into());
        home.carrousel_popular_animes = PopularAnimeCarrousel::from_response(vec![PopularAnime::default()], false);
        home.carrousel_recently_added = RecentlyAddedCarrousel::from_response(
            vec![
                RecentlyAddedAnime {
                    id: "first".to_string(),
                    title: "First".to_string(),
                    ..Default::default()
                },
                RecentlyAddedAnime {
                    id: "second".to_string(),
                    title: "Second".to_string(),
                    ..Default::default()
                },
            ],
            false,
        );

        home.update(HomeActions::SelectNextRecentlyAddedAnime);

        let selected = home.get_current_popular_anime().expect("selected feature");
        assert_eq!("second", selected.anime.id);
        assert_eq!("Second", selected.anime.title);
    }
}
