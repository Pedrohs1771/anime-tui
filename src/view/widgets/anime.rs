use std::path::PathBuf;

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::line::THICK;
use ratatui::text::{Line, ToSpan};
use ratatui::widgets::{Block, LineGauge, Paragraph, StatefulWidget, Widget, Wrap};
use throbber_widgets_tui::{Throbber, ThrobberState};
use tokio::sync::mpsc::UnboundedSender;
use tui_widget_list::PreRender;

use crate::backend::anime_provider::Episode;
use crate::global::{CURRENT_LIST_ITEM_STYLE, ERROR_STYLE, INSTRUCTIONS_STYLE};
use crate::utils::display_dates_since_publication;
use crate::view::pages::anime::AnimePageEvents;

#[derive(Clone, Debug, Default)]
pub enum EpisodeItemState {
    #[default]
    Normal,
    /// When the user tried to download a episode and there was an error
    DownloadError,
    /// When the user tried to read a episode and there was an error
    ReadError,
}

#[derive(Clone, Debug, Default)]
pub struct EpisodeItem {
    pub episode: Episode,
    pub is_read: bool,
    pub is_downloaded: bool,
    pub is_bookmarked: bool,
    pub state: EpisodeItemState,
    pub download_loading_state: Option<f64>,
    pub style: Style,
}

impl Widget for EpisodeItem {
    fn render(self, area: Rect, buf: &mut Buffer)
    where
        Self: Sized,
    {
        let layout = Layout::horizontal([
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Fill(50),
            Constraint::Fill(30),
            Constraint::Fill(20),
        ]);

        let [is_read_area, is_downloaded_area, title_area, scanlator_area, readable_at_area] = layout.areas(area);

        let is_read_icon = if self.is_read { "👀" } else { " " };

        let is_downloaded_icon = if self.is_downloaded { "📥" } else { " " };

        Line::from(is_read_icon).style(self.style).render(is_read_area, buf);
        Line::from(is_downloaded_icon).style(self.style).render(is_downloaded_area, buf);

        let information = if self.is_bookmarked {
            "Bookmarked | ".to_string()
        } else {
            format!("Vol. {} Ch. {} | ", self.episode.installment_number.unwrap_or_default(), self.episode.episode_number)
        };

        Paragraph::new(Line::from(vec![information.into(), self.episode.title.into()]))
            .wrap(Wrap { trim: true })
            .style(self.style)
            .render(title_area, buf);

        match self.download_loading_state.as_ref() {
            Some(progress) => {
                LineGauge::default()
                    .block(Block::bordered().title("Downloading please wait a moment"))
                    .filled_style(Style::default().fg(Color::Blue).bg(Color::Black).add_modifier(Modifier::BOLD))
                    .line_set(THICK)
                    .ratio(*progress)
                    .render(scanlator_area, buf);
            },
            None => match self.state {
                EpisodeItemState::Normal => {
                    Paragraph::new(self.episode.scanlator.unwrap_or_default())
                        .style(self.style)
                        .wrap(Wrap { trim: true })
                        .render(scanlator_area, buf);

                    if let Some(date) = self.episode.publication_date {
                        Paragraph::new(display_dates_since_publication(date))
                            .style(self.style)
                            .wrap(Wrap { trim: true })
                            .render(readable_at_area, buf);
                    }
                },
                EpisodeItemState::DownloadError => {
                    Paragraph::new(
                        "Cannot download this episode due to an error, please try again"
                            .to_span()
                            .style(*ERROR_STYLE),
                    )
                    .render(
                        Rect::new(
                            scanlator_area.x,
                            scanlator_area.y,
                            scanlator_area.width + readable_at_area.width,
                            scanlator_area.height,
                        ),
                        buf,
                    );
                },
                EpisodeItemState::ReadError => {
                    Paragraph::new("Cannot read this episode due to an error, please try again".to_span().style(*ERROR_STYLE))
                        .render(
                            Rect::new(
                                scanlator_area.x,
                                scanlator_area.y,
                                scanlator_area.width + readable_at_area.width,
                                scanlator_area.height,
                            ),
                            buf,
                        );
                },
            },
        }
    }
}

impl PreRender for EpisodeItem {
    fn pre_render(&mut self, context: &tui_widget_list::PreRenderContext) -> u16 {
        if context.is_selected {
            self.style = *CURRENT_LIST_ITEM_STYLE;
        }

        if self.download_loading_state.is_some() { 3 } else { 1 }
    }
}

impl EpisodeItem {
    pub fn new(episode: Episode) -> Self {
        Self {
            episode,
            is_read: false,
            is_downloaded: false,
            is_bookmarked: false,
            download_loading_state: None,
            style: Style::default(),
            state: EpisodeItemState::Normal,
        }
    }

    pub fn set_download_error(&mut self) {
        self.download_loading_state = None;
        self.state = EpisodeItemState::DownloadError;
    }

    pub fn set_read_error(&mut self) {
        self.state = EpisodeItemState::ReadError;
    }

    pub fn set_normal_state(&mut self) {
        self.state = EpisodeItemState::Normal;
    }
}

#[derive(Clone, Debug, Default)]
pub struct EpisodesListWidget {
    pub episodes: Vec<EpisodeItem>,
}

impl EpisodesListWidget {
    pub fn from_response(response: Vec<Episode>) -> Self {
        let mut episodes: Vec<EpisodeItem> = vec![];

        for chap in response {
            episodes.push(EpisodeItem::new(chap));
        }

        Self { episodes }
    }
}

impl StatefulWidget for EpisodesListWidget {
    type State = tui_widget_list::ListState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        let episodes_list = tui_widget_list::List::new(self.episodes);
        StatefulWidget::render(episodes_list, area, buf, state);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DownloadPhase {
    #[default]
    ProccessNotStarted,
    Asking,
    FetchingEpisodesData,
    DownloadingEpisodes,
    AskAbortProcess,
    ErrorEpisodesData,
}

#[derive(Debug)]
pub struct DownloadAllEpisodesState {
    pub phase: DownloadPhase,
    pub total_episodes: f64,
    pub loader_state: ThrobberState,
    pub download_progress: f64,
    pub download_location: PathBuf,
    pub tx: UnboundedSender<AnimePageEvents>,
}

impl DownloadAllEpisodesState {
    pub fn new(tx: UnboundedSender<AnimePageEvents>) -> Self {
        Self {
            phase: DownloadPhase::default(),
            total_episodes: 0.0,
            loader_state: ThrobberState::default(),
            download_progress: 0.0,
            download_location: PathBuf::default(),
            tx,
        }
    }

    pub fn is_downloading(&self) -> bool {
        self.phase == DownloadPhase::DownloadingEpisodes || self.phase == DownloadPhase::AskAbortProcess
    }

    pub fn process_started(&self) -> bool {
        self.phase != DownloadPhase::ProccessNotStarted
    }

    /// Either phase can start download
    pub fn is_ready_to_fetch_data(&self) -> bool {
        self.phase == DownloadPhase::Asking || self.phase == DownloadPhase::ErrorEpisodesData
    }

    pub fn set_download_progress(&mut self) {
        self.download_progress += 1.0;
    }

    pub fn ask_for_confirmation(&mut self) {
        if !self.is_downloading() {
            self.phase = DownloadPhase::Asking;
        }
    }

    pub fn fetch_episodes_data(&mut self) {
        if !self.is_downloading() {
            self.phase = DownloadPhase::FetchingEpisodesData;
        }
    }

    pub fn start_download(&mut self) {
        if !self.is_downloading() {
            self.phase = DownloadPhase::DownloadingEpisodes;
            self.total_episodes = 0.0;
            self.download_progress = 0.0;
        }
    }

    pub fn cancel(&mut self) {
        if !self.is_downloading() {
            self.phase = DownloadPhase::ProccessNotStarted;
        }
    }

    pub fn reset(&mut self) {
        if self.is_downloading() || self.phase == DownloadPhase::AskAbortProcess {
            self.phase = DownloadPhase::ProccessNotStarted;
            self.total_episodes = 0.0;
            self.download_progress = 0.0;
        }
    }

    pub fn ask_abort_proccess(&mut self) {
        if self.is_downloading() {
            self.phase = DownloadPhase::AskAbortProcess;
        }
    }

    pub fn abort_proccess(&mut self) {
        if self.is_downloading() || self.phase == DownloadPhase::AskAbortProcess {
            self.reset();
        }
    }

    pub fn continue_download(&mut self) {
        if self.phase == DownloadPhase::AskAbortProcess {
            self.phase = DownloadPhase::DownloadingEpisodes;
        }
    }

    pub fn set_total_episodes(&mut self, total_episodes: f64) {
        self.total_episodes = total_episodes;
    }

    pub fn finished_downloading(&self) -> bool {
        self.download_progress == self.total_episodes
    }

    pub fn set_download_error(&mut self) {
        self.phase = DownloadPhase::ErrorEpisodesData;
    }

    pub fn set_download_location(&mut self, location: PathBuf) {
        self.download_location = location
    }

    pub fn tick(&mut self) {
        self.loader_state.calc_next();
    }
}

pub struct DownloadAllEpisodesWidget<'a> {
    pub anime_title: &'a str,
}

impl<'a> DownloadAllEpisodesWidget<'a> {
    pub fn new(anime_title: &'a str) -> Self {
        Self { anime_title }
    }
}

impl<'a> DownloadAllEpisodesWidget<'a> {
    fn render_download_information(&mut self, area: Rect, buf: &mut Buffer, state: &mut DownloadAllEpisodesState) {
        let [information_area, loader_area] = Layout::horizontal([Constraint::Fill(2), Constraint::Fill(1)]).areas(area);

        let download_location = format!("Download location : {}", state.download_location.as_path().display(),);

        Paragraph::new(Line::from(vec![
            "Downloading all episodes, this will take a while, ".into(),
            download_location.into(),
            " ".into(),
        ]))
        .wrap(Wrap { trim: true })
        .render(information_area, buf);

        let loader = Throbber::default()
            .label("Download in progress")
            .style(Style::default().fg(Color::Yellow))
            .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
            .use_type(throbber_widgets_tui::WhichUse::Spin);
        StatefulWidget::render(loader, loader_area, buf, &mut state.loader_state);
    }
}

impl<'a> StatefulWidget for DownloadAllEpisodesWidget<'a> {
    type State = DownloadAllEpisodesState;

    fn render(mut self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        Block::bordered().render(area, buf);

        let download_information_area = area.inner(Margin {
            horizontal: 2,
            vertical: 2,
        });

        match state.phase {
            DownloadPhase::ProccessNotStarted => {},
            DownloadPhase::Asking => {
                let instructions = vec![
                    "Do you want to download all episodes? Yes: ".into(),
                    "<Enter>".to_span().style(*INSTRUCTIONS_STYLE),
                    " no ".into(),
                    "<Esc>".to_span().style(*INSTRUCTIONS_STYLE),
                ];

                Paragraph::new(Line::from(instructions)).render(download_information_area, buf);
            },
            DownloadPhase::AskAbortProcess => {
                let instructions = vec![
                    "Are you sure you want to cancel? yes: ".into(),
                    "<Enter>".to_span().style(*INSTRUCTIONS_STYLE),
                    " no: ".into(),
                    "<Esc>".to_span().style(*INSTRUCTIONS_STYLE),
                ];

                Paragraph::new(Line::from(instructions)).render(download_information_area, buf);
            },
            DownloadPhase::FetchingEpisodesData => {
                let loader = Throbber::default()
                    .label("fetching anime data after this each episode will begin to be downloaded")
                    .style(Style::default().fg(Color::Yellow))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                StatefulWidget::render(loader, download_information_area, buf, &mut state.loader_state);
            },
            DownloadPhase::ErrorEpisodesData => {
                "Could not get episodes data, press <Enter> to try again"
                    .to_span()
                    .style(*ERROR_STYLE)
                    .render(download_information_area, buf);
            },
            DownloadPhase::DownloadingEpisodes => {
                if state.finished_downloading() {
                    state.tx.send(AnimePageEvents::FinishedDownloadingAllEpisodes).ok();
                    return;
                }

                let [information_area, progress_area] =
                    Layout::vertical([Constraint::Fill(1), Constraint::Fill(1)]).areas(download_information_area);

                self.render_download_information(information_area, buf, state);

                let download_progress_title = vec![
                    format!("Total episodes: {}, episodes downloaded : {} ", state.total_episodes, state.download_progress).into(),
                    "Cancel download: ".into(),
                    "<Esc>".to_span().style(*INSTRUCTIONS_STYLE),
                ];

                LineGauge::default()
                    .block(Block::bordered().title(download_progress_title))
                    .filled_style(Style::default().fg(Color::Blue).bg(Color::Black).add_modifier(Modifier::BOLD))
                    .line_set(THICK)
                    .ratio(state.download_progress / state.total_episodes)
                    .render(progress_area, buf);
            },
        }
    }
}

#[cfg(test)]
mod test {
    use tokio::sync::mpsc;

    use super::*;

    #[tokio::test]
    async fn download_state_works() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AnimePageEvents>();
        let mut download_all_episodes_state = DownloadAllEpisodesState::new(tx);

        assert_eq!(DownloadPhase::ProccessNotStarted, download_all_episodes_state.phase);
        assert!(!download_all_episodes_state.process_started());
        assert!(!download_all_episodes_state.is_downloading());

        assert_eq!(0.0, download_all_episodes_state.download_progress);

        download_all_episodes_state.ask_for_confirmation();

        assert_eq!(DownloadPhase::Asking, download_all_episodes_state.phase);

        // The user cancelled
        download_all_episodes_state.cancel();

        assert_eq!(DownloadPhase::ProccessNotStarted, download_all_episodes_state.phase);

        download_all_episodes_state.ask_for_confirmation();

        // The user confirmed
        download_all_episodes_state.fetch_episodes_data();

        assert_eq!(DownloadPhase::FetchingEpisodesData, download_all_episodes_state.phase);

        download_all_episodes_state.start_download();

        assert_eq!(DownloadPhase::DownloadingEpisodes, download_all_episodes_state.phase);

        download_all_episodes_state.set_download_error();

        assert_eq!(DownloadPhase::ErrorEpisodesData, download_all_episodes_state.phase);

        download_all_episodes_state.fetch_episodes_data();

        assert_eq!(DownloadPhase::FetchingEpisodesData, download_all_episodes_state.phase);

        download_all_episodes_state.start_download();

        download_all_episodes_state.set_total_episodes(3.0);

        assert_eq!(DownloadPhase::DownloadingEpisodes, download_all_episodes_state.phase);
        assert_eq!(3.0, download_all_episodes_state.total_episodes);

        download_all_episodes_state.set_download_progress();
        download_all_episodes_state.set_download_progress();
        download_all_episodes_state.set_download_progress();

        let area = Rect::new(0, 0, 50, 50);
        let mut buf = Buffer::empty(area);

        StatefulWidget::render(DownloadAllEpisodesWidget::new("some_title"), area, &mut buf, &mut download_all_episodes_state);

        let download_finished = rx.recv().await.unwrap();

        assert_eq!(AnimePageEvents::FinishedDownloadingAllEpisodes, download_finished);
    }
}
