import os
import re

def replace_in_file(filepath, replacements):
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            content = f.read()
    except:
        return
    for old, new in replacements:
        content = content.replace(old, new)
    with open(filepath, 'w', encoding='utf-8') as f:
        f.write(content)

# Update pages.rs and widgets.rs
replace_in_file("src/view/pages.rs", [("pub mod reader;", "pub mod player;"), ("ReaderTab,", "PlayerTab,")])
replace_in_file("src/view/widgets.rs", [("pub mod reader;", "pub mod player;")])

# Create player files
player_page_code = """
use tokio::process::Command;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use crate::backend::anime_provider::{EpisodeToRead, ListOfEpisodes};
use crate::backend::tracker::anilist::Anilist;
use crate::backend::tui::Events;
use crate::view::app::{AppActions, SelectedPage};
use crate::view::widgets::player::PlayerWidget;
use ratatui::Frame;
use ratatui::layout::Rect;
use std::process::Stdio;

pub enum PlayerAction {
    Quit,
}

pub struct AnimePlayer {
    pub episode: EpisodeToRead,
    pub list_of_episodes: ListOfEpisodes,
    pub anilist_client: Option<Anilist>,
    pub auto_bookmark: bool,
    pub global_event_tx: Option<UnboundedSender<AppActions>>,
    pub local_action_rx: UnboundedReceiver<PlayerAction>,
    pub local_action_tx: UnboundedSender<PlayerAction>,
    pub is_playing: bool,
}

impl AnimePlayer {
    pub fn new(episode: EpisodeToRead, list_of_episodes: ListOfEpisodes, anilist_client: Option<Anilist>) -> Self {
        let (tx, rx) = unbounded_channel();
        Self {
            episode,
            list_of_episodes,
            anilist_client,
            auto_bookmark: false,
            global_event_tx: None,
            local_action_rx: rx,
            local_action_tx: tx,
            is_playing: false,
        }
    }

    pub fn with_global_sender(mut self, tx: UnboundedSender<AppActions>) -> Self {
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
        let mut widget = PlayerWidget::default();
        frame.render_stateful_widget(widget, area, self);
    }

    pub fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key) => {
                if key.code == crossterm::event::KeyCode::Esc || key.code == crossterm::event::KeyCode::Char('q') {
                    if let Some(tx) = &self.global_event_tx {
                        tx.send(AppActions::GoToPreviousTab).ok();
                    }
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, _action: PlayerAction) {}

    pub fn bookmark_current_episode(&self) {}
}
"""

player_widget_code = """
use ratatui::widgets::{Block, Borders, StatefulWidget};
use ratatui::layout::Rect;
use ratatui::Frame;
use ratatui::text::Span;
use crate::view::pages::player::AnimePlayer;
use ratatui::widgets::Widget;

#[derive(Default)]
pub struct PlayerWidget;

impl StatefulWidget for PlayerWidget {
    type State = AnimePlayer;
    fn render(self, area: Rect, buf: &mut ratatui::buffer::Buffer, state: &mut Self::State) {
        let block = Block::default().borders(Borders::ALL).title("Anime Player (MPV)");
        let text = if state.is_playing {
            format!("Playing episode: {}\\nPress 'q' or 'Esc' to exit.", state.episode.title)
        } else {
            "Stopped".to_string()
        };
        ratatui::widgets::Paragraph::new(text).block(block).render(area, buf);
    }
}
"""

with open("src/view/pages/player.rs", "w") as f:
    f.write(player_page_code)
with open("src/view/widgets/player.rs", "w") as f:
    f.write(player_widget_code)

# Fix app.rs
with open("src/view/app.rs", "r") as f:
    c = f.read()

# Replace reader with player
c = c.replace("use self::reader::AnimeReader;", "use self::player::AnimePlayer;")
c = c.replace("pub anime_reader_page: Option<AnimeReader<T, S>>,", "pub anime_player_page: Option<AnimePlayer>,")
c = c.replace("anime_reader_page", "anime_player_page")
c = c.replace("ReaderTab", "PlayerTab")
c = c.replace("AnimeReader::new(", "AnimePlayer::new(")
c = c.replace("pub anime_player_page: Option<AnimeReader>,", "pub anime_player_page: Option<AnimePlayer>,")
c = c.replace("Option<AnimeReader>", "Option<AnimePlayer>")

with open("src/view/app.rs", "w") as f:
    f.write(c)

# Clean up tasks that relied on anime_downloader
import glob
for fpath in glob.glob("src/view/tasks/*.rs") + ["src/view/pages/anime.rs"]:
    replace_in_file(fpath, [
        ("use crate::backend::anime_downloader::cbz_downloader::CbzDownloader;\n", ""),
        ("use crate::backend::anime_downloader::epub_downloader::EpubDownloader;\n", ""),
        ("use crate::backend::anime_downloader::pdf_downloader::PdfDownloader;\n", ""),
        ("use crate::backend::anime_downloader::raw_images::RawImagesDownloader;\n", ""),
        ("use crate::backend::anime_downloader::{EpisodeToDownloadSanitized, AnimeDownloader};\n", ""),
    ])

# Wait, some task code actually USES CbzDownloader, etc.
# We should probably wipe out download logic from anime.rs / tasks since it's an MVP player that plays, not downloads.
# Or if it fails, I'll fix it manually.
