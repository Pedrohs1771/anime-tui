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
        let block = Block::default().borders(Borders::ALL).title("Reprodutor de anime (MPV)");
        let text = if let Some(error) = &state.playback_error {
            format!("Não foi possível abrir este episódio.\n{error}\n\nPressione 'q' ou 'Esc' para voltar.")
        } else if state.is_playing {
            let progress = state
                .last_position
                .map(|seconds| format!("\nPosição atual: {seconds:.0}s"))
                .unwrap_or_default();
            let quality = state.episode.video_quality.as_deref().unwrap_or("qualidade automática");
            let source = state.episode.video_source.as_deref().unwrap_or("fonte direta");
            format!(
                "Reproduzindo episódio: {}\n🇧🇷 {source}  •  🎞 {quality}{progress}\nPressione 'q' ou 'Esc' para voltar.",
                state.episode.title
            )
        } else {
            format!("Abrindo episódio: {}…", state.episode.title)
        };
        ratatui::widgets::Paragraph::new(text).block(block).render(area, buf);
    }
}
