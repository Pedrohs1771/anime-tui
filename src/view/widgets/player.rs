use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, StatefulWidget, Widget};

use crate::view::pages::player::AnimePlayer;

pub struct PlayerWidget<S: crate::backend::tracker::AnimeTracker> {
    pub _marker: std::marker::PhantomData<S>,
}

impl<S: crate::backend::tracker::AnimeTracker> StatefulWidget for PlayerWidget<S> {
    type State = AnimePlayer<S>;

    fn render(self, area: Rect, buf: &mut ratatui::buffer::Buffer, state: &mut Self::State) {
        let block = Block::default().borders(Borders::ALL).title("Anime Player (MPV)");
        let text = if let Some(error) = &state.playback_error {
            format!("Could not open this episode.\n{error}\n\nPress 'q' or 'Esc' to return.")
        } else if state.is_playing {
            let progress = state
                .last_position
                .map(|seconds| format!("\nCurrent position: {seconds:.0}s"))
                .unwrap_or_default();
            format!("Playing episode: {}{progress}\nPress 'q' or 'Esc' to return.", state.episode.title)
        } else {
            format!("Opening episode: {}…", state.episode.title)
        };
        ratatui::widgets::Paragraph::new(text).block(block).render(area, buf);
    }
}
