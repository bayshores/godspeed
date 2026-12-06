//! A page's Find in the top bar. Closed it is one key, the pixel glass with its
//! keycap; open it takes the place of the page's other words: the field, then the count and the
//! keys to the place before and after where the page has them, then Close. The page does the finding.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, MouseButton, TestSupportExt as _, Window, div, px};

use crate::kit::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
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
	pub(super) narrow: bool,
}

pub(super) fn bar_find(find: BarFind<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let Some(field) = find.field else {
		let open = find.on_open;
		return Key::new(ctl("head", "find"), KeyKind::Bar)
			.h(tokens.size.bar_word_h())
			.px(px(10.))
			.corner(px(0.))
			.gap(px(8.))
			.tip(find.label)
			.child(PixelIcon::new(PixelGlyph::Search).color(bar.ink))
			// Compact windows keep the glass alone so the page's words stay clear.
			.children((!find.narrow).then(|| keys::bar_keycap("find", bar.ink, "head", "find-key")).flatten())
			.on_click(move |_, window, cx| open(window, cx))
			.into_any_element();
	};
	let field_h = (tokens.bar_type.ui.line + px(6.)).max(px(30.));
	let input = field::bar_input(field, Role::Ui, bar.ink, field_h, px(3.), cx);
	let well = div()
		.id(ctl("head", "find-field"))
		.relative()
		.w(if find.narrow { px(150.) } else { px(220.) })
		.h(field_h)
		.px(px(12.))
		.flex()
		.items_center()
		.occlude()
		.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(pixel::notched_backdrop(bar.ink.opacity(0.1), None))
		.child(input)
		.test_support();
	let square = |thing: &str, tip: &'static str| Key::new(ctl("head", thing), KeyKind::Bar).size(field_h).justify_center().tip(tip);
	let (said, steps) = match find.found {
		Some(Found { said, step }) => {
			let (back, ahead) = (step.clone(), step);
			let keys = [
				square("find-before", "Place before").child(PixelIcon::new(PixelGlyph::Chevron).rotate(270).color(bar.ink)).on_click(move |_, window, cx| back(false, window, cx)),
				square("find-after", "Place after").child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(bar.ink)).on_click(move |_, window, cx| ahead(true, window, cx)),
			];
			(said.map(|said| div().min_w(px(64.)).px(px(12.)).child(Words::new(said, Role::Count, bar.ink).fixed().named("head", "found"))), Some(keys))
		}
		None => (None, None),
	};
	let close = find.on_close;
	h_flex()
		.flex_none()
		.items_center()
		.pl(px(6.))
		.child(well)
		.children(said)
		.children(steps.into_iter().flatten())
		.child(square("find-close", "Close find").child(PixelIcon::new(PixelGlyph::Close).color(bar.ink)).on_click(move |_, window, cx| close(window, cx)))
		.into_any_element()
}
