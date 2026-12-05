//! A space's parts on Home: its highlighted new-files tag (leading to its Files tab) and its topic
//! confidence bar with the counts in its tooltip, or its quiet summary line when no topics exist.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Pixels, Role as A11yRole, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::keys::{self, Key, KeyKind};
use super::meters::{meter, tested_parts};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words, medium_width_of, width_of};
use crate::frame::{Frame, go_to};
use crate::look::ActiveLook as _;
use crate::pages::home::SpaceRow;
use crate::pages::{Place, SpacePage};

/// The chip's horizontal side padding.
const CHIP_SIDE: f32 = 8.;

/// A lit chip's folder and the gap after it, before its words.
const CHIP_ICON: f32 = 12.;
const CHIP_ICON_GAP: f32 = 5.;

/// What a space's chip says: its new files, or "Add files" while it has none.
pub(crate) fn chip_words(space: &SpaceRow) -> Option<String> {
	space.new_files.clone().or_else(|| space.no_files.then(|| "Add files".to_owned()))
}

/// The highlighted tag chip saying `words`, which leads to the space's Files tab.
/// How wide `files_chip` draws a chip of `words`: a lit chip's words are medium, after its folder.
pub(crate) fn files_chip_width(space: &SpaceRow, words: &str, window: &Window, cx: &App) -> Pixels {
	let label = if space.new_files.is_some() { medium_width_of(words, Role::Small, window, cx) + px(CHIP_ICON + CHIP_ICON_GAP) } else { width_of(words, Role::Small, window, cx) };
	label + px(2. * CHIP_SIDE)
}

pub(crate) fn files_chip(space: &SpaceRow, words: String, thing: &str, frame: &Entity<Frame>, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let files = Place::Space { id: space.id.clone(), page: SpacePage::Files };
	let lit = space.new_files.is_some();
	let chip = if lit {
		Key::new(ctl("home", &format!("{thing}-files")), KeyKind::Flat)
			.aria_label(words.clone())
			.fill(tokens.surface.highlight)
			.h(tokens.size.chip)
			.px(px(CHIP_SIDE))
			.gap(px(CHIP_ICON_GAP))
			.corner(tokens.radius.block)
			.child(PixelIcon::new(PixelGlyph::Folder).size(px(CHIP_ICON)).color(tokens.text.one))
			.child(Words::new(words, Role::Small, tokens.text.one).named("home", &format!("{thing}-files")).medium())
	} else {
		Key::new(ctl("home", &format!("{thing}-files")), KeyKind::Plain)
			.aria_label(words.clone())
			.h(tokens.size.chip)
			.px(px(CHIP_SIDE))
			.corner(tokens.radius.block)
			.child(Words::new(words, Role::Small, tokens.text.two).upright().named("home", &format!("{thing}-files")))
	};
	keys::own_press(chip.on_click(go_to(frame, files, window))).into_any_element()
}

/// The space's topics as a segmented meter with its tooltip counts; or its quiet line when empty.
pub(crate) fn space_meter(space: &SpaceRow, thing: &str, line: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	if space.segments.is_empty() {
		let words = Words::new(space.line.clone(), Role::Ui, line).upright().named("home", &format!("{thing}-line")).cut();
		return div().flex_1().min_w_0().flex().child(words).into_any_element();
	}
	let (parts, filled) = tested_parts(space.segments.iter().map(|(status, count)| (*status, *count as f32)), cx);
	let counts = space.line.clone();
	let label = space.line.clone();
	let drawn = meter(thing, &parts, filled, Some(px(8.)), window, cx);
	div()
		.id(ctl("home", &format!("{thing}-meter")))
		.role(A11yRole::Meter)
		.aria_label(label)
		.flex_1()
		.min_w_0()
		.child(drawn)
		.tooltip(move |window, cx| Tooltip::new(counts.clone()).build(window, cx))
		.test_support()
		.into_any_element()
}
