//! The corner card of a space check. Before the check it offers it, with its reasons and the keys
//! Skip and Run check. After it (`EventKind::SpaceChecked`) it shows what the teacher changed in
//! the space, links to Progress or Deadlines, and offers Undo and Close.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, SharedString, TestSupportExt as _, div, px};

use super::corner_card::{self, Drawn};
use super::keys::{self, Key, KeyKind};
use super::popup::OnAction;
use super::words::{Role, Words};
use super::ctl;
use super::lesson::approvals::weight_title;
use crate::derive::space_dialog::{SpaceCheckCard, SpaceCheckOffer, card_lines};
use crate::look::ActiveLook as _;
use gs_core::spaces::work_weight::WeightTier;

/// Visual state of a SpaceCheck corner card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SpaceCheckMode {
	Ready,
	Busy,
	Undone { title: SharedString, left: Option<SharedString> },
	Error(SharedString),
}

/// Everything the corner card needs to render one `SpaceCheckCard`.
#[derive(Clone)]
pub(crate) struct SpaceCheckView {
	pub(crate) check: SpaceCheckCard,
	pub(crate) teacher: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) mode: SpaceCheckMode,
	pub(crate) on_open: OnAction,
	pub(crate) on_undo: OnAction,
	pub(crate) on_close: OnAction,
}

/// Renders the SpaceCheck corner pop-up.
pub(crate) fn space_check_card(view: SpaceCheckView, cx: &App) -> Drawn {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let on_close = view.on_close.clone();
	let close_btn = keys::close("space-notice", "close", cx).on_click(move |_, window, cx| on_close(window, cx));

	if let SpaceCheckMode::Undone { title, left } = view.mode {
		let head = h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(8.))
			.child(div().flex_1().min_w_0().child(Words::new(title.clone(), Role::Section, bar.ink).named("space-notice", "title").wraps()))
			.child(close_btn);
		let body = left.map(|words| Words::new(words, Role::Ui, tokens.text.two).named("space-notice", "left").wraps());
		let card = corner_card::card("space-notice", cx).child(head).children(body).test_support();
		return Drawn { title, card: card.into_any_element() };
	}

	let title = SharedString::from(format!("{} updated {}", view.teacher, view.space_name));
	let head = h_flex()
		.w_full()
		.items_start()
		.justify_between()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(title.clone(), Role::Section, bar.ink).named("space-notice", "title").wraps()))
		.child(close_btn);

	let (shown, more) = card_lines(&view.check.lines);
	let muted = tokens.text.two;
	let wrong = tokens.error_ink();
	let line_els = shown.iter().enumerate().map(|(at, line)| Words::new(line.clone(), Role::Ui, muted).named("space-notice", &format!("line-{at}")).wraps());
	let more_el = (more > 0).then(|| Words::new(format!("and {more} more"), Role::Ui, muted).named("space-notice", "more"));
	let said_el = view.check.said.as_ref().map(|said| Words::new(said.clone(), Role::Ui, muted).named("space-notice", "said").clamped(2));
	let on_open = view.on_open.clone();
	let open_body = corner_card::row(Key::new(ctl("space-notice", "open"), KeyKind::Bar))
		.py(px(4.))
		.items_start()
		.child(v_flex().w_full().gap(px(4.)).children(line_els).children(more_el).children(said_el))
		.on_click(move |_, window, cx| on_open(window, cx));

	let busy = matches!(view.mode, SpaceCheckMode::Busy);
	let err = match &view.mode {
		SpaceCheckMode::Error(msg) => Some(Words::new(msg.clone(), Role::Ui, wrong).named("space-notice", "error").wraps()),
		_ => None,
	};
	let on_undo = view.on_undo.clone();
	let mut undo_btn = corner_card::key("space-notice", "undo", "Undo", cx);
	if busy {
		undo_btn = undo_btn.disabled(true);
	} else {
		undo_btn = undo_btn.on_click(move |_, window, cx| on_undo(window, cx));
	}

	let card = corner_card::card("space-notice", cx).child(head).child(open_body).children(err).child(corner_card::keys([undo_btn])).test_support();
	Drawn { title, card: card.into_any_element() }
}

/// Everything the corner card needs to offer one space check.
#[derive(Clone)]
pub(crate) struct SpaceCheckOfferView {
	pub(crate) offer: SpaceCheckOffer,
	/// Run check or Skip is on its way to the services.
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) on_skip: OnAction,
	pub(crate) on_run: OnAction,
}

/// Renders the offer of a space check: its title and weight, up to three reasons, Skip and Run check.
/// When `on_close` is given (a card grown from its title row), the head includes the `×` close key.
pub(crate) fn space_check_offer_card(view: SpaceCheckOfferView, on_close: Option<OnAction>, cx: &App) -> Drawn {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let (muted, wrong) = (tokens.text.two, tokens.error_ink());
	let tier_ink = if view.offer.tier == WeightTier::Heavy { wrong } else { muted };
	let weight = Words::new(weight_title(view.offer.tier), Role::Key, tier_ink).named("space-notice", "weight");
	let (head, meta) = if on_close.is_some() {
		let head = corner_card::head("space-notice", view.offer.title.clone(), on_close, cx);
		let scope = (!view.offer.scope.is_empty()).then(|| {
			div().flex_shrink_1().min_w_0().max_w_full().child(Words::new(view.offer.scope.clone(), Role::Ui, muted).named("space-notice", "scope").wraps())
		});
		let meta = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(scope).child(weight).into_any_element();
		(head, Some(meta))
	} else {
		// The weight stands level with the title's first line, also where a long title wraps.
		let weight = div().flex_none().h(tokens.type_.section.line).flex().items_center().child(weight);
		let head = h_flex()
			.w_full()
			.items_start()
			.justify_between()
			.gap(px(8.))
			.child(div().flex_1().min_w_0().child(Words::new(view.offer.title.clone(), Role::Section, bar.ink).named("space-notice", "title").wraps()))
			.child(weight)
			.into_any_element();
		let scope = (!view.offer.scope.is_empty()).then(|| Words::new(view.offer.scope.clone(), Role::Ui, muted).named("space-notice", "scope").wraps().into_any_element());
		(head, scope)
	};
	let (shown, more) = card_lines(&view.offer.reasons);
	let reasons = shown.iter().enumerate().map(|(at, line)| Words::new(line.clone(), Role::Ui, bar.ink).named("space-notice", &format!("reason-{at}")).wraps());
	let more_el = (more > 0).then(|| Words::new(format!("and {more} more"), Role::Ui, muted).named("space-notice", "more"));
	let err = view.error.map(|msg| Words::new(msg, Role::Ui, wrong).named("space-notice", "error").wraps());

	let mut skip = corner_card::key("space-notice", "skip", "Skip", cx);
	// A notice comes to the learner, so the page under it keeps the one lit key.
	let mut run = corner_card::key("space-notice", "run", "Run check", cx);
	if view.busy {
		skip = skip.disabled(true);
		run = run.disabled(true);
	} else {
		let (on_skip, on_run) = (view.on_skip, view.on_run);
		skip = skip.on_click(move |_, window, cx| on_skip(window, cx));
		run = run.on_click(move |_, window, cx| on_run(window, cx));
	}

	let card = corner_card::card("space-notice", cx)
		.child(head)
		.children(meta)
		.child(v_flex().w_full().gap(px(4.)).children(reasons).children(more_el))
		.children(err)
		.child(corner_card::keys([skip, run]))
		.test_support();
	Drawn { title: view.offer.title, card: card.into_any_element() }
}
