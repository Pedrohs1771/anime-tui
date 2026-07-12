use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, StatefulWidget, Widget, Wrap};
use ratatui_image::Image;
use throbber_widgets_tui::{Throbber, ThrobberState};

use crate::backend::anime_provider::{PopularAnime, RecentlyAddedAnime};
use crate::common::ImageState;

#[derive(Clone, Default, PartialEq, Eq)]
pub enum CarrouselState {
    #[default]
    Searching,
    Displaying,
    NotFound,
}

#[derive(Clone)]
pub struct CarrouselItemPopularAnime {
    pub anime: PopularAnime,
    pub loader_state: ThrobberState,
}

impl CarrouselItemPopularAnime {
    fn new(anime: PopularAnime, loader_state: ThrobberState) -> Self {
        Self {
            anime,
            loader_state,
        }
    }

    fn render_cover(&mut self, area: Rect, buf: &mut Buffer, state: &mut ImageState) {
        match state.get_image_state(&self.anime.id) {
            Some(image_state) => {
                let cover = Image::new(image_state.as_ref());
                Widget::render(cover, area, buf);
            },
            None => {
                let loader = Throbber::default()
                    .label("Loading cover")
                    .style(Style::default().fg(Color::Yellow))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                StatefulWidget::render(loader, area, buf, &mut self.loader_state);
            },
        };
    }

    fn render_details(&mut self, area: Rect, buf: &mut Buffer) {
        let layout = Layout::vertical([Constraint::Percentage(20), Constraint::Percentage(80)]).margin(1);

        let [tags_area, description_area] = layout.areas(area);

        let [tags_area, status_area] =
            Layout::horizontal([Constraint::Percentage(80), Constraint::Percentage(20)]).areas(tags_area);

        Block::bordered().title(self.anime.title.clone()).render(area, buf);

        Paragraph::new(Line::from_iter(self.anime.genres.clone()))
            .wrap(Wrap { trim: true })
            .render(tags_area, buf);

        if let Some(status) = self.anime.status {
            Paragraph::new(Line::from(Span::from(status)))
                .wrap(Wrap { trim: true })
                .render(status_area, buf);
        }

        Paragraph::new(self.anime.description.clone())
            .wrap(Wrap { trim: true })
            .render(description_area, buf);
    }

    pub fn from_response(value: PopularAnime) -> Self {
        Self::new(value, ThrobberState::default())
    }

    pub fn tick(&mut self) {
        self.loader_state.calc_next();
    }
}

#[derive(Default, Clone)]
pub struct PopularAnimeCarrousel {
    pub items: Vec<CarrouselItemPopularAnime>,
    pub current_item_visible_index: usize,
    pub state: CarrouselState,
    pub can_display_images: bool,
}

impl StatefulWidget for PopularAnimeCarrousel {
    type State = ImageState;

    fn render(mut self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        let layout = Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(70)]);
        let [cover_area, details_area] = layout.areas(area);
        match self.state {
            CarrouselState::Searching => {
                Block::bordered().render(area, buf);
                state.set_area(cover_area);
            },
            CarrouselState::Displaying => {
                match self.items.get_mut(self.current_item_visible_index) {
                    Some(item) => {
                        if self.can_display_images {
                            item.render_cover(cover_area, buf, state);
                        }
                        item.render_details(details_area, buf);
                    },
                    None => Block::bordered().title("Loading").render(area, buf),
                };
            },
            CarrouselState::NotFound => {
                Block::bordered().title("Animes not found").render(area, buf);
            },
        }
    }
}

impl PopularAnimeCarrousel {
    pub fn from_response(response: Vec<PopularAnime>, can_display_images: bool) -> Self {
        let mut items: Vec<CarrouselItemPopularAnime> = vec![];

        for anime in response {
            items.push(CarrouselItemPopularAnime::from_response(anime))
        }

        Self {
            items,
            can_display_images,
            current_item_visible_index: 0,
            state: CarrouselState::Displaying,
        }
    }

    pub fn next_item(&mut self) {
        if self.state == CarrouselState::Displaying {
            if self.current_item_visible_index + 1 >= self.items.len() {
                self.current_item_visible_index = 0
            } else {
                self.current_item_visible_index += 1;
            }
        }
    }

    pub fn previous_item(&mut self) {
        if self.state == CarrouselState::Displaying {
            if self.current_item_visible_index == 0 {
                self.current_item_visible_index = self.items.len() - 1
            } else {
                self.current_item_visible_index = self.current_item_visible_index.saturating_sub(1)
            }
        }
    }

    pub fn get_current_item(&self) -> Option<&CarrouselItemPopularAnime> {
        if self.state == CarrouselState::Displaying { self.items.get(self.current_item_visible_index) } else { None }
    }

    pub fn tick(&mut self) {
        self.items.iter_mut().for_each(|item| item.tick());
    }
}

#[derive(Clone)]
pub struct CarrouselItemRecentlyAddedAnime {
    pub anime: RecentlyAddedAnime,
    pub loader_state: ThrobberState,
}

impl CarrouselItemRecentlyAddedAnime {
    fn render_cover(&mut self, area: Rect, buf: &mut Buffer, state: &mut ImageState) {
        match state.get_image_state(&self.anime.id) {
            Some(image_state) => {
                let cover = Image::new(image_state.as_ref());
                Widget::render(cover, area, buf);
            },
            None => {
                let loader = Throbber::default()
                    .label("Loading cover")
                    .style(Style::default().fg(Color::Yellow))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                StatefulWidget::render(loader, area, buf, &mut self.loader_state);
            },
        };
    }

    pub fn tick(&mut self) {
        self.loader_state.calc_next();
    }
}

#[derive(Clone)]
pub struct RecentlyAddedCarrousel {
    pub items: Vec<CarrouselItemRecentlyAddedAnime>,
    pub selected_item_index: usize,
    pub state: CarrouselState,
    can_display_images: bool,
}

impl StatefulWidget for RecentlyAddedCarrousel {
    type State = ImageState;

    fn render(mut self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        let visible_count = if area.width < 100 { 3 } else { 5 };
        let layout = Layout::horizontal(vec![Constraint::Ratio(1, visible_count as u32); visible_count])
            .margin(1)
            .split(area);
        let first_visible = (self.selected_item_index / visible_count) * visible_count;

        let anime_constraints = if self.can_display_images {
            [Constraint::Percentage(80), Constraint::Percentage(20)]
        } else {
            [Constraint::Percentage(30), Constraint::Percentage(70)]
        };

        match self.state {
            CarrouselState::Displaying => {
                for (slot, area_anime) in layout.iter().enumerate() {
                    let index = first_visible + slot;
                    let margin = area_anime.inner(Margin {
                        horizontal: 1,
                        vertical: 1,
                    });

                    let [top, bottom] = Layout::vertical(anime_constraints).areas(margin);

                    if let Some(item) = self.items.get_mut(index) {
                        if self.can_display_images {
                            item.render_cover(top, buf, state);
                            Paragraph::new(item.anime.title.clone()).render(bottom, buf);
                        } else {
                            Paragraph::new(item.anime.title.clone()).wrap(Wrap { trim: true }).render(top, buf);
                            Paragraph::new(item.anime.description.clone())
                                .wrap(Wrap { trim: true })
                                .render(bottom, buf);
                        }
                    }

                    if self.selected_item_index == index {
                        Block::bordered()
                            .border_style(Style::default().fg(Color::Yellow))
                            .render(*area_anime, buf);
                    }
                }
            },
            CarrouselState::Searching => {
                Block::bordered().title("Searching recent animes").render(area, buf);
                if self.can_display_images {
                    let margin = layout[0].inner(Margin {
                        horizontal: 1,
                        vertical: 1,
                    });

                    let [cover_area, _b] = Layout::vertical(anime_constraints).areas(margin);
                    state.set_area(cover_area);
                }
            },
            CarrouselState::NotFound => {
                Block::bordered().title("Could not get recent animes").render(area, buf);
            },
        }
    }
}

impl RecentlyAddedCarrousel {
    pub fn new(can_display_images: bool) -> Self {
        Self {
            can_display_images,
            items: vec![],
            selected_item_index: 0,
            state: CarrouselState::default(),
        }
    }

    pub fn select_next(&mut self) {
        if self.state == CarrouselState::Displaying && self.selected_item_index + 1 < self.items.len() {
            self.selected_item_index += 1;
        }
    }

    pub fn select_previous(&mut self) {
        if self.state == CarrouselState::Displaying {
            self.selected_item_index = self.selected_item_index.saturating_sub(1);
        }
    }

    pub fn get_current_selected_anime(&self) -> Option<&CarrouselItemRecentlyAddedAnime> {
        if self.state == CarrouselState::Displaying { self.items.get(self.selected_item_index) } else { None }
    }

    pub fn tick(&mut self) {
        self.items.iter_mut().for_each(|item| item.tick());
    }

    pub fn from_response(response: Vec<RecentlyAddedAnime>, can_display_images: bool) -> Self {
        let mut items: Vec<CarrouselItemRecentlyAddedAnime> = vec![];

        for animes in response {
            items.push(CarrouselItemRecentlyAddedAnime {
                anime: animes,
                loader_state: ThrobberState::default(),
            });
        }

        Self {
            can_display_images,
            items,
            selected_item_index: 0,
            state: CarrouselState::Displaying,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recently_added_navigation_reaches_items_beyond_the_first_five() {
        let response = (0..6)
            .map(|index| RecentlyAddedAnime {
                id: index.to_string(),
                title: format!("Anime {index}"),
                ..Default::default()
            })
            .collect();
        let mut carousel = RecentlyAddedCarrousel::from_response(response, false);

        for _ in 0..5 {
            carousel.select_next();
        }

        assert_eq!(5, carousel.selected_item_index);
        assert_eq!("5", carousel.get_current_selected_anime().unwrap().anime.id);
    }
}
