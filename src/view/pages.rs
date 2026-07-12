use strum_macros::{Display, EnumCount, EnumIter, FromRepr};

pub mod feed;
pub mod home;
pub mod anime;
pub mod reader;
pub mod search;

#[derive(Debug, Clone, Copy, Default, FromRepr, Display, EnumIter, EnumCount, PartialEq, Eq, PartialOrd, Ord)]
pub enum SelectedPage {
    ReaderTab,
    AnimeTab,
    #[default]
    Home,
    Search,
    Feed,
}
