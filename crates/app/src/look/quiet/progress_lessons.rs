//! Quiet's lessons on a space's Progress: the label row with "Study something new", then the
//! finished lessons grouped by day, each under a head that folds it, its chevron turning and its
//! rows' height gliding. A row draws only what differs from row to row: the title, and the steps,
//! problems or answers drawn, with their counts in its tooltip. Clicking a finished lesson opens
//! its detail beside the list, or in the column's place on a narrow page.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ClickEvent, Entity, Hsla, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use crate::frame::go_to;
use crate::kit::field::field;
use crate::kit::fold::{self, FoldSpec};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::progress::{Detail, Group, Lessons, Marks, ProgressModel, ProgressPage, Row};
use crate::reading::math_line;
use crate::records::progress::Count;
use crate::records::space_study::Outcome;

const ROW: f32 = 44.;
/// A row's title starts this far in from its group's chevron.
const TITLE_IN: f32 = 28.;
/// The narrowest a row's title is.
const TITLE_LEAST: f32 = 200.;
/// A step or problem block, and an answer's square.
const BLOCK: (f32, f32) = (14., 4.);
const ANSWER: f32 = 8.;
const MARK_GAP: f32 = 3.;
/// Answers drawn before the rest are counted.
const ANSWERS_SHOWN: usize = 16;
const ICON_KEY: f32 = 28.;

pub(super) fn lessons(model: &ProgressModel, lessons: &Lessons, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let new = model.has_space.then(|| {
		let frame = model.frame.clone();
		let space = model.space.id.clone();
		Key::new(ctl(PAGE, "study-new"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(px(10.))
			.gap(px(6.))
			.child(Icon::new(IconName::Plus).size(px(14.)).text_color(tokens.text.two))
			.child(Words::new("Study something new", Role::Key, tokens.text.two).named(PAGE, "study-new"))
			.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.study_in(space.clone(), cx)))
	});
	let count = (lessons.count > 0).then(|| Words::new(lessons.count.to_string(), Role::Count, tokens.text.three).named(PAGE, "lessons-count"));
	let label = h_flex()
		.w_full()
		.min_h(px(48.))
		.items_center()
		.gap(px(10.))
		.child(Words::new("Lessons", Role::Display, tokens.text.one).named(PAGE, "lessons"))
		.children(count)
		.child(div().flex_1())
		.children(new);
	let body: Vec<AnyElement> = if lessons.groups.is_empty() {
		if lessons.total_count == 0 {
			let empty_words = if model.has_space { "No lessons in this space yet." } else { "No finished lessons without a space yet." };
			vec![Words::new(empty_words, Role::Body, tokens.text.three).named(PAGE, "no-lessons").into_any_element()]
		} else {
			Vec::new()
		}
	} else {
		lessons.groups.iter().map(|shown| group(model, shown, window, cx)).collect()
	};
	sheet(model.has_space.then_some(model.space.color_index), cx)
		.id(reg("progress:lessons"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(label)
		.children(body)
		.test_support()
		.into_any_element()
}

fn group(model: &ProgressModel, group: &Group, window: &mut Window, cx: &mut App) -> AnyElement {
	// A group is named in ids by its name, which no other group has: "group-last-week". Its moves
	// are kept by its key, which stays with its lessons when the day turns.
	let at = group.name.to_lowercase().replace(' ', "-");
	let (page, key) = (model.page.clone(), group.key.clone());
	let rows: Vec<AnyElement> = if group.open { group.rows.iter().map(|row| lesson_row(model, row, window, cx)).collect() } else { Vec::new() };
	let show_all = group.show_all.filter(|_| group.open).map(|all| {
		let (page, key) = (model.page.clone(), group.key.clone());
		keys::quiet(PAGE, &format!("show-all-{at}"), format!("Show all {all}"), cx).h(cx.look().tokens.size.bar_key).on_click(move |_, _, cx| page.update(cx, |page, cx| page.show_whole(key.clone(), cx)))
	});
	let body = v_flex().w_full().children(rows).children(show_all);
	let spec = FoldSpec {
		page: PAGE,
		thing: format!("group-{at}").into(),
		motion_key: format!("progress:group:{}", group.key).into(),
		title: group.name.clone(),
		count: Some(group.count.to_string().into()),
		open: group.open,
		card: false,
	};
	fold::fold(spec, body, move |_, _, cx| page.update(cx, |page, cx| page.fold(key.clone(), cx)), window, cx)
}

/// Identity and button sizing for a shared lesson More menu trigger.
pub(super) struct LessonMenuSpec<'a> {
	pub(super) chat_id: &'a SharedString,
	pub(super) title: &'a SharedString,
	pub(super) menu_id: &'a str,
	pub(super) thing: &'a str,
	pub(super) icon_size: Pixels,
}

/// Shared lesson More menu for Progress rows, Continue card, and Detail sheet: Rename, Export as
/// Markdown, Move to another space, and Delete.
pub(super) fn lesson_more_menu(model: &ProgressModel, spec: LessonMenuSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::icon(PAGE, spec.thing, PixelGlyph::More, "More", cx).size(spec.icon_size);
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

fn lesson_row(model: &ProgressModel, row: &Row, window: &mut Window, cx: &mut App) -> AnyElement {
	let (renaming_input, rename_failed) = {
		let state = model.page.read(cx);
		let in_detail = row.picked;
		let input = (!in_detail)
			.then(|| state.actions.renaming.as_ref().filter(|(id, _, _)| id == &row.chat_id).map(|(_, inp, _)| inp.clone()))
			.flatten();
		let failed = !in_detail && state.actions.rename_failed.as_ref() == Some(&row.chat_id);
		(input, failed)
	};
	if let Some(input) = renaming_input {
		return h_flex()
			.w_full()
			.h(px(ROW))
			.px(px(fold::HEAD_SIDE))
			.gap(px(12.))
			.child(div().w(px(TITLE_IN - 12.)).flex_none())
			.child(div().flex_1().min_w_0().child(field(PAGE, &format!("rename-{}", row.chat_id), &input, None, window, cx)))
			.into_any_element();
	}
	let thing = format!("lesson-{}", row.chat_id);
	let menu_id = format!("progress-more:{}", row.chat_id);
	let open = popup::is_shown(&menu_id, cx);
	let more_thing = format!("more-{}", row.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &row.chat_id, title: &row.title, menu_id: &menu_id, thing: &more_thing, icon_size: px(ICON_KEY) }, window, cx);
	let tokens = &cx.look().tokens;
	let spot = tokens.spot(model.has_space.then_some(model.space.color_index));
	let title = Words::new(row.title.clone(), Role::Body, tokens.text.one).named(PAGE, &thing).cut();
	let key = Key::new(ctl(PAGE, &thing), KeyKind::Flat)
		.row_accent(spot)
		.w_full()
		.h(px(ROW))
		.px(px(fold::HEAD_SIDE))
		.gap(px(12.))
		.corner(tokens.radius.row)
		.selected(row.picked)
		.child(div().w(px(TITLE_IN - 12.)).flex_none())
		.child(div().flex_1().min_w(px(TITLE_LEAST)).flex().child(title))
		.child(marks(&row.marks, model.space.color_index, cx))
		.end(div().w(px(ICON_KEY)).flex_none(), more)
		.keep_end(open);
	let key = match &row.tip {
		Some(tip) => key.tip(tip.clone()),
		None => key,
	};
	let row_el = if row.unfinished {
		key.on_click(go_to(&model.frame, Place::SavedLesson(row.chat_id.clone()), window)).into_any_element()
	} else {
		let (page, id) = (model.page.clone(), row.chat_id.clone());
		key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick_lesson(id.clone(), cx))).into_any_element()
	};
	if rename_failed {
		v_flex()
			.w_full()
			.gap(px(2.))
			.child(row_el)
			.child(div().pl(px(TITLE_IN + fold::HEAD_SIDE)).child(Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, &format!("rename-err-{}", row.chat_id))))
			.into_any_element()
	} else {
		row_el
	}
}

/// A row's data, drawn: steps or problems as blocks (done ones in the supporting tone, the current
/// one in the space's color), or a finished lesson's answers as squares.
fn marks(marks: &Marks, color_index: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	match marks {
		Marks::Blocks(Count { done, total }) => {
			let block = |at: u32| {
				let fill = if at < *done { tokens.text.two } else if at == *done { tokens.spaces[color_index].fill } else { tokens.surface.track };
				div().w(px(BLOCK.0)).h(px(BLOCK.1)).flex_none().rounded(px(1.)).bg(fill)
			};
			h_flex().flex_none().gap(px(MARK_GAP)).children((0..*total).map(block)).into_any_element()
		}
		Marks::Answers(outcomes) => {
			let square = |outcome: &Outcome| div().size(px(ANSWER)).flex_none().rounded(px(1.5)).bg(outcome_color(*outcome, cx));
			let rest = outcomes.len().saturating_sub(ANSWERS_SHOWN);
			let more = (rest > 0).then(|| Words::new(format!("+{rest}"), Role::Ui, tokens.text.three));
			h_flex().flex_none().gap(px(MARK_GAP)).children(outcomes.iter().take(ANSWERS_SHOWN).map(square)).children(more).into_any_element()
		}
		Marks::None => div().into_any_element(),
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
	let key_size = cx.look().tokens.size.key;
	let menu_id = format!("progress-detail-more:{}", detail.chat_id);
	let more = lesson_more_menu(model, LessonMenuSpec { chat_id: &detail.chat_id, title: &detail.title, menu_id: &menu_id, thing: "detail-more", icon_size: key_size }, window, cx);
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
		Some(most) => div().id(reg("scroll:progress:detail")).w_full().max_h(most).overflow_y_scroll().child(detail).test_support().into_any_element(),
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
