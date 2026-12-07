//! The corner card of a space check. Before the check it offers it, with its reasons and the keys
//! Skip and Run check. After it (`EventKind::SpaceChecked`) it shows what the teacher changed in
//! the space, links to Progress or Deadlines, and offers Undo and Close.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, div, px};

use super::dialog;
use super::keys::{Key, KeyKind};
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::words::{Role, Words};
use super::{ctl, reg};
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
pub(crate) struct SpaceCheckView {
	pub(crate) check: SpaceCheckCard,
	pub(crate) teacher: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) mode: SpaceCheckMode,
	pub(crate) on_open: OnAction,
	pub(crate) on_undo: OnAction,
	pub(crate) on_close: OnAction,
}

/// Renders the SpaceCheck corner pop-up (`292 px` wide, bar-dark surface).
pub(crate) fn space_check_card(view: SpaceCheckView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let fill = tokens.floating_popup_fill();
	let on_close = view.on_close.clone();
	let close_btn = Key::new(ctl("space-notice", "close"), KeyKind::Bar)
		.on_floating_popup()
		.size(px(24.))
		.justify_center()
		.tip("Close")
		.child(PixelIcon::new(PixelGlyph::Close).color(tokens.floating_popup_muted()))
		.on_click(move |_, window, cx| on_close(window, cx));

	if let SpaceCheckMode::Undone { title, left } = view.mode {
		let head = h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(8.))
			.child(div().flex_1().min_w_0().child(Words::new(title, Role::Key, bar.ink).named("space-notice", "title").wraps()))
			.child(close_btn);
		let body = left.map(|words| Words::new(words, Role::Ui, tokens.floating_popup_muted()).named("space-notice", "left").wraps());
		return v_flex()
			.id(reg("space-notice"))
			.relative()
			.w(px(292.))
			.p(px(14.))
			.gap(px(8.))
			.rounded(tokens.radius.menu)
			.occlude()
			.child(pixel::floating_popup_backdrop(fill))
			.child(head)
			.children(body)
			.test_support()
			.into_any_element();
	}

	let title = format!("{} updated {}", view.teacher, view.space_name);
	let head = h_flex()
		.w_full()
		.items_start()
		.justify_between()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(title, Role::Key, bar.ink).named("space-notice", "title").wraps()))
		.child(close_btn);

	let (shown, more) = card_lines(&view.check.lines);
	let muted = tokens.floating_popup_muted();
	let wrong = tokens.floating_popup_wrong();
	let line_els = shown.iter().enumerate().map(|(at, line)| Words::new(line.clone(), Role::Ui, muted).named("space-notice", &format!("line-{at}")).wraps());
	let more_el = (more > 0).then(|| Words::new(format!("and {more} more"), Role::Ui, muted).named("space-notice", "more"));
	let said_el = view.check.said.as_ref().map(|said| Words::new(said.clone(), Role::Ui, muted).named("space-notice", "said").clamped(2));
	let on_open = view.on_open.clone();
	let open_body = Key::new(ctl("space-notice", "open"), KeyKind::Bar)
		.on_floating_popup()
		.w_full()
		.p(px(4.))
		.items_start()
		.child(v_flex().w_full().gap(px(4.)).children(line_els).children(more_el).children(said_el))
		.on_click(move |_, window, cx| on_open(window, cx));

	let busy = matches!(view.mode, SpaceCheckMode::Busy);
	let err = match &view.mode {
		SpaceCheckMode::Error(msg) => Some(Words::new(msg.clone(), Role::Ui, wrong).named("space-notice", "error").wraps()),
		_ => None,
	};
	let on_undo = view.on_undo.clone();
	let mut undo_btn = dialog::plain_key("space-notice", "undo", "Undo", cx);
	if busy {
		undo_btn = undo_btn.disabled(true);
	} else {
		undo_btn = undo_btn.on_click(move |_, window, cx| on_undo(window, cx));
	}

	v_flex()
		.id(reg("space-notice"))
		.relative()
		.w(px(292.))
		.p(px(14.))
		.gap(px(8.))
		.occlude()
		.child(pixel::floating_popup_backdrop(fill))
		.child(head)
		.child(open_body)
		.children(err)
		.child(h_flex().w_full().justify_end().child(undo_btn))
		.test_support()
		.into_any_element()
}

/// Everything the corner card needs to offer one space check.
pub(crate) struct SpaceCheckOfferView {
	pub(crate) offer: SpaceCheckOffer,
	/// Color index of the offered space so `Run check` wears the space's color when known.
	pub(crate) space_color: Option<usize>,
	/// Run check or Skip is on its way to the services.
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) on_skip: OnAction,
	pub(crate) on_run: OnAction,
}

/// Renders the offer of a space check: its title and weight, up to three reasons, Skip and Run check.
pub(crate) fn space_check_offer_card(view: SpaceCheckOfferView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let (muted, wrong) = (tokens.floating_popup_muted(), tokens.floating_popup_wrong());
	let tier_ink = if view.offer.tier == WeightTier::Heavy { wrong } else { muted };
	let head = h_flex()
		.w_full()
		.items_start()
		.justify_between()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(view.offer.title.clone(), Role::Key, bar.ink).named("space-notice", "title").wraps()))
		.child(Words::new(weight_title(view.offer.tier), Role::Key, tier_ink).named("space-notice", "weight"));
	let scope = (!view.offer.scope.is_empty()).then(|| Words::new(view.offer.scope.clone(), Role::Ui, muted).named("space-notice", "scope").wraps());
	let (shown, more) = card_lines(&view.offer.reasons);
	let reasons = shown.iter().enumerate().map(|(at, line)| Words::new(line.clone(), Role::Ui, bar.ink).named("space-notice", &format!("reason-{at}")).wraps());
	let more_el = (more > 0).then(|| Words::new(format!("and {more} more"), Role::Ui, muted).named("space-notice", "more"));
	let err = view.error.map(|msg| Words::new(msg, Role::Ui, wrong).named("space-notice", "error").wraps());

	let mut skip = dialog::plain_key("space-notice", "skip", "Skip", cx);
	let mut run = match view.space_color {
		Some(idx) => super::keys::space_main("space-notice", "run", "Run check", idx, cx),
		None => dialog::main_key("space-notice", "run", "Run check", cx),
	};
	if view.busy {
		skip = skip.disabled(true);
		run = run.disabled(true);
	} else {
		let (on_skip, on_run) = (view.on_skip, view.on_run);
		skip = skip.on_click(move |_, window, cx| on_skip(window, cx));
		run = run.on_click(move |_, window, cx| on_run(window, cx));
	}

	v_flex()
		.id(reg("space-notice"))
		.relative()
		.w(px(292.))
		.p(px(14.))
		.gap(px(8.))
		.occlude()
		.child(pixel::floating_popup_backdrop(tokens.floating_popup_fill()))
		.child(head)
		.children(scope)
		.child(v_flex().w_full().gap(px(4.)).children(reasons).children(more_el))
		.children(err)
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(skip).child(run))
		.test_support()
		.into_any_element()
}
