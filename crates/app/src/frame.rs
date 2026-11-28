//! The window's root: the spaces beside the lesson page.

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Window, div};

use crate::lesson_screen::LessonScreen;
use crate::spaces_screen::SpacesScreen;

pub(crate) struct Frame {
	spaces: Entity<SpacesScreen>,
	lesson: Entity<LessonScreen>,
}

impl Frame {
	pub(crate) fn new(app: Arc<gs_services::App>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		Self { spaces: cx.new(|cx| SpacesScreen::new(app, cx)), lesson: cx.new(|cx| LessonScreen::new(window, cx)) }
	}

	pub(crate) fn spaces(&self) -> &Entity<SpacesScreen> {
		&self.spaces
	}

	pub(crate) fn lesson(&self) -> &Entity<LessonScreen> {
		&self.lesson
	}
}

impl Render for Frame {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		h_flex()
			.size_full()
			.bg(cx.theme().background)
			.text_color(cx.theme().foreground)
			.child(div().w_64().h_full().child(self.spaces.clone()))
			.child(div().flex_1().min_w_0().h_full().child(self.lesson.clone()))
	}
}
