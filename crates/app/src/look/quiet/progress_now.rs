//! Quiet's Now object on a space's Progress: the page's one raised object, holding what to do in
//! the space next and its one main key. A deadline ahead shows its name, the time left in the
//! space's color, its line, its meter and its keys; ticked done here it strikes through and keeps
//! only "Undo". With no deadline ahead it holds the path's next topic, else the topic to work on,
//! else a way to start. When it turns to another thing, the new one slides in from the right, and
//! its height glides.

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Div, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use crate::derive::progress::{CHANGE_PATH_LINE, PATH_LINE};
use crate::frame::go_to;
use crate::kit::deadlines::cards::{BlockSize, count_block, done_block};
use crate::kit::focus;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{done_share, status_blocks, step_blocks};
use crate::kit::meters::{meter, status_color};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, striking};
use crate::kit::pixel::SheetEdge;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::motion::swap::Swap;
use crate::pages::home::Meter;
use crate::pages::progress::{DeadlineNow, Now, PathMark, PathNow, ProgressModel, ProgressPage, Tone};
use crate::pages::{Place, SpacePage};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};

/// Inside a plain Now card (no flush edge block).
const PAD_X: f32 = 24.;
const PAD_TOP: f32 = 20.;
const PAD_BOTTOM: f32 = 24.;

/// Splits a countdown string like `"in 3 days"`, `"5 hours late"`, or `"due now"` into `(num, unit)`
/// for the flush solid DotGothic16 `CountBlock`.
fn split_left_words(raw: &str) -> (SharedString, SharedString) {
	let trimmed = raw.trim();
	let rest = trimmed.strip_prefix("in ").unwrap_or(trimmed);
	if let Some((first, tail)) = rest.split_once(' ')
		&& first.chars().all(|c| c.is_ascii_digit() || c == '<')
	{
		return (first.to_owned().into(), tail.trim().to_owned().into());
	}
	if let Some((first, tail)) = trimmed.split_once(' ') {
		return (first.to_owned().into(), tail.trim().to_owned().into());
	}
	(trimmed.to_owned().into(), SharedString::default())
}

pub(super) fn now_object(model: &ProgressModel, now: &Now, window: &mut Window, cx: &mut App) -> AnyElement {
	let key: SharedString = match now {
		Now::Deadline(deadline) => deadline.id.clone(),
		Now::Path(_) => "path".into(),
		Now::Topic { .. } => "topic".into(),
		Now::NoTopic => "no-topic".into(),
		Now::AllPast => "all-past".into(),
	};
	let swap = window.use_keyed_state("progress:now-swap", cx, |_, _| Swap::new(key.clone()));
	let moves = cx.look().moves.next;
	let drawn = swap.update(cx, |swap, cx| {
		if *swap.shown() != key {
			swap.swap_to(key.clone(), cx);
		}
		swap.drawn(moves, window, cx)
	});
	let body = match now {
		Now::Deadline(deadline) => deadline_body(model, deadline, window, cx),
		Now::Path(path) => padded(path_body(model, path, window, cx)),
		Now::Topic { topic_id, name, status, meter: segments } => {
			let shares: Vec<(f32, Hsla)> = segments.iter().map(|(status, count)| (*count as f32, status_color(*status, cx))).collect();
			let tokens = &cx.look().tokens;
			let (frame, space_id, topic_id) = (model.frame.clone(), model.space.id.clone(), topic_id.to_string());
			let study_key = keys::main(PAGE, "now-main", "Study", cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_topics_lesson(Some(space_id.clone()), vec![topic_id.clone()], cx)));
			let keys = h_flex().gap(px(4.)).child(add_deadline(model, false, window, cx)).child(ask_path(model, PATH_LINE, "now-ask-path", cx)).child(div().flex_1()).child(study_key);
			padded(
				v_flex()
					.child(title_row(Words::new(name.clone(), Role::Display, tokens.text.one).named(PAGE, "now-title").clamped(2).into_any_element(), Some(Words::new(*status, Role::Count, tokens.text.three).named(PAGE, "now-status").into_any_element())))
					.child(line("No deadlines yet.", cx))
					.child(meter_row(meter("progress:now", &shares, 1., None, window, cx), None, cx))
					.child(keys.pt(px(20.)))
					.into_any_element(),
			)
		}
		Now::NoTopic => {
			let keys = h_flex().gap(px(4.)).child(div().flex_1()).child(ask_path(model, PATH_LINE, "now-ask-path", cx)).child(add_deadline(model, true, window, cx));
			padded(starting(("No deadlines yet.", Some("An exam, homework, quiz, project or interview.")), keys, cx))
		}
		Now::AllPast => padded(starting(("Nothing is coming up.", None), h_flex().child(div().flex_1()).child(add_deadline(model, true, window, cx)), cx)),
	};
	let inside = div().w_full().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(body);
	sheet(Some(model.space.color_index), cx)
		.id(reg("progress:now"))
		.w_full()
		.overflow_hidden()
		.child(glide("progress:now", inside, window, cx))
		.test_support()
		.into_any_element()
}

fn padded(inner: AnyElement) -> AnyElement {
	div().w_full().px(px(PAD_X)).pt(px(PAD_TOP)).pb(px(PAD_BOTTOM)).child(inner).into_any_element()
}

/// The title at the left and, beside its first line at the right, what says where it stands.
fn title_row(title: AnyElement, beside: Option<AnyElement>) -> Div {
	h_flex().w_full().items_start().gap(px(16.)).child(div().flex_1().min_w_0().child(title)).children(beside.map(|beside| div().flex_none().child(beside)))
}

fn line(words: impl Into<SharedString>, cx: &App) -> Div {
	div().w_full().pt(px(8.)).child(Words::new(words, Role::Body, cx.look().tokens.text.two).named(PAGE, "now-line").wraps())
}

/// The meter across, with how far it is at its right.
fn meter_row(drawn: AnyElement, ready: Option<String>, cx: &App) -> Div {
	let two = cx.look().tokens.text.two;
	h_flex().w_full().pt(px(18.)).gap(px(12.)).child(div().flex_1().min_w_0().child(drawn)).children(ready.map(|ready| Words::new(ready, Role::Ui, two).named(PAGE, "now-ready")))
}

/// How far a deadline is as blocks (`DeadlineMarks`), with its words under them.
fn marks_row(marks: Div, ready: Option<String>, cx: &App) -> Div {
	let one = cx.look().tokens.text.one;
	v_flex().w_full().pt(px(18.)).gap(px(8.)).child(marks).children(ready.map(|ready| Words::new(ready, Role::Ui, one).named(PAGE, "now-ready")))
}

/// A form with nothing to study yet: its title, its line and its keys.
fn starting((title, said): (&'static str, Option<&'static str>), keys: Div, cx: &App) -> AnyElement {
	let one = cx.look().tokens.text.one;
	v_flex().child(Words::new(title, Role::Display, one).named(PAGE, "now-title").wraps()).children(said.map(|said| line(said, cx))).child(keys.w_full().pt(px(20.))).into_any_element()
}

fn deadline_body(model: &ProgressModel, deadline: &DeadlineNow, window: &mut Window, cx: &mut App) -> AnyElement {
	let color_index = model.space.color_index;
	let (check, strike) = done_share(deadline.done, model.ticks.moment(&deadline.id).as_ref(), window, cx);
	let tokens = &cx.look().tokens;
	let ink = tokens.text.one.interpolate(&tokens.text.three, strike);
	let name = |named: bool| {
		let words = Words::new(deadline.words.title.clone(), Role::Display, ink).clamped(2);
		if named { words.named(PAGE, "now-title") } else { words }
	};
	let deadline_page = Place::Deadline(deadline.id.clone());
	let title = div().id(ctl(PAGE, &format!("now-open-{}", deadline.id))).cursor_pointer().hover(|style| style.underline()).child(striking(name(true), name(false), strike)).on_click(go_to(&model.frame, deadline_page, window)).test_support();
	let space_fill = tokens.spaces[color_index % tokens.spaces.len()].fill;
	let block_bg = match deadline.tone {
		Tone::Ahead | Tone::Soon | Tone::Late => space_fill,
	};
	let (num, unit) = split_left_words(&deadline.left);
	let left_block = count_block(PAGE, ("now-left", "now-left-unit"), (num, unit), (block_bg, tokens.text.on_space, Some(SheetEdge::Left)), BlockSize::Band, cx).into_any_element();
	let stamp_key = format!("progress-now:{}", deadline.id);
	let tick_moment = model.ticks.moment(&deadline.id);
	let done_mark = if deadline.done {
		done_block(PAGE, "now-done-mark", BlockSize::Band, (&stamp_key, tick_moment.as_ref()), window, cx).into_any_element()
	} else {
		let _ = crate::kit::deadlines::cards::done_print_share(&stamp_key, false, None, window, cx);
		done_block(PAGE, "now-done-mark", BlockSize::Band, (&format!("{stamp_key}:idle"), None), window, cx).into_any_element()
	};
	// The count block gives way to the Done stamp as the deadline is ticked done, and back on "Undo".
	let (to, from, share) = if deadline.done { (done_mark, left_block, check) } else { (left_block, done_mark, 1. - check) };
	let edge_block = if share >= 1. {
		to
	} else {
		div()
			.relative()
			.flex_none()
			.flex()
			.items_stretch()
			.child(div().h_full().opacity(share).child(to))
			.child(div().absolute().inset_0().opacity(1. - share).child(from))
			.into_any_element()
	};
	let marks = match &deadline.meter {
		Meter::Topics(statuses) if !statuses.is_empty() => Some(status_blocks(statuses, cx)),
		Meter::Problems(count) if count.total > 0 => Some(step_blocks(count.done, count.total, cx)),
		_ => None,
	};
	let how_far = marks.filter(|_| !deadline.done).map(|marks| marks_row(marks, deadline.words.ready.clone(), cx));
	let keys = deadline_keys(model, deadline, cx);
	let title = focus::take(title, &ctl(PAGE, &format!("now-open-{}", deadline.id)), cx.look().tokens.radius.key, window, cx);
	let right = v_flex()
		.flex_1()
		.min_w_0()
		.px(px(PAD_X))
		.pt(px(PAD_TOP))
		.pb(px(PAD_BOTTOM))
		.child(title)
		.child(line(deadline.words.line.clone(), cx))
		.children(how_far)
		.child(keys.pt(px(20.)));
	h_flex().w_full().items_stretch().child(edge_block).child(right).into_any_element()
}

/// "Next" at the left when another deadline follows; "Mark done" and the main key at the right;
/// only "Undo" once it is done.
fn deadline_keys(model: &ProgressModel, deadline: &DeadlineNow, cx: &App) -> Div {
	let tick = |page: &Entity<ProgressPage>, id: &SharedString, done: bool| {
		let (page, id) = (page.clone(), id.clone());
		move |_: &ClickEvent, _: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.set_done(id.clone(), done, cx))
	};
	if deadline.done {
		return h_flex().w_full().child(div().flex_1()).child(keys::quiet(PAGE, "now-undo", "Undo", cx).on_click(tick(&model.page, &deadline.id, false)));
	}
	let tokens = &cx.look().tokens;
	let next = deadline.next.as_ref().map(|(id, name)| {
		let (page, id) = (model.page.clone(), id.clone());
		Key::new(ctl(PAGE, "now-next"), KeyKind::Flat)
			.h(tokens.size.key)
			.px(px(10.))
			.gap(px(2.))
			.tip(format!("Show {name}"))
			.child(Words::new("Next", Role::Key, tokens.text.two).named(PAGE, "now-next"))
			.child(PixelIcon::new(PixelGlyph::Chevron).color(tokens.text.two))
			.on_click(move |_, _, cx| page.update(cx, |page, cx| page.turn_to(id.clone(), cx)))
	});
	let done = keys::quiet(PAGE, "now-done", "Mark done", cx).on_click(tick(&model.page, &deadline.id, true));
	let main = deadline.words.key.map(|key| {
		let (frame, space_id, dl_id) = (model.frame.clone(), model.space.id.clone(), deadline.id.clone());
		let homework = key == crate::derive::home::MainKey::WorkOnIt;
		keys::main(PAGE, "now-main", key.words(), cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_deadline_lesson(space_id.clone(), dl_id.clone(), homework, cx)))
	});
	h_flex().w_full().gap(px(4.)).children(next).child(div().flex_1()).child(done).children(main)
}

fn path_body(model: &ProgressModel, path: &PathNow, window: &mut Window, cx: &mut App) -> AnyElement {
	let color_index = model.space.color_index;
	let tokens = &cx.look().tokens;
	let fill = tokens.spaces[color_index].fill;
	let shares: Vec<(f32, Hsla)> = path
		.marks
		.iter()
		.map(|mark| match mark {
			PathMark::Done => (1., fill),
			PathMark::Here => (1., fill.opacity(0.6)),
			PathMark::Ahead => (1., tokens.surface.track),
		})
		.collect();
	let title = Words::new(path.name.clone(), Role::Display, tokens.text.one).named(PAGE, "now-title").clamped(2).into_any_element();
	let count = Words::new(path.count.clone(), Role::Count, tokens.text.three).named(PAGE, "now-count").into_any_element();
	let covers = (!path.covers.is_empty()).then(|| line(path.covers.clone(), cx));
	let (frame, space_id, topic_id) = (model.frame.clone(), model.space.id.clone(), path.id.to_string());
	let study_key = keys::main(PAGE, "now-main", "Study", cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_path_lesson(space_id.clone(), topic_id.clone(), cx)));
	let keys = h_flex().w_full().gap(px(4.)).child(div().flex_1()).child(ask_path(model, CHANGE_PATH_LINE, "now-change-path", cx)).child(study_key);
	v_flex().child(title_row(title, Some(count))).children(covers).child(meter_row(meter("progress:now:path", &shares, 1., None, window, cx), None, cx)).child(keys.pt(px(24.))).into_any_element()
}

/// "Add a deadline": the space's Deadlines tab; the main key where nothing else is to do.
fn add_deadline(model: &ProgressModel, main: bool, window: &Window, cx: &App) -> Key {
	let deadlines = Place::Space { id: model.space.id.clone(), page: SpacePage::Deadlines };
	let key = if main { keys::main(PAGE, "now-main", "Add a deadline", cx) } else { keys::quiet(PAGE, "now-add-deadline", "Add a deadline", cx) };
	key.on_click(go_to(&model.frame, deadlines, window))
}

/// "Ask Quigley for a path", or for the path's change "Ask Quigley to change it".
pub(super) fn ask_words(asked: &str, teacher: &str) -> String {
	if asked == PATH_LINE { format!("Ask {teacher} for a path") } else { format!("Ask {teacher} to change it") }
}

/// A quiet key that asks the teacher `asked`, and Activity opens to watch it work.
pub(super) fn ask_path(model: &ProgressModel, asked: &'static str, thing: &str, cx: &App) -> Key {
	let frame = model.frame.clone();
	keys::quiet(PAGE, thing, ask_words(asked, &model.teacher), cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.stay_and_watch(asked.into(), cx)))
}
