//! Tool's lead slab, the one raised thing on Home: the thing to do now, with its time left as a
//! large number in its space's colour, a thin edge of that colour at its left, and the page's one
//! bright key. It holds the deadline Home picks or the one the learner picked in the week, in its
//! done form once ticked, an outline's question, a lesson or topic when nothing is due this week,
//! "Nothing is due.", and for a new learner "Start with a space". When it turns to another thing,
//! the new one fades in and the slab's height glides.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::time_left::around_number;
use crate::frame::go_to;
use crate::kit::countdown::countdown;
use crate::kit::deadline_keys::to_deadlines;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::motion::swap::Swap;
use crate::motion::Travel;
use crate::pages::home::{Card, HomeModel};
use crate::pages::home_next::{Lead, Next};
use crate::pages::{Place, SpacePage};
use crate::records::Read;

/// The coloured edge at the slab's left.
const EDGE: f32 = 3.;
/// The slab's content is capped, so a wide page does not stretch it.
const CONTENT: f32 = 960.;
/// The new learner's tile in the number's place.
const TILE: f32 = 44.;

/// The slab for what Home leads with. `narrow`: its keys go on a line of their own.
pub(super) fn lead(model: &HomeModel, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let height = cx.look().tokens.type_.count_lead.line + px(40.);
	let content = |next: &Next, window: &mut Window, cx: &mut App| {
		let swap = window.use_keyed_state("home:lead-swap", cx, |_, _| Swap::new(next.lead.clone()));
		let moves = cx.look().moves.next;
		let drawn = swap.update(cx, |swap, cx| {
			if swap.shown().names() == next.lead.names() { swap.renew(next.lead.clone()) } else { swap.swap_to(next.lead.clone(), cx) }
			swap.drawn(moves, window, cx)
		});
		let slab = slab_for(model, &drawn.content, narrow, window, cx).opacity(drawn.opacity);
		Some(glide("lead", slab, window, cx))
	};
	let failed = ("Couldn't load your deadlines.", &model.frame);
	let part = part("lead", &model.next, |cx| block(px(320.), height, cx), content, failed, window, cx)?;
	// A failed read's line stands in the slab, where the lead would be.
	let part = if matches!(model.next, Read::Failed(_)) { slab(None, cx).child(part).into_any_element() } else { part };
	Some(div().id(reg("home:lead")).w_full().child(part).test_support().into_any_element())
}

/// The raised slab, with its edge in `edge`.
fn slab(edge: Option<Hsla>, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let edge = edge.map(|colour| div().absolute().left_0().top_0().bottom_0().w(px(EDGE)).bg(colour));
	div().relative().w_full().p(px(20.)).rounded(tokens.radius.field).bg(tokens.surface.raised).shadow(tokens.shadow.raised.clone()).overflow_hidden().children(edge)
}

/// An ordinary key on the slab.
fn on_slab(thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("home", thing), KeyKind::OnRaised).h(tokens.size.key).px(tokens.space.key_side).child(Words::new(words, Role::Key, tokens.text.one).named("home", thing))
}

/// The slab's parts in its row: the number, the title with its lines, and the keys beside the
/// title, or on a line of their own when `narrow`.
fn row(number: Option<AnyElement>, title: AnyElement, lines: Vec<AnyElement>, keys: Vec<AnyElement>, narrow: bool) -> AnyElement {
	let keys = h_flex().flex_none().gap(px(8.)).children(keys);
	let (head, under) = if narrow { (title, Some(h_flex().w_full().justify_end().child(keys))) } else { (h_flex().w_full().min_w_0().items_center().gap(px(12.)).child(div().flex_1().min_w_0().child(title)).child(keys).into_any_element(), None) };
	let text = v_flex().flex_1().min_w_0().gap(px(2.)).child(head).children(lines);
	let body = h_flex().w_full().items_start().gap(px(20.)).children(number).child(text);
	v_flex().w_full().max_w(px(CONTENT)).gap(px(12.)).child(body).children(under).into_any_element()
}

/// "in 2 days" with its number large in `colour`, the words around it on its foot.
fn number(left: &str, colour: Hsla, words: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let (before, count, after) = around_number(left);
	let word = |text: &str, thing: &str| (!text.is_empty()).then(|| div().pb(px(5.)).child(Words::new(text.to_owned(), Role::Body, words).named("home", thing)));
	let count = countdown("home", "lead-count", count.to_owned().into(), (Role::CountLead, colour), window, cx);
	h_flex().flex_none().items_end().gap(px(4.)).children(word(before, "lead-before")).child(count).children(word(after, "lead-after")).into_any_element()
}

/// The title, which opens `place` where it has one.
fn title(words: SharedString, struck: bool, place: Option<Place>, model: &HomeModel, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = Words::new(words, Role::Section, tokens.text.one).named("home", "lead-title").clamped(2);
	let words = if struck { words.struck() } else { words };
	match place {
		Some(place) => Key::new(ctl("home", "lead-title"), KeyKind::Flat).w_full().min_w_0().px(px(4.)).ml(px(-4.)).child(div().w_full().min_w_0().child(words)).on_click(go_to(&model.frame, place, window)).into_any_element(),
		None => words.into_any_element(),
	}
}

fn line(words: impl Into<SharedString>, thing: &str, colour: Hsla) -> AnyElement {
	Words::new(words, Role::Body, colour).named("home", thing).wraps().into_any_element()
}

/// The slab for `lead`.
fn slab_for(model: &HomeModel, lead: &Lead, narrow: bool, window: &mut Window, cx: &mut App) -> Div {
	let (two, three, wrong) = (cx.look().tokens.text.two, cx.look().tokens.text.three, cx.look().tokens.status.wrong);
	match lead {
		Lead::Week { card: Card::Deadline { id, space_id, words, done, .. }, colour, left, late } => {
			let fill = cx.look().tokens.spaces[*colour].fill;
			let number = if *done { Some(done_mark(model, id, window, cx)) } else { left.as_deref().map(|left| if *late { number(left, wrong, wrong, window, cx) } else { number(left, fill, two, window, cx) }) };
			let deadlines = Place::Space { id: space_id.clone(), page: SpacePage::Deadlines };
			let title = title(words.title.clone(), *done, Some(deadlines), model, window, cx);
			let lines = [Some(line(words.line.clone(), "lead-line", two)), words.ready.clone().map(|ready| line(ready, "lead-ready", three))].into_iter().flatten().collect();
			let (page, tick, id) = (model.page.clone(), !*done, id.clone());
			let toggle = on_slab(if *done { "lead-undo" } else { "lead-done" }, if *done { "Undo" } else { "Mark done" }, cx).on_click(move |_, _, cx| {
				page.update(cx, |page, cx| {
					page.pick(Some(id.clone()), cx);
					page.set_done(id.clone(), tick, cx);
				});
			});
			let main = words.key.filter(|_| !*done).map(|key| keys::main("home", "lead-main", key.words(), cx).on_click(go_to(&model.frame, Place::Lesson, window)).into_any_element());
			slab(Some(fill), cx).child(row(number, title, lines, [Some(toggle.into_any_element()), main].into_iter().flatten().collect(), narrow))
		}
		Lead::Week { card: Card::Outline { key, space_id, title: name, line: words, answer, asks }, colour, left, .. } => {
			let fill = cx.look().tokens.spaces[*colour].fill;
			let number = left.as_deref().map(|left| number(left, three, three, window, cx));
			let (page, wave) = (model.page.clone(), key.clone());
			let answer = Key::new(ctl("home", "lead-answer"), KeyKind::Flat).h(cx.look().tokens.size.key).px(px(10.)).child(Words::new(answer.clone(), Role::Key, two).named("home", "lead-answer")).on_click(move |_, _, cx| page.update(cx, |page, cx| page.wave(&wave, cx)));
			let add = on_slab("lead-add", "Add it myself", cx).on_click(go_to(&model.frame, Place::Space { id: space_id.clone(), page: SpacePage::Deadlines }, window));
			let (frame, asks) = (model.frame.clone(), asks.clone());
			let ask = keys::main("home", "lead-ask", format!("Ask {}", model.teacher), cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.stay_and_watch(asks.clone(), cx)));
			let keys = vec![answer.into_any_element(), add.into_any_element(), ask.into_any_element()];
			// The slab of a deadline that looks missing is not raised: its dashed edge says so.
			let tokens = &cx.look().tokens;
			let gap = div().relative().w_full().p(px(20.)).rounded(tokens.radius.field).bg(tokens.surface.side).border_1().border_dashed().border_color(fill);
			gap.child(row(number, title(name.clone(), false, None, model, window, cx), vec![line(words.clone(), "lead-line", two)], keys, narrow))
		}
		Lead::Next { colour, title: name, detail, key } => {
			let edge = colour.map(|colour| cx.look().tokens.spaces[colour].fill);
			let main = keys::main("home", "lead-main", key.words(), cx).on_click(go_to(&model.frame, Place::Lesson, window)).into_any_element();
			slab(edge, cx).child(row(None, title(name.clone(), false, None, model, window, cx), vec![line(detail.clone(), "lead-line", two)], vec![main], narrow))
		}
		Lead::Nothing => {
			let main = to_deadlines(model, keys::main("home", "lead-add-deadline", "Add a deadline", cx), window);
			slab(None, cx).child(row(None, title("Nothing is due.".into(), false, None, model, window, cx), Vec::new(), vec![main], narrow))
		}
	}
}

/// A done deadline's mark in the number's place: the check in the right colour, drawn in as it is
/// ticked, and "Done".
fn done_mark(model: &HomeModel, id: &SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let moves = cx.look().moves.done;
	let drawn = model.ticked.get(id).map_or(1., |ticked| ticked.at(moves.check, Duration::ZERO, Travel::Tone, window, cx));
	let tokens = &cx.look().tokens;
	let check = Icon::new(IconName::Check).size(px(32.)).text_color(tokens.status.right).opacity(drawn);
	h_flex().flex_none().h(tokens.type_.count_lead.line).items_center().gap(px(8.)).child(check).child(Words::new("Done", Role::Body, tokens.text.two).named("home", "lead-done-mark")).into_any_element()
}

/// The new learner's slab: a tile with a plus in the number's place, "Start with a space", what a
/// space is, and "Add a space" as the page's bright key.
pub(super) fn start(model: &HomeModel, narrow: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let tile = div().size(px(TILE)).flex_none().rounded(tokens.radius.key).bg(tokens.keys.plain.rest).flex().items_center().justify_center().child(Icon::new(IconName::Plus).size(px(20.)).text_color(tokens.text.two));
	let words = Words::new("Start with a space", Role::Section, tokens.text.one).named("home", "lead-title").into_any_element();
	let line = line("A space holds one subject's files, deadlines and lessons.", "lead-line", tokens.text.two);
	let add = keys::main("home", "add-space", "Add a space", cx).on_click(go_to(&model.frame, Place::Outside("New space"), window)).into_any_element();
	let tokens = &cx.look().tokens;
	let plain = div().relative().w_full().p(px(20.)).rounded(tokens.radius.field).bg(tokens.surface.side);
	div().id(reg("home:lead")).w_full().child(plain.child(row(Some(tile.into_any_element()), words, vec![line], vec![add], narrow))).test_support().into_any_element()
}
