//! Quiet's Continue card under deadlines on Home (`53bdf4d1`): highlights the newest unfinished
//! lesson with its space, age/stopping place, step or problem blocks and Continue / Work on it
//! key, followed by compact rows for any older unfinished lessons.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::keys::{self, Key, KeyKind};
use super::marks::square;
use super::reg;
use super::words::{Role, Words};
use crate::frame::{Frame, go_to};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::records::progress::Count;

const STEP_W: f32 = 14.;
const STEP_H: f32 = 4.;
const STEP_GAP: f32 = 3.;

/// One unfinished lesson projected for Home's Continue card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContinueLesson {
	pub(crate) chat_id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) space_name: Option<SharedString>,
	pub(crate) color_index: Option<usize>,
	/// "1 hour ago", "Yesterday, Bayes' rule is next", and the like.
	pub(crate) when: String,
	pub(crate) blocks: Option<Count>,
	pub(crate) is_homework: bool,
	/// "Work on it" for homework, else "Continue".
	pub(crate) key_label: &'static str,
}

/// Draws Home's Continue card under deadlines, or `None` when no unfinished lesson waits.
pub(crate) fn continue_card(lessons: &[ContinueLesson], frame: &Entity<Frame>, window: &Window, cx: &App) -> Option<AnyElement> {
	let newest = lessons.first()?;
	let tokens = &cx.look().tokens;
	let meta_text = match &newest.space_name {
		Some(space) if !newest.when.is_empty() => format!("{space}, {}", newest.when),
		Some(space) => space.to_string(),
		None => newest.when.clone(),
	};
	let meta = (!meta_text.is_empty()).then(|| {
		h_flex()
			.w_full()
			.min_w_0()
			.items_center()
			.gap(px(8.))
			.children(newest.color_index.map(|color| square(color, cx)))
			.child(div().flex_1().min_w_0().flex().child(Words::new(meta_text, Role::Ui, tokens.text.two).named("home", "continue-left").cut()))
	});
	let progress = newest.blocks.map(|blocks| step_blocks("home", blocks, newest.color_index, newest.is_homework, cx));
	let action = keys::plain("home", "continue-key", newest.key_label, cx)
		.on_click(go_to(frame, Place::SavedLesson(newest.chat_id.clone()), window));
	let hero = h_flex()
		.w_full()
		.min_w_0()
		.items_end()
		.gap(px(16.))
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(6.))
				.child(Words::new(newest.title.clone(), Role::Section, tokens.text.one).named("home", "continue-title").clamped(2))
				.children(meta)
				.children(progress),
		)
		.child(action);
	let older: Vec<AnyElement> = lessons
		.iter()
		.skip(1)
		.take(3)
		.map(|lesson| older_row(lesson, frame, window, cx))
		.collect();
	let card = v_flex()
		.w_full()
		.px(px(16.))
		.py(px(14.))
		.gap(px(10.))
		.bg(tokens.surface.hover)
		.rounded(tokens.radius.raised)
		.child(hero)
		.children((!older.is_empty()).then(|| v_flex().w_full().gap(px(2.)).children(older)));
	Some(
		v_flex()
			.id(reg("home:continue"))
			.w_full()
			.gap(tokens.space.inside)
			.child(Words::new("Continue", Role::Body, tokens.text.two).named("home", "continue-heading"))
			.child(card)
			.test_support()
			.into_any_element(),
	)
}

/// Renders the step/problem progress blocks and count label for a Continue card.
pub(crate) fn step_blocks(page: &str, blocks: Count, color_index: Option<usize>, is_homework: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let current = color_index.map_or(tokens.text.one, |color| tokens.spaces[color].fill);
	let bars = (0..blocks.total.min(12)).map(|at| {
		let fill = if at < blocks.done { tokens.text.two } else if at == blocks.done { current } else { tokens.surface.track };
		div().w(px(STEP_W)).h(px(STEP_H)).flex_none().rounded(px(1.)).bg(fill)
	});
	let count = if is_homework {
		format!("{} of {} problems done", blocks.done, blocks.total)
	} else {
		format!("{} of {}", blocks.done, blocks.total)
	};
	h_flex()
		.items_center()
		.gap(px(10.))
		.pt(px(2.))
		.child(h_flex().flex_none().gap(px(STEP_GAP)).children(bars))
		.child(Words::new(count, Role::Ui, tokens.text.three).named(page, "continue-count"))
		.into_any_element()
}

fn older_row(lesson: &ContinueLesson, frame: &Entity<Frame>, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("continue-{}", lesson.chat_id);
	let detail = lesson.blocks.map(|blocks| Words::new(format!("{} of {}", blocks.done, blocks.total), Role::Ui, tokens.text.three).named("home", &format!("{thing}-count")));
	Key::new(ctl("home", &thing), KeyKind::Flat)
		.w_full()
		.min_w_0()
		.h(px(36.))
		.px(px(8.))
		.gap(px(8.))
		.children(lesson.color_index.map(|color| square(color, cx)))
		.child(div().flex_1().min_w_0().flex().child(Words::new(lesson.title.clone(), Role::Body, tokens.text.one).named("home", &thing).cut()))
		.children(detail)
		.on_click(go_to(frame, Place::SavedLesson(lesson.chat_id.clone()), window))
		.into_any_element()
}
