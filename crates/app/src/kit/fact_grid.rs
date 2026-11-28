//! The fact grid: one square per fact, coloured by how often it was answered right on the look's
//! five-step ramp, a fact studied but not answered yet in the look's fourth text tone and one not
//! studied on the track, with the ramp's key under it ("Wrong", the five steps, "Right"). On first
//! show the rows fill in one after another with the meter's move. A square's tooltip names its fact
//! and how often it was right; a click opens it on the Graph.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::words::{Role, Words};
use crate::derive::progress::{Cell, FactCell};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

const SQUARE: f32 = 7.;
const GAP: f32 = 3.;
const CORNER: f32 = 1.5;
/// Rows of squares shown; the facts past them are reached on the Graph.
const ROWS: usize = 12;

type Open = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn per_row(width: Pixels) -> usize {
	((f32::from(width) + GAP) / (SQUARE + GAP)).floor().max(1.) as usize
}

/// More facts than the grid shows in `width`.
pub(crate) fn overflows(cells: usize, width: Pixels) -> bool {
	cells > per_row(width) * ROWS
}

fn colour(cell: &Cell, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match cell {
		Cell::Answered(step) => tokens.status.ramp[(*step).min(4)],
		Cell::Studied => tokens.text.four,
		Cell::NotStudied => tokens.surface.track,
	}
}

/// The grid of `cells`, `width` wide and at most twelve rows, then its key. Each square takes
/// `open` on a click.
pub(crate) fn fact_grid(page: &str, cells: &[FactCell], width: Pixels, open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let open: Open = std::rc::Rc::new(open);
	let per_row = per_row(width);
	let shown = *window.use_keyed_state(ElementId::Name(format!("facts:{page}").into()), cx, |_, cx| Moment::now(cx)).read(cx);
	let moves = cx.look().moves.meter;
	let mut rows = Vec::new();
	for (row, chunk) in cells.chunks(per_row).take(ROWS).enumerate() {
		let fill = shown.at(moves.first, moves.apart * u32::try_from(row).unwrap_or(0), Travel::Tone, window, cx);
		let squares: Vec<AnyElement> = chunk.iter().enumerate().map(|(at, cell)| square(page, row * per_row + at, cell, &open, cx)).collect();
		rows.push(h_flex().gap(px(GAP)).opacity(fill).children(squares));
	}
	v_flex().w(width).gap(px(12.)).child(v_flex().gap(px(GAP)).children(rows)).child(ramp_key(page, cx)).into_any_element()
}

fn square(page: &str, at: usize, cell: &FactCell, open: &Open, cx: &App) -> AnyElement {
	let (name, right) = (cell.name.clone(), cell.right.clone());
	let open = open.clone();
	div()
		.id(ctl(page, &format!("fact-{at}")))
		.size(px(SQUARE))
		.flex_none()
		.rounded(px(CORNER))
		.bg(colour(&cell.cell, cx))
		.cursor_pointer()
		.on_click(move |event, window, cx| open(event, window, cx))
		.tooltip(move |window, cx| {
			let (name, right) = (name.clone(), right.clone());
			Tooltip::element(move |_, cx| {
				let tokens = &cx.look().tokens;
				v_flex().max_w(px(280.)).child(Words::new(name.clone(), Role::Body, tokens.text.one).wraps()).children(right.clone().map(|right| Words::new(right, Role::Ui, tokens.text.two)))
			})
			.build(window, cx)
		})
		.test_support()
		.into_any_element()
}

/// The ramp's key, an axis rather than a label: "Wrong", its five steps, "Right".
fn ramp_key(page: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let steps = tokens.status.ramp.map(|step| div().size(px(SQUARE)).flex_none().rounded(px(CORNER)).bg(step));
	h_flex()
		.gap(px(6.))
		.child(Words::new("Wrong", Role::Ui, tokens.text.three).named(page, "ramp-wrong"))
		.child(h_flex().gap(px(GAP)).children(steps))
		.child(Words::new("Right", Role::Ui, tokens.text.three).named(page, "ramp-right"))
		.into_any_element()
}
