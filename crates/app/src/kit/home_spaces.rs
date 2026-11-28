//! A space's parts on Home, the same in every look: its chip, which leads to its Files ("2 new
//! files since Monday", or "Add files" while it has none), and its meter of topics by status with
//! the counts in its tooltip, or its line where it has no topics to show.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, TestSupportExt as _, Window, div, px};

use super::keys::{self, Key, KeyKind};
use super::meters::{meter, status_colour};
use super::words::{Role, Words};
use super::ctl;
use crate::frame::{Frame, go_to};
use crate::look::ActiveLook as _;
use crate::pages::home::SpaceRow;
use crate::pages::{Place, SpacePage};

/// The chip's empty sides around its words.
pub(crate) const CHIP_SIDE: f32 = 8.;

/// What a space's chip says: its new files, or "Add files" while it has none.
pub(crate) fn chip_words(space: &SpaceRow) -> Option<String> {
	space.new_files.clone().or_else(|| space.no_files.then(|| "Add files".to_owned()))
}

/// The chip saying `words`, which leads to the space's Files.
pub(crate) fn files_chip(space: &SpaceRow, words: String, thing: &str, frame: &Entity<Frame>, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let files = Place::Space { id: space.id.clone(), page: SpacePage::Files };
	let chip = Key::new(ctl("home", &format!("{thing}-files")), KeyKind::Plain).h(tokens.size.chip).px(px(CHIP_SIDE)).corner(tokens.radius.block).child(Words::new(words, Role::Ui, tokens.text.two).named("home", &format!("{thing}-files")));
	keys::own_press(chip.on_click(go_to(frame, files, window))).into_any_element()
}

/// The space's topics as a meter as long as its share of the most any space has, its tooltip the
/// counts; or, with no topics, its line in `line`. Either takes the room its parent leaves.
pub(crate) fn space_meter(space: &SpaceRow, thing: &str, line: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	if space.segments.is_empty() {
		let words = Words::new(space.line.clone(), Role::Ui, line).named("home", &format!("{thing}-line")).cut();
		return div().flex_1().min_w_0().flex().child(words).into_any_element();
	}
	let parts: Vec<(f32, Hsla)> = space.segments.iter().map(|(status, count)| (*count as f32, status_colour(*status, space.colour, cx))).collect();
	let counts = space.line.clone();
	let drawn = meter(thing, &parts, space.share, window, cx);
	div().id(ctl("home", &format!("{thing}-meter"))).flex_1().min_w_0().py(px(4.)).child(drawn).tooltip(move |window, cx| Tooltip::new(counts.clone()).build(window, cx)).test_support().into_any_element()
}
