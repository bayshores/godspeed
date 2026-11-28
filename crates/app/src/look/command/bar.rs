//! Command's frame bar along the top, on the floor: the window buttons' gutter, the place tiles
//! (Home, Ask, each open space, "+") with one place fill that slides to the tile on screen, the
//! command bar centred on the window, and the settings key at the right end. Every control in it
//! is the same flat key. Short of room, the tiles' names go first (the spaces not on screen from
//! the rightmost, then Ask's, then Home's, never the one on screen's), then the command bar leaves
//! the middle for the room after the tiles, then it is a key, and last the spaces that still do not
//! fit move into the "+" menu, which counts them.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::marks::{mark, plain_mark};
use super::tokens::KEY;
use super::palette::{self, Palette};
use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::motion::fill::sliding;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

pub(super) const BAR: f32 = 52.;
/// The window buttons' gutter at the bar's left.
const BUTTONS: f32 = 78.;
const SQUARE: f32 = 22.;
const SIDE: f32 = 10.;
const NAME_ROOM: f32 = 8.;
/// A tile's name is cut past this, so one long name does not take the bar.
const NAME_MOST: f32 = 180.;
const APART: f32 = 4.;
/// The count after "+"'s glyph once spaces have moved into its menu.
const COUNT: f32 = 16.;
const END: f32 = 12.;
/// The command bar is this share of the window, between the least and the most.
const FIELD_SHARE: f32 = 0.36;
const FIELD_LEAST: f32 = 240.;
const FIELD_MOST: f32 = 520.;
/// With less room than this after the tiles, the command bar is a key.
const FIELD_KEY_UNDER: f32 = 200.;
const AFTER_TILES: f32 = 16.;
/// What "+" leads to while it has the place fill.
const NO_SPACE: &str = "Lessons with no space";

/// Where the command bar is: a field `width` wide from `left`, or a key at the bar's right end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum FieldPlace {
	Well { left: Pixels, width: Pixels },
	Key,
}

/// Which tiles keep their names and which stay in the bar; the others are in "+"'s menu.
#[derive(Debug, PartialEq)]
struct Fit {
	named: Vec<bool>,
	kept: Vec<bool>,
}

fn tile_width(name: Pixels, named: bool) -> Pixels {
	let bare = px(SIDE * 2. + SQUARE);
	if named { bare + px(NAME_ROOM) + name.min(px(NAME_MOST)) } else { bare }
}

/// The row's width: the tiles it keeps, "+" (with its count when it has one) and the room between.
fn row_width(names: &[Pixels], fit: &Fit) -> Pixels {
	let kept = names.iter().zip(&fit.named).zip(&fit.kept).filter(|(_, kept)| **kept);
	let tiles = kept.fold(px(0.), |sum, ((name, named), _)| sum + tile_width(*name, *named) + px(APART));
	let plus = if fit.kept.iter().all(|kept| *kept) { px(KEY) } else { px(KEY + COUNT) };
	tiles + plus
}

/// The tiles fitted to `room`: names go first, and with `may_drop` then the spaces, never the tile
/// on screen. Tiles 0 and 1 are Home and Ask, the rest the spaces in order.
fn fit(names: &[Pixels], on_screen: Option<usize>, room: Pixels, may_drop: bool) -> Fit {
	let count = names.len();
	let mut fit = Fit { named: vec![true; count], kept: vec![true; count] };
	let others = |at: &usize| Some(*at) != on_screen;
	for at in (2..count).rev().chain([1, 0]).filter(others) {
		if row_width(names, &fit) <= room {
			return fit;
		}
		fit.named[at] = false;
	}
	for at in (2..count).rev().filter(others) {
		if !may_drop || row_width(names, &fit) <= room {
			break;
		}
		fit.kept[at] = false;
	}
	fit
}

/// The tiles and the command bar in a window `window` wide: the bar centred where the tiles fit
/// beside it, else after them in the room left, else a key.
fn place(window: Pixels, names: &[Pixels], on_screen: Option<usize>, narrow: bool) -> (Fit, FieldPlace) {
	// The settings key, and the command bar's key where it is one.
	let right = |key: bool| px(END + KEY) + if key { px(KEY + APART) } else { px(0.) };
	if !narrow {
		let width = (window * FIELD_SHARE).clamp(px(FIELD_LEAST), px(FIELD_MOST));
		let left = (window - width) / 2.;
		let fitted = fit(names, on_screen, left - px(AFTER_TILES + BUTTONS), false);
		let after = px(BUTTONS + AFTER_TILES) + row_width(names, &fitted);
		if after <= left {
			return (fitted, FieldPlace::Well { left, width });
		}
		let room = window - right(false) - px(AFTER_TILES) - after;
		if room >= px(FIELD_KEY_UNDER) {
			return (fitted, FieldPlace::Well { left: after, width: room.min(width) });
		}
	}
	(fit(names, on_screen, window - px(BUTTONS + AFTER_TILES) - right(true), true), FieldPlace::Key)
}

/// A place tile: its square, and its name where it keeps one, else the name in a tooltip.
fn tile(thing: &str, square: impl IntoElement, name: &SharedString, (named, picked): (bool, bool), cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let tone = if picked { tokens.text.one } else { tokens.text.two };
	let words = named.then(|| div().max_w(px(NAME_MOST)).min_w_0().flex().child(Words::new(name.clone(), Role::Ui, tone).named("bar", thing).cut()));
	let key = Key::new(ctl("bar", thing), KeyKind::Flat).h(px(KEY)).px(px(SIDE)).gap(px(NAME_ROOM)).slid(picked).child(square).children(words);
	if named { key } else { key.tip(name.clone()) }
}

/// The frame bar, and where its command bar is.
pub(super) fn frame_bar(parts: &FrameParts, palette: &Entity<Palette>, narrow: bool, window: &mut Window, cx: &mut App) -> (AnyElement, FieldPlace) {
	let viewport = window.viewport_size().width;
	let names: Vec<Pixels> = ["Home", "Ask"].into_iter().map(SharedString::from).chain(parts.spaces.iter().map(|space| space.name.clone())).map(|name| width_of(&name, Role::Ui, window, cx)).collect();
	let on_screen = match &parts.place {
		Place::Home => Some(0),
		Place::Ask => Some(1),
		Place::Space { id, .. } => parts.spaces.iter().position(|space| &space.id == id).map(|at| at + 2),
		Place::Lesson | Place::Outside(_) => None,
	};
	let (fitted, field) = place(viewport, &names, on_screen, narrow);
	let mut row = Vec::new();
	let mut picked = None;
	let fixed = [("home", "Home", IconName::House, Place::Home), ("ask", "Ask", IconName::MessageCircle, Place::Ask)];
	for (at, (thing, name, glyph, place)) in fixed.into_iter().enumerate() {
		picked = picked.or((on_screen == Some(at)).then_some(row.len()));
		let key = tile(thing, plain_mark(glyph, px(SQUARE), cx), &name.into(), (fitted.named[at], on_screen == Some(at)), cx);
		row.push(key.on_click(go_to(&parts.frame, place, window)).into_any_element());
	}
	let mut left_out = Vec::new();
	for (at, space) in parts.spaces.iter().enumerate() {
		if !fitted.kept[at + 2] {
			left_out.push(space.clone());
			continue;
		}
		picked = picked.or((on_screen == Some(at + 2)).then_some(row.len()));
		let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
		let key = tile(&format!("space-{}", space.id), mark(space.colour, None, px(SQUARE), cx), &space.name, (fitted.named[at + 2], on_screen == Some(at + 2)), cx);
		row.push(key.on_click(go_to(&parts.frame, progress, window)).into_any_element());
	}
	let plus_picked = parts.place == Place::Outside(NO_SPACE);
	picked = picked.or(plus_picked.then_some(row.len()));
	row.push(plus(parts, &left_out, plus_picked, window, cx));
	let selected = cx.look().tokens.surface.selected;
	let tiles = sliding("bar:places", h_flex().gap(px(APART)).children(row), picked, selected, window, cx);
	let search = (field == FieldPlace::Key).then(|| palette::key(palette, cx));
	let settings = keys::icon("bar", "settings", IconName::Settings, "Settings", cx).selected(parts.place == Place::Outside("Settings")).on_click(go_to(&parts.frame, Place::Outside("Settings"), window));
	let ends = h_flex().size_full().pl(px(BUTTONS)).pr(px(END)).gap(px(APART)).child(tiles).child(div().flex_1()).children(search).child(settings);
	let well = match field {
		FieldPlace::Well { left, width } => Some(div().absolute().left(left).top(px((BAR - KEY) / 2.)).w(width).h(px(KEY)).child(palette::well(palette, cx))),
		FieldPlace::Key => None,
	};
	let floor = cx.look().tokens.surface.frame;
	let bar = div().id(reg("bar")).relative().w_full().h(px(BAR)).flex_none().bg(floor).child(ends).children(well).test_support();
	(bar.into_any_element(), field)
}

/// "+": Add a space at once with nothing else to list, else a menu of the spaces that left the
/// bar, "Add a space" and the lessons with no space. It counts the spaces that left the bar.
fn plus(parts: &FrameParts, left_out: &[Space], picked: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let count = (!left_out.is_empty()).then(|| Words::new(left_out.len().to_string(), Role::Count, tokens.text.two).named("bar", "plus-count"));
	let key = Key::new(ctl("bar", "plus"), KeyKind::Flat).h(px(KEY)).min_w(px(KEY)).px(px(8.)).gap(px(2.)).justify_center().slid(picked).child(Icon::new(IconName::Plus).size(px(16.)).text_color(tokens.text.two)).children(count);
	if left_out.is_empty() && !parts.no_space_lessons {
		return key.tip("Add a space").on_click(go_to(&parts.frame, Place::Outside("New space"), window)).into_any_element();
	}
	let (frame, left_out, no_space) = (parts.frame.clone(), left_out.to_vec(), parts.no_space_lessons);
	Popover::new("menu:plus")
		.trigger(key)
		.w(px(260.))
		.p(px(4.))
		.content(move |_, _, cx| {
			let popover = cx.entity();
			let tokens = &cx.look().tokens;
			let row = |thing: String, words: SharedString, square: Option<usize>, place: Place| {
				let (popover, frame) = (popover.clone(), frame.clone());
				let square = square.map(|colour| mark(colour, None, px(16.), cx));
				Key::new(ctl("menu", &thing), KeyKind::Flat).w_full().h(tokens.size.nav_row).px(px(8.)).gap(px(8.)).children(square).child(Words::new(words, Role::Ui, tokens.text.one).named("menu", &thing).cut()).on_click(move |_, window, cx| {
					popover.update(cx, |menu, cx| menu.dismiss(window, cx));
					frame.update(cx, |frame, cx| frame.go(place.clone(), cx));
				})
			};
			let head = (!left_out.is_empty()).then(|| div().h(px(32.)).px(px(8.)).flex().items_center().child(Words::new("Open spaces", Role::Ui, tokens.text.three).named("menu", "open-spaces")));
			let spaces = left_out.iter().map(|space| row(format!("plus-space-{}", space.id), space.name.clone(), Some(space.colour), Place::Space { id: space.id.clone(), page: SpacePage::Progress }));
			let add = row("plus-add-space".to_owned(), "Add a space".into(), None, Place::Outside("New space"));
			let loose = no_space.then(|| row("plus-no-space".to_owned(), NO_SPACE.into(), None, Place::Outside(NO_SPACE)));
			v_flex().children(head).children(spaces).child(add).children(loose)
		})
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Home, Ask and three spaces, the first space's name long.
	fn names() -> Vec<Pixels> {
		[40., 28., 330., 56., 92.].map(px).to_vec()
	}

	#[test]
	fn names_go_from_the_rightmost_space_not_on_screen_then_asks_then_homes() {
		let full = row_width(&names(), &Fit { named: vec![true; 5], kept: vec![true; 5] });
		let fitted = fit(&names(), Some(3), full - px(1.), false);
		assert_eq!(fitted.named, [true, true, true, true, false], "the rightmost space's name went first");
		let fitted = fit(&names(), Some(3), px(0.), false);
		assert_eq!((fitted.named, fitted.kept), (vec![false, false, false, true, false], vec![true; 5]), "every name but the one on screen's went, and no tile left the bar");
	}

	#[test]
	fn the_spaces_that_still_do_not_fit_leave_from_the_right_but_never_the_one_on_screen() {
		let fitted = fit(&names(), Some(4), px(300.), true);
		assert_eq!(fitted.kept, [true, true, false, false, true]);
		assert!(row_width(&names(), &fitted) <= px(300.));
	}

	#[test]
	fn the_command_bar_is_centred_then_after_the_tiles_then_a_key() {
		let (_, wide) = place(px(2200.), &names(), Some(0), false);
		assert_eq!(wide, FieldPlace::Well { left: px(840.), width: px(520.) });
		let (_, medium) = place(px(1100.), &names(), Some(0), false);
		assert!(matches!(medium, FieldPlace::Well { left, width } if left > px(352.) && (f32::from(width) - 396.).abs() < 0.01), "at 1100 the bar is {medium:?}");
		assert_eq!(place(px(720.), &names(), Some(0), true).1, FieldPlace::Key);
	}
}
