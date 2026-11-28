//! Command's detail on Home: the picked thing large. Nothing sits above its title: the title has
//! its mark beside it and one supporting line under it. A deadline then shows its time left as a
//! large number in its space's colour with its words beside it (or, ticked done today, a drawn check
//! and "Done"), how ready the learner is, and its topics once by strength or its problems; a missing
//! deadline shows when it would be due; an unfinished lesson its steps; a topic its strength. The
//! panel has a thin edge of the space's colour at its left, and no tint. When the picked thing
//! changes, the old content fades out and the new rises in.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Hsla, SharedString, Window, div, px};
use gs_core::study::progress::TopicStatus;

use super::marks::{State, TILE, deadline_mark, mark, missing_mark, plain_mark};
use super::tokens::ink;
use crate::derive::time_left::around_number;
use crate::frame::go_to;
use crate::kit::countdown::countdown;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::meters::meter;
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::swap::Swap;
use crate::pages::home::{Card, HomeModel, Meter};
use crate::pages::home_next::{Lead, Listed, Next};
use crate::pages::{Place, SpacePage};

/// The readiness meter is at most this wide.
const METER_MOST: f32 = 560.;
const STRENGTH: f32 = 240.;
/// A strength group lists this many names, then how many more.
const NAMES: usize = 4;
const PROBLEM: f32 = 28.;
const CHECK: f32 = 40.;

/// The detail's content for the thing Home leads with. `wide`: the topic groups sit side by side;
/// else each is one wrapping line. `keys`: the thing's keys, drawn under it in a sparse Home.
pub(super) fn detail(model: &HomeModel, next: &Next, wide: bool, keys: Vec<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let swap = window.use_keyed_state("home:detail-swap", cx, |_, _| Swap::new(next.lead.clone()));
	let moves = cx.look().moves.next;
	let drawn = swap.update(cx, |swap, cx| {
		if swap.shown().names() == next.lead.names() { swap.renew(next.lead.clone()) } else { swap.swap_to(next.lead.clone(), cx) }
		swap.drawn(moves, window, cx)
	});
	let content = content(model, next, &drawn.content, wide, window, cx);
	let keys = (!keys.is_empty()).then(|| h_flex().w_full().pt(px(24.)).gap(px(8.)).justify_end().children(keys));
	v_flex().w_full().relative().top(drawn.off.1).opacity(drawn.opacity).child(content).children(keys).into_any_element()
}

/// The space's colour of what the detail shows, for its edge.
pub(super) fn edge(lead: &Lead, cx: &App) -> Option<Hsla> {
	let colour = match lead {
		Lead::Week { colour, .. } => Some(*colour),
		Lead::Next { colour, .. } => *colour,
		Lead::Nothing => None,
	};
	colour.map(|colour| cx.look().tokens.spaces[colour % 8].fill)
}

/// The title with its mark beside it, centred on its first line, and its one line under it. With
/// `place` the title leads there.
fn titled(mark: Div, title: SharedString, (line, struck): (Option<String>, bool), place: Option<Place>, model: &HomeModel, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = Words::new(title, Role::Mark { narrow: false }, tokens.text.one).named("home", "lead-title").clamped(3);
	let words = if struck { words.struck() } else { words };
	let title = match place {
		Some(place) => Key::new(ctl("home", "lead-title"), KeyKind::Flat).w_full().min_w_0().px(px(4.)).ml(px(-4.)).child(div().w_full().min_w_0().child(words)).on_click(go_to(&model.frame, place, window)).into_any_element(),
		None => words.into_any_element(),
	};
	let line = line.map(|line| Words::new(line, Role::Body, tokens.text.two).named("home", "lead-line").wraps());
	let text = v_flex().flex_1().min_w_0().gap(px(4.)).child(title).children(line);
	h_flex().w_full().items_start().gap(px(16.)).child(div().pt(px(4.)).child(mark)).child(text).into_any_element()
}

/// "in 2 days": the number large in `colour`, the words beside it on its foot.
fn time_left(left: &str, colour: Hsla, late: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (before, count, after) = around_number(left);
	let count = countdown("home", "lead-count", count.to_owned().into(), (Role::CountLead, colour), window, cx);
	let tokens = &cx.look().tokens;
	let word = |text: &str, thing: &str, tone: Hsla| (!text.is_empty()).then(|| div().pb(px(6.)).child(Words::new(text.to_owned(), Role::Sub, tone).named("home", thing)));
	let after_tone = if late { tokens.status.late } else { tokens.text.two };
	h_flex().items_end().gap(px(8.)).children(word(before, "lead-before", tokens.text.two)).child(count).children(word(after, "lead-after", after_tone)).into_any_element()
}

/// A done deadline's check in the right colour, drawn in as it is ticked, and "Done".
fn done_mark(model: &HomeModel, id: &SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let moves = cx.look().moves.done;
	let drawn = model.ticked.get(id).map_or(1., |ticked| ticked.at(moves.check, Duration::ZERO, Travel::Tone, window, cx));
	let tokens = &cx.look().tokens;
	let check = Icon::new(IconName::Check).size(px(CHECK)).text_color(tokens.status.right).opacity(drawn);
	h_flex().items_center().gap(px(12.)).child(check).child(Words::new("Done", Role::Sub, tokens.text.two).named("home", "lead-done-mark")).into_any_element()
}

/// The topics once by strength: Weak, Shaky and Strong, each with its square, its count and its
/// names, weakest first.
fn strengths(topics: &[(TopicStatus, SharedString)], wide: bool, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let groups: Vec<AnyElement> = [(TopicStatus::Weak, "Weak", tokens.status.wrong), (TopicStatus::Shaky, "Shaky", tokens.status.late), (TopicStatus::Strong, "Strong", tokens.status.right)]
		.into_iter()
		.filter_map(|(status, name, tone)| {
			let names: Vec<&SharedString> = topics.iter().filter(|(of, _)| *of == status).map(|(_, name)| name).collect();
			if names.is_empty() {
				return None;
			}
			let thing = format!("strength-{}", name.to_lowercase());
			let head = h_flex().gap(px(8.)).child(div().size(px(10.)).flex_none().rounded(px(2.)).bg(tone)).child(Words::new(format!("{name}  {}", names.len()), Role::Ui, tokens.text.two).named("home", &thing));
			let more = names.len().saturating_sub(NAMES);
			let shown: Vec<String> = names.iter().take(NAMES).map(|name| name.to_string()).collect();
			let more = (more > 0).then(|| format!("and {more} more"));
			if wide {
				let lines = shown.into_iter().chain(more).enumerate().map(|(at, line)| Words::new(line, Role::Body, tokens.text.one).named("home", &format!("{thing}-{at}")).cut());
				Some(v_flex().flex_1().min_w_0().gap(px(4.)).child(head).children(lines).into_any_element())
			} else {
				let line = shown.into_iter().chain(more).collect::<Vec<_>>().join(", ");
				Some(v_flex().w_full().gap(px(2.)).child(head).child(Words::new(line, Role::Body, tokens.text.one).named("home", &format!("{thing}-names")).wraps()).into_any_element())
			}
		})
		.collect();
	if groups.is_empty() {
		return None;
	}
	Some(if wide { h_flex().w_full().items_start().gap(px(24.)).children(groups).into_any_element() } else { v_flex().w_full().gap(px(12.)).children(groups).into_any_element() })
}

/// Homework's problems as numbered squares: the done ones in the space's colour.
fn problems(done: u32, total: u32, colour: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let squares = (0..total).map(|at| {
		let (fill, tone) = if at < done { (tokens.spaces[colour % 8].fill, ink(colour)) } else { (tokens.surface.raised, tokens.text.two) };
		div().size(px(PROBLEM)).flex_none().rounded(px(6.)).bg(fill).flex().items_center().justify_center().child(Words::new((at + 1).to_string(), Role::Count, tone))
	});
	h_flex().w_full().flex_wrap().gap(px(6.)).children(squares).into_any_element()
}

/// A line in the detail's sub-head type, over a meter as wide as the content allows.
fn measured(words: String, thing: &str, parts: &[(f32, Hsla)], window: &mut Window, cx: &mut App) -> AnyElement {
	let drawn = meter(thing, parts, 1., window, cx);
	let tokens = &cx.look().tokens;
	v_flex().w_full().gap(px(10.)).child(Words::new(words, Role::Sub, tokens.text.one).named("home", thing)).child(div().w_full().max_w(px(METER_MOST)).child(drawn)).into_any_element()
}

fn content(model: &HomeModel, next: &Next, lead: &Lead, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let column = v_flex().w_full().gap(px(28.));
	match lead {
		Lead::Week { card: Card::Deadline { id, space_id, kind, words, ready, meter, done }, colour, left, late } => {
			let state = if *done { State::Done } else if *late { State::Late } else { State::Open };
			let deadlines = Place::Space { id: space_id.clone(), page: SpacePage::Deadlines };
			let title = titled(deadline_mark(*colour, kind, state, px(TILE), cx), words.title.clone(), (Some(words.line.clone()), *done), Some(deadlines), model, window, cx);
			let fill = cx.look().tokens.spaces[*colour % 8].fill;
			let when = if *done { Some(done_mark(model, id, window, cx)) } else { left.as_deref().map(|left| time_left(left, fill, *late, window, cx)) };
			let track = cx.look().tokens.surface.track;
			let ready = match (words.ready.clone(), ready, *done) {
				(Some(line), Some(share), false) => Some(measured(line, "lead-ready", &[(*share, fill), (1. - share, track)], window, cx)),
				(Some(line), None, false) => Some(Words::new(line, Role::Sub, cx.look().tokens.text.one).named("home", "lead-ready").into_any_element()),
				_ => None,
			};
			let picture = match meter {
				Meter::Topics(topics) if !*done => strengths(topics, wide, cx),
				Meter::Problems(count) if !*done => Some(problems(count.done, count.total, *colour, cx)),
				_ => None,
			};
			column.child(title).children(when).children(ready).children(picture).into_any_element()
		}
		Lead::Week { card: Card::Outline { title, line, .. }, colour, left, .. } => {
			let title = titled(missing_mark(*colour, px(TILE), cx), title.clone(), (Some(line.clone()), false), None, model, window, cx);
			let two = cx.look().tokens.text.two;
			let when = left.as_deref().map(|left| time_left(left, two, false, window, cx));
			column.child(title).children(when).into_any_element()
		}
		Lead::Next { colour, title, detail, from, .. } => {
			let fill = colour.map_or(cx.look().tokens.text.two, |colour| cx.look().tokens.spaces[colour % 8].fill);
			let track = cx.look().tokens.surface.track;
			let picture = match from {
				Listed::Lesson(at) => next.unfinished.get(*at).and_then(|lesson| lesson.steps).map(|steps| {
					let parts: Vec<(f32, Hsla)> = (0..steps.total).map(|step| (1., if step < steps.done { fill } else { track })).collect();
					measured(format!("{} of {} done", steps.done, steps.total), "lead-steps", &parts, window, cx)
				}),
				Listed::Topic(at) => next.topics.get(*at).map(|topic| strength(topic.status, window, cx)),
			};
			// The line says what the picture draws, so it shows only where there is no picture.
			let line = (picture.is_none() && !detail.is_empty()).then(|| detail.clone());
			let glyph = if matches!(from, Listed::Lesson(_)) { IconName::BookOpen } else { IconName::Network };
			let drawn = colour.map_or_else(|| plain_mark(glyph, px(TILE), cx), |colour| mark(colour, Some(glyph), px(TILE), cx));
			let head = titled(drawn, title.clone(), (line, false), None, model, window, cx);
			column.child(head).children(picture).into_any_element()
		}
		Lead::Nothing => {
			let tokens = &cx.look().tokens;
			column.child(Words::new("Nothing is due.", Role::Mark { narrow: false }, tokens.text.one).named("home", "lead-title")).into_any_element()
		}
	}
}

/// A topic's strength as three steps, 240 points wide, with its status word beside it.
fn strength(status: TopicStatus, window: &mut Window, cx: &mut App) -> AnyElement {
	let (wrong, late, right, track, two) = {
		let tokens = &cx.look().tokens;
		(tokens.status.wrong, tokens.status.late, tokens.status.right, tokens.surface.track, tokens.text.one)
	};
	let (lit, tone, word) = match status {
		TopicStatus::Weak => (1, wrong, "Weak"),
		TopicStatus::Shaky => (2, late, "Shaky"),
		TopicStatus::Strong => (3, right, "Strong"),
		TopicStatus::Untested => (0, right, "Not tested"),
	};
	let parts: Vec<(f32, Hsla)> = (0..3).map(|at| (1., if at < lit { tone } else { track })).collect();
	let drawn = meter("lead-strength", &parts, 1., window, cx);
	h_flex().items_center().gap(px(16.)).child(div().w(px(STRENGTH)).flex_none().child(drawn)).child(Words::new(word, Role::Sub, two).named("home", "lead-strength")).into_any_element()
}
