//! The fact grid: one 12 pt square per fact, colored by how often it was answered right on the
//! look's five-step ramp, a fact studied but not answered yet in the look's fourth text tone and
//! one not studied on the track, with a line under it saying what the colors mean. On first show
//! the rows fill in one after another with the meter's move. A square's tooltip names its fact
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

const SQUARE: f32 = 12.;
const GAP: f32 = 3.;
/// A square in the line under the grid.
const KEY_SQUARE: f32 = 10.;

type Open = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn per_row(width: Pixels) -> usize {
	((f32::from(width) + GAP) / (SQUARE + GAP)).floor().max(1.) as usize
}

fn color(cell: &Cell, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match cell {
		Cell::Answered(step) => tokens.status.ramp[(*step).min(4)],
		Cell::Studied => tokens.text.four,
		Cell::NotStudied => tokens.surface.track,
	}
}

/// The grid of `cells`, `width` wide, then what its colors mean. Each square takes `open` on a
/// click.
pub(crate) fn fact_grid(page: &str, cells: &[FactCell], width: Pixels, open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let open: Open = std::rc::Rc::new(open);
	let per_row = per_row(width);
	let shown = *window.use_keyed_state(ElementId::Name(format!("facts:{page}").into()), cx, |_, cx| Moment::now(cx)).read(cx);
	let moves = cx.look().moves.meter;
	let mut rows = Vec::new();
	for (row, chunk) in cells.chunks(per_row).enumerate() {
		let fill = shown.at(moves.first, moves.apart * u32::try_from(row).unwrap_or(0), Travel::Tone, window, cx);
		let squares: Vec<AnyElement> = chunk.iter().enumerate().map(|(at, cell)| square(page, row * per_row + at, cell, &open, cx)).collect();
		rows.push(h_flex().gap(px(GAP)).opacity(fill).children(squares));
	}
	v_flex().w(width).gap(px(16.)).child(v_flex().gap(px(GAP)).children(rows)).child(fact_key(page, cx)).into_any_element()
}

fn square(page: &str, at: usize, cell: &FactCell, open: &Open, cx: &App) -> AnyElement {
	let (name, right) = (cell.name.clone(), cell.right.clone());
	let open = open.clone();
	div()
		.id(ctl(page, &format!("fact-{at}")))
		.size(px(SQUARE))
		.flex_none()
		.bg(color(&cell.cell, cx))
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

/// What the squares' colors mean: one square a fact, the ramp from wrong to right, studied and not
/// answered, and not studied.
fn fact_key(page: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let ink = tokens.text.two;
	let mark = |color: Hsla| div().size(px(KEY_SQUARE)).flex_none().bg(color);
	let said = |thing: &str, words: &'static str| Words::new(words, Role::Ui, ink).named(page, thing);
	let ramp = h_flex().gap(px(GAP)).children(tokens.status.ramp.map(mark));
	h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap_x(px(20.))
		.gap_y(px(4.))
		.child(said("fact-key", "One square is one fact"))
		.child(h_flex().items_center().gap(px(GAP)).child(ramp).child(div().pl(px(6.)).child(said("fact-key-answered", "Answered, wrong to right"))))
		.child(h_flex().items_center().gap(px(6.)).child(mark(color(&Cell::Studied, cx))).child(said("fact-key-studied", "In a lesson, not answered")))
		.child(h_flex().items_center().gap(px(6.)).child(mark(color(&Cell::NotStudied, cx))).child(said("fact-key-not-studied", "Not studied")))
		.into_any_element()
}
