//! Quiet's Now card on a space's Progress, under Continue in the side column: what to do in the
//! space next. A deadline ahead shows the time left as a band in the space's color (across the
//! card's top in a side column, down its left in a wider card), its name, its line, its meter and
//! its keys; ticked done here it strikes through and keeps only "Undo". With no deadline ahead it
//! holds the path's next topic, else the topic to work on, else a way to start, else that nothing
//! is coming up. Its keys are bright only with no Continue card above, so the column has one bright
//! key. When it turns to another thing, the new one slides in from the right, and its height
//! glides.

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Div, Entity, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::progress::PAGE;
use super::progress_lessons::KEY_SIDE;
use crate::derive::progress::{CHANGE_PATH_LINE, PATH_LINE};
use crate::frame::go_to;
use crate::kit::deadlines::cards::{BlockSize, count_block, done_block};
use crate::kit::focus;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{done_share, status_blocks, step_blocks};
use crate::kit::meters::{meter, tested_parts};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, striking};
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
/// for the flush solid tabular count block.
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

/// Wider than this, the time left runs down the card's left side.
const BAND_BESIDE: f32 = 480.;

/// The Now card `width` wide, its keys bright when `main`.
pub(super) fn now_object(model: &ProgressModel, now: &Now, (width, main): (Pixels, bool), window: &mut Window, cx: &mut App) -> AnyElement {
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
		Now::Deadline(deadline) => deadline_body(model, deadline, (width, main), window, cx),
		Now::Path(path) => padded(path_body(model, path, main, window, cx)),
		Now::Topic { topic_id, name, status, meter: segments } => {
			let (shares, filled) = tested_parts(segments.iter().map(|(status, count)| (*status, *count as f32)), cx);
			let tokens = &cx.look().tokens;
			let (frame, space_id, topic_id) = (model.frame.clone(), model.space.id.clone(), topic_id.to_string());
			let study_key = lead_key(main, "now-main", "Study", cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_topics_lesson(Some(space_id.clone()), vec![topic_id.clone()], cx)));
			let keys = key_row().child(add_deadline(model, (false, main), window, cx)).child(ask_path(model, PATH_LINE, "now-ask-path", cx)).child(study_key);
			padded(
				v_flex()
					.child(title_row(Words::new(name.clone(), Role::Display, tokens.text.one).named(PAGE, "now-title").clamped(2).into_any_element(), Some(Words::new(*status, Role::Count, tokens.text.three).named(PAGE, "now-status").into_any_element())))
					.child(line("No deadlines yet.", cx))
					.child(meter_row(meter("progress:now", &shares, filled, None, window, cx), None, cx))
					.child(keys.pt(px(20.)))
					.into_any_element(),
			)
		}
		Now::NoTopic => {
			let keys = key_row().child(ask_path(model, PATH_LINE, "now-ask-path", cx)).child(add_deadline(model, (true, main), window, cx));
			padded(starting(("No deadlines yet.", Some("An exam, homework, quiz, project or interview.")), keys, cx))
		}
		Now::AllPast => padded(nothing_ahead(model, window, cx)),
	};
	let inside = div().w_full().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(body);
	let card_color = match now {
		Now::Deadline(deadline) if deadline.done => None,
		_ => Some(model.space.color_index),
	};
	sheet(card_color, cx)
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

/// The card's big key with `words`: the bright main one, or with `main` false a plate.
fn lead_key(main: bool, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	keys::big(if main { KeyKind::Main } else { KeyKind::Plain }, PAGE, thing, words, cx)
}

/// A row of keys at the card's right, going onto more lines where the card is too narrow.
fn key_row() -> Div {
	h_flex().w_full().flex_wrap().justify_end().items_center().gap(px(4.))
}

/// "Nothing is coming up." and "Add a deadline", beside it where the card is wide enough.
fn nothing_ahead(model: &ProgressModel, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let deadlines = Place::Space { id: model.space.id.clone(), page: SpacePage::Deadlines };
	let add = Key::new(ctl(PAGE, "now-add-deadline"), KeyKind::Plain)
		.h(tokens.size.key)
		.px(px(18.))
		.gap(px(8.))
		.child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.one))
		.child(Words::new("Add a deadline", Role::Key, tokens.text.one).named(PAGE, "now-add-deadline"))
		.on_click(go_to(&model.frame, deadlines, window));
	let said = div().flex_grow(1.).flex_basis(px(160.)).min_w_0().child(Words::new("Nothing is coming up.", Role::Section, tokens.text.two).named(PAGE, "now-title").wraps());
	h_flex().w_full().flex_wrap().items_center().justify_end().gap(px(16.)).child(said).child(add).into_any_element()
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

/// How far a deadline is as blocks, with its words under them.
fn marks_row(marks: Div, ready: Option<String>, cx: &App) -> Div {
	let one = cx.look().tokens.text.one;
	v_flex().w_full().pt(px(18.)).gap(px(8.)).child(marks).children(ready.map(|ready| Words::new(ready, Role::Ui, one).named(PAGE, "now-ready")))
}

/// A form with nothing to study yet: its title, its line and its keys.
fn starting((title, said): (&'static str, Option<&'static str>), keys: Div, cx: &App) -> AnyElement {
	let one = cx.look().tokens.text.one;
	v_flex().child(Words::new(title, Role::Display, one).named(PAGE, "now-title").wraps()).children(said.map(|said| line(said, cx))).child(keys.w_full().pt(px(20.))).into_any_element()
}

fn deadline_body(model: &ProgressModel, deadline: &DeadlineNow, (width, main): (Pixels, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let beside = width >= px(BAND_BESIDE);
	let color_index = model.space.color_index;
	let (check, strike) = done_share(deadline.done, model.ticks.moment(&deadline.id).as_ref(), window, cx);
	let tokens = &cx.look().tokens;
	let ink = tokens.text.one.interpolate(&tokens.text.three, strike);
	let name = |named: bool| {
		let words = Words::new(deadline.words.title.clone(), Role::Ask, ink).clamped(2);
		if named { words.named(PAGE, "now-title") } else { words }
	};
	let deadline_page = Place::Deadline(deadline.id.clone());
	let title = div()
		.id(ctl(PAGE, &format!("now-open-{}", deadline.id)))
		.role(gpui_kit::Role::Link)
		.aria_label(deadline.words.title.clone())
		.cursor_pointer()
		.hover(|style| style.underline())
		.child(striking(name(true), name(false), strike))
		.on_click(go_to(&model.frame, deadline_page, window))
		.test_support();
	let space_fill = tokens.spaces[color_index % tokens.spaces.len()].fill;
	let block_bg = match deadline.tone {
		Tone::Ahead | Tone::Soon | Tone::Late => space_fill,
	};
	let (num, unit) = split_left_words(&deadline.left);
	let block_size = if beside { BlockSize::Band } else { BlockSize::TopBand };
	let across = |block: gpui_kit::Div| if beside { block } else { block.w_full() };
	let left_block = across(count_block(PAGE, ("now-left", "now-left-unit"), (num, unit), (block_bg, tokens.text.on_space, Some(block_size.edge())), block_size, cx)).into_any_element();
	let stamp_key = format!("progress-now:{}", deadline.id);
	let tick_moment = model.ticks.moment(&deadline.id);
	let done_mark = if deadline.done {
		across(done_block(PAGE, "now-done-mark", block_size, (&stamp_key, tick_moment.as_ref()), window, cx)).into_any_element()
	} else {
		let _ = crate::kit::deadlines::cards::done_print_share(&stamp_key, false, None, window, cx);
		across(done_block(PAGE, "now-done-mark", block_size, (&format!("{stamp_key}:idle"), None), window, cx)).into_any_element()
	};
	// The count block gives way to the Done stamp as the deadline is ticked done, and back on "Undo".
	let (to, from, share) = if deadline.done { (done_mark, left_block, check) } else { (left_block, done_mark, 1. - check) };
	let edge_block = if share >= 1. {
		to
	} else {
		across(div().relative().flex_none().flex().items_stretch())
			.child(across(div().h_full().opacity(share)).child(to))
			.child(div().absolute().inset_0().opacity(1. - share).child(from))
			.into_any_element()
	};
	let marks = match &deadline.meter {
		Meter::Topics(statuses) if !statuses.is_empty() => Some(status_blocks(statuses, cx)),
		Meter::Problems(count) if count.total > 0 => Some(step_blocks(count.done, count.total, cx)),
		_ => None,
	};
	let how_far = marks.filter(|_| !deadline.done).map(|marks| marks_row(marks, deadline.words.ready.clone(), cx));
	let keys = deadline_keys(model, deadline, (width, main), cx);
	let title = focus::take(title, &ctl(PAGE, &format!("now-open-{}", deadline.id)), cx.look().tokens.radius.key, window, cx);
	let (pad_top, pad_bottom, keys_pt) = if beside { (px(PAD_TOP), px(PAD_BOTTOM), px(20.)) } else { (px(16.), px(18.), px(14.)) };
	let right = v_flex()
		.flex_1()
		.min_w_0()
		.px(px(PAD_X))
		.pt(pad_top)
		.pb(pad_bottom)
		.child(title)
		.child(line(deadline.words.line.clone(), cx))
		.children(how_far)
		.child(keys.pt(keys_pt));
	let card = if beside { h_flex().items_stretch() } else { v_flex() };
	card.w_full().child(edge_block).child(right).into_any_element()
}

/// "Next" at the left when another deadline follows; "Mark done" and the main key at the right,
/// wrapping the main key onto a second row only in a narrow side column with "Next"; only "Undo"
/// once it is done.
fn deadline_keys(model: &ProgressModel, deadline: &DeadlineNow, (width, main): (Pixels, bool), cx: &App) -> Div {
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
		div().ml(px(-KEY_SIDE)).child(
			Key::new(ctl(PAGE, "now-next"), KeyKind::Flat)
				.h(tokens.size.key)
				.px(px(KEY_SIDE))
				.gap(px(2.))
				.tip(format!("Show {name}"))
				.child(Words::new("Next", Role::Key, tokens.text.two).named(PAGE, "now-next"))
				.child(PixelIcon::new(PixelGlyph::Chevron).color(tokens.text.two))
				.on_click(move |_, _, cx| page.update(cx, |page, cx| page.turn_to(id.clone(), cx))),
		)
	});
	let done = keys::quiet(PAGE, "now-done", "Mark done", cx).on_click(tick(&model.page, &deadline.id, true));
	let start = deadline.words.key.map(|key| {
		let (frame, space_id, dl_id) = (model.frame.clone(), model.space.id.clone(), deadline.id.clone());
		let homework = key == crate::derive::home::MainKey::WorkOnIt;
		lead_key(main, "now-main", key.words(), cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_deadline_lesson(space_id.clone(), dl_id.clone(), homework, cx)))
	});
	if width < px(BAND_BESIDE) && next.is_none() {
		// In the side column with one deadline, Mark done and the action key share one row like Continue above.
		h_flex().w_full().items_center().justify_between().gap(px(8.)).child(div().ml(px(-KEY_SIDE)).child(done)).children(start)
	} else if width >= px(320.) {
		h_flex().w_full().items_center().gap(px(4.)).children(next).child(div().flex_1()).child(done).children(start)
	} else {
		let row = h_flex().w_full().items_center().gap(px(4.)).children(next).child(div().flex_1()).child(done);
		v_flex().w_full().items_end().gap(px(12.)).child(row).children(start)
	}
}

fn path_body(model: &ProgressModel, path: &PathNow, main: bool, window: &mut Window, cx: &mut App) -> AnyElement {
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
	let study_key = lead_key(main, "now-main", "Study", cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_path_lesson(space_id.clone(), topic_id.clone(), cx)));
	let keys = key_row().child(ask_path(model, CHANGE_PATH_LINE, "now-change-path", cx)).child(study_key);
	v_flex().child(title_row(title, Some(count))).children(covers).child(meter_row(meter("progress:now:path", &shares, 1., None, window, cx), None, cx)).child(keys.pt(px(24.))).into_any_element()
}

/// "Add a deadline": the space's Deadlines tab; the card's lead key where nothing else is to do.
fn add_deadline(model: &ProgressModel, (lead, main): (bool, bool), window: &Window, cx: &App) -> Key {
	let deadlines = Place::Space { id: model.space.id.clone(), page: SpacePage::Deadlines };
	let key = if lead { lead_key(main, "now-main", "Add a deadline", cx) } else { keys::quiet(PAGE, "now-add-deadline", "Add a deadline", cx) };
	key.on_click(go_to(&model.frame, deadlines, window))
}

/// "Ask Quigley for a path", or for the path's change "Ask Quigley to change it".
pub(super) fn ask_words(asked: &str, teacher: &str) -> String {
	if asked == PATH_LINE { format!("Ask {teacher} for a path") } else { format!("Ask {teacher} to change it") }
}

/// A quiet key that asks the teacher `asked`, and Activity opens to watch it work.
pub(super) fn ask_path(model: &ProgressModel, asked: &'static str, thing: &str, cx: &App) -> Key {
	let frame = model.frame.clone();
	keys::quiet(PAGE, thing, ask_words(asked, &model.teacher), cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_teacher(asked.into(), cx)))
}
