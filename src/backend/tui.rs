use std::error::Error;
use std::time::Duration;

use crossterm::event::{KeyEvent, MouseEvent};
use futures::{FutureExt, StreamExt};
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui_image::picker::{Picker, ProtocolType};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

use super::anime_provider::{Anime, AnimeProvider, EpisodeReader, EpisodeToRead};
use super::error_log::write_to_error_log;
use super::tracker::AnimeTracker;
use crate::view::app::{AnimeToRead, App, AppState};
use crate::view::widgets::Component;

pub enum Action {
    Quit,
}

/// These are the events this app will listen to
#[derive(Clone, Debug, PartialEq)]
pub enum Events {
    Tick,
    Resize(u16, u16),
    Key(KeyEvent),
    Mouse(MouseEvent),
    GoToAnimePage(Anime),
    GoBackAnimePage,
    GoToHome,
    GoSearchPage,
    GoFeedPage,
    Error(String),
    ReadEpisode(EpisodeToRead, AnimeToRead),
    ReadEpisodeReference(EpisodeReader, AnimeToRead),
}

#[cfg(unix)]
fn get_picker() -> Option<Picker> {
    Picker::from_termios()
        .ok()
        .map(|mut picker| {
            picker.guess_protocol();
            picker
        })
        .filter(|picker| picker.protocol_type != ProtocolType::Halfblocks)
}

#[cfg(target_os = "windows")]
fn get_picker() -> Option<Picker> {
    use windows_sys::Win32::System::Console::GetConsoleWindow;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

    struct FontSize {
        pub width: u16,
        pub height: u16,
    }
    impl Default for FontSize {
        fn default() -> Self {
            FontSize {
                width: 17,
                height: 38,
            }
        }
    }

    let size: FontSize = match unsafe { GetDpiForWindow(GetConsoleWindow()) } {
        96 => FontSize {
            width: 9,
            height: 20,
        },
        120 => FontSize {
            width: 12,
            height: 25,
        },
        144 => FontSize {
            width: 14,
            height: 32,
        },
        _ => FontSize::default(),
    };

    let mut picker = Picker::new((size.width, size.height));

    let protocol = picker.guess_protocol();

    if protocol == ProtocolType::Halfblocks {
        return None;
    }
    Some(picker)
}

///Start app's main loop
pub async fn run_app<T: AnimeProvider>(
    mut terminal: Terminal<impl Backend>,
    api_client: T,
    anime_tracker: Option<impl AnimeTracker>,
    filter_state: T::FiltersHandler,
    filter_widget: T::Widget,
) -> Result<(), Box<dyn Error>> {
    let mut app = App::new(api_client, anime_tracker, get_picker(), filter_state, filter_widget);

    let tick_rate = std::time::Duration::from_millis(100);

    let main_event_handle = handle_events(tick_rate, app.global_event_tx.clone());
    let mut draw_error_logged = false;
    let mut redraw = true;

    while app.state == AppState::Runnning {
        if redraw {
            terminal.autoresize().ok();
            match terminal.draw(|f| app.render(f.area(), f)) {
                Ok(_) => {
                    draw_error_logged = false;
                    redraw = false;
                },
                Err(error) => {
                    if !draw_error_logged {
                        write_to_error_log(format!("transient terminal draw error during resize: {error}").into());
                        draw_error_logged = true;
                    }
                    // Retry after the next event, while continuing to consume
                    // resize input instead of spinning or starving the queue.
                    redraw = true;
                },
            }
        }

        redraw |= app.listen_to_event().await;
        redraw |= app.update_based_on_action();
    }

    main_event_handle.abort();

    Ok(())
}

pub fn handle_events(tick_rate: Duration, event_tx: UnboundedSender<Events>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut reader = crossterm::event::EventStream::new();
        let mut tick_interval = tokio::time::interval(tick_rate);
        tick_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            let delay = tick_interval.tick();
            let event = reader.next().fuse();
            tokio::select! {
                maybe_event = event => {
                    match maybe_event  {
                        Some(Ok(evt)) => {
                            match evt {
                                crossterm::event::Event::Key(key) => {
                                    if key.kind == crossterm::event::KeyEventKind::Press {
                                        event_tx.send(Events::Key(key)).ok();
                                    }
                                },
                                crossterm::event::Event::Mouse(mouse_event) => {
                                    if mouse_event.kind != crossterm::event::MouseEventKind::Moved {
                                        event_tx.send(Events::Mouse(mouse_event)).ok();
                                    }
                                }
                                crossterm::event::Event::Resize(width, height) => {
                                    event_tx.send(Events::Resize(width, height)).ok();
                                }
                                _ => {}
                            }
                        }
                        Some(Err(_)) => {

                        }
                        None => {}

                    }

                }
                    _ = delay => {
                        event_tx.send(Events::Tick).ok();
                    }
            }
        }
    })
}
