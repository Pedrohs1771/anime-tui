//! Database module for managing anime reading history, bookmarks, and user data persistence.
//!
//! This module provides the `Database` struct and related types for managing anime-related data in a SQLite database.
//! It handles various aspects of anime tracking including:
//!
//! - **Reading History**: Track which anime episodes have been read and when
//! - **Plan to Read**: Manage a list of anime that users plan to read later
//! - **Downloads**: Track which episodes have been downloaded for offline reading
//! - **Bookmarks**: Save reading progress within specific episodes
//! - **Multi-provider Support**: Handle anime from different sources (AnimeDx, Weebcentral, etc.)
//!
//! ## Database Schema
//!
//! The database consists of several interconnected tables:
//! - `animes`: Core anime information (id, title, cover image, provider)
//! - `episodes`: Episode details with read/download/bookmark status
//! - `history_types`: Categories for organizing anime (ReadingHistory, PlanToRead)
//! - `anime_history_union`: Links anime to history categories
//!
//! ## Key Features
//!
//! ### History Management
//! - Separate tracking for "currently reading" vs "plan to read" anime
//! - Search and pagination support for large anime collections
//! - Provider-specific filtering (e.g., only show AnimeDx anime)
//!
//! ### Episode Tracking  
//! - Mark episodes as read/unread
//! - Track download status for offline reading
//! - Bookmark specific pages within episodes
//! - Only one bookmark per anime (automatically replaces previous bookmarks)
//!
//! ### Data Integrity
//! - Automatic creation of anime records when adding episodes
//! - Foreign key relationships ensure data consistency
//! - Graceful handling of duplicate entries
//!
//! ## Example Usage
//!
//! ```rust
//! # use rusqlite::Connection;
//! # use crate::backend::database::{Database, AnimeReadingHistorySave, EpisodeToSaveHistory};
//! # use crate::backend::anime_provider::AnimeProviders;
//! let conn = Connection::open("anime.db")?;
//! let db = Database::new(&conn);
//! db.setup()?;
//!
//! // Save reading progress
//! db.save_history(AnimeReadingHistorySave {
//!     id: "anime_123",
//!     title: "One Piece",
//!     img_url: Some("cover.jpg"),
//!     episode: EpisodeToSaveHistory {
//!         id: "episode_456",
//!         title: "Episode 1000",
//!         translated_language: "en",
//!     },
//!     provider: AnimeProviders::Fixture,
//! })?;
//! ```
use std::time::Duration;

use anime_tui::SearchTerm;
use chrono::Utc;
use rusqlite::types::ToSqlOutput;
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use strum_macros::{Display, EnumIter};

use super::AppDirectories;
use super::anime_provider::{AnimeProviders, Languages};
use crate::view::widgets::feed::FeedTabs;

/// Represents the type of anime history list.
///
/// Anime can be categorized into different lists for user organization:
/// - `PlanToRead`: Anime the user intends to read in the future
/// - `ReadingHistory`: Anime the user has actually started reading
#[derive(Display, Debug, Clone, Copy)]
pub enum AnimeHistoryType {
    PlanToRead,
    ReadingHistory,
}

impl ToSql for AnimeHistoryType {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        let as_string = self.to_string();

        Ok(ToSqlOutput::from(as_string))
    }
}

impl From<FeedTabs> for AnimeHistoryType {
    fn from(value: FeedTabs) -> Self {
        match value {
            FeedTabs::History => Self::ReadingHistory,
            FeedTabs::PlantToRead => Self::PlanToRead,
        }
    }
}

#[derive(Debug, Clone, Copy, Display, EnumIter)]
pub enum Table {
    #[strum(to_string = "animes")]
    Animes,
    #[strum(to_string = "history_types")]
    HistoryTypes,
    #[strum(to_string = "episodes")]
    Episodes,
    #[strum(to_string = "anime_history_union")]
    AnimeHistoryUnion,
}

#[derive(Clone)]
pub struct AnimeInsert<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub img_url: Option<&'a str>,
    pub provider: AnimeProviders,
}

#[derive(Debug, Default)]
pub struct EpisodeToSaveHistory<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub translated_language: &'a str,
}

pub struct AnimeReadingHistorySave<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub img_url: Option<&'a str>,
    pub episode: EpisodeToSaveHistory<'a>,
    pub provider: AnimeProviders,
}

pub struct AnimeReadingHistoryRetrieve {
    pub id: String,
    pub is_downloaded: bool,
    pub is_read: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AnimeHistory {
    pub id: String,
    pub title: String,
    // img_url: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AnimeHistoryResponse {
    pub animes: Vec<AnimeHistory>,
    pub page: u32,
    pub total_items: u32,
}

/// Arguments for retrieving anime history with filtering and pagination.
///
/// Used with `Database::get_history()` to specify exactly what anime to retrieve.
/// Supports complex queries with provider filtering, text search, and pagination.
#[derive(Debug)]
pub struct GetHistoryArgs {
    /// Which type of history to retrieve (ReadingHistory or PlanToRead)
    pub hist_type: AnimeHistoryType,
    /// Page number (1-based) for pagination
    pub page: u32,
    /// Optional search term to filter by anime title
    pub search: Option<SearchTerm>,
    /// Number of items to return per page
    pub items_per_page: u32,
    /// Filter results to only this anime provider
    pub provider: AnimeProviders,
}

/// This is used in the `feed` page to retrieve the animes the user is currently reading
pub struct AnimePlanToReadSave<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub img_url: Option<&'a str>,
    pub provider: AnimeProviders,
}

/// Information needed to mark a episode as downloaded.
///
/// Used with `Database::set_episode_downloaded()` when a user downloads
/// a episode for offline reading. Contains both anime and episode information
/// since the anime record may need to be created.
pub struct SetEpisodeDownloaded<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub anime_id: &'a str,
    pub anime_title: &'a str,
    pub img_url: Option<&'a str>,
    pub provider: AnimeProviders,
}

/// Database wrapper providing high-level operations for anime data management.
///
/// The `Database` struct encapsulates a SQLite connection and provides methods for:
/// - Managing reading history and "plan to read" lists
/// - Tracking episode read/download status
/// - Handling bookmarks with page-level precision
/// - Multi-provider anime support
///
/// ## Lifecycle
///
/// 1. Create with `Database::new(&connection)`
/// 2. Initialize schema with `setup()`
/// 3. Use various methods to manage anime data
///
/// ## Thread Safety
///
/// This struct holds a reference to a SQLite connection. SQLite connections are not
/// thread-safe by default, so ensure proper synchronization if using across threads.
#[derive(Debug)]
pub struct Database<'a> {
    connection: &'a Connection,
}

impl<'a> Database<'a> {
    /// Creates a new Database instance wrapping the provided SQLite connection.
    ///
    /// # Arguments
    ///
    /// * `conn` - Reference to an open SQLite connection
    ///
    /// # Example
    ///
    /// ```rust
    /// # use rusqlite::Connection;
    /// # use crate::backend::database::Database;
    /// let conn = Connection::open_in_memory()?;
    /// let db = Database::new(&conn);
    /// ```
    #[inline]
    pub fn new(conn: &'a Connection) -> Self {
        Self { connection: conn }
    }

    /// Initializes the database schema and default data.
    ///
    /// Creates all required tables if they don't exist:
    /// - `app_version`: Tracks application version
    /// - `animes`: Core anime information
    /// - `episodes`: Episode details and status
    /// - `history_types`: Categories (ReadingHistory, PlanToRead)
    /// - `anime_history_union`: Links anime to categories
    ///
    /// This method is idempotent - safe to call multiple times.
    ///
    /// # Errors
    ///
    /// Returns `rusqlite::Result<()>` on database errors.
    pub fn setup(&self) -> rusqlite::Result<()> {
        self.connection.execute(
            "CREATE TABLE if not exists app_version (
                version TEXT PRIMARY KEY
             )",
            (),
        )?;

        let already_has_data: i32 = self.connection.query_row("SELECT COUNT(*) from app_version", [], |row| row.get(0))?;

        if already_has_data == 0 {
            self.connection
                .execute("INSERT INTO app_version(version) VALUES (?1) ", [env!("CARGO_PKG_VERSION")])?;
        }

        self.connection.execute(
            "CREATE TABLE if not exists history_types (
                id    INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE
             )",
            (),
        )?;

        self.connection.execute(
            "CREATE TABLE if not exists animes (
                id    TEXT  PRIMARY KEY,
                title TEXT  NOT NULL,
                created_at  DATETIME DEFAULT (datetime('now')),
                updated_at  DATETIME DEFAULT (datetime('now')),
                last_read  DATETIME DEFAULT (datetime('now')),
                deleted_at  DATETIME NULL,
                img_url TEXT NULL,
                anime_provider TEXT NOT NULL DEFAULT mangadex
             )",
            (),
        )?;

        self.connection.execute(
            "CREATE TABLE if not exists episodes (
                id    TEXT  PRIMARY KEY,
                title TEXT  NOT NULL,
                anime_id TEXT  NOT NULL,
                is_read BOOLEAN NOT NULL DEFAULT 0,
                is_downloaded BOOLEAN NOT NULL DEFAULT 0,
                is_bookmarked BOOLEAN NOT NULL DEFAULT false,
                translated_language TEXT NULL,
                number_page_bookmarked INT NULL,
                FOREIGN KEY (anime_id) REFERENCES animes (id)
            )",
            (),
        )?;

        self.connection.execute(
            "CREATE TABLE if not exists anime_history_union (
                anime_id TEXT, 
                type_id INTEGER, 
                PRIMARY KEY (anime_id, type_id),
                FOREIGN KEY (anime_id) REFERENCES animes (id),
                FOREIGN KEY (type_id) REFERENCES history_types (id)
             )",
            (),
        )?;

        let already_has_data: i32 = self.connection.query_row("SELECT COUNT(*) from history_types", [], |row| row.get(0))?;

        if already_has_data < 2 {
            self.connection
                .execute("INSERT INTO history_types(name) VALUES (?1) ", [AnimeHistoryType::ReadingHistory.to_string()])?;

            self.connection
                .execute("INSERT INTO history_types(name) VALUES (?1) ", [AnimeHistoryType::PlanToRead.to_string()])?;
        }

        Ok(())
    }

    /// Gets a database connection, using in-memory for tests or file-based for production.
    ///
    /// # Returns
    ///
    /// - In test mode: Returns an in-memory SQLite connection
    /// - In production: Returns a file-based connection to the app's history database
    #[inline]
    pub fn get_connection() -> rusqlite::Result<Connection> {
        let connection =
            if cfg!(test) { Connection::open_in_memory()? } else { Connection::open(AppDirectories::History.get_full_path())? };
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        if !cfg!(test) {
            connection.pragma_update(None, "journal_mode", "WAL")?;
            connection.pragma_update(None, "synchronous", "NORMAL")?;
        }
        Ok(connection)
    }

    /// Checks if a episode has already been marked as read.
    ///
    /// # Arguments
    ///
    /// * `id` - Episode ID to check
    ///
    /// # Returns
    ///
    /// - `Ok(true)` if episode exists and is marked as read
    /// - `Ok(false)` if episode doesn't exist or is not read
    ///
    /// # Example
    ///
    /// ```rust
    /// # let db = setup_test_db();
    /// if !db.check_episode_is_already_reading("episode_123")? {
    ///     // Episode not read yet, safe to mark as read
    ///     db.save_history(reading_data)?;
    /// }
    /// ```
    fn check_episode_is_already_reading(&self, id: &str) -> rusqlite::Result<bool> {
        let exists = self.check_exists(id, Table::Episodes)?;

        if !exists {
            return Ok(false);
        }

        let is_read: bool = self
            .connection
            .query_row("SELECT is_read FROM episodes WHERE id = ?1", params![id], |row| row.get(0))?;

        Ok(is_read)
    }

    fn create_anime_if_not_exists(&self, anime: AnimeInsert<'_>) -> rusqlite::Result<()> {
        if self.check_exists(anime.id, Table::Animes)? {
            return Ok(());
        }

        self.connection
            .execute("INSERT INTO animes(id, title, img_url, anime_provider) VALUES(?1, ?2, ?3, ?4)", params![
                anime.id,
                anime.title,
                anime.img_url,
                anime.provider.to_string()
            ])?;

        Ok(())
    }

    fn create_episode_if_not_exists(&self, chap: EpisodeToInsert<'_>) -> rusqlite::Result<()> {
        if self.check_exists(chap.id, Table::Episodes)? {
            return Ok(());
        }

        self.connection
            .execute("INSERT INTO episodes(id, title, anime_id, is_read, translated_language, number_page_bookmarked, is_downloaded, is_bookmarked) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)", params![chap.id, chap.title, chap.anime_id, chap.is_read, chap.translated_language, chap.number_page_bookmarked, chap.is_downloaded, chap.is_bookmarked])?;

        Ok(())
    }

    fn bookmark_episode(&mut self, episode_to_bookmark: EpisodeToBookmark<'_>) -> rusqlite::Result<()> {
        self.create_anime_if_not_exists(AnimeInsert {
            id: episode_to_bookmark.anime_id,
            title: episode_to_bookmark.anime_title,
            img_url: episode_to_bookmark.anime_cover_url,
            provider: episode_to_bookmark.provider,
        })?;

        self.create_episode_if_not_exists(EpisodeToInsert {
            id: episode_to_bookmark.episode_id,
            title: episode_to_bookmark.episode_title,
            anime_id: episode_to_bookmark.anime_id,
            is_read: false,
            is_downloaded: false,
            is_bookmarked: true,
            number_page_bookmarked: episode_to_bookmark.page_number,
            translated_language: episode_to_bookmark.translated_language.as_iso_code(),
        })?;

        self.connection
            .execute("UPDATE episodes SET is_bookmarked = false WHERE anime_id = ?1", [episode_to_bookmark.anime_id])?;

        self.connection
            .execute("UPDATE episodes SET is_bookmarked = true, number_page_bookmarked = ?1 WHERE id = ?2", params![
                episode_to_bookmark.page_number,
                episode_to_bookmark.episode_id
            ])?;

        Ok(())
    }

    fn get_episode_bookmarked(&self, anime_id: &str) -> rusqlite::Result<Option<EpisodeBookmarked>> {
        let query = r"
        SELECT episodes.id, episodes.translated_language, episodes.number_page_bookmarked, animes.title, animes.id 

        FROM episodes INNER JOIN animes ON episodes.anime_id = animes.id

        WHERE anime_id = ?1 AND is_bookmarked = true
        ";

        self.connection
            .query_row(query, params![anime_id], |row| {
                let episode: EpisodeBookmarked = EpisodeBookmarked {
                    id: row.get(0)?,
                    translated_language: row.get(1)?,
                    number_page_bookmarked: row.get(2)?,
                    anime_title: row.get(3)?,
                    anime_id: row.get(4)?,
                };

                Ok(episode)
            })
            .optional()
    }

    fn get_history_type(&self, hist_type: AnimeHistoryType) -> rusqlite::Result<i32> {
        let history_type_id: i32 =
            self.connection
                .query_row("SELECT id FROM history_types where name = ?1", params![hist_type.to_string()], |row| row.get(0))?;
        Ok(history_type_id)
    }

    fn anime_is_plan_to_read(&self, anime_id: &str) -> rusqlite::Result<bool> {
        let history_type = self.get_history_type(AnimeHistoryType::PlanToRead)?;
        let is_already_plan_to_read: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT * FROM anime_history_union WHERE anime_id = ?1 AND type_id = ?2)",
            params![anime_id, history_type],
            |row| row.get(0),
        )?;

        Ok(is_already_plan_to_read)
    }

    /// check if a value exists in a table
    fn check_exists(&self, id: &str, table: Table) -> rusqlite::Result<bool> {
        let table = table.to_string();
        let exists: bool = self.connection.query_row(
            format!("SELECT EXISTS(SELECT id FROM {table} WHERE id = ?1) as row_exists").as_str(),
            rusqlite::params![id],
            |row| row.get(0),
        )?;
        Ok(exists)
    }

    fn anime_is_reading(&self, id: &str) -> rusqlite::Result<bool> {
        let history_type: i32 = self.connection.query_row(
            "SELECT id FROM history_types where name = ?1",
            params![AnimeHistoryType::ReadingHistory.to_string()],
            |row| row.get(0),
        )?;
        let exists: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT * FROM anime_history_union WHERE anime_id = ?1 AND type_id = ?2)",
            rusqlite::params![id, history_type],
            |row| row.get(0),
        )?;
        Ok(exists)
    }

    fn insert_anime_in_reading_history(&self, anime_id: &str) -> rusqlite::Result<()> {
        let reading_history: i32 = self.connection.query_row(
            "SELECT id FROM history_types where name = ?1",
            params![AnimeHistoryType::ReadingHistory.to_string()],
            |row| row.get(0),
        )?;

        self.connection
            .execute("INSERT INTO anime_history_union VALUES (?1, ?2)", (anime_id, reading_history))?;
        Ok(())
    }

    /// Insert a anime in the reading history type or update the `last_read` field
    fn update_or_insert_anime_in_most_recent_reading_history(&self, anime_id: &str) -> rusqlite::Result<()> {
        if !self.anime_is_reading(anime_id)? {
            self.insert_anime_in_reading_history(anime_id)?;
            Ok(())
        } else {
            let now = Utc::now().naive_utc();
            self.connection
                .execute("UPDATE animes SET last_read = ?1 WHERE id = ?2", params![now.to_string(), anime_id])?;
            Ok(())
        }
    }

    /// Marks a episode as downloaded and read.
    ///
    /// This method handles the complete flow for downloaded episodes:
    /// 1. Creates anime record if it doesn't exist
    /// 2. Adds episode to reading history
    /// 3. Marks episode as both downloaded and read
    ///
    /// Used when a user downloads a episode for offline reading.
    ///
    /// # Arguments
    ///
    /// * `episode` - Episode download information
    ///
    /// # Example
    ///
    /// ```rust
    /// # use crate::backend::database::SetEpisodeDownloaded;
    /// db.set_episode_downloaded(SetEpisodeDownloaded {
    ///     id: "episode_123",
    ///     title: "Episode 1",
    ///     anime_id: "anime_456",
    ///     anime_title: "One Piece",
    ///     img_url: Some("cover.jpg"),
    ///     provider: AnimeProviders::Fixture,
    /// })?;
    /// ```
    pub fn set_episode_downloaded(&self, episode: SetEpisodeDownloaded<'_>) -> rusqlite::Result<()> {
        if self.check_exists(episode.anime_id, Table::Animes)? {
            self.update_or_insert_anime_in_most_recent_reading_history(episode.anime_id)?;

            if self.check_exists(episode.id, Table::Episodes)? {
                self.connection
                    .execute("UPDATE episodes SET is_downloaded = ?1, is_read = ?2 WHERE id = ?3", params![
                        true, true, episode.id
                    ])?;
            } else {
                self.create_episode_if_not_exists(EpisodeToInsert {
                    id: episode.id,
                    title: episode.title,
                    anime_id: episode.anime_id,
                    is_read: true,
                    is_downloaded: true,
                    is_bookmarked: false,
                    number_page_bookmarked: None,
                    translated_language: "",
                })?;
            }

            Ok(())
        } else {
            self.create_anime_if_not_exists(AnimeInsert {
                id: episode.anime_id,
                title: episode.anime_title,
                img_url: episode.img_url,
                provider: episode.provider,
            })?;

            self.create_episode_if_not_exists(EpisodeToInsert {
                id: episode.id,
                title: episode.title,
                anime_id: episode.anime_id,
                is_read: true,
                is_downloaded: true,
                is_bookmarked: false,
                number_page_bookmarked: None,
                translated_language: "",
            })?;

            self.insert_anime_in_reading_history(episode.anime_id)?;

            Ok(())
        }
    }

    /// Records that a user has read a episode, adding it to reading history.
    ///
    /// This is the main method for tracking reading progress. It:
    /// 1. Creates anime and episode records if they don't exist
    /// 2. Adds anime to reading history (if not already there)
    /// 3. Marks the specific episode as read
    /// 4. Updates the anime's last_read timestamp
    ///
    /// If the episode is already marked as read, this method does nothing.
    ///
    /// # Arguments
    ///
    /// * `data` - Reading history data including anime and episode info
    ///
    /// # Example
    ///
    /// ```rust
    /// # use crate::backend::database::{AnimeReadingHistorySave, EpisodeToSaveHistory};
    /// db.save_history(AnimeReadingHistorySave {
    ///     id: "anime_123",
    ///     title: "Attack on Titan",
    ///     img_url: Some("cover.jpg"),
    ///     episode: EpisodeToSaveHistory {
    ///         id: "episode_456",
    ///         title: "The Final Episode",
    ///         translated_language: "en",
    ///     },
    ///     provider: AnimeProviders::Fixture,
    /// })?;
    /// ```
    pub fn save_history(&self, data: AnimeReadingHistorySave<'_>) -> rusqlite::Result<()> {
        if self.check_episode_is_already_reading(data.episode.id)? {
            return Ok(());
        }

        self.create_anime_if_not_exists(AnimeInsert {
            id: data.id,
            title: data.title,
            img_url: data.img_url,
            provider: data.provider,
        })?;

        self.create_episode_if_not_exists(EpisodeToInsert {
            id: data.episode.id,
            title: data.episode.title,
            anime_id: data.id,
            is_read: false,
            is_downloaded: false,
            is_bookmarked: false,
            translated_language: data.episode.translated_language,
            number_page_bookmarked: None,
        })?;

        self.update_or_insert_anime_in_most_recent_reading_history(data.id)?;

        self.connection
            .execute("UPDATE episodes SET is_read = true WHERE id = ?1", params![data.episode.id])?;
        Ok(())
    }

    /// Adds a anime to the "Plan to Read" list.
    ///
    /// This method allows users to bookmark anime they want to read later.
    /// If the anime is already in the plan to read list, this method does nothing.
    ///
    /// # Arguments
    ///
    /// * `anime` - Anime information to add to plan to read
    ///
    /// # Example
    ///
    /// ```rust
    /// # use crate::backend::database::AnimePlanToReadSave;
    /// db.save_plan_to_read(AnimePlanToReadSave {
    ///     id: "anime_789",
    ///     title: "Demon Slayer",
    ///     img_url: Some("cover.jpg"),
    ///     provider: AnimeProviders::Fixture,
    /// })?;
    /// ```
    pub fn save_plan_to_read(&self, anime: AnimePlanToReadSave<'_>) -> rusqlite::Result<()> {
        let history_type = self.get_history_type(AnimeHistoryType::PlanToRead)?;

        if !self.anime_is_plan_to_read(anime.id)? {
            if self.check_exists(anime.id, Table::Animes)? {
                self.connection
                    .execute("INSERT INTO anime_history_union VALUES (?1, ?2)", (anime.id, history_type))?;
                return Ok(());
            }

            self.create_anime_if_not_exists(AnimeInsert {
                id: anime.id,
                title: anime.title,
                img_url: anime.img_url,
                provider: anime.provider,
            })?;

            self.connection
                .execute("INSERT INTO anime_history_union VALUES (?1, ?2)", (anime.id, history_type))?;
        }
        Ok(())
    }

    /// Retrieves the read/download status of all episodes for a specific anime.
    ///
    /// Returns a list of all episodes associated with the anime, along with their
    /// current read and download status. Useful for displaying episode lists in the UI.
    ///
    /// # Arguments
    ///
    /// * `anime_id` - ID of the anime to get episode status for
    ///
    /// # Returns
    ///
    /// Vector of `AnimeReadingHistoryRetrieve` containing episode IDs and their status.
    ///
    /// # Example
    ///
    /// ```rust
    /// let episodes = db.get_episodes_history_status("anime_123")?;
    /// for episode in episodes {
    ///     println!(
    ///         "Episode {}: read={}, downloaded={}",
    ///         episode.id, episode.is_read, episode.is_downloaded
    ///     );
    /// }
    /// ```
    pub fn get_episodes_history_status(&self, anime_id: &str) -> rusqlite::Result<Vec<AnimeReadingHistoryRetrieve>> {
        let mut episode_ids: Vec<AnimeReadingHistoryRetrieve> = vec![];

        let mut result = self.connection
        .prepare("SELECT episodes.id, episodes.is_downloaded, episodes.is_read from episodes INNER JOIN animes ON animes.id = episodes.anime_id WHERE animes.id = ?1")?;

        let result_iter = result.query_map(params![anime_id], |row| {
            Ok(AnimeReadingHistoryRetrieve {
                id: row.get(0)?,
                is_downloaded: row.get(1)?,
                is_read: row.get(2)?,
            })
        })?;

        for episode_id in result_iter.flatten() {
            episode_ids.push(episode_id);
        }

        Ok(episode_ids)
    }

    fn get_total_animes_in_history(&self, history_type_id: i32, provider: AnimeProviders) -> rusqlite::Result<u32> {
        let total: u32 = self.connection.query_row(
            "
                SELECT COUNT(*) from animes
                INNER JOIN anime_history_union ON animes.id = anime_history_union.anime_id 
                WHERE anime_history_union.type_id = ?1 AND animes.anime_provider = ?2",
            params![history_type_id, provider.to_string()],
            |row| row.get(0),
        )?;

        Ok(total)
    }

    fn filter_anime_history_by_search_term(
        &self,
        search_term: SearchTerm,
        history_type_id: i32,
        current_page: u32,
        items_per_page: u32,
        offset: u32,
        provider: AnimeProviders,
    ) -> rusqlite::Result<AnimeHistoryResponse> {
        let search_term = search_term.get();
        let mut anime_history: Vec<AnimeHistory> = vec![];
        let total_animes_with_search: u32 = self.connection.query_row(
            "
                SELECT COUNT(*) from animes
                INNER JOIN anime_history_union ON animes.id = anime_history_union.anime_id 
                WHERE anime_history_union.type_id = ?1 AND LOWER(animes.title) LIKE '%' || ?2 || '%' AND animes.anime_provider = ?3",
            params![history_type_id, search_term, provider.to_string()],
            |row| row.get(0),
        )?;

        let mut get_statement_with_search_term = self.connection.prepare(
            "SELECT  animes.id, animes.title from animes 
                     INNER JOIN anime_history_union ON animes.id = anime_history_union.anime_id 
                     WHERE anime_history_union.type_id = ?1 AND LOWER(animes.title) LIKE '%' || ?2 || '%' AND animes.anime_provider = ?3
                     ORDER BY animes.last_read DESC
                     LIMIT ?4 OFFSET ?5",
        )?;
        let iter_animes = get_statement_with_search_term.query_map(
            params![history_type_id, search_term, provider.to_string(), items_per_page, offset],
            |row| {
                Ok(AnimeHistory {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    // img_url: row.get(2)?,
                })
            },
        )?;

        for anime in iter_animes {
            anime_history.push(anime?);
        }

        Ok(AnimeHistoryResponse {
            animes: anime_history,
            total_items: total_animes_with_search,
            page: current_page,
        })
    }

    /// Retrieves anime from reading history or plan to read list with pagination and search.
    ///
    /// This is the main method for fetching anime collections for display in the UI.
    /// Supports:
    /// - Pagination for large collections
    /// - Text search by anime title
    /// - Provider filtering (only show anime from specific sources)
    /// - Separate history types (ReadingHistory vs PlanToRead)
    ///
    /// Results are ordered by last_read timestamp (most recent first).
    ///
    /// # Arguments
    ///
    /// * `args` - Query parameters including page, search term, provider filter
    ///
    /// # Returns
    ///
    /// `AnimeHistoryResponse` containing:
    /// - `animes`: List of anime for the requested page
    /// - `page`: Current page number
    /// - `total_items`: Total count of matching anime (for pagination)
    ///
    /// # Example
    ///
    /// ```rust
    /// # use crate::backend::database::{GetHistoryArgs, AnimeHistoryType};
    /// # use anime_tui::SearchTerm;
    /// let history = db.get_history(GetHistoryArgs {
    ///     hist_type: AnimeHistoryType::ReadingHistory,
    ///     page: 1,
    ///     search: Some(SearchTerm::new("attack on titan")),
    ///     items_per_page: 20,
    ///     provider: AnimeProviders::Fixture,
    /// })?;
    ///
    /// println!("Found {} anime", history.total_items);
    /// for anime in history.animes {
    ///     println!("- {}", anime.title);
    /// }
    /// ```
    pub fn get_history(&self, args: GetHistoryArgs) -> rusqlite::Result<AnimeHistoryResponse> {
        let items_per_page = args.items_per_page;
        let offset = (args.page - 1) * items_per_page;

        let history_type_id: i32 = self.connection.query_row(
            "SELECT id from history_types WHERE name = ?1",
            params![args.hist_type.to_string()],
            |row| row.get(0),
        )?;

        if let Some(search_term) = args.search {
            return self.filter_anime_history_by_search_term(
                search_term,
                history_type_id,
                args.page,
                items_per_page,
                offset,
                args.provider,
            );
        }

        let total_animes: u32 = self.get_total_animes_in_history(history_type_id, args.provider)?;

        let mut get_statement = self.connection.prepare(
            "SELECT  animes.id, animes.title from animes 
                     INNER JOIN anime_history_union ON animes.id = anime_history_union.anime_id 
                     WHERE anime_history_union.type_id = ?1 AND animes.anime_provider = ?2
                     ORDER BY animes.last_read DESC
                     LIMIT ?3 OFFSET ?4",
        )?;

        let mut anime_history: Vec<AnimeHistory> = vec![];

        let iter_animes =
            get_statement.query_map(params![history_type_id, args.provider.to_string(), items_per_page, offset], |row| {
                Ok(AnimeHistory {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    // img_url: row.get(2)?,
                })
            })?;

        for anime in iter_animes {
            anime_history.push(anime?);
        }

        Ok(AnimeHistoryResponse {
            animes: anime_history,
            total_items: total_animes,
            page: args.page,
        })
    }

    /// Removes a specific anime from all history lists.
    ///
    /// This removes the anime from both reading history and plan to read lists,
    /// but does not delete the anime or episode records themselves.
    ///
    /// # Arguments
    ///
    /// * `anime_id` - ID of anime to remove from history
    ///
    /// # Example
    ///
    /// ```rust
    /// // Remove anime from user's history lists
    /// db.remove_from_history("anime_123")?;
    /// ```
    pub fn remove_from_history(&self, anime_id: &str, hist_type: AnimeHistoryType) -> rusqlite::Result<()> {
        let hist_type_id = self.get_history_type(hist_type)?;

        self.connection.execute(
            "DELETE FROM anime_history_union WHERE anime_history_union.anime_id = ?1 AND anime_history_union.type_id = ?2",
            params![anime_id, hist_type_id],
        )?;

        Ok(())
    }

    /// Removes all anime of a specific provider from a specific history type.
    ///
    /// This is a bulk operation to clear entire sections of a user's library.
    /// For example, removing all AnimeDx anime from reading history while
    /// leaving plan to read and other providers untouched.
    ///
    /// # Arguments
    ///
    /// * `hist_type` - Which history list to clear (ReadingHistory or PlanToRead)
    /// * `provider` - Which anime provider to remove (Animedx, Weebcentral, etc.)
    ///
    /// # Example
    ///
    /// ```rust
    /// // Clear all AnimeDx anime from reading history
    /// db.remove_all_from_history(AnimeHistoryType::ReadingHistory, AnimeProviders::Fixture)?;
    /// ```
    pub fn remove_all_from_history(&self, hist_type: AnimeHistoryType, provider: AnimeProviders) -> rusqlite::Result<()> {
        let history_type_id = self.get_history_type(hist_type)?;

        let get_ids_anime_to_delete_statement = r#"SELECT animes.id from animes 
                     INNER JOIN anime_history_union ON animes.id = anime_history_union.anime_id 
                     WHERE anime_history_union.type_id = ?1 AND animes.anime_provider = ?2
            "#;

        let delete_statement = format!(
            "DELETE FROM anime_history_union WHERE anime_history_union.anime_id IN ({get_ids_anime_to_delete_statement}) AND anime_history_union.type_id = ?3"
        );

        self.connection
            .execute(&delete_statement, params![history_type_id, provider.to_string(), history_type_id])?;

        Ok(())
    }
}

#[derive(Default, Debug, Clone)]
pub struct EpisodeToInsert<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub anime_id: &'a str,
    pub is_read: bool,
    pub is_downloaded: bool,
    pub is_bookmarked: bool,
    pub translated_language: &'a str,
    pub number_page_bookmarked: Option<u32>,
}

/// Information needed to save a episode bookmark.
///
/// Bookmarks allow users to save their exact reading position within a episode,
/// including the specific page number. Only one bookmark per anime is allowed -
/// setting a new bookmark automatically removes any previous bookmark for that anime.
#[derive(Default, Debug)]
pub struct EpisodeToBookmark<'a> {
    pub episode_id: &'a str,
    pub anime_id: &'a str,
    pub episode_title: &'a str,
    pub anime_title: &'a str,
    pub anime_cover_url: Option<&'a str>,
    pub translated_language: Languages,
    pub page_number: Option<u32>,
    pub provider: AnimeProviders,
}

/// Trait for types that can create episode bookmarks.
///
/// Implementing this trait allows a type to save user bookmarks, which track
/// the exact page where a user stopped reading within a episode.
pub trait Bookmark {
    /// Creates or updates a bookmark for the specified episode.
    ///
    /// If a bookmark already exists for this anime, it will be replaced.
    /// Only one bookmark per anime is allowed at a time.
    ///
    /// # Arguments
    ///
    /// * `episode_to_bookmark` - Complete bookmark information
    ///
    /// # Errors
    ///
    /// Returns an error if the database operation fails.
    fn bookmark(&mut self, episode_to_bookmark: EpisodeToBookmark<'_>) -> Result<(), Box<dyn std::error::Error>>;
}

/// A retrieved bookmark containing the user's saved reading position.
///
/// This represents a bookmark that was previously saved and is now being
/// retrieved from the database. Contains all the information needed to
/// resume reading at the exact position where the user left off.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpisodeBookmarked {
    pub id: String,
    pub translated_language: Option<String>,
    pub number_page_bookmarked: Option<u32>,
    pub anime_title: String,
    pub anime_id: String,
}

/// Trait for types that can retrieve saved bookmarks.
///
/// Implementing this trait allows a type to fetch previously saved bookmarks,
/// enabling users to resume reading exactly where they left off.
pub trait RetrieveBookmark {
    /// Gets the current bookmark for a specific anime.
    ///
    /// Since only one bookmark per anime is allowed, this returns the single
    /// active bookmark if one exists.
    ///
    /// # Arguments
    ///
    /// * `anime_id` - ID of the anime to get the bookmark for
    ///
    /// # Returns
    ///
    /// - `Ok(Some(bookmark))` if a bookmark exists
    /// - `Ok(None)` if no bookmark is set for this anime
    /// - `Err(...)` if the database operation fails
    ///
    /// # Example
    ///
    /// ```rust
    /// # let db = setup_test_db();
    /// if let Some(bookmark) = db.get_bookmarked("anime_123")? {
    ///     println!("Resume reading at page {}", bookmark.number_page_bookmarked.unwrap_or(1));
    /// }
    /// ```
    fn get_bookmarked(&self, anime_id: &str) -> Result<Option<EpisodeBookmarked>, Box<dyn std::error::Error>>;
}

impl<'a> Bookmark for Database<'a> {
    /// Creates or updates a bookmark for the specified episode.
    ///
    /// This implementation handles the complete bookmark workflow:
    /// 1. Creates anime record if it doesn't exist
    /// 2. Creates episode record if it doesn't exist
    /// 3. Removes any existing bookmark for this anime (only one bookmark per anime allowed)
    /// 4. Sets the new bookmark with the specified page number
    ///
    /// Bookmarks are used to save the exact page where a user stopped reading,
    /// allowing them to resume exactly where they left off.
    ///
    /// # Arguments
    ///
    /// * `episode_to_bookmark` - Complete bookmark information including anime, episode, and page number
    ///
    /// # Errors
    ///
    /// Returns an error if any database operation fails (insert, update, etc.)
    ///
    /// # Example
    ///
    /// ```rust
    /// # use crate::backend::database::{Database, EpisodeToBookmark};
    /// # use crate::backend::anime_provider::{AnimeProviders, Languages};
    /// # let mut db = setup_test_db();
    /// let bookmark_data = EpisodeToBookmark {
    ///     episode_id: "episode_123",
    ///     anime_id: "anime_456",
    ///     episode_title: "Episode 1",
    ///     anime_title: "One Piece",
    ///     anime_cover_url: Some("cover.jpg"),
    ///     translated_language: Languages::English,
    ///     page_number: Some(15), // User stopped at page 15
    ///     provider: AnimeProviders::Fixture,
    /// };
    ///
    /// db.bookmark(bookmark_data)?;
    /// ```
    fn bookmark(&mut self, episode_to_bookmark: EpisodeToBookmark<'_>) -> Result<(), Box<dyn std::error::Error>> {
        Ok(self.bookmark_episode(episode_to_bookmark)?)
    }
}

impl<'a> RetrieveBookmark for Database<'a> {
    /// Retrieves the current bookmark for a specific anime.
    ///
    /// This implementation queries the database to find the active bookmark for the given anime.
    /// Since only one bookmark per anime is allowed, this returns the single bookmark if it exists.
    ///
    /// The bookmark contains all information needed to resume reading:
    /// - Episode ID and title
    /// - Anime ID and title
    /// - Translated language
    /// - Exact page number where reading stopped
    ///
    /// # Arguments
    ///
    /// * `anime_id` - ID of the anime to get the bookmark for
    ///
    /// # Returns
    ///
    /// - `Ok(Some(bookmark))` if a bookmark exists for this anime
    /// - `Ok(None)` if no bookmark is set for this anime
    /// - `Err(...)` if the database query fails
    ///
    /// # Example
    ///
    /// ```rust
    /// # use crate::backend::database::Database;
    /// # let db = setup_test_db();
    /// match db.get_bookmarked("anime_456")? {
    ///     Some(bookmark) => {
    ///         println!(
    ///             "Resume reading '{}' at episode '{}', page {}",
    ///             bookmark.anime_title,
    ///             bookmark.id,
    ///             bookmark.number_page_bookmarked.unwrap_or(1)
    ///         );
    ///     },
    ///     None => {
    ///         println!("No bookmark found for this anime");
    ///     },
    /// }
    /// ```
    fn get_bookmarked(&self, anime_id: &str) -> Result<Option<EpisodeBookmarked>, Box<dyn std::error::Error>> {
        Ok(self.get_episode_bookmarked(anime_id)?)
    }
}

#[cfg(test)]
mod test {

    use std::error::Error;

    use pretty_assertions::assert_eq;
    use rusqlite::Result;
    use strum::IntoEnumIterator;
    use uuid::Uuid;

    use super::*;

    fn check_tables_exist(connection: &Connection) -> Result<()> {
        for table in Table::iter() {
            connection.query_row(
                format!("SELECT name FROM sqlite_master WHERE type='table' AND name='{table}'").as_str(),
                [],
                |row| row.get::<_, String>(0),
            )?;
        }

        let amount_types: i32 =
            connection.query_row(format!("SELECT COUNT(*) from {}", Table::HistoryTypes).as_str(), [], |row| row.get(0))?;

        assert!(amount_types > 0, "there should be history types");

        Ok(())
    }

    struct GetEpisodes {
        id: String,
        title: String,
        anime_id: String,
        is_read: bool,
        is_downloaded: bool,
    }

    fn get_all_episodes(conn: &Connection) -> Result<Vec<GetEpisodes>> {
        let mut statement = conn.prepare(format!("SELECT * FROM {}", Table::Episodes).as_str())?;

        let mut episodes: Vec<GetEpisodes> = vec![];

        let episode_rows = statement.query_map(params![], |row| {
            Ok(GetEpisodes {
                id: row.get(0)?,
                title: row.get(1)?,
                anime_id: row.get(2)?,
                is_read: row.get(3)?,
                is_downloaded: row.get(4)?,
            })
        })?;

        for episode in episode_rows {
            episodes.push(episode?);
        }

        Ok(episodes)
    }

    #[test]
    fn database_is_initialized() -> Result<()> {
        let connection = Connection::open_in_memory()?;

        let database = Database::new(&connection);

        database.setup().expect("could not setup the database");

        check_tables_exist(&connection)?;

        Ok(())
    }

    #[test]
    fn insert_anime_and_episode() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_id = Uuid::new_v4().to_string();

        let episode_id = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.create_episode_if_not_exists(EpisodeToInsert {
            id: &episode_id,
            title: "some_title",
            anime_id: &anime_id,
            is_read: true,
            is_downloaded: false,
            is_bookmarked: false,
            number_page_bookmarked: None,
            translated_language: "en",
        })?;

        Ok(())
    }

    #[test]
    fn check_episode_is_already_reading() -> Result<()> {
        let conn = Connection::open_in_memory()?;

        let database = Database::new(&conn);

        database.setup()?;

        let anime_id = Uuid::new_v4().to_string();

        let episode_id_not_read = Uuid::new_v4().to_string();
        let episode_id_is_read = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        conn.execute("INSERT INTO episodes(id, title, anime_id) VALUES(?1, ?2, ?3)", params![
            episode_id_not_read.clone(),
            "some_title",
            anime_id.clone(),
        ])?;

        conn.execute("INSERT INTO episodes(id, is_read, title, anime_id) VALUES(?1, ?2, ?3, ?4)", params![
            episode_id_is_read.clone(),
            true,
            "some_title",
            anime_id,
        ])?;

        let non_existent = database.check_episode_is_already_reading("non_existent")?;
        let is_already_reading = database.check_episode_is_already_reading(&episode_id_is_read)?;
        let not_reading = database.check_episode_is_already_reading(&episode_id_not_read)?;

        assert!(is_already_reading);
        assert!(!non_existent);
        assert!(!not_reading);

        Ok(())
    }

    #[test]
    fn save_anime_plan_to_read_which_does_not_exist() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;
        let anime_id = Uuid::new_v4().to_string();

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let anime_was_saved = database.check_exists(&anime_id, Table::Animes)?;

        assert!(anime_was_saved, "anime should have been saved");

        let anime_is_plan_to_read = database.anime_is_plan_to_read(&anime_id)?;

        assert!(anime_is_plan_to_read, "the anime was not plan to read");

        Ok(())
    }

    #[test]
    fn save_already_existing_anime_plan_to_read() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;
        let anime_id = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let anime_should_not_be_plan_to_read = database.anime_is_plan_to_read(&anime_id)?;

        assert!(!anime_should_not_be_plan_to_read);

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let anime_should_be_plan_to_read = database.anime_is_plan_to_read(&anime_id)?;

        assert!(anime_should_be_plan_to_read);

        Ok(())
    }

    // Both anime and episode are not in the database
    #[test]
    fn save_anime_reading_status_which_does_not_exist() -> Result<()> {
        let connection = Connection::open_in_memory()?;

        let database = Database::new(&connection);

        database.setup()?;

        let anime_id = Uuid::new_v4().to_string();
        let episode_id = Uuid::new_v4().to_string();

        database.save_history(AnimeReadingHistorySave {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            episode: EpisodeToSaveHistory {
                id: &episode_id,
                ..Default::default()
            },
            provider: AnimeProviders::Fixture,
        })?;

        let anime_was_created = database.check_exists(&anime_id, Table::Animes)?;
        let episode_was_created = database.check_exists(&episode_id, Table::Episodes)?;

        assert!(anime_was_created);

        assert!(episode_was_created);

        Ok(())
    }

    // anime is already in database, episode isnt
    #[test]
    fn save_anime_reading_status_which_already_exists() -> Result<()> {
        let connection = Connection::open_in_memory()?;

        let database = Database::new(&connection);

        database.setup()?;

        let anime_id = Uuid::new_v4().to_string();
        let episode_id = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id,
            title: "some_title",
            img_url: None,

            provider: AnimeProviders::Fixture,
        })?;

        database.save_history(AnimeReadingHistorySave {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            episode: EpisodeToSaveHistory {
                id: &episode_id,
                ..Default::default()
            },

            provider: AnimeProviders::Fixture,
        })?;

        let episodes = get_all_episodes(&connection)?;

        let saved_episode = episodes
            .iter()
            .find(|chap| chap.id == episode_id)
            .expect("no episode was saved as being read");

        assert!(saved_episode.is_read);

        Ok(())
    }

    #[test]
    fn save_anime_reading_both_anime_and_episode_exist_and_episode_is_already_reading() -> Result<()> {
        let connection = Database::get_connection()?;

        let database = Database::new(&connection);
        database.setup()?;
        let anime_id = Uuid::new_v4().to_string();
        let episode_id = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let episode_which_is_already_reading = EpisodeToInsert {
            id: &episode_id,
            title: "some_title",
            anime_id: &anime_id,
            is_read: true,
            is_downloaded: true,
            is_bookmarked: false,
            number_page_bookmarked: None,
            translated_language: "en",
        };

        database.create_episode_if_not_exists(episode_which_is_already_reading.clone())?;

        database
            .save_history(AnimeReadingHistorySave {
                id: &anime_id,
                title: episode_which_is_already_reading.title,
                img_url: None,
                episode: EpisodeToSaveHistory {
                    id: &episode_id,
                    ..Default::default()
                },
                provider: AnimeProviders::Fixture,
            })
            .expect("could not save episode history");

        let episodes = get_all_episodes(&connection)?;

        let saved_episode = episodes
            .iter()
            .find(|chap| chap.id == episode_id)
            .expect("no episode was saved as being read");

        // saving reading status should not have overwritten its donwload status
        assert!(saved_episode.is_downloaded);
        assert!(saved_episode.is_read);

        Ok(())
    }

    #[test]
    fn get_episodes_which_have_reading_status() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_id = Uuid::new_v4().to_string();
        let episode_id_not_read = Uuid::new_v4().to_string();
        let episode_id_read = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id,
            title: "some_anime",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.create_episode_if_not_exists(EpisodeToInsert {
            id: &episode_id_not_read,
            title: "some_episode",
            anime_id: &anime_id,
            is_read: false,
            is_downloaded: false,
            ..Default::default()
        })?;

        database.create_episode_if_not_exists(EpisodeToInsert {
            id: &episode_id_read,
            title: "some_episode",
            anime_id: &anime_id,
            is_read: true,
            is_downloaded: false,
            ..Default::default()
        })?;

        let episodes = database.get_episodes_history_status(&anime_id)?;

        assert!(!episodes.is_empty());

        let mut episodes = episodes.into_iter();

        let first_episode = episodes.next().unwrap();

        assert_eq!(episode_id_not_read, first_episode.id);
        assert!(!first_episode.is_read);

        let second_episode = episodes.next().unwrap();

        assert_eq!(episode_id_read, second_episode.id);
        assert!(second_episode.is_read);

        Ok(())
    }

    #[test]
    fn get_anime_history_reading_with_no_search_term() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_is_in_reading_history_id = Uuid::new_v4().to_string();
        let anime_not_in_reading_history_id = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_is_in_reading_history_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_is_in_reading_history_id)?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_not_in_reading_history_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let history = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 100,
            provider: AnimeProviders::Fixture,
        })?;

        assert!(history.total_items > 0);

        assert!(history.animes.iter().any(|anime| anime.id == anime_is_in_reading_history_id));

        assert!(!history.animes.iter().any(|anime| anime.id == anime_not_in_reading_history_id));

        Ok(())
    }

    #[test]
    #[ignore]
    fn get_anime_history_reading_of_provider() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_id_mangadex = Uuid::new_v4().to_string();
        let anime_id_weebcentral = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_weebcentral,
            title: "of Weebcentral",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_weebcentral)?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_mangadex,
            title: "of mangadex",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex)?;

        // No search term
        let history = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 100,
            provider: AnimeProviders::Fixture,
        })?;

        // There are 2 animes but of Weebcentral there is only one
        assert_eq!(1, history.total_items);

        assert!(!history.animes.iter().any(|anime| anime.id == anime_id_mangadex));

        assert!(history.animes.iter().any(|anime| anime.id == anime_id_weebcentral));

        let history = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: SearchTerm::trimmed_lowercased("Weebcentral"),
            items_per_page: 100,
            provider: AnimeProviders::Fixture,
        })?;

        // Should be 0 because it is requesting animes from mangadex
        assert_eq!(0, history.total_items);

        assert!(!history.animes.iter().any(|anime| anime.id == anime_id_mangadex));
        assert!(!history.animes.iter().any(|anime| anime.id == anime_id_weebcentral));

        Ok(())
    }

    #[test]
    fn get_anime_history_reading_with_search_term() -> Result<()> {
        let connection = Database::get_connection()?;

        let database = Database::new(&connection);
        database.setup()?;
        let anime_id_filtered_out = Uuid::new_v4().to_string();
        let anime_id_included_in_search = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_filtered_out,
            title: "filtered_out",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_filtered_out)?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_included_in_search,
            title: "included",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_included_in_search)?;

        let history = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: SearchTerm::trimmed_lowercased("Included"),
            items_per_page: 100,
            provider: AnimeProviders::Fixture,
        })?;

        assert!(history.total_items > 0);

        assert!(!history.animes.iter().any(|anime| anime.id == anime_id_filtered_out));
        assert!(history.animes.iter().any(|anime| anime.id == anime_id_included_in_search));

        Ok(())
    }

    #[test]
    fn get_anime_planned_to_read_with_search_term() -> Result<()> {
        let connection = Database::get_connection()?;

        let database = Database::new(&connection);
        database.setup()?;
        let anime_id_filtered_out = Uuid::new_v4().to_string();
        let anime_id_included_in_search = Uuid::new_v4().to_string();

        let anime_filtered_out = AnimePlanToReadSave {
            id: &anime_id_filtered_out,
            title: "filtered_out",
            img_url: None,
            provider: AnimeProviders::Fixture,
        };

        let anime_included = AnimePlanToReadSave {
            id: &anime_id_included_in_search,
            title: "included",
            img_url: None,
            provider: AnimeProviders::Fixture,
        };

        database.save_plan_to_read(anime_filtered_out)?;

        database.save_plan_to_read(anime_included)?;

        let history = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::PlanToRead,
            page: 1,
            search: SearchTerm::trimmed_lowercased("Included"),
            items_per_page: 100,
            provider: AnimeProviders::Fixture,
        })?;

        assert!(history.total_items > 0);

        assert!(!history.animes.iter().any(|anime| anime.id == anime_id_filtered_out));
        assert!(history.animes.iter().any(|anime| anime.id == anime_id_included_in_search));

        Ok(())
    }

    #[test]
    fn get_anime_planned_to_read() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_id_1 = Uuid::new_v4().to_string();
        let anime_id_2 = Uuid::new_v4().to_string();

        let anime_1 = AnimePlanToReadSave {
            id: &anime_id_1,
            title: "anime_1",
            img_url: None,
            provider: AnimeProviders::Fixture,
        };

        let anime_2 = AnimePlanToReadSave {
            id: &anime_id_2,
            title: "anime_2",
            img_url: None,
            provider: AnimeProviders::Fixture,
        };

        database.save_plan_to_read(anime_1)?;

        database.save_plan_to_read(anime_2)?;

        let history = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::PlanToRead,
            page: 1,
            search: None,
            items_per_page: 100,
            provider: AnimeProviders::Fixture,
        })?;

        assert!(history.total_items > 0);

        assert!(history.animes.iter().any(|anime| anime.id == anime_id_1));
        assert!(history.animes.iter().any(|anime| anime.id == anime_id_2));

        Ok(())
    }

    // Test the case when a anime is not in the database and a episodes is not in the database
    // either
    #[test]
    fn save_episode_download_status_anime_doesnt_exist_and_episode_doesnt_exist() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let episode_id = Uuid::new_v4().to_string();
        let anime_id = Uuid::new_v4().to_string();

        database.set_episode_downloaded(SetEpisodeDownloaded {
            id: &episode_id,
            title: "some_title",
            anime_id: &anime_id,
            anime_title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        assert!(database.check_exists(&anime_id, Table::Animes)?);

        let episodes = get_all_episodes(&connection)?;

        let episode_downloaded = episodes
            .iter()
            .find(|chap| chap.id == episode_id)
            .expect("episode downloaded was nost found");

        assert!(episode_downloaded.is_read);
        assert!(episode_downloaded.is_downloaded);

        Ok(())
    }

    // Test the case when both anime and episode already exist in database
    #[test]
    fn save_episode_download_status_anime_and_episode_exists() -> Result<()> {
        let connection = Database::get_connection()?;

        let database = Database::new(&connection);
        database.setup()?;
        let episode_id_exist_in_database = Uuid::new_v4().to_string();
        let anime_id_exist_in_database = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_exist_in_database,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.create_episode_if_not_exists(EpisodeToInsert {
            id: &episode_id_exist_in_database,
            title: "some_title",
            anime_id: &anime_id_exist_in_database,
            is_read: false,
            is_downloaded: false,
            ..Default::default()
        })?;

        database.set_episode_downloaded(SetEpisodeDownloaded {
            id: &episode_id_exist_in_database,
            title: "some_title",
            anime_id: &anime_id_exist_in_database,
            anime_title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let episodes = get_all_episodes(&connection)?;

        let episode_downloaded = episodes
            .iter()
            .find(|chap| chap.id == episode_id_exist_in_database)
            .expect("episode downloaded was nost found");

        assert!(episode_downloaded.is_read);
        assert!(episode_downloaded.is_downloaded);

        Ok(())
    }

    #[test]
    fn save_episode_download_status_anime_exist_and_episode_doesnt_exist() -> Result<()> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let episode_id = Uuid::new_v4().to_string();
        let anime_id = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.set_episode_downloaded(SetEpisodeDownloaded {
            id: &episode_id,
            title: "some_title",
            anime_id: &anime_id,
            anime_title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let episodes = get_all_episodes(&connection)?;

        let episode_downloaded = episodes
            .iter()
            .find(|chap| chap.id == episode_id)
            .expect("episode downloaded was nost found");

        assert!(episode_downloaded.is_read);
        assert!(episode_downloaded.is_downloaded);

        Ok(())
    }

    #[test]
    fn database_bookmarks_episode() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        let mut database = Database::new(&connection);

        database.setup()?;

        let episode_id = Uuid::new_v4().to_string();
        let anime_id = Uuid::new_v4().to_string();

        connection.execute("INSERT INTO animes(id, title) VALUES(?1,?2)", params![anime_id.clone(), "some_title"])?;

        connection.execute("INSERT INTO episodes(id, title, anime_id) VALUES(?1,?2,?3)", params![
            episode_id.clone(),
            "some_title",
            anime_id
        ])?;

        let episode_to_bookmark1: EpisodeToBookmark = EpisodeToBookmark {
            episode_id: &episode_id,
            anime_id: &anime_id,
            page_number: Some(3),
            ..Default::default()
        };

        database.bookmark(episode_to_bookmark1).expect("failed to bookmark episode");

        let was_bookmarked: bool =
            connection.query_row("SELECT is_bookmarked FROM episodes WHERE id = ?1", params![episode_id], |row| row.get(0))?;

        let page_set: Option<u32> =
            connection
                .query_row("SELECT number_page_bookmarked FROM episodes WHERE id = ?1", params![episode_id], |row| row.get(0))?;

        assert!(was_bookmarked);
        assert_eq!(page_set.expect("should not be null"), 3);

        let episode_to_bookmark1: EpisodeToBookmark = EpisodeToBookmark {
            episode_id: &episode_id,
            anime_id: &anime_id,
            page_number: None,
            ..Default::default()
        };

        database.bookmark(episode_to_bookmark1).expect("failed to bookmark episode");

        let page_set_to_none: Option<u32> =
            connection
                .query_row("SELECT number_page_bookmarked FROM episodes WHERE id = ?1", params![episode_id], |row| row.get(0))?;

        assert!(page_set_to_none.is_none());
        Ok(())
    }

    #[test]
    fn database_only_bookmarks_one_episode_at_a_time_per_anime() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        let mut database = Database::new(&connection);

        database.setup()?;

        let episode_id = Uuid::new_v4().to_string();
        let episode_id_2 = Uuid::new_v4().to_string();
        let episode_id_should_stay_bookmarked = Uuid::new_v4().to_string();
        let anime_id = Uuid::new_v4().to_string();
        let anime_id_2 = Uuid::new_v4().to_string();

        connection.execute("INSERT INTO animes(id, title) VALUES(?1,?2)", params![anime_id.clone(), "some_title"])?;
        connection.execute("INSERT INTO animes(id, title) VALUES(?1,?2)", params![anime_id_2.clone(), "some_title2"])?;

        connection.execute("INSERT INTO episodes(id, title, anime_id) VALUES(?1,?2,?3)", params![
            episode_id.clone(),
            "some_title",
            anime_id
        ])?;

        connection.execute("INSERT INTO episodes(id, title, anime_id) VALUES(?1,?2,?3)", params![
            episode_id_2.clone(),
            "some_title",
            anime_id
        ])?;

        connection.execute("INSERT INTO episodes(id, title, anime_id) VALUES(?1,?2,?3)", params![
            episode_id_should_stay_bookmarked.clone(),
            "some_title",
            anime_id_2
        ])?;

        let episode_to_bookmark1: EpisodeToBookmark = EpisodeToBookmark {
            episode_id: &episode_id,
            anime_id: &anime_id,
            page_number: None,
            ..Default::default()
        };

        database.bookmark_episode(episode_to_bookmark1).expect("failed to bookmark episode1");

        let episode_to_bookmark_should_stay_bookmarked: EpisodeToBookmark = EpisodeToBookmark {
            episode_id: &episode_id_should_stay_bookmarked,
            anime_id: &anime_id_2,
            page_number: None,
            ..Default::default()
        };

        database
            .bookmark_episode(episode_to_bookmark_should_stay_bookmarked)
            .expect("failed to bookmark episode_id_should_stay_bookmarked");

        let episode_to_bookmark2 = EpisodeToBookmark {
            episode_id: &episode_id_2,
            anime_id: &anime_id,
            page_number: None,
            ..Default::default()
        };

        database.bookmark_episode(episode_to_bookmark2).expect("failed to bookmark episode2");

        let was_bookmarked_1: bool =
            connection.query_row("SELECT is_bookmarked FROM episodes WHERE id = ?1", params![episode_id], |row| row.get(0))?;

        let was_bookmarked_2: bool =
            connection.query_row("SELECT is_bookmarked FROM episodes WHERE id = ?1", params![episode_id_2], |row| row.get(0))?;

        let should_stay_bookmarked: bool = connection.query_row(
            "SELECT is_bookmarked FROM episodes WHERE id = ?1",
            params![episode_id_should_stay_bookmarked],
            |row| row.get(0),
        )?;

        assert!(!was_bookmarked_1);
        assert!(was_bookmarked_2);
        assert!(should_stay_bookmarked);

        Ok(())
    }

    #[test]
    fn it_inserts_anime_and_episode_if_it_does_not_exists() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        let database = Database::new(&connection);

        database.setup()?;

        let id_anime = Uuid::new_v4().to_string();
        let episode_id = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &id_anime,
            title: "some_title",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let id_was_created: String = connection
            .query_row("SELECT id from animes WHERE id = ?1", params![id_anime], |row| row.get(0))
            .expect("anime was not created");

        assert_eq!(id_was_created, id_anime);

        database
            .create_anime_if_not_exists(AnimeInsert {
                id: &id_anime,
                title: "some_title",
                img_url: None,
                provider: AnimeProviders::Fixture,
            })
            .expect("should not try to create already existing anime");

        database
            .create_episode_if_not_exists(EpisodeToInsert {
                id: &episode_id,
                title: "some_title",
                anime_id: &id_anime,
                ..Default::default()
            })
            .expect("should create episode");

        let id_episode_was_created: String = connection
            .query_row("SELECT id from episodes WHERE id = ?1", params![episode_id], |row| row.get(0))
            .expect("episode was not created");

        assert_eq!(episode_id, id_episode_was_created);

        database
            .create_episode_if_not_exists(EpisodeToInsert {
                id: &episode_id,
                title: "some_title",
                anime_id: &id_anime,
                ..Default::default()
            })
            .expect("should try to create episode already existing");

        Ok(())
    }

    #[test]
    fn it_bookmarks_episode_if_it_does_not_exits_in_database() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        let mut database = Database::new(&connection);

        database.setup()?;

        let episode_id = Uuid::new_v4().to_string();
        let anime_id = Uuid::new_v4().to_string();

        let episode_to_bookmark = EpisodeToBookmark {
            episode_id: &episode_id,
            anime_id: &anime_id,
            page_number: None,
            ..Default::default()
        };

        database.bookmark_episode(episode_to_bookmark).expect("failed to bookmark episode");

        let was_bookmarked: bool = connection
            .query_row("SELECT is_bookmarked FROM episodes WHERE id = ?1", params![episode_id], |row| row.get(0))
            .expect("episode was not created");

        assert!(was_bookmarked);

        Ok(())
    }

    #[test]
    fn database_gets_episode_bookmarked() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        let database = Database::new(&connection);

        database.setup()?;

        let episode_id = Uuid::new_v4().to_string();
        let anime_id = Uuid::new_v4().to_string();

        connection.execute("INSERT INTO animes(id, title) VALUES(?1, ?2)", params![anime_id.clone(), "some_title"])?;

        connection.execute("INSERT INTO episodes(id, title, anime_id) VALUES(?1,?2,?3)", params![
            episode_id.clone(),
            "some_title",
            anime_id
        ])?;

        let expected: EpisodeBookmarked = EpisodeBookmarked {
            id: "bookmarked".to_string(),
            translated_language: Some("en".to_string()),
            number_page_bookmarked: Some(2),
            anime_id: anime_id.clone(),
            anime_title: "some_title".to_string(),
        };

        connection.execute(
            "INSERT INTO episodes(id, title, anime_id, translated_language, number_page_bookmarked, is_bookmarked) VALUES(?1,?2,?3,?4,?5,?6)",
            params![expected.id, "some_title", anime_id, expected.translated_language, expected.number_page_bookmarked, true],
        )?;

        let result = database.get_bookmarked(&anime_id).expect("should be ok").expect("should not be none");

        assert_eq!(expected, result);

        Ok(())
    }

    #[test]
    fn it_deletes_a_anime_from_reading_history() -> Result<(), Box<dyn Error>> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_id_mangadex = Uuid::new_v4().to_string();
        let anime_id_mangadex2 = Uuid::new_v4().to_string();

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_mangadex,
            title: "of mangadex 1",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex)?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_mangadex2,
            title: "of mangadex 2",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex2)?;

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* at this point 2 animes must be stored in reading history */
        assert_eq!(expected.animes.len(), 2);

        database.remove_from_history(&anime_id_mangadex, AnimeHistoryType::ReadingHistory)?;

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* now only one should exist */
        assert_eq!(expected.animes.len(), 1);

        Ok(())
    }

    #[test]
    fn it_deletes_a_anime_from_plan_to_read() -> Result<(), Box<dyn Error>> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_id_mangadex = Uuid::new_v4().to_string();
        let anime_id_mangadex2 = Uuid::new_v4().to_string();

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id_mangadex,
            title: "of mangadex 1",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex)?;

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id_mangadex2,
            title: "of mangadex 2",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex2)?;

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::PlanToRead,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* at this point 2 animes must be stored in reading history */
        assert_eq!(expected.animes.len(), 2);

        database.remove_from_history(&anime_id_mangadex, AnimeHistoryType::PlanToRead)?;

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::PlanToRead,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* now only one should exist */
        assert_eq!(expected.animes.len(), 1);

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* the reading history should be ketp the same */
        assert_eq!(expected.animes.len(), 2);

        Ok(())
    }

    #[test]
    #[ignore]
    fn it_delets_all_animes_from_history() -> Result<(), Box<dyn Error>> {
        let connection = Database::get_connection()?;
        let database = Database::new(&connection);
        database.setup()?;

        let anime_id_mangadex = Uuid::new_v4().to_string();
        let anime_id_mangadex2 = Uuid::new_v4().to_string();
        let anime_id_mangadex3 = Uuid::new_v4().to_string();

        let anime_id_plan_to_read = Uuid::new_v4().to_string();
        let anime_id_plan_to_read2 = Uuid::new_v4().to_string();

        let anime_id_weeb_central = Uuid::new_v4().to_string();
        let anime_id_weeb_centra2 = Uuid::new_v4().to_string();

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id_mangadex,
            title: "of mangadex 1",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex)?;

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id_mangadex2,
            title: "of mangadex 2",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex2)?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_mangadex3,
            title: "of mangadex 3",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_mangadex3)?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_weeb_central,
            title: "of weebcentral",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_weeb_central)?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_weeb_centra2,
            title: "of weebcentral #2",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.insert_anime_in_reading_history(&anime_id_weeb_centra2)?;

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* at this point 3 animes must be stored in reading history */
        assert_eq!(expected.animes.len(), 3);

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_plan_to_read,
            title: "of mangadex 1",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id_plan_to_read,
            title: "of mangadex 1 plan to read",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.create_anime_if_not_exists(AnimeInsert {
            id: &anime_id_plan_to_read2,
            title: "of mangadex 1",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        database.save_plan_to_read(AnimePlanToReadSave {
            id: &anime_id_plan_to_read2,
            title: "of mangadex 2 plan to read",
            img_url: None,
            provider: AnimeProviders::Fixture,
        })?;

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::PlanToRead,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* at this point 4 animes in plant to read should exist */
        assert_eq!(expected.animes.len(), 4);

        database.remove_all_from_history(AnimeHistoryType::ReadingHistory, AnimeProviders::Fixture)?;

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* now none from mangadex should exist */
        assert_eq!(expected.animes.len(), 0);

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::ReadingHistory,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* weebcentral reading history should remain untouched */
        assert_eq!(expected.animes.len(), 2);

        let expected = database.get_history(GetHistoryArgs {
            hist_type: AnimeHistoryType::PlanToRead,
            page: 1,
            search: None,
            items_per_page: 10,
            provider: AnimeProviders::Fixture,
        })?;

        /* the plan to read history should remain untouched */
        assert_eq!(expected.animes.len(), 4);

        Ok(())
    }
}
