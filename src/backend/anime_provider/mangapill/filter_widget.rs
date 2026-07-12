use ratatui::layout::Margin;
use ratatui::widgets::Widget;

use super::filter_state::AnimePillFiltersProvider;
use crate::backend::anime_provider::FiltersWidget;
use crate::view::widgets::StatefulWidgetFrame;

/// TODO: implement AnimePill filters in future release
#[derive(Debug, Clone)]
pub struct AnimePillFilterWidget {}

impl AnimePillFilterWidget {
    pub fn new() -> Self {
        Self {}
    }
}

impl FiltersWidget for AnimePillFilterWidget {
    type FilterState = AnimePillFiltersProvider;
}

impl StatefulWidgetFrame for AnimePillFilterWidget {
    type State = AnimePillFiltersProvider;

    fn render(&mut self, area: ratatui::prelude::Rect, frame: &mut ratatui::Frame<'_>, _state: &mut Self::State) {
        let buf = frame.buffer_mut();
        "no filters available on AnimePill".render(
            area.inner(Margin {
                horizontal: 2,
                vertical: 2,
            }),
            buf,
        );
    }
}
