//! A collapsible fold: a filled head row whose chevron rotates 90 degrees with `moves.turn` and
//! whose body glides to its new height with `motion::glide::glide`.

use std::f32::consts::FRAC_PI_2;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, Radians, SharedString, Window, div, px};

use super::ctl;
use super::keys::{Key, KeyKind};
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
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
	let turn_move = cx.look().moves.turn;
	let turn = window.with_element_namespace(ElementId::Name(format!("fold:{}", spec.motion_key).into()), |window| {
		motion::to("chevron", if spec.open { FRAC_PI_2 } else { 0. }, turn_move, Travel::Place, window, cx)
	});
	let tokens = &cx.look().tokens;
	let look = &tokens.fold;
	let count = spec.count.map(|count| Words::new(count, Role::Ui, tokens.text.three).named(spec.page, &format!("{}-count", spec.thing)));
	let head = Key::new(ctl(spec.page, &spec.thing), KeyKind::Flat)
		.w_full()
		.h(look.head)
		.px(px(HEAD_SIDE))
		.gap(px(6.))
		.corner(look.radius)
		.child(Icon::new(IconName::ChevronRight).size(px(14.)).text_color(tokens.text.three).rotate(Radians(turn)))
		.child(Words::new(spec.title, Role::Key, tokens.text.one).named(spec.page, &spec.thing))
		.children(count)
		.on_click(on_toggle);
	// The head's own fill at rest sits under the flat key's clear rest tone.
	let head = div().w_full().rounded(look.radius).bg(look.fill).child(head);
	let content = if spec.open { body.into_any_element() } else { v_flex().w_full().into_any_element() };
	v_flex().w_full().gap(px(2.)).child(head).child(glide(&spec.motion_key, content, window, cx)).into_any_element()
}
