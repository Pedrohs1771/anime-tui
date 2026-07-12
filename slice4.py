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

# 1. Update backend/anime_provider.rs
with open("src/backend/anime_provider.rs", "r") as f:
    c = f.read()

c = c.replace("pub mod mangadex;", "pub mod fixture;")
c = c.replace("pub mod mangapill;", "")
c = c.replace("pub mod weebcentral;", "")
c = c.replace("pub mod manganato;", "")
c = re.sub(r'pub enum AnimeProviders \{[\s\S]*?\}', '''pub enum AnimeProviders {
    #[default]
    #[strum(to_string = "fixture")]
    Fixture,
}''', c)

with open("src/backend/anime_provider.rs", "w") as f:
    f.write(c)

# 2. main.rs
main_rs_content = """#![allow(unused)]
#![allow(dead_code)]
#![allow(deprecated)]
#![allow(clippy::single_match)]

use std::io::stdout;
use std::process::exit;
use std::sync::Arc;
use std::time::Duration;

use backend::cache::Cacher;
use backend::cache::in_memory::InMemoryCache;
use backend::anime_provider::AnimeProviders;
use backend::anime_provider::fixture::{FixtureAnimeProvider, FixtureFilterProvider, FixtureFilterWidget};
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
             \\n this could be for many reasons such as the application not having enough permissions
            \\n Try setting the environment variable `ANIME_TUI_DATA_DIR` to some path pointing to a directory, example: /home/user/somedirectory 
            \\n Error details : {e}"
        ).into()
            );
            exit(1)
        },
    }

    let cli_args = CliArgs::parse();
    cli_args.proccess_args().await?;
    let config = AnimeTuiConfig::get();

    let anilist_storage = KeyringStorage::new();
    let init_anilist = |credentials: Credentials| {
        Anilist::new(BASE_ANILIST_API_URL.parse().unwrap())
            .with_token(credentials.access_token)
            .with_client_id(credentials.client_id)
    };

    let anilist_client = match config.check_anilist_credentials() {
        Some(credentials) => Some(init_anilist(credentials)),
        None => check_anilist_credentials_are_stored(anilist_storage)
            .ok()
            .flatten()
            .map(init_anilist),
    }.filter(|_| config.track_reading_history);

    let mut connection = Database::get_connection()?;
    let database = Database::new(&connection);

    database.setup()?;
    update_database_with_migrations(&mut connection, &logger)?;
    drop(connection);

    color_eyre::install()?;
    stdout().execute(EnableMouseCapture)?;

    logger.inform("Using Fixture provider");
    
    run_app(
        ratatui::init(),
        FixtureAnimeProvider,
        anilist_client,
        FixtureFilterProvider::default(),
        FixtureFilterWidget::default(),
    )
    .await?;
    
    ratatui::restore();
    stdout().execute(DisableMouseCapture)?;

    Ok(())
}
"""

with open("src/main.rs", "w") as f:
    f.write(main_rs_content)

# Add FixtureFilterProvider to fixture.rs
with open("src/backend/anime_provider/fixture.rs", "a") as f:
    f.write('''
use crate::view::widgets::StatefulWidgetFrame;

#[derive(Default)]
pub struct FixtureFilterProvider {
    pub is_open: bool,
}

impl EventHandler for FixtureFilterProvider {
    fn handle_events(&mut self, _events: Events) {}
}

impl FiltersHandler for FixtureFilterProvider {
    type InnerState = ();
    fn toggle(&mut self) { self.is_open = !self.is_open; }
    fn is_open(&self) -> bool { self.is_open }
    fn get_state(&mut self) -> &mut Self::InnerState { Box::leak(Box::new(())) }
}

#[derive(Default)]
pub struct FixtureFilterWidget;

impl StatefulWidgetFrame for FixtureFilterWidget {
    type State = ();
    fn render_with_frame(&mut self, _frame: &mut ratatui::Frame, _area: ratatui::layout::Rect, _state: &mut Self::State) {}
}
''')

# Fix UI (feed.rs etc) to remove old variants
replace_in_file("src/view/app.rs", [
    ("AnimeProviders::Mangadex => 10,", "AnimeProviders::Fixture => 10,"),
    ("AnimeProviders::Weebcentral => 24,", ""),
    ("AnimeProviders::Mangapill => 50,", "")
])

# For cli.rs, config.rs, widgets/feed.rs, database.rs, migration.rs, etc...
files_to_fix_variants = [
    "src/cli.rs",
    "src/config.rs",
    "src/view/widgets/feed.rs",
    "src/view/pages/feed.rs",
    "src/backend/database.rs",
    "src/backend/migration.rs"
]

for filepath in files_to_fix_variants:
    replace_in_file(filepath, [
        ("AnimeProviders::Mangadex", "AnimeProviders::Fixture"),
        ("AnimeProviders::Weebcentral", "AnimeProviders::Fixture"),
        ("AnimeProviders::Mangapill", "AnimeProviders::Fixture"),
        ("AnimeProviders::Animedx", "AnimeProviders::Fixture"),
    ])
