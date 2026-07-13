use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, StatefulWidget, StatefulWidgetRef, Widget, Wrap};
use ratatui_image::Image;
use throbber_widgets_tui::{Throbber, ThrobberState};

use crate::backend::anime_provider::{Languages, PopularAnime, RecentlyAddedAnime};
use crate::backend::preferences::text;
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
    pub rating: String,
    pub episode_count: Option<u32>,
    pub loader_state: ThrobberState,
}

impl CarrouselItemPopularAnime {
    fn new(anime: PopularAnime, loader_state: ThrobberState) -> Self {
        Self {
            anime,
            rating: String::new(),
            episode_count: None,
            loader_state,
        }
    }

    fn render_cover(&self, area: Rect, buf: &mut Buffer, state: &mut ImageState) {
        match state.get_image_state(&self.anime.id) {
            Some(image_state) => {
                let cover = Image::new(image_state.as_ref());
                Widget::render(cover, area, buf);
            },
            None => {
                let loader = Throbber::default()
                    .label(text("Carregando capa", "Loading cover"))
                    .style(Style::default().fg(Color::Yellow))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                let mut loader_state = self.loader_state.clone();
                StatefulWidget::render(loader, area, buf, &mut loader_state);
            },
        };
    }

    fn render_details(&self, area: Rect, buf: &mut Buffer) {
        let layout = Layout::vertical([Constraint::Length(3), Constraint::Fill(1)]).margin(1);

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

        let metadata = match self.episode_count {
            Some(total) if !self.rating.is_empty() => format!("⭐ {}  •  {total} {}", self.rating, text("episódios", "episodes")),
            Some(total) => format!("{total} {}", text("episódios", "episodes")),
            None if !self.rating.is_empty() => format!("⭐ {}", self.rating),
            None => String::new(),
        };
        Paragraph::new(metadata).render(Rect::new(tags_area.x, tags_area.y.saturating_add(1), tags_area.width, 1), buf);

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

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        self.render_ref(area, buf, state);
    }
}

impl StatefulWidgetRef for PopularAnimeCarrousel {
    type State = ImageState;

    fn render_ref(&self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        let cover_width = area.height.saturating_mul(3) / 2;
        let cover_width = cover_width.clamp(16, area.width.saturating_div(3).max(16));
        let layout = Layout::horizontal([Constraint::Length(cover_width), Constraint::Fill(1)]);
        let [cover_area, details_area] = layout.areas(area);
        state.set_area(cover_area);
        match self.state {
            CarrouselState::Searching => {
                Block::bordered().render(area, buf);
            },
            CarrouselState::Displaying => {
                match self.items.get(self.current_item_visible_index) {
                    Some(item) => {
                        if self.can_display_images {
                            item.render_cover(cover_area, buf, state);
                        }
                        item.render_details(details_area, buf);
                    },
                    None => Block::bordered().title(text("Carregando", "Loading")).render(area, buf),
                };
            },
            CarrouselState::NotFound => {
                Block::bordered()
                    .title(text("Animes não encontrados", "Anime not found"))
                    .render(area, buf);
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
        if self.state == CarrouselState::Displaying && !self.items.is_empty() {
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
    fn render_cover(&self, area: Rect, buf: &mut Buffer, state: &mut ImageState) {
        match state.get_image_state(&self.anime.id) {
            Some(image_state) => {
                let cover = Image::new(image_state.as_ref());
                Widget::render(cover, area, buf);
            },
            None => {
                let loader = Throbber::default()
                    .label(text("Carregando capa", "Loading cover"))
                    .style(Style::default().fg(Color::Yellow))
                    .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                    .use_type(throbber_widgets_tui::WhichUse::Spin);

                let mut loader_state = self.loader_state.clone();
                StatefulWidget::render(loader, area, buf, &mut loader_state);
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

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        self.render_ref(area, buf, state);
    }
}

impl StatefulWidgetRef for RecentlyAddedCarrousel {
    type State = ImageState;

    fn render_ref(&self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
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
        if let Some(first_area) = layout.first() {
            let margin = first_area.inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            let [cover_area, _] = Layout::vertical(anime_constraints).areas(margin);
            state.set_area(cover_area);
        }

        match self.state {
            CarrouselState::Displaying => {
                for (slot, area_anime) in layout.iter().enumerate() {
                    let index = first_visible + slot;
                    let margin = area_anime.inner(Margin {
                        horizontal: 1,
                        vertical: 1,
                    });

                    let [top, bottom] = Layout::vertical(anime_constraints).areas(margin);

                    if let Some(item) = self.items.get(index) {
                        if self.can_display_images {
                            item.render_cover(top, buf, state);
                            Paragraph::new(Line::from(vec![
                                format!(" {} HD ", Languages::get_preferred_lang().as_emoji()).black().on_green().bold(),
                                " ".into(),
                                item.anime.title.clone().into(),
                            ]))
                            .wrap(Wrap { trim: true })
                            .render(bottom, buf);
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
                Block::bordered()
                    .title(text("Buscando animes recentes", "Loading recent anime"))
                    .render(area, buf);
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
                Block::bordered()
                    .title(text("Não foi possível carregar animes recentes", "Could not load recent anime"))
                    .render(area, buf);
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
