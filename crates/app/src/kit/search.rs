//! Search lessons: the centred 640 pt palette on the dialog shell (`quiet.md` line 51). Holds a
//! single-line search field, matching lessons grouped by space (each group's head carrying its
//! space's color square and name), matched words in text-1 over text-2, the lesson's day in its
//! row tooltip, and Up/Down + Enter to open the picked lesson's place.

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, HighlightStyle, KeyDownEvent, MouseButton, SharedString, StyledText, TestSupportExt as _, Window, div, px};

use super::dialog::{self, Card, Open};
use super::marks::{hollow_square, square};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::words::{Role, Words, in_role};
use super::{ctl, reg};
use crate::derive::search::{MatchedLesson, SearchGroup, search_groups};
use crate::look::ActiveLook as _;
use crate::records::Read;
use crate::records::feed::Feed;

pub(crate) type OnPick = Rc<dyn Fn(SharedString, bool, &mut Window, &mut App)>;
pub(crate) type OnMove = Rc<dyn Fn(usize, &mut App)>;
pub(crate) type OnRetry = Rc<dyn Fn(&mut App)>;

/// Its name in test ids.
pub(crate) const NAME: &str = "search";
pub(crate) const TITLE: &str = "Search sessions";
pub(crate) const PLACEHOLDER: &str = "Search lessons and chats";
pub(crate) const NO_MATCHES: &str = "No sessions match.";
pub(crate) const NO_LESSONS: &str = "No sessions yet.";
pub(crate) const LOAD_FAILED: &str = "Couldn't load your sessions.";
/// Palette width from `quiet.md` line 51.
const WIDTH: f32 = 640.;
/// Maximum height of the scrollable results area inside the palette.
const RESULTS_MAX_H: f32 = 380.;

/// The open palette's view state passed to `draw`.
pub(crate) struct SearchView<'a> {
	pub(crate) open: &'a Open,
	pub(crate) field: &'a Entity<InputState>,
	pub(crate) picked: usize,
	pub(crate) feed: &'a Entity<Feed>,
	pub(crate) now_ms: i64,
}

/// Callbacks the palette invokes as the learner moves, picks, retries or closes.
pub(crate) struct Callbacks {
	pub(crate) on_pick: OnPick,
	pub(crate) on_move: OnMove,
	pub(crate) on_retry: OnRetry,
	pub(crate) on_close: OnAction,
}

/// The session `(id, is_talk)` currently highlighted for `query` and `picked`, using the same
/// ordering and clamping as `draw`. Called when the search field emits Enter.
pub(crate) fn picked_id(feed: &Entity<Feed>, query: &str, picked: usize, now_ms: i64, cx: &App) -> Option<(SharedString, bool)> {
	let data = feed.read(cx).data();
	let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
	let groups = search_groups(data.lessons.ready()?, spaces, query, now_ms);
	let count: usize = groups.iter().map(|group| group.lessons.len()).sum();
	let active = picked.min(count.saturating_sub(1));
	groups.into_iter().flat_map(|group| group.lessons.into_iter()).nth(active).map(|lesson| (lesson.id, lesson.is_talk))
}

/// Draws the Search lessons palette on the dialog shell.
pub(crate) fn draw(view: SearchView<'_>, callbacks: Callbacks, window: &mut Window, cx: &mut App) -> AnyElement {
	let query = view.field.read(cx).value().to_string();
	let (lessons_state, groups) = {
		let data = view.feed.read(cx).data();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		let groups = data.lessons.ready().map(|lessons| search_groups(lessons, spaces, &query, view.now_ms));
		let state = match &data.lessons {
			Read::Waiting { .. } => 0_u8,
			Read::Failed(_) => 1_u8,
			Read::Ready(_) => 2_u8,
		};
		(state, groups)
	};
	let count: usize = groups.iter().flat_map(|gs| gs.iter()).map(|group| group.lessons.len()).sum();
	let active = view.picked.min(count.saturating_sub(1));
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	// The palette sits on the bar-dark dialog surface on every theme, so its 40 pt search bar
	// uses `bar.hover` with `bar.ink` text for high contrast on both Graphite and Paper light.
	let field_row = h_flex()
		.id(ctl(NAME, "field"))
		.w_full()
		.h(px(40.))
		.px(px(12.))
		.gap(px(8.))
		.items_center()
		.bg(bar.hover)
		.rounded(tokens.radius.key)
		.child(PixelIcon::new(PixelGlyph::Search).color(bar.muted))
		.child(div().flex_1().min_w_0().child(Input::new(view.field).appearance(false).font_family(tokens.fonts.ui).text_size(tokens.type_.body.size).line_height(tokens.type_.body.line).text_color(bar.ink)))
		.test_support();
	let results = match (lessons_state, groups) {
		(0, _) => div().py(px(12.)).child(Words::new("Loading...", Role::Ui, bar.muted).named(NAME, "loading")).into_any_element(),
		(1, _) => {
			let retry = callbacks.on_retry;
			h_flex()
				.py(px(12.))
				.gap(px(12.))
				.items_center()
				.child(Words::new(LOAD_FAILED, Role::Ui, bar.wrong).named(NAME, "failed"))
				.child(dialog::plain_key(NAME, "retry", "Try again", cx).on_click(move |_, _, cx| retry(cx)))
				.into_any_element()
		}
		(_, Some(groups)) if groups.is_empty() => {
			let empty = if query.trim().is_empty() { NO_LESSONS } else { NO_MATCHES };
			div().py(px(12.)).child(Words::new(empty, Role::Ui, bar.muted).named(NAME, "empty")).into_any_element()
		}
		(_, Some(groups)) => draw_groups(groups, active, &callbacks.on_pick, &callbacks.on_move, cx),
		_ => div().into_any_element(),
	};
	let on_move = callbacks.on_move;
	let body = v_flex()
		.w_full()
		.min_h_0()
		.gap(px(12.))
		.capture_key_down(move |event: &KeyDownEvent, window, cx| {
			if count == 0 || event.keystroke.modifiers.modified() {
				return;
			}
			match event.keystroke.key.as_str() {
				"down" => {
					cx.stop_propagation();
					window.prevent_default();
					on_move((active + 1) % count, cx);
				}
				"up" => {
					cx.stop_propagation();
					window.prevent_default();
					on_move((active + count - 1) % count, cx);
				}
				_ => {}
			}
		})
		.child(field_row)
		.child(results)
		.into_any_element();
	let card_width = dialog::width(px(WIDTH), window, cx);
	let card = Card { name: NAME, title: TITLE.into(), width: card_width, body };
	let on_close = callbacks.on_close;
	dialog::draw(view.open, card, move |window, cx| on_close(window, cx), window, cx)
}

fn draw_groups(groups: Vec<SearchGroup>, active: usize, on_pick: &OnPick, on_move: &OnMove, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mut index = 0_usize;
	let mut children: Vec<AnyElement> = Vec::new();
	for (group_at, group) in groups.into_iter().enumerate() {
		let mark: AnyElement = match group.color_index {
			Some(color) => square(color, cx).into_any_element(),
			None => hollow_square(tokens.bar.muted, cx).into_any_element(),
		};
		let head = h_flex()
			.w_full()
			.h(px(32.))
			.px(px(8.))
			.gap(px(8.))
			.items_center()
			.child(mark)
			.child(Words::new(group.space_name, Role::Ui, tokens.bar.muted).named(NAME, &format!("group-{group_at}")).cut());
		children.push(head.into_any_element());
		for lesson in group.lessons {
			children.push(draw_lesson_row(lesson, index, index == active, on_pick, on_move, cx));
			index += 1;
		}
	}
	v_flex()
		.id(reg("scroll:search"))
		.w_full()
		.flex_shrink_1()
		.min_h_0()
		.max_h(px(RESULTS_MAX_H))
		.overflow_y_scroll()
		.gap(px(2.))
		.children(children)
		.test_support()
		.into_any_element()
}

fn draw_lesson_row(lesson: MatchedLesson, index: usize, picked: bool, on_pick: &OnPick, on_move: &OnMove, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let base_color = if lesson.highlights.is_empty() { bar.ink } else { bar.muted };
	let aria_label = lesson.title.clone();
	let title_el: AnyElement = if lesson.highlights.is_empty() {
		Words::new(lesson.title, Role::Body, base_color).named(NAME, &format!("lesson-{}", lesson.id)).cut().into_any_element()
	} else {
		let highlight = HighlightStyle { color: Some(bar.ink), ..Default::default() };
		let runs: Vec<_> = lesson.highlights.into_iter().map(|range| (range, highlight)).collect();
		in_role(Role::Body, base_color, cx)
			.id(gpui_kit::ElementId::Name(format!("cut:{NAME}:lesson-{}", lesson.id).into()))
			.whitespace_nowrap()
			.min_w_0()
			.overflow_hidden()
			.text_ellipsis()
			.child(StyledText::new(lesson.title).with_highlights(runs))
			.test_support()
			.into_any_element()
	};
	let (on_pick, on_move, id, is_talk) = (on_pick.clone(), on_move.clone(), lesson.id.clone(), lesson.is_talk);
	let mut row = h_flex()
		.id(ctl(NAME, &format!("lesson-{}", lesson.id)))
		.role(gpui_kit::Role::ListBoxOption)
		.aria_label(aria_label)
		.aria_selected(picked)
		.w_full()
		.h(px(40.))
		.px(px(12.))
		.gap(px(8.))
		.items_center()
		.rounded(tokens.radius.row)
		.cursor_pointer()
		.when(picked, |row| row.bg(bar.hover))
		.child(div().flex_1().min_w_0().flex().child(title_el))
		.on_hover(move |over, _, cx| {
			if *over {
				on_move(index, cx);
			}
		})
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.on_click(move |_, window, cx| on_pick(id.clone(), is_talk, window, cx));
	if !lesson.day_tip.is_empty() {
		let tip = lesson.day_tip;
		row = row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
	}
	row.test_support().into_any_element()
}
