//! The lesson page as far as it is built: the teacher's text with find above it and "Your turn"
//! below. It shows a fixed lesson until lessons are read from the services.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Subscription, Window, div};

use crate::reading::TeacherText;
use crate::writing::WritingBox;

/// A lesson with each thing the page draws: math in a line and on its own, code in four languages,
/// source marks, and Chinese, Japanese, Korean and an emoji.
const LESSON: &str = include_str!("lesson_fixture.md");

pub(crate) struct LessonScreen {
	teacher: Entity<TeacherText>,
	find: Entity<InputState>,
	writing: Entity<WritingBox>,
	_finding: Subscription,
}

impl LessonScreen {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let teacher = cx.new(|cx| TeacherText::new(LESSON, cx));
		let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
		let _finding = cx.subscribe(&find, |this, find, event: &InputEvent, cx| match event {
			InputEvent::Change => {
				let word = find.read(cx).value();
				this.teacher.update(cx, |teacher, cx| teacher.find(&word, cx));
			}
			InputEvent::PressEnter { .. } => this.teacher.update(cx, TeacherText::find_next),
			InputEvent::Focus | InputEvent::Blur => {}
		});
		Self { teacher, find, writing: cx.new(|cx| WritingBox::new(window, cx)), _finding }
	}

	pub(crate) fn teacher(&self) -> &Entity<TeacherText> {
		&self.teacher
	}

	/// The lesson's title, its first heading.
	pub(crate) fn topic(&self) -> &'static str {
		LESSON.lines().next().and_then(|line| line.strip_prefix("# ")).unwrap_or_default()
	}
}

impl Render for LessonScreen {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let teacher = self.teacher.read(cx);
		let (at, count) = teacher.found();
		let found = (!self.find.read(cx).value().is_empty()).then(|| if count == 0 { "No match".to_owned() } else { format!("{at} of {count}") });
		let opened = teacher.opened_source().map(|(number, source)| format!("Source {number}: {}", source.label()));
		v_flex()
			.size_full()
			.min_w_0()
			.p_4()
			.gap_3()
			.child(h_flex().gap_2().child(div().w_64().child(Input::new(&self.find))).children(found.map(Label::new)))
			.child(div().flex_1().min_h_0().child(self.teacher.clone()))
			.children(opened.map(Label::new))
			.child(self.writing.clone())
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{px, size};

	use super::*;
	use crate::headless;

	#[test]
	fn the_lesson_text_lays_out_every_formula_and_draws_it() {
		let mut cx = headless::context();
		let (window, lesson) = headless::open(&mut cx, size(px(1000.), px(1400.)), |window, cx| cx.new(|cx| LessonScreen::new(window, cx)));
		for _ in 0..3 {
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		let teacher = cx.update(|cx| lesson.read(cx).teacher().clone());
		assert_eq!(cx.update(|cx| teacher.read(cx).readout(cx)), Some(Ok(10)));
		headless::picture(&mut cx, window, "lesson");
	}
}
