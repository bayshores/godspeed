//! Quiet's lessons on a space's Progress: the label row with "Study something new", then the
//! groups ("Unfinished", then the finished lessons by day), each under a head that folds it, its
//! chevron turning and its rows' height gliding. A row draws only what differs from row to row:
//! the title, and the steps, problems or answers drawn, with their counts in its tooltip. An
//! unfinished lesson opens on a click; a finished one opens its detail beside the list, or in the
//! column's place on a narrow page.

use std::f32::consts::FRAC_PI_2;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, Entity, Hsla, Pixels, Radians, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::not_built;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::motion::{self, Travel};
use crate::pages::Place;
use crate::pages::progress::{Detail, Group, Lessons, Marks, ProgressModel, ProgressPage, Row};
use crate::records::progress::Count;
use crate::reading::math_line;
use crate::records::space_study::Outcome;

const HEAD: f32 = 32.;
const ROW: f32 = 44.;
/// A row's title starts this far in from its group's chevron.
const TITLE_IN: f32 = 28.;
/// A row's sides, and its group head's.
const SIDE: f32 = 8.;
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
	let frame = model.frame.clone();
	let space = model.space.id.clone();
	let new = Key::new(ctl(PAGE, "study-new"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.gap(px(6.))
		.child(Icon::new(IconName::Plus).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Study something new", Role::Key, tokens.text.two).named(PAGE, "study-new"))
		.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.study_in(space.clone(), cx)));
	let count = (lessons.count > 0).then(|| Words::new(lessons.count.to_string(), Role::Body, tokens.text.three).named(PAGE, "lessons-count"));
	let label = h_flex().w_full().gap(px(8.)).child(Words::new("Lessons", Role::Body, tokens.text.two).named(PAGE, "lessons")).children(count).child(div().flex_1()).child(new);
	let body: Vec<AnyElement> = if lessons.groups.is_empty() {
		vec![Words::new("No lessons in this space yet.", Role::Body, tokens.text.three).named(PAGE, "no-lessons").into_any_element()]
	} else {
		lessons.groups.iter().map(|shown| group(model, shown, window, cx)).collect()
	};
	v_flex().id(reg("progress:lessons")).w_full().gap(px(8.)).child(label).children(body).test_support().into_any_element()
}

fn group(model: &ProgressModel, group: &Group, window: &mut Window, cx: &mut App) -> AnyElement {
	// A group is named in ids by its name, which no other group has: "group-last-week". Its moves
	// are kept by its key, which stays with its lessons when the day turns.
	let at = group.name.to_lowercase().replace(' ', "-");
	let turn = window.with_element_namespace(ElementId::Name(format!("group:{}", group.key).into()), |window| motion::to("chevron", if group.open { FRAC_PI_2 } else { 0. }, cx.look().moves.turn, Travel::Place, window, cx));
	let tokens = &cx.look().tokens;
	let (page, key) = (model.page.clone(), group.key.clone());
	let head = Key::new(ctl(PAGE, &format!("group-{at}")), KeyKind::Flat)
		.w_full()
		.h(px(HEAD))
		.px(px(SIDE))
		.gap(px(6.))
		.corner(tokens.radius.block)
		.child(Icon::new(IconName::ChevronRight).size(px(14.)).text_color(tokens.text.three).rotate(Radians(turn)))
		.child(Words::new(group.name.clone(), Role::Key, tokens.text.one).named(PAGE, &format!("group-{at}")))
		.child(Words::new(group.count.to_string(), Role::Ui, tokens.text.three).named(PAGE, &format!("group-{at}-count")))
		.on_click(move |_, _, cx| page.update(cx, |page, cx| page.fold(key.clone(), cx)));
	// The head's own fill at rest, under the key's clear one.
	let head = div().w_full().rounded(tokens.radius.block).bg(tokens.surface.hover).child(head);
	let rows: Vec<AnyElement> = if group.open { group.rows.iter().map(|row| lesson_row(model, row, window, cx)).collect() } else { Vec::new() };
	let show_all = group.show_all.filter(|_| group.open).map(|all| {
		let (page, key) = (model.page.clone(), group.key.clone());
		keys::quiet(PAGE, &format!("show-all-{at}"), format!("Show all {all}"), cx).h(cx.look().tokens.size.bar_key).on_click(move |_, _, cx| page.update(cx, |page, cx| page.show_whole(key.clone(), cx)))
	});
	let body = v_flex().w_full().children(rows).children(show_all);
	v_flex().w_full().gap(px(2.)).child(head).child(glide(&format!("progress:group:{}", group.key), body, window, cx)).into_any_element()
}

fn lesson_row(model: &ProgressModel, row: &Row, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("lesson-{}", row.chat_id);
	let title = Words::new(row.title.clone(), Role::Body, tokens.text.one).named(PAGE, &thing).cut();
	let more = keys::own_press(keys::icon(PAGE, &format!("more-{}", row.chat_id), IconName::Ellipsis, "More", cx).size(px(ICON_KEY)).tip(not_built::tip("The lesson's menu")));
	let key = Key::new(ctl(PAGE, &thing), KeyKind::Flat)
		.w_full()
		.h(px(ROW))
		.px(px(SIDE))
		.gap(px(12.))
		.corner(tokens.radius.row)
		.selected(row.picked)
		.child(div().w(px(TITLE_IN - 12.)).flex_none())
		.child(div().flex_1().min_w(px(TITLE_LEAST)).flex().child(title))
		.child(marks(&row.marks, model.space.color_index, cx))
		.end(div().w(px(ICON_KEY)).flex_none(), more);
	let key = match &row.tip {
		Some(tip) => key.tip(tip.clone()),
		None => key,
	};
	if row.unfinished {
		return key.on_click(go_to(&model.frame, Place::SavedLesson(row.chat_id.clone()), window)).into_any_element();
	}
	let (page, id) = (model.page.clone(), row.chat_id.clone());
	key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick_lesson(id.clone(), cx))).into_any_element()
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
pub(super) fn detail_view(model: &ProgressModel, detail: &Detail, beside: Option<Pixels>, window: &mut Window, cx: &App) -> AnyElement {
	let narrow = beside.is_none();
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
			.child(Icon::new(IconName::ChevronLeft).size(px(14.)).text_color(tokens.text.two))
			.child(Words::new("Back", Role::Key, tokens.text.two).named(PAGE, "detail-back"))
			.on_click(close(&model.page))
	});
	let close_key = (!narrow).then(|| keys::icon(PAGE, "detail-close", IconName::Close, "Close", cx).on_click(close(&model.page)));
	let title = h_flex().w_full().items_start().gap(px(8.)).child(div().flex_1().min_w_0().child(Words::new(detail.title.clone(), Role::Title, tokens.text.one).named(PAGE, "detail-title").clamped(3))).children(close_key);
	let questions = detail.questions.iter().enumerate().map(|(at, (outcome, question))| question_row(at, *outcome, question, cx));
	let keys = h_flex()
		.gap(px(4.))
		.child(keys::plain(PAGE, "detail-open", "Open lesson", cx).on_click(go_to(&model.frame, Place::SavedLesson(detail.chat_id.clone()), window)))
		.child(keys::icon(PAGE, "detail-more", IconName::Ellipsis, "More", cx).size(tokens.size.key).tip(not_built::tip("The lesson's menu")));
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.children(back)
		.child(title)
		.child(Words::new(detail.line.clone(), Role::Body, tokens.text.two).named(PAGE, "detail-line"))
		.child(v_flex().w_full().gap(px(10.)).children(questions))
		.child(keys.pt(px(8.)));
	let detail = div().id(reg("progress:detail")).w_full().child(body).test_support();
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
