//! The keys of the thing Home leads with, the same in every look: what each one is called and what
//! it does. A look draws them in its own place and form: Tool on its lead slab, Command in its foot
//! bar.

use gpui_kit::{AnyElement, IntoElement as _, SharedString, Window};

use super::deadline_keys::to_deadlines;
use super::keys::Key;
use crate::frame::go_to;
use crate::pages::home::{Card, HomeModel};
use crate::pages::home_next::Lead;
use crate::pages::{Place, SpacePage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weight {
	/// The thing's main action, the page's bright key.
	Main,
	/// An ordinary key beside it.
	Plain,
	/// A light key: an outline's answer, which waves the outline off.
	Light,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Does {
	/// Opens a place: the lesson, or a space's Deadlines.
	Open(Place),
	/// Marks the deadline done, or with `done` false undoes it. The lead turns to it first, so it
	/// stays on the deadline in its done form.
	Tick { id: SharedString, done: bool },
	/// Waves an outline off.
	Wave(SharedString),
	/// Asks the teacher while the page stays, and Activity opens to watch.
	Ask(SharedString),
	/// A space's Deadlines, or with several open spaces a menu of them first.
	AddDeadline,
}

pub(crate) struct LeadKey {
	/// Its test name, `ctl:home:<thing>`.
	pub(crate) thing: &'static str,
	pub(crate) words: SharedString,
	pub(crate) weight: Weight,
	pub(crate) does: Does,
}

impl LeadKey {
	fn new(thing: &'static str, words: impl Into<SharedString>, weight: Weight, does: Does) -> LeadKey {
		LeadKey { thing, words: words.into(), weight, does }
	}
}

/// The keys of `lead`, in the order they sit, the main one last. A deadline ticked done has only
/// "Undo".
pub(crate) fn lead_keys(model: &HomeModel, lead: &Lead) -> Vec<LeadKey> {
	match lead {
		Lead::Week { card: Card::Deadline { id, words, done, .. }, .. } => {
			let toggle = if *done { LeadKey::new("lead-undo", "Undo", Weight::Plain, Does::Tick { id: id.clone(), done: false }) } else { LeadKey::new("lead-done", "Mark done", Weight::Plain, Does::Tick { id: id.clone(), done: true }) };
			let main = words.key.filter(|_| !*done).map(|key| LeadKey::new("lead-main", key.words(), Weight::Main, Does::Open(Place::Lesson)));
			[Some(toggle), main].into_iter().flatten().collect()
		}
		Lead::Week { card: Card::Outline { key, space_id, answer, asks, .. }, .. } => vec![
			LeadKey::new("lead-answer", answer.clone(), Weight::Light, Does::Wave(key.clone())),
			LeadKey::new("lead-add", "Add it myself", Weight::Plain, Does::Open(Place::Space { id: space_id.clone(), page: SpacePage::Deadlines })),
			LeadKey::new("lead-ask", format!("Ask {}", model.teacher), Weight::Main, Does::Ask(asks.clone())),
		],
		Lead::Next { key, .. } => vec![LeadKey::new("lead-main", key.words(), Weight::Main, Does::Open(Place::Lesson))],
		Lead::Nothing => vec![LeadKey::new("lead-add-deadline", "Add a deadline", Weight::Main, Does::AddDeadline)],
	}
}

/// `key`, which a look drew for a lead key, doing `does`.
pub(crate) fn attach(key: Key, does: &Does, model: &HomeModel, window: &Window) -> AnyElement {
	match does {
		Does::Open(place) => key.on_click(go_to(&model.frame, place.clone(), window)).into_any_element(),
		Does::Tick { id, done } => {
			let (page, id, done) = (model.page.clone(), id.clone(), *done);
			key.on_click(move |_, _, cx| {
				page.update(cx, |page, cx| {
					page.pick(Some(id.clone()), cx);
					page.set_done(id.clone(), done, cx);
				});
			})
			.into_any_element()
		}
		Does::Wave(outline) => {
			let (page, outline) = (model.page.clone(), outline.clone());
			key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.wave(&outline, cx))).into_any_element()
		}
		Does::Ask(asks) => {
			let (frame, asks) = (model.frame.clone(), asks.clone());
			key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.stay_and_watch(asks.clone(), cx))).into_any_element()
		}
		Does::AddDeadline => to_deadlines(model, key, window),
	}
}
