//! The window's root: the spaces beside the lesson page and its bar.

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Window, div};

use crate::lesson_bar::LessonBar;
use crate::lesson_screen::LessonScreen;
use crate::spaces_screen::SpacesScreen;

pub(crate) struct Frame {
	spaces: Entity<SpacesScreen>,
	lesson: Entity<LessonScreen>,
	bar: Entity<LessonBar>,
}

impl Frame {
	pub(crate) fn new(app: Arc<gs_services::App>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let lesson = cx.new(|cx| LessonScreen::new(window, cx));
		let topic = lesson.read(cx).topic();
		let bar = cx.new(|cx| LessonBar::new(app.clone(), topic, cx));
		Self { spaces: cx.new(|cx| SpacesScreen::new(app, cx)), lesson, bar }
	}

	pub(crate) fn spaces(&self) -> &Entity<SpacesScreen> {
		&self.spaces
	}

	pub(crate) fn lesson(&self) -> &Entity<LessonScreen> {
		&self.lesson
	}

	pub(crate) fn bar(&self) -> &Entity<LessonBar> {
		&self.bar
	}
}

impl Render for Frame {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		h_flex()
			.size_full()
			.bg(cx.theme().background)
			.text_color(cx.theme().foreground)
			.child(div().w_64().h_full().child(self.spaces.clone()))
			.child(v_flex().flex_1().min_w_0().h_full().child(div().px_4().pt_2().child(self.bar.clone())).child(div().flex_1().min_h_0().child(self.lesson.clone())))
	}
}
