//! A collapsible fold: a filled head row whose pixel chevron turns 90 degrees with `moves.turn`
//! and whose body glides to its new height with `motion::glide::glide`.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, SharedString, Window, div, px};

use super::ctl;
use super::keys::{Key, KeyKind};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_open;
use crate::motion::{self, Travel};

/// Side padding inside a fold's head row (and the rows aligned under it).
pub(crate) const HEAD_SIDE: f32 = 8.;

/// What `fold` needs to draw a collapsible section.
pub(crate) struct FoldSpec {
	pub(crate) page: &'static str,
	/// Suffix for the head control and text test ids: `ctl:<page>:<thing>`.
	pub(crate) thing: SharedString,
	/// Stable motion namespace key kept across label changes (such as when a day turns).
	pub(crate) motion_key: SharedString,
	pub(crate) title: SharedString,
	pub(crate) count: Option<SharedString>,
	pub(crate) open: bool,
	/// The head of a card: its title at card size and its count in the count
	/// face, with no fill; otherwise a filled row with the title at key size.
	pub(crate) card: bool,
}

/// How far a fold's chevron has turned, in whole degrees: 90 while it is open, turning on the look's
/// turn move. `key` keeps the turn across the fold's label changes.
pub(crate) fn chevron_degrees(key: &str, open: bool, window: &mut Window, cx: &mut App) -> i32 {
	let turn = cx.look().moves.turn;
	let degrees = window.with_element_namespace(ElementId::Name(format!("fold:{key}").into()), |window| motion::to("chevron", if open { 90. } else { 0. }, turn, Travel::Place, window, cx));
	degrees.round() as i32
}

/// Draws a fold head and height-gliding `body`. When `spec.open` is false, the caller may pass an
/// empty body (or `fold` glides to zero height automatically).
pub(crate) fn fold(
	spec: FoldSpec,
	body: impl IntoElement,
	on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let degrees = chevron_degrees(&spec.motion_key, spec.open, window, cx);
	let tokens = &cx.look().tokens;
	let look = &tokens.fold;
	let chevron = div().w(px(12.)).flex().items_center().justify_center();
	if spec.card {
		let count = spec.count.map(|count| Words::new(count, Role::Count, tokens.text.two).named(spec.page, &format!("{}-count", spec.thing)));
		let head = Key::new(ctl(spec.page, &spec.thing), KeyKind::Row)
			.aria_expanded(spec.open)
			.w_full()
			.min_h(px(40.))
			.px(px(0.))
			.gap(px(12.))
			.corner(px(0.))
			.child(chevron.child(PixelIcon::new(PixelGlyph::Chevron).rotate(degrees).color(tokens.text.one)))
			.child(Words::new(spec.title, Role::Display, tokens.text.one).named(spec.page, &spec.thing))
			.children(count)
			.on_click(on_toggle);
		let content = div().w_full().pt(px(6.)).child(body);
		return v_flex().w_full().child(head).child(glide_open(&spec.motion_key, spec.open, content, window, cx)).into_any_element();
	}
	let count = spec.count.map(|count| Words::new(count, Role::Ui, tokens.text.three).upright().named(spec.page, &format!("{}-count", spec.thing)));
	let chevron = chevron.child(PixelIcon::new(PixelGlyph::Chevron).rotate(degrees).color(tokens.text.three));
	let head = Key::new(ctl(spec.page, &spec.thing), KeyKind::Row)
		.aria_expanded(spec.open)
		.w_full()
		.h(tokens.size.key)
		.px(px(HEAD_SIDE))
		.gap(px(6.))
		.corner(look.radius)
		.child(chevron)
		.child(Words::new(spec.title, Role::Key, tokens.text.one).named(spec.page, &spec.thing))
		.children(count)
		.on_click(on_toggle);
	let head = div().w_full().rounded(look.radius).bg(look.fill).child(head);
	let content = div().w_full().pt(px(2.)).child(body);
	v_flex().w_full().child(head).child(glide_open(&spec.motion_key, spec.open, content, window, cx)).into_any_element()
}
