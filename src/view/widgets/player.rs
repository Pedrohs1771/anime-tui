
use ratatui::widgets::{Block, Borders, StatefulWidget};
use ratatui::layout::Rect;
use ratatui::Frame;
use ratatui::text::Span;
use crate::view::pages::player::AnimePlayer;
use ratatui::widgets::Widget;

pub struct PlayerWidget<S: crate::backend::tracker::AnimeTracker> { pub _marker: std::marker::PhantomData<S> }

impl<S: crate::backend::tracker::AnimeTracker> StatefulWidget for PlayerWidget<S> {
    type State = AnimePlayer<S>;
    fn render(self, area: Rect, buf: &mut ratatui::buffer::Buffer, state: &mut Self::State) {
        let block = Block::default().borders(Borders::ALL).title("Anime Player (MPV)");
        let text = if state.is_playing {
            format!("Playing episode: {}\nPress 'q' or 'Esc' to exit.", state.episode.title)
        } else {
            "Stopped".to_string()
        };
        ratatui::widgets::Paragraph::new(text).block(block).render(area, buf);
    }
}
