//! Quiet's Lessons card on a space's Progress: its head with "Study something new", then the
//! finished lessons newest first as flat rows, the day said once where it changes, with "Show all"
//! for the rest. A row draws its day, its title and its answers as squares, every title starting
//! at one edge and every run of answers ending at one; More shows under the pointer. Clicking a
//! finished lesson opens its detail in the side column, or in the page's place on a narrow page.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ClickEvent, Entity, Hsla, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use crate::frame::go_to;
use crate::kit::corner_room;
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::progress::{Detail, Lessons, ProgressModel, ProgressPage, Row};
use crate::reading::math_line;
use crate::records::space_study::Outcome;

const ROW: f32 = 40.;
/// A row's sides, which reach this far past the card's inset.
pub(super) const ROW_SIDE: f32 = 12.;
/// Between a row's columns: the day, the title, More and the answers.
const COLUMNS_APART: f32 = 16.;
/// An answer's square and the gap between squares.
const ANSWER: f32 = 12.;
const ANSWER_GAP: f32 = 3.;
/// A word key's sides, which "More" sits between and a flush key's words line up past
/// (`.lh-btn-flush`).
pub(super) const KEY_SIDE: f32 = 10.;

pub(super) fn lessons(model: &ProgressModel, lessons: &Lessons, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let new = model.has_space.then(|| {
		let frame = model.frame.clone();
		let space = model.space.id.clone();
		keys::plain(PAGE, "study-new", "Study something new", cx)
			.gap(px(10.))
			.children(keys::keycap("new-session", tokens.text.one, PAGE, "study-new-key"))
			.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.study_in(space.clone(), cx)))
	});
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap_x(px(16.))
		.gap_y(px(8.))
		.child(Words::new("Lessons", Role::Display, tokens.text.one).named(PAGE, "lessons"))
		.children(new);
	let none = (lessons.total_count == 0).then(|| Words::new("No lessons yet.", Role::Ui, tokens.text.two).named(PAGE, "no-lessons"));
	// The columns every row takes, so titles start at one edge and answers end at one.
	let day_w = lessons.rows.iter().filter_map(|row| row.day.as_deref()).map(|day| width_of(day, Role::Count, window, cx)).fold(px(0.), Pixels::max).ceil();
	let answers_w = lessons.rows.iter().map(|row| answers_width(row.answers.len())).fold(px(0.), Pixels::max);
	let more_w = more_width(window, cx);
	let rows: Vec<AnyElement> = lessons.rows.iter().map(|row| lesson_row(model, row, (day_w, more_w, answers_w), window, cx)).collect();
	let list = (!rows.is_empty()).then(|| v_flex().mx(px(-ROW_SIDE)).gap(px(2.)).children(rows));
	let show_all = lessons.show_all.map(|all| {
		let page = model.page.clone();
		div().ml(px(-KEY_SIDE)).child(keys::quiet(PAGE, "lessons-show-all", format!("Show all {all}"), cx).on_click(move |_, _, cx| page.update(cx, ProgressPage::show_all_lessons)))
	});
	sheet(model.has_space.then_some(model.space.color_index), cx)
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
		.children(show_all)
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

/// Shared lesson More menu for Progress rows, Continue card, and Detail sheet: Rename, Export as
/// Markdown, Move to another space, and Delete.
pub(super) fn lesson_more_menu(model: &ProgressModel, spec: LessonMenuSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::quiet(PAGE, spec.thing, "More", cx).small();
	let (p_ren, id_ren, title_ren) = (model.page.clone(), spec.chat_id.clone(), spec.title.clone());
	let (p_exp, id_exp) = (model.page.clone(), spec.chat_id.clone());
	let (p_mov, id_mov, title_mov) = (model.page.clone(), spec.chat_id.clone(), spec.title.clone());
	let (p_del, id_del, title_del) = (model.page.clone(), spec.chat_id.clone(), spec.title.clone());
	let items = vec![
		MenuItem {
			id: "lesson-rename".into(),
			lead: MenuLead::Icon(IconName::Pencil),
			label: "Rename".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| p_ren.update(cx, |p, cx| p.start_rename(id_ren.clone(), title_ren.clone(), window, cx))),
		},
		MenuItem {
			id: "lesson-export".into(),
			lead: MenuLead::Icon(IconName::Download),
			label: "Export as Markdown".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |_, cx| p_exp.update(cx, |p, cx| p.export_lesson(id_exp.clone(), cx))),
		},
		MenuItem {
			id: "lesson-move".into(),
			lead: MenuLead::Icon(IconName::FolderInput),
			label: "Move to another space".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| p_mov.update(cx, |p, cx| p.open_move_lesson(id_mov.clone(), title_mov.clone(), window, cx))),
		},
		MenuItem {
			id: "lesson-delete".into(),
			lead: MenuLead::Icon(IconName::Trash),
			label: "Delete".into(),
			hint: None,
			tip: None,
			danger: true,
			on_pick: Rc::new(move |window, cx| p_del.update(cx, |p, cx| p.open_delete_lesson(id_del.clone(), title_del.clone(), window, cx))),
		},
	];
	div()
		.flex_none()
		.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(menu::menu(SharedString::from(spec.menu_id.to_owned()), trigger, Anchor::TopRight, items, window, cx))
		.into_any_element()
}

fn lesson_row(model: &ProgressModel, row: &Row, (day_w, more_w, answers_w): (Pixels, Pixels, Pixels), window: &mut Window, cx: &mut App) -> AnyElement {
	let (renaming_input, rename_failed) = {
		let state = model.page.read(cx);
		let input = (!row.picked).then(|| state.actions.renaming.as_ref().filter(|(id, _, _)| id == &row.chat_id).map(|(_, inp, _)| inp.clone())).flatten();
		let failed = !row.picked && state.actions.rename_failed.as_ref() == Some(&row.chat_id);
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
	let spot = tokens.spot(model.has_space.then_some(model.space.color_index));
	let title = Words::new(row.title.clone(), Role::Section, tokens.text.one).named(PAGE, &thing).cut();
	let answers = || h_flex().w(answers_w).flex_none().justify_end().gap(px(ANSWER_GAP)).children(row.answers.iter().map(|outcome| div().size(px(ANSWER)).flex_none().bg(outcome_color(*outcome, cx))));
	let end = |more: Option<AnyElement>| h_flex().flex_none().gap(px(COLUMNS_APART)).child(div().w(more_w).flex().justify_center().children(more)).child(answers());
	let key = Key::new(ctl(PAGE, &thing), KeyKind::Flat)
		.row_accent(spot)
		.w_full()
		.h(px(ROW))
		.px(px(ROW_SIDE))
		.gap(px(COLUMNS_APART))
		.corner(tokens.radius.row)
		.selected(row.picked)
		.child(day)
		.child(div().flex_1().min_w_0().flex().child(title))
		.end(end(None), end(Some(more)))
		.keep_end(open);
	let key = match &row.tip {
		Some(tip) => key.tip(tip.clone()),
		None => key,
	};
	let (page, id) = (model.page.clone(), row.chat_id.clone());
	let row_el = key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick_lesson(id.clone(), cx))).into_any_element();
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

/// A finished lesson's detail: its title with a close key, its day and how many questions it
/// asked, each question with how it went, and its keys. Beside the list (`beside`, the most it may
/// take of the page's height) it scrolls on its own past that height, so its top stays in sight;
/// on a narrow page "Back" stands above it and the page scrolls it.
pub(super) fn detail_view(model: &ProgressModel, detail: &Detail, beside: Option<Pixels>, window: &mut Window, cx: &mut App) -> AnyElement {
	let narrow = beside.is_none();
	let menu_id = format!("progress-detail-more:{}", detail.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &detail.chat_id, title: &detail.title, menu_id: &menu_id, thing: "detail-more" }, window, cx);
	let tokens = &cx.look().tokens;
	let close = |page: &Entity<ProgressPage>| {
		let page = page.clone();
		move |_: &ClickEvent, _: &mut Window, cx: &mut App| page.update(cx, ProgressPage::close_detail)
	};
	let back = narrow.then(|| {
		Key::new(ctl(PAGE, "detail-back"), KeyKind::Flat)
			.h(tokens.size.key)
			.px(px(10.))
			.gap(px(4.))
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(tokens.text.two))
			.child(Words::new("Back", Role::Key, tokens.text.two).named(PAGE, "detail-back"))
			.on_click(close(&model.page))
	});
	let (renaming_input, rename_failed) = {
		let state = model.page.read(cx);
		let input = state.actions.renaming.as_ref().filter(|(id, _, _)| id == &detail.chat_id).map(|(_, inp, _)| inp.clone());
		let failed = state.actions.rename_failed.as_ref() == Some(&detail.chat_id);
		(input, failed)
	};
	let title_inner: AnyElement = if let Some(input) = renaming_input {
		field(PAGE, "detail-rename", &input, None, window, cx)
	} else {
		Words::new(detail.title.clone(), Role::Title, cx.look().tokens.text.one).named(PAGE, "detail-title").clamped(3).into_any_element()
	};
	let tokens = &cx.look().tokens;
	let close_key = (!narrow).then(|| keys::icon(PAGE, "detail-close", PixelGlyph::Close, "Close", cx).on_click(close(&model.page)));
	let title = h_flex().w_full().items_start().gap(px(8.)).child(div().flex_1().min_w_0().child(title_inner)).children(close_key);
	let rename_err = rename_failed.then(|| Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, "detail-rename-err"));
	let questions = detail.questions.iter().enumerate().map(|(at, (outcome, question))| question_row(at, *outcome, question, cx));
	let keys = h_flex()
		.gap(px(4.))
		.child(keys::plain(PAGE, "detail-open", "Open lesson", cx).on_click(go_to(&model.frame, Place::SavedLesson(detail.chat_id.clone()), window)))
		.child(more);
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.children(back)
		.child(title)
		.children(rename_err)
		.child(Words::new(detail.line.clone(), Role::Body, tokens.text.two).named(PAGE, "detail-line"))
		.child(v_flex().w_full().gap(px(10.)).children(questions))
		.child(keys.pt(px(8.)));
	let detail = sheet(model.has_space.then_some(model.space.color_index), cx)
		.id(reg("progress:detail"))
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.child(body)
		.test_support();
	match beside {
		Some(most) => div().id(reg("scroll:progress:detail")).w_full().max_h(most).overflow_y_scroll().child(detail).child(corner_room::foot(cx)).test_support().into_any_element(),
		None => detail.into_any_element(),
	}
}

/// A question's verdict mark (a check, a cross, or a dash for "Didn't know") and its first line.
fn question_row(at: usize, outcome: Outcome, question: &SharedString, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (icon, color) = match outcome {
		Outcome::Right => (IconName::Check, tokens.status.right),
		Outcome::Hinted => (IconName::Check, tokens.status.ramp[2]),
		Outcome::Wrong => (IconName::Close, tokens.status.wrong),
		Outcome::DontKnow => (IconName::Minus, tokens.text.three),
	};
	h_flex()
		.w_full()
		.items_start()
		.gap(px(10.))
		.child(div().pt(px(3.)).flex_none().child(Icon::new(icon).size(px(16.)).text_color(color)))
		.child(in_role(Role::Body, tokens.text.one, cx).flex_1().min_w_0().child(math_line(SharedString::from(format!("detail-q-{at}")), question.clone()).max_lines(2)))
		.into_any_element()
}
