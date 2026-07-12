use std::path::PathBuf;
use std::process::Stdio;

use ratatui::Frame;
use ratatui::layout::Rect;
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::backend::anime_provider::{EpisodeToRead, ListOfEpisodes};
use crate::backend::database::{AnimeReadingHistorySave, Bookmark, Database, EpisodeToBookmark, EpisodeToSaveHistory};
use crate::backend::error_log::write_to_error_log;
use crate::backend::mpv::{MpvIpc, mpv_arguments, unique_socket_path};
use crate::backend::tracker::track_anime;
use crate::backend::tui::Events;
use crate::view::app::AnimeToRead;
use crate::view::widgets::player::PlayerWidget;

#[derive(Debug, PartialEq)]
pub enum PlayerAction {
    Start,
    Progress {
        position: f64,
        percentage: Option<f64>,
    },
    Finished,
    LaunchFailed(String),
}

pub struct AnimePlayer<S: crate::backend::tracker::AnimeTracker> {
    pub episode: EpisodeToRead,
    pub list_of_episodes: ListOfEpisodes,
    pub anime: AnimeToRead,
    pub anime_tracker: Option<S>,
    pub auto_bookmark: bool,
    pub global_event_tx: Option<UnboundedSender<Events>>,
    pub local_action_rx: UnboundedReceiver<PlayerAction>,
    pub local_action_tx: UnboundedSender<PlayerAction>,
    pub is_playing: bool,
    pub last_position: Option<f64>,
    pub last_percentage: Option<f64>,
    pub playback_error: Option<String>,
    child: Option<Child>,
    socket_path: Option<PathBuf>,
}

impl<S: crate::backend::tracker::AnimeTracker> AnimePlayer<S> {
    pub fn new(episode: EpisodeToRead, anime: AnimeToRead, anime_tracker: Option<S>) -> Self {
        let (local_action_tx, local_action_rx) = unbounded_channel();
        Self {
            episode,
            list_of_episodes: anime.list.clone(),
            anime,
            anime_tracker,
            auto_bookmark: false,
            global_event_tx: None,
            local_action_rx,
            local_action_tx,
            is_playing: false,
            last_position: None,
            last_percentage: None,
            playback_error: None,
            child: None,
            socket_path: None,
        }
    }

    pub fn with_global_sender(mut self, tx: UnboundedSender<Events>) -> Self {
        self.global_event_tx = Some(tx);
        self
    }

    pub fn set_auto_bookmark(&mut self) {
        self.auto_bookmark = true;
    }

    pub fn playback_url(&self) -> Result<&str, String> {
        self.episode
            .pages_url
            .first()
            .map(|url| url.as_str())
            .ok_or_else(|| "Este episódio não possui uma URL reproduzível".to_string())
    }

    pub fn queue_playback(&self) {
        self.local_action_tx.send(PlayerAction::Start).ok();
    }

    fn start_playback(&mut self) {
        let video_url = match self.playback_url() {
            Ok(url) => url.to_string(),
            Err(error) => {
                self.playback_error = Some(error);
                return;
            },
        };

        if video_url.contains("blogger.com/video") || video_url.contains("/episodio/") {
            self.local_action_tx
                .send(PlayerAction::LaunchFailed(
                    "A fonte retornou uma página incorporada em vez de um stream direto. Nenhum navegador foi aberto; tente outra fonte PT-BR."
                        .to_string(),
                ))
                .ok();
            return;
        }

        let socket_path = unique_socket_path();
        let resume_seconds = self.episode.num_page_bookmarked.map(f64::from);
        let arguments = mpv_arguments(&socket_path, &video_url, resume_seconds);

        match Command::new("mpv").args(arguments).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            Ok(child) => {
                self.child = Some(child);
                self.socket_path = Some(socket_path.clone());
                self.is_playing = true;
                self.playback_error = None;

                #[cfg(unix)]
                {
                    let event_tx = self.local_action_tx.clone();
                    tokio::spawn(async move {
                        MpvIpc::new(socket_path)
                            .track_progress(move |position, percentage| {
                                event_tx
                                    .send(PlayerAction::Progress {
                                        position,
                                        percentage,
                                    })
                                    .ok();
                            })
                            .await;
                    });
                }
            },
            Err(error) => {
                self.local_action_tx
                    .send(PlayerAction::LaunchFailed(format!("Não foi possível iniciar o MPV: {error}")))
                    .ok();
            },
        }
    }

    pub fn clean_up(&mut self) {
        self.bookmark_current_episode();
        if let Some(child) = self.child.as_mut() {
            child.start_kill().ok();
        }
        self.child = None;
        if let Some(socket_path) = self.socket_path.take() {
            std::fs::remove_file(socket_path).ok();
        }
        self.is_playing = false;
    }

    pub fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let widget = PlayerWidget {
            _marker: std::marker::PhantomData,
        };
        frame.render_stateful_widget(widget, area, self);
    }

    pub fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key) if key.code == crossterm::event::KeyCode::Esc || key.code == crossterm::event::KeyCode::Char('q') => {
                if let Some(tx) = &self.global_event_tx {
                    tx.send(Events::GoBackAnimePage).ok();
                }
            },
            Events::Tick => self.poll_child(),
            _ => {},
        }
    }

    fn poll_child(&mut self) {
        let finished = self.child.as_mut().and_then(|child| child.try_wait().ok()).flatten().is_some();
        if finished {
            self.update(PlayerAction::Finished);
        }
    }

    pub fn update(&mut self, action: PlayerAction) {
        match action {
            PlayerAction::Start => self.start_playback(),
            PlayerAction::Progress {
                position,
                percentage,
            } => {
                self.last_position = Some(position);
                self.last_percentage = percentage;
            },
            PlayerAction::Finished => {
                let completed = self.last_percentage.is_some_and(|percentage| percentage >= 85.0);
                self.clean_up();
                if completed {
                    self.mark_episode_watched();
                }
                if let Some(tx) = &self.global_event_tx {
                    tx.send(Events::GoBackAnimePage).ok();
                }
            },
            PlayerAction::LaunchFailed(error) => {
                self.is_playing = false;
                self.playback_error = Some(error);
            },
        }
    }

    pub fn bookmark_current_episode(&self) {
        let Some(position) = self.last_position.filter(|position| *position > 0.0) else {
            return;
        };
        let Ok(connection) = Database::get_connection() else {
            return;
        };
        let mut database = Database::new(&connection);
        if let Err(error) = database.bookmark(EpisodeToBookmark {
            episode_id: &self.episode.id,
            anime_id: &self.anime.anime_id,
            episode_title: &self.episode.title,
            anime_title: &self.anime.title,
            anime_cover_url: Some(&self.anime.cover_img_url),
            translated_language: self.episode.language,
            page_number: Some(position.round() as u32),
            provider: self.anime.provider,
        }) {
            write_to_error_log(format!("could not save playback progress: {error}").into());
        }
    }

    fn mark_episode_watched(&self) {
        if let Ok(connection) = Database::get_connection() {
            let database = Database::new(&connection);
            if let Err(error) = database.save_history(AnimeReadingHistorySave {
                id: &self.anime.anime_id,
                title: &self.anime.title,
                img_url: Some(&self.anime.cover_img_url),
                episode: EpisodeToSaveHistory {
                    id: &self.episode.id,
                    title: &self.episode.title,
                    translated_language: self.episode.language.as_iso_code(),
                },
                provider: self.anime.provider,
            }) {
                write_to_error_log(format!("could not save watched episode: {error}").into());
            }
        }

        track_anime(
            self.anime_tracker.clone(),
            self.anime.title.clone(),
            self.episode.number.sort_key as u32,
            self.episode.installment_number.as_deref().and_then(|value| value.parse().ok()),
            |error| write_to_error_log(format!("could not sync watched episode: {error}").into()),
        );
    }
}

impl<S: crate::backend::tracker::AnimeTracker> Drop for AnimePlayer<S> {
    fn drop(&mut self) {
        self.clean_up();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::global::test_utils::TrackerTest;

    #[test]
    fn playback_requires_a_provider_url_instead_of_using_a_sample() {
        let player = AnimePlayer::<TrackerTest>::new(EpisodeToRead::default(), AnimeToRead::default(), None);

        assert!(player.playback_url().is_err());
    }

    #[tokio::test]
    async fn embedded_player_is_rejected_without_opening_a_browser() {
        let mut player = AnimePlayer::<TrackerTest>::new(
            EpisodeToRead {
                pages_url: vec!["https://www.blogger.com/video.g?token=test".parse().unwrap()],
                ..EpisodeToRead::default()
            },
            AnimeToRead::default(),
            None,
        );

        player.start_playback();
        let action = player.local_action_rx.recv().await.expect("playback result");

        assert!(matches!(action, PlayerAction::LaunchFailed(message) if message.contains("Nenhum navegador")));
        assert!(!player.is_playing);
        assert!(player.child.is_none());
    }
}
