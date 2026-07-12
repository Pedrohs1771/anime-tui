
use tokio::process::Command;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use crate::backend::anime_provider::{EpisodeToRead, ListOfEpisodes};
use crate::backend::tracker::anilist::Anilist;
use crate::backend::tui::Events;

use crate::view::pages::SelectedPage;
use crate::view::widgets::player::PlayerWidget;
use ratatui::Frame;
use ratatui::layout::Rect;
use std::process::Stdio;

pub enum PlayerAction {
    Quit,
}

pub struct AnimePlayer<S: crate::backend::tracker::AnimeTracker> {
    pub episode: EpisodeToRead,
    pub list_of_episodes: ListOfEpisodes,
    pub anime_tracker: Option<S>,
    pub auto_bookmark: bool,
    pub global_event_tx: Option<UnboundedSender<Events>>,
    pub local_action_rx: UnboundedReceiver<PlayerAction>,
    pub local_action_tx: UnboundedSender<PlayerAction>,
    pub is_playing: bool,
}

impl<S: crate::backend::tracker::AnimeTracker> AnimePlayer<S> {
    pub fn new(episode: EpisodeToRead, list_of_episodes: ListOfEpisodes, anime_tracker: Option<S>) -> Self {
        let (tx, rx) = unbounded_channel();
        Self {
            episode,
            list_of_episodes,
            anime_tracker,
            auto_bookmark: false,
            global_event_tx: None,
            local_action_rx: rx,
            local_action_tx: tx,
            is_playing: false,
        }
    }

    pub fn with_global_sender(mut self, tx: UnboundedSender<Events>) -> Self {
        self.global_event_tx = Some(tx);
        self
    }

    pub fn set_auto_bookmark(&mut self) {
        self.auto_bookmark = true;
    }

    pub fn init_fetching_pages(&mut self) {
        // Start mpv
        self.is_playing = true;
        let _ = Command::new("mpv")
            .arg("--no-video")
            .arg("mock-episode-url-for-now") // Fake url since we use Fixture
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    pub fn clean_up(&mut self) {
        self.is_playing = false;
    }

    pub fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let mut widget = PlayerWidget { _marker: std::marker::PhantomData };
        frame.render_stateful_widget(widget, area, self);
    }

    pub fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key) => {
                if key.code == crossterm::event::KeyCode::Esc || key.code == crossterm::event::KeyCode::Char('q') {
                    if let Some(tx) = &self.global_event_tx {
                        tx.send(Events::GoToHome).ok();
                    }
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, _action: PlayerAction) {}

    pub fn bookmark_current_episode(&self) {}
}
