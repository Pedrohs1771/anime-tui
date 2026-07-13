use strum_macros::{Display, EnumCount, EnumIter, FromRepr};

pub mod anime;
pub mod feed;
pub mod home;
pub mod player;
pub mod search;
pub mod settings;

#[derive(Debug, Clone, Copy, Default, FromRepr, Display, EnumIter, EnumCount, PartialEq, Eq, PartialOrd, Ord)]
pub enum SelectedPage {
    PlayerTab,
    AnimeTab,
    #[default]
    Home,
    Search,
    Feed,
    Settings,
}
