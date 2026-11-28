//! Command's spaces panel on Home: a raised tile per open space in the order they were made, as many
//! to a row as the panel holds at 260 points or more, the rows sharing the panel's height. A tile
//! has its space's mark and name with "2 new files" or "Add files" at its top right (which lead to
//! its Files; under the supporting line where the name would not fit beside it), one supporting line (its nearest deadline, else the space's own line), its topics as
//! squares coloured by status, and its status bar along its foot. One click on a tile opens its
//! Progress; a space whose progress could not be read says so with "Try again".

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, TestSupportExt as _, Window, div, px};

use super::marks::{TILE, mark};
use crate::frame::go_to;
use crate::kit::error_line::error_line;
use crate::kit::home_spaces::{CHIP_SIDE, chip_words, files_chip, space_meter};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::meters::status_colour;
use crate::kit::placeholder::{block, part, retry};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::tokens::KeyTones;
use crate::pages::home::{HomeModel, SpaceRow};
use crate::pages::{Place, SpacePage};

const PADDING: f32 = 24.;
const GAP: f32 = 12.;
const TILE_LEAST: f32 = 260.;
const TILE_HEIGHT_LEAST: f32 = 180.;
const ACROSS_MOST: usize = 4;
const TILE_PADDING: f32 = 20.;
/// A topic's square in a tile's record.
const TOPIC: f32 = 12.;

/// How many tiles a row of a panel `inner` wide holds, at most `count`.
fn across(inner: Pixels, count: usize) -> usize {
	let fits = (f32::from(inner) + GAP) / (TILE_LEAST + GAP);
	(fits.floor() as usize).clamp(1, ACROSS_MOST).min(count.max(1))
}

/// The panel, `width` wide; none while there is no space to show. `fills`: it takes the room its
/// parent gives it, its rows sharing it and scrolling past it; else it is as tall as its tiles.
pub(super) fn spaces_panel(model: &HomeModel, width: Pixels, fills: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let inner = width - px(PADDING * 2.);
	let content = |rows: &Vec<SpaceRow>, window: &mut Window, cx: &mut App| {
		if rows.is_empty() {
			return None;
		}
		let across = across(inner, rows.len());
		let room = (inner - px(GAP) * (across - 1) as f32) / across as f32 - px(TILE_PADDING * 2.);
		let tiles: Vec<Vec<AnyElement>> = rows.chunks(across).map(|chunk| chunk.iter().map(|space| tile(model, space, room, window, cx)).collect()).collect();
		let lines = tiles.into_iter().map(|mut line| {
			// A short last row keeps its tiles as wide as the others'.
			while line.len() < across {
				line.push(div().flex_1().into_any_element());
			}
			let line = h_flex().w_full().min_h(px(TILE_HEIGHT_LEAST)).gap(px(GAP)).children(line.into_iter().map(|tile| div().flex_1().min_w_0().h_full().child(tile)));
			if fills { line.flex_1() } else { line }
		});
		let grid = v_flex().w_full().gap(px(GAP)).children(lines);
		Some(if fills { grid.h_full() } else { grid }.into_any_element())
	};
	let blocks = |cx: &App| h_flex().w_full().gap(px(GAP)).child(block(px(TILE_LEAST), px(TILE_HEIGHT_LEAST), cx)).child(block(px(TILE_LEAST), px(TILE_HEIGHT_LEAST), cx));
	let grid = part("spaces", &model.spaces, blocks, content, ("Couldn't load your spaces.", &model.frame), window, cx)?;
	let tokens = &cx.look().tokens;
	let count = model.spaces.ready().map(|rows| rows.len().to_string());
	let head = h_flex().gap(px(8.)).child(Words::new("Spaces", Role::Ui, tokens.text.three).named("home", "spaces")).children(count.map(|count| Words::new(count, Role::Ui, tokens.text.three).named("home", "spaces-count")));
	// A row container stretches the part's wrapper to its height, so the grid can share it out.
	let grid = if fills { div().id(reg("scroll:home-spaces")).flex().flex_1().min_h_0().overflow_y_scroll().child(grid).test_support().into_any_element() } else { grid };
	let panel = v_flex().id(reg("home:spaces")).w_full().p(px(PADDING)).gap(px(GAP)).child(head).child(grid);
	Some(if fills { panel.h_full() } else { panel }.test_support().into_any_element())
}

/// One space's tile, its content `room` wide.
fn tile(model: &HomeModel, space: &SpaceRow, room: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let bar = (!space.segments.is_empty()).then(|| space_meter(space, &thing, cx.look().tokens.text.three, window, cx));
	let words = chip_words(space);
	let beside = words.as_ref().is_none_or(|words| px(TILE + 24. + CHIP_SIDE * 2.) + width_of(&space.name, Role::Sub, window, cx) + width_of(words, Role::Ui, window, cx) <= room);
	let chip = words.map(|words| files_chip(space, words, &thing, &model.frame, window, cx));
	let (top_chip, own_row) = if beside { (chip, None) } else { (None, chip.map(|chip| div().w_full().flex().child(chip))) };
	let tokens = &cx.look().tokens;
	let name = div().flex_1().min_w_0().flex().child(Words::new(space.name.clone(), Role::Sub, tokens.text.one).named("home", &thing).cut());
	let top = h_flex().w_full().gap(px(12.)).child(mark(space.colour, None, px(TILE), cx)).child(name).children(top_chip);
	let line = space.next_deadline.clone().or_else(|| (!space.failed && !space.line.is_empty()).then(|| space.line.clone()));
	let line = line.map(|line| Words::new(line, Role::Body, tokens.text.two).named("home", &format!("{thing}-line")).cut());
	let record = if space.failed {
		Some(error_line("home", &format!("{thing}-failed"), "Couldn't load its progress.", retry(&model.frame), cx))
	} else {
		let squares = space.segments.iter().flat_map(|(status, count)| (0..*count).map(move |_| *status)).map(|status| div().size(px(TOPIC)).flex_none().rounded(px(3.)).bg(status_colour(status, space.colour, cx)));
		let squares: Vec<_> = squares.collect();
		(!squares.is_empty()).then(|| h_flex().w_full().flex_wrap().gap(px(3.)).children(squares).into_any_element())
	};
	let tones = KeyTones { rest: tokens.surface.raised, hover: tokens.surface.raised_hover, pressed: tokens.surface.today };
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let content = v_flex().size_full().p(px(TILE_PADDING)).gap(px(8.)).child(top).children(line).children(own_row).child(div().h(px(4.))).children(record).child(div().flex_1()).children(bar.map(|bar| div().w_full().flex().child(bar)));
	// The key draws its own fill and press; its corner and shadow are the raised recipe's.
	let key = Key::new(ctl("home", &thing), KeyKind::Flat).tones(tones).corner(px(10.)).size_full().items_start().child(content).on_click(go_to(&model.frame, progress, window));
	div().size_full().rounded(px(10.)).shadow(tokens.shadow.raised.clone()).child(key).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_row_holds_as_many_tiles_as_fit_at_260_up_to_four_and_the_spaces_there_are() {
		assert_eq!([across(px(200.), 3), across(px(532.), 3), across(px(1100.), 3), across(px(1500.), 9)], [1, 2, 3, 4]);
	}
}
