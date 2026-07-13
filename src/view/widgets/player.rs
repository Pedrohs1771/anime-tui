use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, StatefulWidget, Widget};

use crate::backend::preferences;
use crate::view::pages::player::AnimePlayer;

pub struct PlayerWidget<S: crate::backend::tracker::AnimeTracker> {
    pub _marker: std::marker::PhantomData<S>,
}

impl<S: crate::backend::tracker::AnimeTracker> StatefulWidget for PlayerWidget<S> {
    type State = AnimePlayer<S>;

    fn render(self, area: Rect, buf: &mut ratatui::buffer::Buffer, state: &mut Self::State) {
        let block = Block::default()
            .borders(Borders::ALL)
            .title(preferences::text("Reprodutor de anime (MPV)", "Anime player (MPV)"));
        let text = if let Some(error) = &state.playback_error {
            format!(
                "{}\n{error}\n\n{}",
                preferences::text("Não foi possível abrir este episódio.", "Could not open this episode."),
                preferences::text("Pressione 'q' ou 'Esc' para voltar.", "Press 'q' or 'Esc' to go back.")
            )
        } else if state.is_playing {
            let progress = state
                .last_position
                .map(|seconds| format!("\n{}: {seconds:.0}s", preferences::text("Posição atual", "Current position")))
                .unwrap_or_default();
            let quality = state
                .active_stream()
                .and_then(|stream| stream.quality.as_deref())
                .or(state.episode.video_quality.as_deref())
                .unwrap_or_else(|| preferences::text("qualidade automática", "automatic quality"));
            let source = state
                .active_stream()
                .map(|stream| stream.provider.as_str())
                .or(state.episode.video_source.as_deref())
                .unwrap_or_else(|| preferences::text("fonte direta", "direct source"));
            let settings = preferences::get();
            let upscale_state = match state.upscale_verification {
                Some((count, true)) if count > 0 => format!("{} ({count} shaders)", preferences::text("confirmado", "verified")),
                Some((_, true)) => preferences::text("não confirmado", "not verified").to_string(),
                Some((_, false)) => preferences::text("desligado", "off").to_string(),
                None => preferences::text("verificando", "checking").to_string(),
            };
            let warning = state
                .upscale_warning
                .as_deref()
                .map(|warning| format!("\n⚠ {warning}"))
                .unwrap_or_default();
            format!(
                "{}: {}\n{source}  •  🎞 {quality}  •  Upscale: {} — {upscale_state}{progress}{warning}\n{}\n{}",
                preferences::text("Reproduzindo episódio", "Playing episode"),
                state.episode.title,
                settings.upscale.label(settings.interface_language),
                preferences::text("Próximo episódio: 'n'  •  Voltar: 'q' ou 'Esc'.", "Next episode: 'n'  •  Back: 'q' or 'Esc'."),
                preferences::text("No MPV, pressione 'n' para avançar.", "Inside MPV, press 'n' to advance."),
            )
        } else {
            format!("{}: {}…", preferences::text("Abrindo episódio", "Opening episode"), state.episode.title)
        };
        ratatui::widgets::Paragraph::new(text).block(block).render(area, buf);
    }
}
