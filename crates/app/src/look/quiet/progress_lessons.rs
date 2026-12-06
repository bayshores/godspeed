//! Quiet's compact Lessons preview card on a space's Progress: its head with "See all in Study"
//! (opening Study pre-filtered to this space) and the recent finished lessons newest first as flat
//! rows, the day said once where it changes. A row draws its day, its title and its answers as
//! squares, every title starting at one edge and every run of answers ending at one; More shows
//! under the pointer. Clicking a finished lesson opens it directly in Study.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Hsla, MouseButton, PathBuilder, Pixels, SharedString, TestSupportExt as _, Window, canvas, div, point, px};

use super::progress::PAGE;
use crate::frame::go_to;
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::progress::{Lessons, ProgressModel, Row};
use crate::records::space_study::Outcome;
use gs_core::study::cheat_sheet::space_sheet_key;

const ROW: f32 = 40.;
/// A row's sides, which reach this far past the card's inset.
pub(super) const ROW_SIDE: f32 = 12.;
/// Between a row's columns: the day, the title, More and the answers.
const COLUMNS_APART: f32 = 16.;
/// An answer's square and the gap between squares.
const ANSWER: f32 = 14.;
const ANSWER_GAP: f32 = 3.;
/// A word key's sides, which "More" sits between and a flush key's words line up past
/// (`.lh-btn-flush`).
pub(super) const KEY_SIDE: f32 = 10.;

pub(super) fn lessons(model: &ProgressModel, lessons: &Lessons, (can_practice, due_reviews): (bool, usize), window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let frame = model.frame.clone();
	let space = model.space.id.clone();
	let quick_check = (due_reviews > 0).then(|| {
		let frame = model.frame.clone();
		let space = model.space.id.clone();
		keys::quiet(PAGE, "quick-check", format!("Quick check ({due_reviews} due)"), cx)
			.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.open_quick_check(space.clone(), cx)))
	});
	let take_mock = can_practice.then(|| {
		let page = model.page.clone();
		keys::quiet(PAGE, "take-mock", "Take a mock", cx).on_click(move |_, window, cx| page.update(cx, |p, cx| p.open_take_mock(window, cx)))
	});
	let cheat_sheet = can_practice.then(|| {
		let target: SharedString = space_sheet_key(&model.space.id).into();
		keys::quiet(PAGE, "cheat-sheet", "Cheat sheet", cx).on_click(go_to(&model.frame, Place::CheatSheet(target), window))
	});
	let see_all = keys::plain(PAGE, "see-all-study", "See all in Study", cx)
		.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.open_study_for_space(space.clone(), true, cx)));
	let actions = h_flex().flex_wrap().items_center().gap(px(6.)).children(quick_check).children(take_mock).children(cheat_sheet).child(see_all);
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap_x(px(16.))
		.gap_y(px(8.))
		.child(Words::new("Lessons", Role::Display, tokens.text.one).named(PAGE, "lessons"))
		.child(actions);
	let none = (lessons.total_count == 0).then(|| Words::new("No lessons yet.", Role::Ui, tokens.text.two).named(PAGE, "no-lessons"));
	// The columns every row takes, so titles start at one edge and answers end at one.
	let day_w = lessons.rows.iter().filter_map(|row| row.day.as_deref()).map(|day| width_of(day, Role::Count, window, cx)).fold(px(0.), Pixels::max).ceil();
	let answers_w = lessons.rows.iter().map(|row| answers_width(row.answers.len())).fold(px(0.), Pixels::max);
	let more_w = more_width(window, cx);
	let rows: Vec<AnyElement> = lessons.rows.iter().map(|row| lesson_row(model, row, (day_w, more_w, answers_w), window, cx)).collect();
	let list = (!rows.is_empty()).then(|| v_flex().mx(px(-ROW_SIDE)).gap(px(2.)).children(rows));
	sheet(Some(model.space.color_index), cx)
		.id(reg("progress:lessons"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(head)
		.children(none)
		.children(list)
		.test_support()
		.into_any_element()
}

/// The width of a row's More key, which its place keeps while the key is hidden.
pub(super) fn more_width(window: &Window, cx: &App) -> Pixels {
	(width_of("More", Role::Key, window, cx) + px(KEY_SIDE * 2.)).ceil()
}

fn answers_width(count: usize) -> Pixels {
	if count == 0 { px(0.) } else { px(count as f32 * ANSWER + (count - 1) as f32 * ANSWER_GAP) }
}

/// Which lesson a More menu is for, and its ids.
pub(super) struct LessonMenuSpec<'a> {
	pub(super) chat_id: &'a SharedString,
	pub(super) title: &'a SharedString,
	pub(super) menu_id: &'a str,
	pub(super) thing: &'a str,
}

/// Shared lesson More menu for Progress rows and Continue card: Rename, Export as Markdown, Move
/// to another space, and Delete.
pub(super) fn lesson_more_menu(model: &ProgressModel, spec: LessonMenuSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::quiet(PAGE, spec.thing, "More", cx).small();
	let page = model.page.clone();
	let chat_id = spec.chat_id.clone();
	let title = spec.title.clone();
	let menu_el = menu::menu_lazy(
		SharedString::from(spec.menu_id.to_owned()),
		trigger,
		Anchor::TopRight,
		move || {
			let (p_ren, id_ren, title_ren) = (page.clone(), chat_id.clone(), title.clone());
			let (p_exp, id_exp) = (page.clone(), chat_id.clone());
			let (p_mov, id_mov, title_mov) = (page.clone(), chat_id.clone(), title.clone());
			let (p_del, id_del, title_del) = (page, chat_id, title);
			vec![
				MenuItem {
					id: "lesson-rename".into(),
					square: None,
					label: "Rename".into(),
					end: None,
					danger: false,
					on_pick: Rc::new(move |window, cx| p_ren.update(cx, |p, cx| p.start_rename(id_ren.clone(), title_ren.clone(), window, cx))),
				},
				MenuItem {
					id: "lesson-export".into(),
					square: None,
					label: "Export as Markdown".into(),
					end: None,
					danger: false,
					on_pick: Rc::new(move |_, cx| p_exp.update(cx, |p, cx| p.export_lesson(id_exp.clone(), cx))),
				},
				MenuItem {
					id: "lesson-move".into(),
					square: None,
					label: "Move to another space".into(),
					end: None,
					danger: false,
					on_pick: Rc::new(move |window, cx| p_mov.update(cx, |p, cx| p.open_move_lesson(id_mov.clone(), title_mov.clone(), window, cx))),
				},
				MenuItem {
					id: "lesson-delete".into(),
					square: None,
					label: "Delete".into(),
					end: None,
					danger: true,
					on_pick: Rc::new(move |window, cx| p_del.update(cx, |p, cx| p.open_delete_lesson(id_del.clone(), title_del.clone(), window, cx))),
				},
			]
		},
		window,
		cx,
	);
	div()
		.flex_none()
		.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(menu_el)
		.into_any_element()
}

fn lesson_row(model: &ProgressModel, row: &Row, (day_w, more_w, answers_w): (Pixels, Pixels, Pixels), window: &mut Window, cx: &mut App) -> AnyElement {
	let (renaming_input, rename_failed) = {
		let state = model.page.read(cx);
		let input = state.actions.renaming.as_ref().filter(|(id, _, _)| id == &row.chat_id).map(|(_, inp, _)| inp.clone());
		let failed = state.actions.rename_failed.as_ref() == Some(&row.chat_id);
		(input, failed)
	};
	let tokens = &cx.look().tokens;
	let day = div().w(day_w).flex_none().children(row.day.clone().map(|day| Words::new(day, Role::Count, tokens.text.two).named(PAGE, &format!("day-{}", row.chat_id))));
	if let Some(input) = renaming_input {
		return h_flex()
			.w_full()
			.h(px(ROW))
			.px(px(ROW_SIDE))
			.gap(px(COLUMNS_APART))
			.child(day)
			.child(div().flex_1().min_w_0().child(field(PAGE, &format!("rename-{}", row.chat_id), &input, None, window, cx)))
			.into_any_element();
	}
	let thing = format!("lesson-{}", row.chat_id);
	let menu_id = format!("progress-more:{}", row.chat_id);
	let open = popup::is_shown(&menu_id, cx);
	let more_thing = format!("more-{}", row.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &row.chat_id, title: &row.title, menu_id: &menu_id, thing: &more_thing }, window, cx);
	let tokens = &cx.look().tokens;
	let spot = tokens.spot(Some(model.space.color_index));
	let title = Words::new(row.title.clone(), Role::Section, tokens.text.one).named(PAGE, &thing).cut();
	let answers = || h_flex().w(answers_w).flex_none().justify_end().gap(px(ANSWER_GAP)).children(row.answers.iter().map(|outcome| outcome_square(*outcome, cx)));
	let end = |more: Option<AnyElement>| h_flex().flex_none().gap(px(COLUMNS_APART)).child(div().w(more_w).flex().justify_center().children(more)).child(answers());
	let key = Key::new(ctl(PAGE, &thing), KeyKind::Flat)
		.aria_label(row.title.clone())
		.row_accent(spot)
		.w_full()
		.h(px(ROW))
		.px(px(ROW_SIDE))
		.gap(px(COLUMNS_APART))
		.corner(tokens.radius.row)
		.child(day)
		.child(div().flex_1().min_w_0().flex().child(title))
		.end(end(None), end(Some(more)))
		.keep_end(open);
	let key = match &row.tip {
		Some(tip) => key.tip(tip.clone()),
		None => key,
	};
	let row_el = key.on_click(go_to(&model.frame, Place::SavedLesson(row.chat_id.clone()), window)).into_any_element();
	if rename_failed {
		v_flex()
			.w_full()
			.gap(px(2.))
			.child(row_el)
			.child(div().px(px(ROW_SIDE)).child(Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, &format!("rename-err-{}", row.chat_id))))
			.into_any_element()
	} else {
		row_el
	}
}

/// Draws one `14×14 px` outcome square with both color and an unmistakable shape cue so colorblind
/// learners can tell outcomes apart at a glance: Right = check, Hinted = dash, Wrong = cross,
/// DontKnow = hollow outlined square. Uses stroked paths instead of per-pixel quads so Progress
/// stays inside its scroll-perf quad budget while keeping `2–3 px` inner margin inside `14×14`.
fn outcome_square(outcome: Outcome, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if outcome == Outcome::DontKnow {
		return div()
			.size(px(ANSWER))
			.flex_none()
			.border_2()
			.border_color(tokens.text.three)
			.bg(tokens.surface.track.opacity(0.35))
			.into_any_element();
	}
	let bg = outcome_color(outcome, cx);
	let mark = if (bg.l - tokens.surface.page.l).abs() >= (bg.l - tokens.text.one.l).abs() { tokens.surface.page } else { tokens.text.one };
	div()
		.size(px(ANSWER))
		.flex_none()
		.relative()
		.bg(bg)
		.child(
			canvas(
				|_, _, _| {},
				move |bounds, (), window, _| {
					let pt = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
					let stroke_seg = |pts: &[(f32, f32)], width: f32, window: &mut Window| {
						let Some((first, rest)) = pts.split_first() else { return };
						let mut path = PathBuilder::stroke(px(width));
						path.move_to(pt(first.0, first.1));
						for &(x, y) in rest {
							path.line_to(pt(x, y));
						}
						if let Ok(built) = path.build() {
							window.paint_path(built, mark);
						}
					};
					match outcome {
						Outcome::Right => stroke_seg(&[(3.2, 7.2), (5.8, 9.8), (10.8, 4.4)], 1.8, window),
						Outcome::Hinted => stroke_seg(&[(3.2, 7.0), (10.8, 7.0)], 2.0, window),
						Outcome::Wrong => {
							stroke_seg(&[(3.8, 3.8), (10.2, 10.2)], 1.8, window);
							stroke_seg(&[(10.2, 3.8), (3.8, 10.2)], 1.8, window);
						}
						Outcome::DontKnow => {}
					}
				},
			)
			.absolute()
			.inset_0(),
		)
		.into_any_element()
}

/// Right in the right color, wrong in the wrong one, solved with hints on the ramp's middle step,
/// "I don't know" on the track.
fn outcome_color(outcome: Outcome, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match outcome {
		Outcome::Right => tokens.status.right,
		Outcome::Hinted => tokens.status.ramp[2],
		Outcome::Wrong => tokens.status.wrong,
		Outcome::DontKnow => tokens.surface.track,
	}
}
