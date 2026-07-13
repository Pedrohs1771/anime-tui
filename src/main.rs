#![allow(unused)]
#![allow(dead_code)]
#![allow(deprecated)]
#![allow(clippy::single_match)]

use std::io::stdout;
use std::process::exit;
use std::sync::Arc;
use std::time::Duration;

use backend::anime_provider::AnimeProviders;
use backend::anime_provider::anime_fire::{AnimeFire, AnimeFireFilterProvider, AnimeFireFilterWidget};
use backend::anime_provider::animes_online::{AnimesOnline, AnimesOnlineFilterProvider, AnimesOnlineFilterWidget};
use backend::anime_provider::fixture::{FixtureAnimeProvider, FixtureFilterProvider, FixtureFilterWidget};
use backend::anime_provider::pt_br::PtBrProvider;
use backend::cache::Cacher;
use backend::cache::in_memory::InMemoryCache;
use backend::release_notifier::{GITHUB_URL, ReleaseNotifier};
use backend::secrets::keyring::KeyringStorage;
use backend::tracker::anilist::{Anilist, BASE_ANILIST_API_URL};
use clap::Parser;
use cli::{Credentials, check_anilist_credentials_are_stored};
use crossterm::ExecutableCommand;
use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use http::StatusCode;
use log::LevelFilter;
use logger::{ILogger, Logger};

use self::backend::build_data_dir;
use self::backend::database::Database;
use self::backend::migration::update_database_with_migrations;
use self::backend::tui::run_app;
use self::cli::CliArgs;
use self::config::AnimeTuiConfig;

/// Restores the alternate screen, cursor and mouse mode even when the TUI
/// returns an error or unwinds. `std::process::exit` must not be used after the
/// guard is created because it skips destructors.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
        stdout().execute(DisableMouseCapture).ok();
    }
}

mod backend;
mod cli;
mod common;
mod config;
mod global;
mod logger;
mod utils;
mod view;

#[tokio::main(flavor = "multi_thread", worker_threads = 7)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let logger = Logger;

    pretty_env_logger::formatted_builder()
        .format_module_path(false)
        .filter_level(LevelFilter::Info)
        .init();

    match build_data_dir(&logger) {
        Ok(_) => {},
        Err(e) => {
            logger.error(
            format!(
            "Data directory could not be created, this is where your anime history and anime downloads is stored
             \n this could be for many reasons such as the application not having enough permissions
            \n Try setting the environment variable `ANIME_TUI_DATA_DIR` to some path pointing to a directory, example: /home/user/somedirectory 
            \n Error details : {e}"
        ).into()
            );
            exit(1)
        },
    }

    let cli_args = CliArgs::parse();
    let requested_provider = cli_args.anime_provider;
    cli_args.proccess_args().await?;
    let config = AnimeTuiConfig::get();
    // Old Phase 1 installations wrote `fixture` to disk. Keep that deterministic
    // provider available through `--provider fixture`, but never let the stale
    // migration value silently replace the live runtime provider.
    let selected_provider = requested_provider.unwrap_or(match config.default_anime_provider {
        AnimeProviders::Fixture => AnimeProviders::AnimeFire,
        provider => provider,
    });

    let anilist_storage = KeyringStorage::new();
    let init_anilist = |credentials: Credentials| {
        Anilist::new(BASE_ANILIST_API_URL.parse().unwrap())
            .with_token(credentials.access_token)
            .with_client_id(credentials.client_id)
    };

    let anilist_client = match config.check_anilist_credentials() {
        Some(credentials) => Some(init_anilist(credentials)),
        None => check_anilist_credentials_are_stored(anilist_storage).ok().flatten().map(init_anilist),
    }
    .filter(|_| config.track_reading_history);

    let mut connection = Database::get_connection()?;
    let database = Database::new(&connection);

    database.setup()?;
    update_database_with_migrations(&mut connection, &logger)?;
    drop(connection);

    color_eyre::install()?;
    stdout().execute(EnableMouseCapture)?;
    let _terminal_guard = TerminalGuard;

    logger.inform(format!("Using {selected_provider} provider"));

    match selected_provider {
        AnimeProviders::AnimeFire => {
            run_app(
                ratatui::init(),
                PtBrProvider::new(),
                anilist_client,
                AnimeFireFilterProvider::default(),
                AnimeFireFilterWidget,
            )
            .await?;
        },
        AnimeProviders::AnimesOnline => {
            run_app(
                ratatui::init(),
                AnimesOnline::new(),
                anilist_client,
                AnimesOnlineFilterProvider::default(),
                AnimesOnlineFilterWidget,
            )
            .await?;
        },
        AnimeProviders::Fixture => {
            run_app(ratatui::init(), FixtureAnimeProvider, anilist_client, FixtureFilterProvider::default(), FixtureFilterWidget)
                .await?;
        },
    }

    Ok(())
}
