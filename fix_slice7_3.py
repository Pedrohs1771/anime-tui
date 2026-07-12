import re

with open("src/config.rs", "r") as f:
    c = f.read()

c = c.replace('values: mangadex, weebcentral, mangapill', 'values: fixture')
c = c.replace('default: "mangadex"', 'default: "fixture"')
c = c.replace('default_anime_provider = "mangadex"', 'default_anime_provider = "fixture"')
c = c.replace('r#""mangadex""#', 'r#""fixture""#')

with open("src/config.rs", "w") as f:
    f.write(c)

with open("src/backend/database.rs", "r") as f:
    c = f.read()

# Replace all mangadex strings in tests to fixture so that AnimeProviders::from_str works correctly
c = c.replace('"mangadex"', '"fixture"')
c = c.replace('"mangapill"', '"fixture"')
c = c.replace('"weebcentral"', '"fixture"')
c = c.replace('AnimeProviders::Mangadex', 'AnimeProviders::Fixture')

with open("src/backend/database.rs", "w") as f:
    f.write(c)

with open("src/view/app.rs", "r") as f:
    c = f.read()

c = c.replace(
    "#[test]\n    fn reader_page_is_initialized_corectly() {",
    "#[tokio::test]\n    async fn reader_page_is_initialized_corectly() {"
)

with open("src/view/app.rs", "w") as f:
    f.write(c)
