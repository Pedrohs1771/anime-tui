import os

with open("src/backend/anime_provider.rs", "r") as f:
    c = f.read()

c = c.replace("pub mod mangadex;", "pub mod fixture;")
c = c.replace("pub mod mangapill;", "")
c = c.replace("pub mod weebcentral;", "")
c = c.replace("pub mod manganato;", "")
c = c.replace("use mangadex::filters::filter_provider::FilterListItem;\n", "")

enum_to_replace = """pub enum AnimeProviders {
    #[default]
    #[strum(to_string = "mangadex")]
    Mangadex,
    #[strum(to_string = "weebcentral")]
    Weebcentral,
    #[strum(to_string = "mangapill")]
    Mangapill,
}"""
c = c.replace(enum_to_replace, """pub enum AnimeProviders {
    #[default]
    #[strum(to_string = "fixture")]
    Fixture,
}""")

impl_to_remove = """impl From<FilterListItem> for Languages {
    fn from(value: FilterListItem) -> Self {
        Self::iter()
            .find(|lang| value.name == format!("{} {}", lang.as_emoji(), lang.as_human_readable()))
            .unwrap_or_default()
    }
}"""
c = c.replace(impl_to_remove, "")

with open("src/backend/anime_provider.rs", "w") as f:
    f.write(c)
