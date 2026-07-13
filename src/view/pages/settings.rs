use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph, StatefulWidget, Widget};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinSet;

use crate::backend::preferences::{self, InterfaceLanguage, PlaybackPreferences, UpscalePreset};
use crate::backend::tui::Events;
use crate::global::{ERROR_STYLE, INSTRUCTIONS_STYLE};
use crate::view::widgets::Component;

const ROWS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    Up,
    Down,
    Previous,
    Next,
}

#[derive(Debug)]
enum SettingsEvent {
    ShadersInstalled(UpscalePreset, Result<(), String>),
}

pub struct SettingsPage {
    preferences: PlaybackPreferences,
    selected: usize,
    state: ListState,
    status: Option<(String, bool)>,
    pub local_action_tx: UnboundedSender<SettingsAction>,
    pub local_action_rx: UnboundedReceiver<SettingsAction>,
    event_tx: UnboundedSender<SettingsEvent>,
    event_rx: UnboundedReceiver<SettingsEvent>,
    tasks: JoinSet<()>,
}

impl Default for SettingsPage {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsPage {
    pub fn new() -> Self {
        let (local_action_tx, local_action_rx) = unbounded_channel();
        let (event_tx, event_rx) = unbounded_channel();
        let mut state = ListState::default();
        state.select(Some(0));
        Self {
            preferences: preferences::get(),
            selected: 0,
            state,
            status: None,
            local_action_tx,
            local_action_rx,
            event_tx,
            event_rx,
            tasks: JoinSet::new(),
        }
    }

    pub fn refresh(&mut self) {
        self.preferences = preferences::get();
    }

    pub fn needs_redraw_on_tick(&self) -> bool {
        !self.event_rx.is_empty()
    }

    fn language(&self) -> InterfaceLanguage {
        self.preferences.interface_language
    }

    fn label<'a>(&self, portuguese: &'a str, english: &'a str) -> &'a str {
        match self.language() {
            InterfaceLanguage::Portuguese => portuguese,
            InterfaceLanguage::English => english,
        }
    }

    fn persist(&mut self) {
        match preferences::replace(self.preferences.clone()) {
            Ok(()) => {
                self.status = Some((
                    self.label("Configuração salva e aplicada instantaneamente", "Settings saved and applied instantly")
                        .to_string(),
                    false,
                ))
            },
            Err(error) => self.status = Some((format!("{}: {error}", self.label("Falha ao salvar", "Could not save")), true)),
        }
    }

    fn install_selected_shaders(&mut self) {
        let preset = self.preferences.upscale;
        if preset == UpscalePreset::Off {
            return;
        }
        self.status = Some((
            self.label("Ativando shaders empacotados do perfil de Upscale…", "Activating bundled Upscale shaders…")
                .to_string(),
            false,
        ));
        let tx = self.event_tx.clone();
        self.tasks.spawn(async move {
            let result = preferences::install_shaders(preset).await.map_err(|error| error.to_string());
            tx.send(SettingsEvent::ShadersInstalled(preset, result)).ok();
        });
    }

    fn cycle_selected(&mut self, forward: bool) {
        match self.selected {
            0 => self.preferences.interface_language = self.preferences.interface_language.toggle(),
            1 => {
                self.preferences.audio_preference =
                    if forward { self.preferences.audio_preference.next() } else { self.preferences.audio_preference.previous() };
            },
            2 => {
                self.status = Some((
                    self.label(
                        "AnimeFire + AniTube + Goyabu + AnimesOnline + AllAnime: reproduzíveis",
                        "AnimeFire + AniTube + Goyabu + AnimesOnline + AllAnime: playable",
                    )
                    .to_string(),
                    false,
                ));
                return;
            },
            3 => {
                self.preferences.upscale =
                    if forward { self.preferences.upscale.next() } else { self.preferences.upscale.previous() };
            },
            4 => self.preferences.hardware_decoding = !self.preferences.hardware_decoding,
            5 => self.preferences.auto_play_next = !self.preferences.auto_play_next,
            _ => return,
        }
        let changed_upscale = self.selected == 3;
        self.persist();
        if changed_upscale {
            self.install_selected_shaders();
        }
    }

    fn tick(&mut self) {
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                SettingsEvent::ShadersInstalled(preset, Ok(())) => {
                    if self.preferences.upscale == preset {
                        self.status = Some((
                            self.label(
                                "✓ Shaders verificados e prontos; o MPV confirmará ao reproduzir",
                                "✓ Verified shaders ready; MPV will confirm during playback",
                            )
                            .to_string(),
                            false,
                        ));
                    }
                },
                SettingsEvent::ShadersInstalled(_, Err(error)) => {
                    self.preferences.upscale = UpscalePreset::Off;
                    self.persist();
                    self.status = Some((
                        format!(
                            "{}: {error}",
                            self.label(
                                "Falha ao instalar shaders; revertendo para Off",
                                "Shader download failed; reverting to Off"
                            )
                        ),
                        true,
                    ));
                },
            }
        }
        while self.tasks.try_join_next().is_some() {}
    }

    fn render_rows(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let language = self.language();
        let yes_no = |value: bool| match (value, language) {
            (true, InterfaceLanguage::Portuguese) => "Ativado",
            (false, InterfaceLanguage::Portuguese) => "Desativado",
            (true, InterfaceLanguage::English) => "Enabled",
            (false, InterfaceLanguage::English) => "Disabled",
        };
        let rows = [
            (self.label("Idioma da interface", "Interface language"), self.preferences.interface_language.label()),
            (
                self.label("Áudio e legendas preferidos", "Preferred audio and subtitles"),
                self.preferences.audio_preference.label(language),
            ),
            (
                self.label("Estado das fontes", "Source health"),
                self.label("5 reproduzíveis · 1 catálogo · 3 externas", "5 playable · 1 catalog · 3 external"),
            ),
            (self.label("Upscale em tempo real no MPV", "Real-time MPV upscaling"), self.preferences.upscale.label(language)),
            (self.label("Decodificação por hardware", "Hardware decoding"), yes_no(self.preferences.hardware_decoding)),
            (self.label("Reproduzir próximo episódio auto", "Auto-play next episode"), yes_no(self.preferences.auto_play_next)),
        ];
        let items = rows.into_iter().map(|(name, value)| {
            ListItem::new(Line::from(vec![Span::raw(format!("{name:<36}")), Span::styled(value, Style::default().bold().yellow())]))
        });
        StatefulWidget::render(
            List::new(items)
                .block(Block::bordered().title(self.label(" Configurações (F4) ", " Settings (F4) ")))
                .highlight_style(Style::default().bg(Color::Blue).fg(Color::White).add_modifier(Modifier::BOLD))
                .highlight_symbol("▶ "),
            area,
            frame.buffer_mut(),
            &mut self.state,
        );
    }
}

impl Component for SettingsPage {
    type Actions = SettingsAction;

    fn render(&mut self, area: Rect, frame: &mut Frame<'_>) {
        let [instructions, rows, status] =
            Layout::vertical([Constraint::Length(2), Constraint::Length(10), Constraint::Length(2)]).areas(area);
        Paragraph::new(Line::from(vec![
            self.label("Mover ", "Move ").into(),
            Span::styled("<j>/<k>", *INSTRUCTIONS_STYLE),
            self.label("  alterar ", "  change ").into(),
            Span::styled("<←>/<→>/<Enter>", *INSTRUCTIONS_STYLE),
            self.label("  voltar ", "  back ").into(),
            Span::styled("<Esc>", *INSTRUCTIONS_STYLE),
        ]))
        .render(instructions, frame.buffer_mut());
        self.render_rows(rows, frame);
        if let Some((message, is_error)) = &self.status {
            let style = if *is_error { *ERROR_STYLE } else { Style::default().green() };
            Paragraph::new(message.as_str()).style(style).render(status, frame.buffer_mut());
        }
    }

    fn update(&mut self, action: Self::Actions) {
        match action {
            SettingsAction::Up => self.selected = self.selected.saturating_sub(1),
            SettingsAction::Down => self.selected = self.selected.saturating_add(1).min(ROWS - 1),
            SettingsAction::Previous => self.cycle_selected(false),
            SettingsAction::Next => self.cycle_selected(true),
        }
        self.state.select(Some(self.selected));
    }

    fn handle_events(&mut self, events: Events) {
        match events {
            Events::Key(key) => match key.code {
                crossterm::event::KeyCode::Char('j') | crossterm::event::KeyCode::Down => {
                    self.local_action_tx.send(SettingsAction::Down).ok();
                },
                crossterm::event::KeyCode::Char('k') | crossterm::event::KeyCode::Up => {
                    self.local_action_tx.send(SettingsAction::Up).ok();
                },
                crossterm::event::KeyCode::Left => {
                    self.local_action_tx.send(SettingsAction::Previous).ok();
                },
                crossterm::event::KeyCode::Right | crossterm::event::KeyCode::Enter => {
                    self.local_action_tx.send(SettingsAction::Next).ok();
                },
                _ => {},
            },
            Events::Tick => self.tick(),
            _ => {},
        }
    }

    fn clean_up(&mut self) {
        self.tasks.abort_all();
    }
}
