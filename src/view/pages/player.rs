use std::path::PathBuf;
use std::process::Stdio;

use ratatui::Frame;
use ratatui::layout::Rect;
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::backend::anime_provider::{EpisodeToRead, ListOfEpisodes};
use crate::backend::database::{AnimeReadingHistorySave, Bookmark, Database, EpisodeToBookmark, EpisodeToSaveHistory};
use crate::backend::error_log::write_to_error_log;
use crate::backend::mpv::{MpvIpc, mpv_arguments, unique_input_config_path, unique_socket_path};
use crate::backend::stream::StreamCandidate;
use crate::backend::tracker::track_anime;
use crate::backend::tui::Events;
use crate::backend::{preferences, source_health};
use crate::view::app::AnimeToRead;
use crate::view::widgets::player::PlayerWidget;

#[derive(Debug, PartialEq)]
pub enum PlayerAction {
    Start,
    Progress {
        position: f64,
        percentage: Option<f64>,
    },
    Finished {
        next_requested: bool,
        failed: bool,
    },
    NextEpisode,
    UpscaleVerified {
        loaded_shaders: usize,
        expected: bool,
    },
    LaunchFailed(String),
    StartupFailed {
        generation: u64,
        error: String,
    },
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
    pub upscale_verification: Option<(usize, bool)>,
    pub upscale_warning: Option<String>,
    health_reported: bool,
    child: Option<Child>,
    socket_path: Option<PathBuf>,
    input_config_path: Option<PathBuf>,
    candidates: Vec<StreamCandidate>,
    active_candidate: usize,
    playback_generation: u64,
}

impl<S: crate::backend::tracker::AnimeTracker> AnimePlayer<S> {
    pub fn new(episode: EpisodeToRead, anime: AnimeToRead, anime_tracker: Option<S>) -> Self {
        let (local_action_tx, local_action_rx) = unbounded_channel();
        let candidates = source_health::rank(episode.playable_streams());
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
            upscale_verification: None,
            upscale_warning: None,
            health_reported: false,
            child: None,
            socket_path: None,
            input_config_path: None,
            candidates,
            active_candidate: 0,
            playback_generation: 0,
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
        self.active_stream()
            .map(|stream| stream.url.as_str())
            .ok_or_else(|| "Este episódio não possui uma URL reproduzível".to_string())
    }

    pub fn active_stream(&self) -> Option<&StreamCandidate> {
        self.candidates.get(self.active_candidate)
    }

    fn advance_candidate(&mut self) -> bool {
        if self.active_candidate + 1 >= self.candidates.len() {
            return false;
        }
        self.active_candidate += 1;
        true
    }

    pub fn queue_playback(&self) {
        self.local_action_tx.send(PlayerAction::Start).ok();
    }

    fn start_playback(&mut self) {
        self.playback_generation = self.playback_generation.wrapping_add(1);
        let generation = self.playback_generation;
        let stream = match self.active_stream().cloned() {
            Some(stream) => stream,
            None => {
                self.local_action_tx
                    .send(PlayerAction::LaunchFailed(
                        "A fonte não entregou um stream direto reproduzível. Nenhum navegador foi aberto.".to_string(),
                    ))
                    .ok();
                return;
            },
        };

        let socket_path = unique_socket_path();
        let input_config_path = unique_input_config_path();
        if let Err(error) = std::fs::write(&input_config_path, "n quit 4\nN quit 4\n") {
            self.local_action_tx
                .send(PlayerAction::LaunchFailed(format!("Não foi possível preparar os atalhos do MPV: {error}")))
                .ok();
            return;
        }
        let resume_seconds = self.last_position.or_else(|| self.episode.num_page_bookmarked.map(f64::from));
        let arguments = mpv_arguments(&socket_path, &input_config_path, &stream, resume_seconds, &preferences::get());

        match Command::new("mpv").args(arguments).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            Ok(child) => {
                self.child = Some(child);
                self.socket_path = Some(socket_path.clone());
                self.input_config_path = Some(input_config_path);
                self.is_playing = true;
                self.playback_error = None;
                self.upscale_verification = None;
                self.upscale_warning = None;

                #[cfg(any(unix, windows))]
                {
                    let event_tx = self.local_action_tx.clone();
                    let upscale_expected = preferences::get().upscale != crate::backend::preferences::UpscalePreset::Off;
                    tokio::spawn(async move {
                        let ipc = MpvIpc::new(socket_path);
                        let mut loaded_shaders = None;
                        for _ in 0..20 {
                            match ipc.get_loaded_shader_count().await {
                                Ok(count) => {
                                    loaded_shaders = Some(count);
                                    break;
                                },
                                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
                            }
                        }
                        let loaded_shaders = loaded_shaders.unwrap_or(0);
                        event_tx
                            .send(PlayerAction::UpscaleVerified {
                                loaded_shaders,
                                expected: upscale_expected,
                            })
                            .ok();
                        let progress_tx = event_tx.clone();
                        let received_progress = ipc
                            .track_progress(move |position, percentage| {
                                progress_tx
                                    .send(PlayerAction::Progress {
                                        position,
                                        percentage,
                                    })
                                    .ok();
                            })
                            .await;
                        if !received_progress {
                            event_tx
                                .send(PlayerAction::StartupFailed {
                                    generation,
                                    error: "O stream não iniciou no MPV; tentando a próxima fonte.".to_string(),
                                })
                                .ok();
                        }
                    });
                }
            },
            Err(error) => {
                std::fs::remove_file(input_config_path).ok();
                self.local_action_tx
                    .send(PlayerAction::LaunchFailed(format!("Não foi possível iniciar o MPV: {error}")))
                    .ok();
            },
        }
    }

    fn stop_process(&mut self, save_progress: bool) {
        if save_progress {
            self.bookmark_current_episode();
        }
        if let Some(child) = self.child.as_mut() {
            child.start_kill().ok();
        }
        self.child = None;
        if let Some(socket_path) = self.socket_path.take() {
            std::fs::remove_file(socket_path).ok();
        }
        if let Some(input_config_path) = self.input_config_path.take() {
            std::fs::remove_file(input_config_path).ok();
        }
        self.is_playing = false;
    }

    pub fn clean_up(&mut self) {
        self.stop_process(true);
    }

    pub fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let widget = PlayerWidget {
            _marker: std::marker::PhantomData,
        };
        frame.render_stateful_widget(widget, area, self);
    }

    pub fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key) => match key.code {
                crossterm::event::KeyCode::Esc | crossterm::event::KeyCode::Char('q') => {
                    if let Some(tx) = &self.global_event_tx {
                        tx.send(Events::GoBackAnimePage).ok();
                    }
                },
                crossterm::event::KeyCode::Char('n') => {
                    self.local_action_tx.send(PlayerAction::NextEpisode).ok();
                },
                _ => {},
            },
            Events::Tick => self.poll_child(),
            _ => {},
        }
    }

    fn poll_child(&mut self) {
        let status = self.child.as_mut().and_then(|child| child.try_wait().ok()).flatten();
        if let Some(status) = status {
            self.update(PlayerAction::Finished {
                next_requested: status.code() == Some(4),
                failed: !status.success() && status.code() != Some(4),
            });
        }
    }

    pub fn update(&mut self, action: PlayerAction) {
        match action {
            PlayerAction::Start => self.start_playback(),
            PlayerAction::Progress {
                position,
                percentage,
            } => {
                if !self.health_reported {
                    if let Some(stream) = self.active_stream() {
                        source_health::record_success(stream);
                    }
                    self.health_reported = true;
                }
                self.last_position = Some(position);
                self.last_percentage = percentage;
            },
            PlayerAction::UpscaleVerified {
                loaded_shaders,
                expected,
            } => {
                self.upscale_verification = Some((loaded_shaders, expected));
                if expected && loaded_shaders == 0 {
                    self.upscale_warning = Some(
                        "O MPV abriu o vídeo, mas não confirmou nenhum shader de upscale; a reprodução continua sem afirmar que o perfil está ativo."
                            .to_string(),
                    );
                } else {
                    self.upscale_warning = None;
                }
            },
            PlayerAction::Finished {
                next_requested,
                failed,
            } => {
                if failed {
                    if let Some(stream) = self.active_stream() {
                        source_health::record_failure(stream);
                    }
                    if self.advance_candidate() {
                        self.stop_process(false);
                        self.health_reported = false;
                        self.start_playback();
                        return;
                    }
                }
                let completed = self.last_percentage.is_some_and(|percentage| percentage >= 85.0);
                self.clean_up();
                if completed {
                    self.mark_episode_watched();
                }
                if next_requested || (completed && preferences::get().auto_play_next) {
                    self.request_next_episode();
                } else if let Some(tx) = &self.global_event_tx {
                    tx.send(Events::GoBackAnimePage).ok();
                }
            },
            PlayerAction::NextEpisode => {
                self.clean_up();
                self.request_next_episode();
            },
            PlayerAction::LaunchFailed(error) => {
                self.is_playing = false;
                if let Some(stream) = self.active_stream() {
                    source_health::record_failure(stream);
                }
                if self.advance_candidate() {
                    self.stop_process(false);
                    self.health_reported = false;
                    self.start_playback();
                } else {
                    self.playback_error = Some(error);
                }
            },
            PlayerAction::StartupFailed { generation, error } => {
                if generation != self.playback_generation {
                    return;
                }
                // The child-exit tick owns normal/failed process termination.
                // A late IPC monitor result must never overwrite that state or
                // report failure after another candidate has started playing.
                if self.child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(Some(_)))) {
                    return;
                }
                self.is_playing = false;
                if let Some(stream) = self.active_stream() {
                    source_health::record_failure(stream);
                }
                if self.advance_candidate() {
                    self.stop_process(false);
                    self.health_reported = false;
                    self.start_playback();
                } else {
                    self.stop_process(false);
                    self.playback_error = Some(error);
                }
            },
        }
    }

    fn request_next_episode(&mut self) {
        let next = self
            .list_of_episodes
            .get_next_episode(self.episode.installment_number.as_deref(), self.episode.number.sort_key);
        match (next, self.global_event_tx.as_ref()) {
            (Some(next), Some(tx)) => {
                tx.send(Events::ReadEpisodeReference(next, self.anime.clone())).ok();
            },
            (None, _) => {
                self.playback_error = Some("Este é o último episódio disponível.".to_string());
            },
            _ => {},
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
            self.list_of_episodes
                .get_next_episode(self.episode.installment_number.as_deref(), self.episode.number.sort_key)
                .is_none(),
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
    use crate::backend::anime_provider::{EpisodeNumber, EpisodeReader, Installments, SortedEpisodes, SortedInstallments};
    use crate::global::test_utils::TrackerTest;

    #[test]
    fn playback_requires_a_provider_url_instead_of_using_a_sample() {
        let player = AnimePlayer::<TrackerTest>::new(EpisodeToRead::default(), AnimeToRead::default(), None);

        assert!(player.playback_url().is_err());
    }

    #[test]
    fn fallback_advances_to_the_next_resolved_candidate() {
        let candidate = |provider: &str, path: &str| crate::backend::stream::StreamCandidate {
            provider: provider.to_string(),
            host: "media.example".to_string(),
            url: format!("https://media.example/{path}").parse().unwrap(),
            quality: Some("1080p".to_string()),
            audio: vec![],
            subtitles: vec![],
            headers: vec![],
            expires_at: None,
        };
        let episode = EpisodeToRead {
            streams: vec![candidate("primary", "one.m3u8"), candidate("fallback", "two.m3u8")],
            ..EpisodeToRead::default()
        };
        let mut player = AnimePlayer::<TrackerTest>::new(episode, AnimeToRead::default(), None);

        assert_eq!(Some("primary"), player.active_stream().map(|stream| stream.provider.as_str()));
        assert!(player.advance_candidate());
        assert_eq!(Some("fallback"), player.active_stream().map(|stream| stream.provider.as_str()));
        assert!(!player.advance_candidate());
    }

    #[test]
    fn stale_startup_failure_cannot_interrupt_the_current_candidate() {
        let candidate = |provider: &str, path: &str| crate::backend::stream::StreamCandidate {
            provider: provider.to_string(),
            host: "media.example".to_string(),
            url: format!("https://media.example/{path}").parse().unwrap(),
            quality: Some("1080p".to_string()),
            audio: vec![],
            subtitles: vec![],
            headers: vec![],
            expires_at: None,
        };
        let episode = EpisodeToRead {
            streams: vec![candidate("primary", "one.m3u8"), candidate("fallback", "two.m3u8")],
            ..EpisodeToRead::default()
        };
        let mut player = AnimePlayer::<TrackerTest>::new(episode, AnimeToRead::default(), None);
        player.playback_generation = 2;

        player.update(PlayerAction::StartupFailed {
            generation: 1,
            error: "late failure".to_string(),
        });

        assert_eq!(0, player.active_candidate);
        assert!(player.playback_error.is_none());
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

    #[test]
    fn next_episode_requests_the_following_item_from_the_provider() {
        let list = ListOfEpisodes {
            installments: SortedInstallments::new(vec![Installments {
                installment: "1".to_string(),
                episodes: SortedEpisodes::new(vec![
                    EpisodeReader {
                        id: "episode-1".to_string(),
                        number: "1".to_string(),
                        installment: "1".to_string(),
                    },
                    EpisodeReader {
                        id: "episode-2".to_string(),
                        number: "2".to_string(),
                        installment: "1".to_string(),
                    },
                ]),
                ..Installments::default()
            }]),
        };
        let anime = AnimeToRead {
            anime_id: "anime".to_string(),
            list: list.clone(),
            ..AnimeToRead::default()
        };
        let episode = EpisodeToRead {
            id: "episode-1".to_string(),
            number: EpisodeNumber {
                raw: "1".to_string(),
                sort_key: 1.0,
            },
            installment_number: Some("1".to_string()),
            ..EpisodeToRead::default()
        };
        let (tx, mut rx) = unbounded_channel();
        let mut player = AnimePlayer::<TrackerTest>::new(episode, anime, None).with_global_sender(tx);

        player.update(PlayerAction::NextEpisode);

        assert!(matches!(
            rx.try_recv(),
            Ok(Events::ReadEpisodeReference(EpisodeReader { id, .. }, _)) if id == "episode-2"
        ));
    }
}
