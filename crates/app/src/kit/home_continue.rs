//! `v0.6.83` Continue `.lh-sheet` card on Home: highlights the newest unfinished lesson with its
//! space square, age/stopping place, sharp step or problem blocks with DotGothic16 count, and
//! `Continue` / `Work on it` key, followed by compact rows for older unfinished lessons.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::keys::{self, Key, KeyKind};
use super::marks::square;
use super::reg;
use super::sheet::sheet;
use super::words::{Role, Words};
use crate::frame::{Frame, go_to};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::records::progress::Count;

const STEP_W: f32 = 14.;
const STEP_H: f32 = 6.;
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

/// Draws Home's Continue `.lh-sheet` card, or `None` when no unfinished lesson waits.
pub(crate) fn continue_card(lessons: &[ContinueLesson], frame: &Entity<Frame>, main: bool, window: &Window, cx: &App) -> Option<AnyElement> {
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
			.children(newest.color_index.map(|color| square(color, cx).size(px(10.))))
			.child(div().flex_1().min_w_0().flex().child(Words::new(meta_text, Role::Ui, tokens.text.two).named("home", "continue-left").cut()))
	});
	let progress = newest.blocks.map(|blocks| step_blocks("home", blocks, newest.color_index, newest.is_homework, cx));
	let action = if main {
		keys::main("home", "continue-key", newest.key_label, cx)
	} else {
		keys::plain("home", "continue-key", newest.key_label, cx)
	}
	.on_click(go_to(frame, Place::SavedLesson(newest.chat_id.clone()), window));
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.items_center()
		.justify_between()
		.gap(px(16.))
		.child(Words::new("Continue", Role::Display, tokens.text.one).named("home", "continue-heading"))
		.child(action);
	let hero = v_flex()
		.w_full()
		.min_w_0()
		.gap(px(8.))
		.child(Words::new(newest.title.clone(), Role::Title, tokens.text.one).named("home", "continue-title").clamped(2))
		.children(meta)
		.children(progress);
	let older: Vec<AnyElement> = lessons
		.iter()
		.skip(1)
		.take(3)
		.map(|lesson| older_row(lesson, frame, window, cx))
		.collect();
	let card = sheet(None, cx)
		.id(reg("home:continue"))
		.w_full()
		.h_full()
		.flex()
		.flex_col()
		.pt(px(20.))
		.px(px(24.))
		.pb(px(24.))
		.gap(px(12.))
		.child(head)
		.child(hero)
		.children((!older.is_empty()).then(|| v_flex().w_full().pt(px(4.)).gap(px(4.)).children(older)))
		.test_support();
	Some(card.into_any_element())
}

/// Renders the step/problem progress blocks and DotGothic16 count label for a Continue card.
pub(crate) fn step_blocks(page: &str, blocks: Count, color_index: Option<usize>, is_homework: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let current = color_index.map_or(tokens.text.one, |color| tokens.spaces[color].fill);
	let bars = (0..blocks.total.min(12)).map(|at| {
		let fill = if at < blocks.done { tokens.text.two } else if at == blocks.done { current } else { tokens.surface.track };
		div().w(px(STEP_W)).h(px(STEP_H)).flex_none().bg(fill)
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
		.child(Words::new(count, Role::Count, tokens.text.two).named(page, "continue-count"))
		.into_any_element()
}

fn older_row(lesson: &ContinueLesson, frame: &Entity<Frame>, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("continue-{}", lesson.chat_id);
	let detail = lesson.blocks.map(|blocks| Words::new(format!("{} of {}", blocks.done, blocks.total), Role::Count, tokens.text.two).named("home", &format!("{thing}-count")));
	Key::new(ctl("home", &thing), KeyKind::Flat)
		.fill(tokens.surface.hover)
		.w_full()
		.min_w_0()
		.h(px(40.))
		.px(px(12.))
		.gap(px(10.))
		.children(lesson.color_index.map(|color| square(color, cx).size(px(10.))))
		.child(div().flex_1().min_w_0().flex().child(Words::new(lesson.title.clone(), Role::Section, tokens.text.one).named("home", &thing).cut()))
		.children(detail)
		.on_click(go_to(frame, Place::SavedLesson(lesson.chat_id.clone()), window))
		.into_any_element()
}
