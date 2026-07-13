use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use futures::stream::{FuturesUnordered, StreamExt};
use image::DynamicImage;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, StatefulWidget, Tabs, Widget, Wrap};
use ratatui_image::Resize;
use ratatui_image::picker::Picker;
use throbber_widgets_tui::{Throbber, ThrobberState};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use crate::backend::anilist_catalog::{AniListCatalog, DiscoveryAnime, DiscoveryKind, DiscoveryPage};
use crate::backend::anime_provider::{Anime, FeedPageProvider};
use crate::backend::error_log::write_to_error_log;
use crate::backend::preferences::{self, InterfaceLanguage};
use crate::backend::translation::PortugueseTranslator;
use crate::backend::tui::Events;
use crate::common::ImageState;
use crate::global::{ERROR_STYLE, INSTRUCTIONS_STYLE};
use crate::view::widgets::Component;
use crate::view::widgets::feed::DiscoveryFeedWidget;

const PREFETCH_DISTANCE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedState {
    Loading,
    Displaying,
    ResolvingPlayback,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedActions {
    NextAnime,
    PreviousAnime,
    SwitchTab,
    OpenAnime,
    Retry,
}

#[derive(Debug, PartialEq)]
pub enum FeedEvents {
    LoadPage(DiscoveryKind, Option<DiscoveryPage>, Option<String>),
    LoadCover(u32, Option<DynamicImage>),
    ResolveAnime(u32, Option<Box<Anime>>, Option<String>),
    TranslateDescription(u32, Option<String>),
}

pub struct Feed<T>
where
    T: FeedPageProvider,
{
    pub kind: DiscoveryKind,
    pub items: Vec<DiscoveryAnime>,
    pub selected: usize,
    state: FeedState,
    page: u32,
    has_next_page: bool,
    error_message: Option<String>,
    loading_state: ThrobberState,
    global_event_tx: Option<UnboundedSender<Events>>,
    pub local_action_tx: UnboundedSender<FeedActions>,
    pub local_action_rx: UnboundedReceiver<FeedActions>,
    local_event_tx: UnboundedSender<FeedEvents>,
    local_event_rx: UnboundedReceiver<FeedEvents>,
    tasks: JoinSet<()>,
    anime_provider: Option<Arc<T>>,
    catalog: AniListCatalog,
    picker: Option<Picker>,
    cover_state: ImageState,
    pending_images: HashMap<u32, DynamicImage>,
    requested_covers: HashSet<u32>,
    resolved_animes: HashMap<u32, Anime>,
    category_cache: HashMap<DiscoveryKind, (Vec<DiscoveryAnime>, usize, u32, bool)>,
    translator: PortugueseTranslator,
    requested_translations: HashSet<u32>,
    translated_descriptions: HashMap<u32, String>,
    original_descriptions: HashMap<u32, String>,
    active_language: InterfaceLanguage,
}

impl<T> Feed<T>
where
    T: FeedPageProvider,
{
    pub fn new() -> Self {
        let (local_action_tx, local_action_rx) = mpsc::unbounded_channel();
        let (local_event_tx, local_event_rx) = mpsc::unbounded_channel();
        Self {
            kind: DiscoveryKind::Trending,
            items: vec![],
            selected: 0,
            state: FeedState::Displaying,
            page: 0,
            has_next_page: true,
            error_message: None,
            loading_state: ThrobberState::default(),
            global_event_tx: None,
            local_action_tx,
            local_action_rx,
            local_event_tx,
            local_event_rx,
            tasks: JoinSet::new(),
            anime_provider: None,
            catalog: AniListCatalog::new(),
            picker: None,
            cover_state: ImageState::default(),
            pending_images: HashMap::new(),
            requested_covers: HashSet::new(),
            resolved_animes: HashMap::new(),
            category_cache: HashMap::new(),
            translator: PortugueseTranslator::new(),
            requested_translations: HashSet::new(),
            translated_descriptions: HashMap::new(),
            original_descriptions: HashMap::new(),
            active_language: preferences::get().interface_language,
        }
    }

    #[cfg(test)]
    fn with_catalog(mut self, catalog: AniListCatalog) -> Self {
        self.catalog = catalog;
        self
    }

    #[cfg(test)]
    fn with_translator(mut self, translator: PortugueseTranslator) -> Self {
        self.translator = translator;
        self
    }

    pub fn with_global_sender(mut self, sender: UnboundedSender<Events>) -> Self {
        self.global_event_tx = Some(sender);
        self
    }

    pub fn with_api_client(mut self, api_client: Arc<T>) -> Self {
        self.anime_provider = Some(api_client);
        self
    }

    pub fn with_picker(mut self, picker: Option<Picker>) -> Self {
        self.picker = picker;
        self
    }

    pub fn is_typing(&self) -> bool {
        false
    }

    pub fn init_search(&mut self) {
        if self.items.is_empty() && self.state != FeedState::Loading {
            self.fetch_page(1);
        }
    }

    fn fetch_page(&mut self, page: u32) {
        if page > 1 && (!self.has_next_page || self.state == FeedState::Loading) {
            return;
        }
        self.state = FeedState::Loading;
        self.error_message = None;
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let catalog = self.catalog.clone();
        let tx = self.local_event_tx.clone();
        let kind = self.kind;
        self.tasks.spawn(async move {
            match catalog.discover(kind, page).await {
                Ok(response) => {
                    tx.send(FeedEvents::LoadPage(kind, Some(response), None)).ok();
                },
                Err(error) => {
                    tx.send(FeedEvents::LoadPage(kind, None, Some(error.to_string()))).ok();
                },
            }
        });
    }

    fn load_page(&mut self, kind: DiscoveryKind, page: Option<DiscoveryPage>, error: Option<String>) {
        if kind != self.kind {
            return;
        }
        let Some(mut page) = page else {
            self.state = FeedState::Error;
            self.error_message = error;
            return;
        };
        self.page = page.page;
        self.has_next_page = page.has_next_page;
        for anime in &mut page.items {
            self.original_descriptions
                .entry(anime.anilist_id)
                .or_insert_with(|| anime.description.clone());
            if let Some(translated) = self.translated_descriptions.get(&anime.anilist_id) {
                anime.description.clone_from(translated);
            }
        }
        let existing = self.items.iter().map(|anime| anime.anilist_id).collect::<HashSet<_>>();
        self.items
            .extend(page.items.into_iter().filter(|anime| !existing.contains(&anime.anilist_id)));
        self.state = FeedState::Displaying;
        self.request_visible_covers();
        self.request_selected_translation();
    }

    fn select_next(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.selected = self.selected.saturating_add(1).min(self.items.len() - 1);
        self.request_visible_covers();
        self.request_selected_translation();
        if self.has_next_page && self.selected.saturating_add(PREFETCH_DISTANCE) >= self.items.len() {
            self.fetch_page(self.page.saturating_add(1));
        }
    }

    fn select_previous(&mut self) {
        self.selected = self.selected.saturating_sub(1);
        self.request_visible_covers();
        self.request_selected_translation();
    }

    fn switch_tab(&mut self) {
        self.tasks.abort_all();
        self.category_cache
            .insert(self.kind, (std::mem::take(&mut self.items), self.selected, self.page, self.has_next_page));
        self.kind = self.kind.cycle();
        self.error_message = None;
        let ready_covers = self
            .requested_covers
            .iter()
            .copied()
            .filter(|id| self.cover_state.contains(&id.to_string()) || self.pending_images.contains_key(id))
            .collect();
        self.requested_covers = ready_covers;
        if let Some((items, selected, page, has_next_page)) = self.category_cache.remove(&self.kind) {
            self.items = items;
            for anime in &mut self.items {
                if let Some(translated) = self.translated_descriptions.get(&anime.anilist_id) {
                    anime.description.clone_from(translated);
                }
            }
            self.selected = selected.min(self.items.len().saturating_sub(1));
            self.page = page;
            self.has_next_page = has_next_page;
            self.state = FeedState::Displaying;
            self.request_visible_covers();
            self.request_selected_translation();
        } else {
            self.selected = 0;
            self.page = 0;
            self.has_next_page = true;
            self.fetch_page(1);
        }
    }

    fn request_visible_covers(&mut self) {
        let Some(provider) = self.anime_provider.as_ref().cloned() else {
            return;
        };
        let from = self.selected.saturating_sub(1);
        let to = self.selected.saturating_add(PREFETCH_DISTANCE).min(self.items.len());
        for anime in &self.items[from..to] {
            if anime.cover_url.is_empty() || !self.requested_covers.insert(anime.anilist_id) {
                continue;
            }
            let id = anime.anilist_id;
            let url = anime.cover_url.clone();
            let tx = self.local_event_tx.clone();
            let provider = Arc::clone(&provider);
            self.tasks.spawn(async move {
                let image = provider.get_image(&url).await.ok();
                tx.send(FeedEvents::LoadCover(id, image)).ok();
            });
        }
    }

    fn request_selected_translation(&mut self) {
        if preferences::get().interface_language == InterfaceLanguage::English {
            return;
        }
        let Some(anime) = self.items.get(self.selected) else {
            return;
        };
        if self.translated_descriptions.contains_key(&anime.anilist_id) || !self.requested_translations.insert(anime.anilist_id) {
            return;
        }
        let id = anime.anilist_id;
        let description = anime.description.clone();
        let translator = self.translator.clone();
        let tx = self.local_event_tx.clone();
        self.tasks.spawn(async move {
            let translated = translator.to_brazilian_portuguese(&description).await.ok();
            tx.send(FeedEvents::TranslateDescription(id, translated)).ok();
        });
    }

    fn load_translated_description(&mut self, id: u32, translated: Option<String>) {
        let Some(translated) = translated.filter(|text| !text.trim().is_empty()) else {
            return;
        };
        self.translated_descriptions.insert(id, translated.clone());
        if let Some(anime) = self.items.iter_mut().find(|anime| anime.anilist_id == id) {
            anime.description = translated;
        }
    }

    fn sync_language(&mut self) {
        let language = preferences::get().interface_language;
        if language == self.active_language {
            return;
        }
        self.active_language = language;
        match language {
            InterfaceLanguage::Portuguese => self.request_selected_translation(),
            InterfaceLanguage::English => {
                for anime in &mut self.items {
                    if let Some(original) = self.original_descriptions.get(&anime.anilist_id) {
                        anime.description.clone_from(original);
                    }
                }
            },
        }
    }

    fn prepare_cover_protocol(&mut self) {
        let area = self.cover_state.get_img_area();
        if area.width < 2 || area.height < 2 {
            self.pending_images.clear();
            return;
        }
        let Some(picker) = self.picker.as_mut() else {
            self.pending_images.clear();
            return;
        };
        let selected_id = self.items.get(self.selected).map(|anime| anime.anilist_id);
        let next_id = selected_id
            .filter(|id| self.pending_images.contains_key(id))
            .or_else(|| self.pending_images.keys().next().copied());
        if let Some(id) = next_id
            && let Some(image) = self.pending_images.remove(&id)
            && let Ok(protocol) = picker.new_protocol(image, area, Resize::Fit(None))
        {
            self.cover_state.insert_anime(protocol, id.to_string());
        }
    }

    fn open_selected(&mut self) {
        let Some(selected) = self.items.get(self.selected) else {
            return;
        };
        if let Some(anime) = self.resolved_animes.get(&selected.anilist_id).cloned() {
            self.global_event_tx.as_ref().and_then(|tx| tx.send(Events::GoToAnimePage(anime)).ok());
            return;
        }
        let Some(provider) = self.anime_provider.as_ref().cloned() else {
            return;
        };
        self.state = FeedState::ResolvingPlayback;
        self.error_message = None;
        let id = selected.anilist_id;
        let titles = selected.search_titles.clone();
        let tx = self.local_event_tx.clone();
        self.tasks.spawn(async move {
            let mut requests = FuturesUnordered::new();
            for title in titles.into_iter().take(6) {
                let provider = Arc::clone(&provider);
                requests.push(async move { provider.find_anime_by_title(&title).await.map_err(|error| error.to_string()) });
            }
            let mut last_error = None;
            while let Some(result) = requests.next().await {
                match result {
                    Ok(Some(anime)) => {
                        tx.send(FeedEvents::ResolveAnime(id, Some(Box::new(anime)), None)).ok();
                        return;
                    },
                    Ok(None) => {},
                    Err(error) => last_error = Some(error),
                }
            }
            if let Some(error) = last_error {
                write_to_error_log(error.clone().into());
            }
            tx.send(FeedEvents::ResolveAnime(
                id,
                None,
                Some("Este título ainda não foi encontrado nas fontes disponíveis.".to_string()),
            ))
            .ok();
        });
    }

    fn resolve_anime(&mut self, id: u32, anime: Option<Box<Anime>>, error: Option<String>) {
        let Some(anime) = anime else {
            self.state = FeedState::Displaying;
            self.error_message = error;
            return;
        };
        let anime = *anime;
        self.resolved_animes.insert(id, anime.clone());
        self.state = FeedState::Displaying;
        if self.items.get(self.selected).is_some_and(|selected| selected.anilist_id == id) {
            self.global_event_tx.as_ref().and_then(|tx| tx.send(Events::GoToAnimePage(anime)).ok());
        }
    }

    pub fn handle_resize(&mut self) {
        self.cover_state = ImageState::default();
        self.pending_images.clear();
        self.requested_covers.clear();
        self.request_visible_covers();
    }

    pub fn tick(&mut self) {
        if self.needs_redraw_on_tick() {
            self.loading_state.calc_next();
        }
        while let Ok(event) = self.local_event_rx.try_recv() {
            match event {
                FeedEvents::LoadPage(kind, page, error) => self.load_page(kind, page, error),
                FeedEvents::LoadCover(id, Some(image)) => {
                    self.pending_images.insert(id, image);
                },
                FeedEvents::LoadCover(_, None) => {},
                FeedEvents::ResolveAnime(id, anime, error) => self.resolve_anime(id, anime, error),
                FeedEvents::TranslateDescription(id, translated) => self.load_translated_description(id, translated),
            }
        }
        self.prepare_cover_protocol();
        while self.tasks.try_join_next().is_some() {}
    }

    pub fn needs_redraw_on_tick(&self) -> bool {
        !self.local_event_rx.is_empty()
            || !self.pending_images.is_empty()
            || matches!(self.state, FeedState::Loading | FeedState::ResolvingPlayback)
    }

    fn handle_key_events(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.local_action_tx.send(FeedActions::NextAnime).ok(),
            KeyCode::Char('k') | KeyCode::Up => self.local_action_tx.send(FeedActions::PreviousAnime).ok(),
            KeyCode::Tab => self.local_action_tx.send(FeedActions::SwitchTab).ok(),
            KeyCode::Enter | KeyCode::Char('r') => self.local_action_tx.send(FeedActions::OpenAnime).ok(),
            KeyCode::Char('R') => self.local_action_tx.send(FeedActions::Retry).ok(),
            _ => None,
        };
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollDown => self.local_action_tx.send(FeedActions::NextAnime).ok(),
            MouseEventKind::ScrollUp => self.local_action_tx.send(FeedActions::PreviousAnime).ok(),
            _ => None,
        };
    }

    fn render_header(&self, area: Rect, frame: &mut Frame<'_>) {
        let selected = match self.kind {
            DiscoveryKind::Trending => 0,
            DiscoveryKind::Popular => 1,
            DiscoveryKind::TopRated => 2,
        };
        Tabs::new([
            format!("🔥 {}", preferences::text("Em alta", "Trending")),
            format!("👁 {}", preferences::text("Mais vistos", "Most popular")),
            format!("⭐ {}", preferences::text("Melhor avaliados", "Top rated")),
        ])
        .select(selected)
        .highlight_style(Style::default().yellow().bold())
        .divider("  ")
        .block(Block::bordered().title(Line::from(vec![
            preferences::text("Descobrir no AniList  ", "Discover on AniList  ").bold(),
            preferences::text("trocar ", "switch ").into(),
            Span::styled("<Tab>", *INSTRUCTIONS_STYLE),
        ])))
        .render(area, frame.buffer_mut());
    }

    fn render_status(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let buf = frame.buffer_mut();
        if let Some(error) = self.error_message.as_deref() {
            Paragraph::new(Line::from(vec![Span::styled("⚠ ", *ERROR_STYLE), error.into()]))
                .wrap(Wrap { trim: true })
                .render(area, buf);
        } else if matches!(self.state, FeedState::Loading | FeedState::ResolvingPlayback) {
            let label = if self.state == FeedState::ResolvingPlayback {
                preferences::text("Procurando versão reproduzível no MPV…", "Looking for a playable MPV version…")
            } else if self.items.is_empty() {
                preferences::text("Montando seu feed pelo AniList…", "Building your AniList feed…")
            } else {
                preferences::text("Carregando mais animes…", "Loading more anime…")
            };
            StatefulWidget::render(
                Throbber::default()
                    .label(label)
                    .style(Style::default().yellow())
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin),
                area,
                buf,
                &mut self.loading_state,
            );
        }
    }
}

impl<T> Component for Feed<T>
where
    T: FeedPageProvider,
{
    type Actions = FeedActions;

    fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        self.sync_language();
        let [tabs, status, body] =
            Layout::vertical([Constraint::Length(3), Constraint::Length(2), Constraint::Fill(1)]).areas(area);
        self.render_header(tabs, frame);
        self.render_status(status, frame);
        self.prepare_cover_protocol();
        StatefulWidget::render(
            DiscoveryFeedWidget::new(&self.items, self.selected, self.kind, self.picker.is_some()),
            body,
            frame.buffer_mut(),
            &mut self.cover_state,
        );
    }

    fn update(&mut self, action: Self::Actions) {
        match action {
            FeedActions::NextAnime => self.select_next(),
            FeedActions::PreviousAnime => self.select_previous(),
            FeedActions::SwitchTab => self.switch_tab(),
            FeedActions::OpenAnime => self.open_selected(),
            FeedActions::Retry => {
                if self.items.is_empty() {
                    self.fetch_page(1);
                } else {
                    self.open_selected();
                }
            },
        }
    }

    fn clean_up(&mut self) {
        self.tasks.abort_all();
        self.requested_translations.retain(|id| self.translated_descriptions.contains_key(id));
        if matches!(self.state, FeedState::Loading | FeedState::ResolvingPlayback) {
            self.state = FeedState::Displaying;
        }
    }

    fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key) => self.handle_key_events(key),
            Events::Mouse(mouse) => self.handle_mouse(mouse),
            Events::Resize(_, _) => self.handle_resize(),
            Events::Tick => self.tick(),
            _ => {},
        }
    }
}

#[cfg(test)]
mod tests {
    use httpmock::Method::{GET, POST};
    use httpmock::MockServer;

    use super::*;
    use crate::backend::anime_provider::mock::MockAnimePageProvider;

    fn catalog_response() -> serde_json::Value {
        serde_json::json!({"data":{"Page":{
            "pageInfo":{"currentPage":1,"hasNextPage":true},
            "media":[{
                "id":1,"title":{"romaji":"Frieren","english":"Frieren","native":null},
                "description":"A jornada continua.","format":"TV","status":"FINISHED","episodes":28,
                "averageScore":91,"popularity":500000,"trending":100,"seasonYear":2023,
                "coverImage":{"extraLarge":"https://img.test/1.jpg","large":null,"color":"#abcdef"},
                "genres":["Adventure"]
            }]
        }}})
    }

    #[tokio::test]
    async fn feed_loads_editorial_anime_from_anilist() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/");
            then.status(200).json_body(catalog_response());
        });
        server.mock(|when, then| {
            when.method(GET).path("/translate");
            then.status(200).json_body(serde_json::json!([
                [["A jornada continua.", "The journey continues.", null, null]],
                null,
                "en"
            ]));
        });
        let catalog = AniListCatalog::with_endpoint(server.url("/").parse().unwrap());
        let translator = PortugueseTranslator::with_endpoint(server.url("/translate").parse().unwrap());
        let mut feed: Feed<MockAnimePageProvider> = Feed::new()
            .with_catalog(catalog)
            .with_translator(translator)
            .with_api_client(Arc::new(MockAnimePageProvider::new()));

        feed.fetch_page(1);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        feed.tick();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        feed.tick();

        assert_eq!(1, feed.items.len());
        assert_eq!("Frieren", feed.items[0].title);
        assert_eq!(Some(91), feed.items[0].score);
        assert_eq!("A jornada continua.", feed.items[0].description);
    }

    #[test]
    fn switching_tab_resets_the_editorial_feed() {
        let mut feed: Feed<MockAnimePageProvider> = Feed::new();
        feed.items.push(DiscoveryAnime {
            anilist_id: 1,
            title: "Anime".into(),
            search_title: "Anime".into(),
            search_titles: vec!["Anime".into()],
            description: String::new(),
            cover_url: String::new(),
            cover_color: None,
            genres: vec![],
            format: "TV".into(),
            status: "Completo".into(),
            episodes: None,
            score: None,
            popularity: 0,
            trending: 0,
            year: None,
        });

        feed.switch_tab();

        assert_eq!(DiscoveryKind::Popular, feed.kind);
        assert!(feed.items.is_empty());
    }
}
