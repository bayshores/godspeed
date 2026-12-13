//! A page's Find in the top bar. Closed it is one icon tile; open it takes the place of the page's
//! other words: the field, then the count and the tiles to the place before and after where the
//! page has them, then Close. The page does the finding.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, MouseButton, TestSupportExt as _, Window, div, px};

use super::top_bar::between_looks;
use crate::kit::{bar_tile, field};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, pixel};
use crate::look::ActiveLook as _;

pub(super) type OnBar = Rc<dyn Fn(&mut Window, &mut App)>;
type OnStep = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Where the matches are and how to walk them: the line ("2 of 5", "No match") and a step forward
/// (`true`) or back.
pub(super) struct Found {
	pub(super) said: Option<String>,
	pub(super) step: OnStep,
}

pub(super) struct BarFind<'a> {
	/// Its name, as the key's tip and the field's hint ("Find a file").
	pub(super) label: &'static str,
	/// The field while Find is open.
	pub(super) field: Option<&'a Entity<InputState>>,
	pub(super) found: Option<Found>,
	pub(super) on_open: OnBar,
	pub(super) on_close: OnBar,
	/// How far the field's room has traveled from the compact look's to the wide look's.
	pub(super) wide: f32,
}

pub(super) fn bar_find(find: BarFind<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let Some(field) = find.field else {
		let open = find.on_open;
		return bar_tile::words("head", "find", "Find", cx).tip(find.label).on_click(move |_, window, cx| open(window, cx)).into_any_element();
	};
	let field_h = (tokens.bar_type.ui.line + px(6.)).max(px(30.));
	let input = field::bar_input(field, Role::Ui, bar.ink, field_h, px(3.), cx);
	let well = div()
		.id(ctl("head", "find-field"))
		.relative()
		.w(px(between_looks(150., 220., find.wide)))
		.h(tokens.size.bar_tile_h())
		.px(px(12.))
		.flex()
		.items_center()
		.occlude()
		.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(pixel::notched_backdrop(bar.ink.opacity(0.1), None))
		.child(input)
		.test_support();
	let square = |thing: &str, icon: IconName, tip: &'static str| bar_tile::icon("head", thing, icon, tip, cx);
	let (said, steps) = match find.found {
		Some(Found { said, step }) => {
			let (back, ahead) = (step.clone(), step);
			let keys = [
				square("find-before", IconName::ChevronUp, "Place before").on_click(move |_, window, cx| back(false, window, cx)),
				square("find-after", IconName::ChevronDown, "Place after").on_click(move |_, window, cx| ahead(true, window, cx)),
			];
			(said.map(|said| div().min_w(px(64.)).px(px(12.)).child(Words::new(said, Role::Count, bar.ink).fixed().named("head", "found"))), Some(keys))
		}
		None => (None, None),
	};
	let close = find.on_close;
	h_flex()
		.flex_none()
		.items_center()
		.gap(px(bar_tile::GAP))
		.child(well)
		.children(said)
		.children(steps.into_iter().flatten())
		.child(square("find-close", IconName::Close, "Close find").on_click(move |_, window, cx| close(window, cx)))
		.into_any_element()
}
