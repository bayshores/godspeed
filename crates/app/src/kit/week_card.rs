//! A week block's card, which opens under the block: a deadline's name, its line, how far it is and
//! its keys, or an outline's question with its answer, "Add it myself" and asking the teacher. Every
//! key closes the card as it acts.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Entity, Hsla, SharedString, Window, div, px};

use super::keys;
use super::meters::{meter, problem_color, status_color};
use super::popup::PopupControl;
use super::words::{Role, Words};
use crate::frame::{Frame, mark_done};
use crate::look::ActiveLook as _;
use crate::pages::home::{Card, Meter};
use crate::pages::{Place, SpacePage};

/// A click that closes the card and then does `act`.
fn closing(control: &PopupControl, act: impl Fn(&mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	let control = control.clone();
	move |_, window, cx| {
		control.close(window, cx);
		act(window, cx);
	}
}

fn go(frame: &Entity<Frame>, place: Place) -> impl Fn(&mut Window, &mut App) + 'static {
	let frame = frame.clone();
	move |_, cx| frame.update(cx, |frame, cx| frame.go(place.clone(), cx))
}

/// The card `shown`, for a block in the space color `color`, asking the teacher `teacher`.
pub(crate) fn card(shown: &Card, frame: &Entity<Frame>, color_index: usize, teacher: &SharedString, control: &PopupControl, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	let lines = v_flex().gap(px(4.));
	let keys = h_flex().gap(px(4.)).pt(px(12.));
	match shown {
		Card::Deadline { id, space_id, words, meter: parts, done } => {
			let deadline_page = Place::Deadline(id.clone());
			let lines = lines.child(Words::new(words.title.clone(), Role::Section, one).named("card", "title").wraps()).child(Words::new(words.line.clone(), Role::Body, two).named("card", "line").wraps());
			let shares: Vec<(f32, Hsla)> = match parts {
				Meter::Topics(statuses) => statuses.iter().map(|status| (1., status_color(*status, color_index, cx))).collect(),
				Meter::Problems(count) => (0..count.total).map(|at| (1., problem_color(at < count.done, color_index, cx))).collect(),
				Meter::None => Vec::new(),
			};
			let how_far = (!shares.is_empty() && !done).then(|| {
				let ready = words.ready.clone().map(|ready| Words::new(ready, Role::Ui, two).named("card", "ready"));
				h_flex().pt(px(12.)).gap(px(12.)).child(div().flex_1().child(meter(&format!("card:{id}"), &shares, 1., window, cx))).children(ready)
			});
			let (tick_id, dl_id, tick) = (id.clone(), id.clone(), !done);
			let toggle = {
				let frame = frame.clone();
				move |_: &mut Window, cx: &mut App| mark_done(&frame, &tick_id, tick, cx)
			};
			let tick_key = keys::quiet("card", if *done { "undo" } else { "done" }, if *done { "Undo" } else { "Mark done" }, cx).on_click(closing(control, toggle));
			let open = keys::quiet("card", "open", "Open", cx).on_click(closing(control, go(frame, deadline_page)));
			let main = words.key.map(|key| {
				let (frame, space_id, dl_id) = (frame.clone(), space_id.clone(), dl_id.clone());
				let homework = key == crate::derive::home::MainKey::WorkOnIt;
				keys::main("card", "main", key.words(), cx).on_click(closing(control, move |_, cx| {
					frame.update(cx, |frame, cx| frame.start_deadline_lesson(space_id.clone(), dl_id.clone(), homework, cx));
				}))
			});
			let keys = if *done { keys.child(tick_key).child(open) } else { keys.child(open).child(tick_key).child(div().flex_1()).children(main) };
			v_flex().child(lines).children(how_far).child(keys).into_any_element()
		}
		Card::Outline { key, space_id, title, line, answer, asks } => {
			let lines = lines.child(Words::new(title.clone(), Role::Section, one).named("card", "title").wraps()).child(Words::new(line.clone(), Role::Body, two).named("card", "line").wraps());
			let (feed, key) = (frame.read(cx).feed().clone(), key.clone());
			let wave = keys::quiet("card", "answer", answer.clone(), cx).on_click(closing(control, move |_, cx| feed.update(cx, |feed, cx| feed.wave(&key, cx))));
			let add = keys::quiet("card", "add", "Add it myself", cx).on_click(closing(control, go(frame, Place::Space { id: space_id.clone(), page: SpacePage::Deadlines })));
			let (frame, asks) = (frame.clone(), asks.clone());
			let ask = keys::main("card", "ask", format!("Ask {teacher}"), cx).on_click(closing(control, move |_, cx| frame.update(cx, |frame, cx| frame.stay_and_watch(asks.clone(), cx))));
			v_flex().child(lines).child(keys.child(wave).child(add).child(div().flex_1()).child(ask)).into_any_element()
		}
	}
}
