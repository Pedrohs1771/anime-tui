import re

# 1. anime_provider.rs: remove mangadex FilterListItem and Languages From impl
with open("src/backend/anime_provider.rs", "r") as f:
    c = f.read()

c = c.replace("use mangadex::filters::filter_provider::FilterListItem;\n", "")
# Delete the From<FilterListItem> impl
c = re.sub(r'impl From<FilterListItem> for Languages \{[\s\S]*?\}', '', c)
# And the anime provider empty trait impl if missing
with open("src/backend/anime_provider.rs", "w") as f:
    f.write(c)

# 2. fixture.rs: add next_page to GetAnimesResponse, FilterState to FiltersWidget, impl AnimeProvider
with open("src/backend/anime_provider/fixture.rs", "r") as f:
    c = f.read()

c = c.replace("""            Ok(GetAnimesResponse {
                animes: vec![],
                total_animes: 0,
            })""", """            Ok(GetAnimesResponse {
                animes: vec![],
                total_animes: 0,
                next_page: false,
            })""")

c = c.replace("""impl FiltersWidget for FixtureFilterWidget {}""", """impl FiltersWidget for FixtureFilterWidget {
    type FilterState = FixtureFilterProvider;
}""")

c += "\nimpl AnimeProvider for FixtureAnimeProvider {}\n"

with open("src/backend/anime_provider/fixture.rs", "w") as f:
    f.write(c)
