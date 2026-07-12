import re

with open("src/backend/anime_provider/fixture.rs", "r") as f:
    c = f.read()

# Fix ProviderIdentity
c = c.replace("""impl ProviderIdentity for FixtureAnimeProvider {
    fn get_name(&self) -> &'static str {
        "Fixture"
    }
}""", """impl ProviderIdentity for FixtureAnimeProvider {
    fn name(&self) -> AnimeProviders {
        AnimeProviders::Fixture
    }
}""")

# Add missing traits to end of file
new_traits = """
impl SearchPageProvider for FixtureAnimeProvider {
    type InnerState = ();
    type FiltersHandler = FixtureFilterProvider;
    type Widget = FixtureFilterWidget;

    fn search_animes(
        &self,
        _search_term: Option<SearchTerm>,
        _filters: Self::InnerState,
        _pagination: Pagination,
    ) -> impl Future<Output = Result<GetAnimesResponse, Box<dyn Error>>> + Send {
        Box::pin(async {
            Ok(GetAnimesResponse {
                animes: vec![],
                total_animes: 0,
            })
        })
    }
}

impl FeedPageProvider for FixtureAnimeProvider {
    fn get_latest_episodes(&self, _anime_id: &str) -> impl Future<Output = Result<Vec<LatestEpisode>, Box<dyn Error>>> + Send {
        Box::pin(async {
            Ok(vec![])
        })
    }
}
"""

c += new_traits

# Fix FiltersHandler
c = c.replace("""impl FiltersHandler for FixtureFilterProvider {
    type InnerState = ();
    fn toggle(&mut self) { self.is_open = !self.is_open; }
    fn is_open(&self) -> bool { self.is_open }
    fn get_state(&mut self) -> &mut Self::InnerState { Box::leak(Box::new(())) }
}""", """
static STATE: () = ();

impl FiltersHandler for FixtureFilterProvider {
    type InnerState = ();
    fn toggle(&mut self) { self.is_open = !self.is_open; }
    fn is_open(&self) -> bool { self.is_open }
    fn get_state(&self) -> &Self::InnerState { &STATE }
    fn is_typing(&self) -> bool { false }
}
""")

# Fix Widget
c = c.replace("""impl StatefulWidgetFrame for FixtureFilterWidget {
    type State = ();
    fn render_with_frame(&mut self, _frame: &mut ratatui::Frame, _area: ratatui::layout::Rect, _state: &mut Self::State) {}
}""", """impl StatefulWidgetFrame for FixtureFilterWidget {
    type State = ();
    fn render(&mut self, _area: ratatui::layout::Rect, _frame: &mut ratatui::Frame<'_>, _state: &mut Self::State) {}
}
impl FiltersWidget for FixtureFilterWidget {}
""")

with open("src/backend/anime_provider/fixture.rs", "w") as f:
    f.write(c)

