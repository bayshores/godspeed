//! A week block's card, which opens under the block: a deadline's name, its line, how far it is and
//! its keys, or an outline's question with its answer, "Add it myself" and asking the teacher. Every
//! key closes the card as it acts.

use gpui_kit::component::popover::PopoverState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Context, Entity, Hsla, SharedString, Window, div, px};

use super::keys::{self, Key, KeyKind};
use super::meters::{meter, problem_colour, status_colour};
use super::words::{Role, Words};
use super::ctl;
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::pages::home::{Card, HomePage, Meter};
use crate::pages::{Place, SpacePage};

/// A quiet key on the card: no fill at rest, its words in the supporting tone.
fn quiet(thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("card", thing), KeyKind::Flat).h(tokens.size.key).px(px(10.)).child(Words::new(words, Role::Key, tokens.text.two).named("card", thing))
}

/// A click that closes the card and then does `act`.
fn closing(popover: &Entity<PopoverState>, act: impl Fn(&mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	let popover = popover.clone();
	move |_, window, cx| {
		popover.update(cx, |card, cx| card.dismiss(window, cx));
		act(window, cx);
	}
}

fn go(frame: &Entity<Frame>, place: Place) -> impl Fn(&mut Window, &mut App) + 'static {
	let frame = frame.clone();
	move |_, cx| frame.update(cx, |frame, cx| frame.go(place.clone(), cx))
}

/// The card `shown`, for a block in the space colour `colour`, asking the teacher `teacher`.
pub(crate) fn card(shown: &Card, (frame, page): (&Entity<Frame>, &Entity<HomePage>), colour: usize, teacher: &SharedString, window: &mut Window, cx: &mut Context<PopoverState>) -> AnyElement {
	let popover = cx.entity();
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	let lines = v_flex().gap(px(4.));
	let keys = h_flex().gap(px(4.)).pt(px(12.));
	match shown {
		Card::Deadline { id, space_id, words, meter: parts, done, .. } => {
			let deadline_page = Place::Space { id: space_id.clone(), page: SpacePage::Deadlines };
			let lines = lines.child(Words::new(words.title.clone(), Role::Section, one).named("card", "title").wraps()).child(Words::new(words.line.clone(), Role::Body, two).named("card", "line").wraps());
			let shares: Vec<(f32, Hsla)> = match parts {
				Meter::Topics(topics) => topics.iter().map(|(status, _)| (1., status_colour(*status, colour, cx))).collect(),
				Meter::Problems(count) => (0..count.total).map(|at| (1., problem_colour(at < count.done, colour, cx))).collect(),
				Meter::None => Vec::new(),
			};
			let how_far = (!shares.is_empty() && !done).then(|| {
				let ready = words.ready.clone().map(|ready| Words::new(ready, Role::Ui, two).named("card", "ready"));
				h_flex().pt(px(12.)).gap(px(12.)).child(div().flex_1().child(meter(&format!("card:{id}"), &shares, 1., window, cx))).children(ready)
			});
			let (id, tick) = (id.clone(), !done);
			let toggle = {
				let page = page.clone();
				move |_: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.set_done(id.clone(), tick, cx))
			};
			let tick_key = quiet(if *done { "undo" } else { "done" }, if *done { "Undo" } else { "Mark done" }, cx).on_click(closing(&popover, toggle));
			let open = quiet("open", "Open", cx).on_click(closing(&popover, go(frame, deadline_page)));
			let main = words.key.map(|key| keys::main("card", "main", key.words(), cx).on_click(closing(&popover, go(frame, Place::Lesson))));
			let keys = if *done { keys.child(tick_key).child(open) } else { keys.child(open).child(tick_key).child(div().flex_1()).children(main) };
			v_flex().child(lines).children(how_far).child(keys).into_any_element()
		}
		Card::Outline { key, space_id, title, line, answer, asks } => {
			let lines = lines.child(Words::new(title.clone(), Role::Section, one).named("card", "title").wraps()).child(Words::new(line.clone(), Role::Body, two).named("card", "line").wraps());
			let (page, key) = (page.clone(), key.clone());
			let wave = quiet("answer", answer.clone(), cx).on_click(closing(&popover, move |_, cx| page.update(cx, |page, cx| page.wave(&key, cx))));
			let add = quiet("add", "Add it myself", cx).on_click(closing(&popover, go(frame, Place::Space { id: space_id.clone(), page: SpacePage::Deadlines })));
			let (frame, asks) = (frame.clone(), asks.clone());
			let ask = keys::main("card", "ask", format!("Ask {teacher}"), cx).on_click(closing(&popover, move |_, cx| frame.update(cx, |frame, cx| frame.stay_and_watch(asks.clone(), cx))));
			v_flex().child(lines).child(keys.child(wave).child(add).child(div().flex_1()).child(ask)).into_any_element()
		}
	}
}
