//! The fact grid: one 12 pt square per fact, colored by how often it was answered right on the
//! look's five-step ramp, a fact studied but not answered yet in the look's fourth text tone and
//! one not studied on the track, with a line under it saying what the colors mean. On first show
//! the rows fill in one after another with the meter's move. A square's tooltip names its fact
//! and how often it was right; a click opens it on the Graph.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, AnyTooltip, App, Bounds, ClickEvent, CursorStyle, DispatchPhase, ElementId, HitboxBehavior, Hsla, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, SharedString, Task,
	TestSupportExt as _, Window, canvas, div, fill, point, px, size,
};

use super::ctl;
use super::words::{Role, Words};
use crate::derive::progress::{Cell, FactCell};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

const SQUARE: f32 = 12.;
const GAP: f32 = 3.;
const STEP: f32 = SQUARE + GAP;
/// A square in the line under the grid.
const KEY_SQUARE: f32 = 10.;
/// Matches GPUI's default hover delay before a tooltip appears.
const TOOLTIP_SHOW_DELAY: Duration = Duration::from_millis(500);

type Open = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct RenderedCell {
	color: Hsla,
	name: SharedString,
	right: Option<String>,
}

enum HoverTooltip {
	Waiting { _task: Task<()> },
	Visible { tooltip: AnyTooltip },
}

#[derive(Default)]
struct GridHoverState {
	hovered: Option<usize>,
	tooltip: Option<HoverTooltip>,
	bounds: Bounds<Pixels>,
}

fn per_row(width: Pixels) -> usize {
	((f32::from(width) + GAP) / STEP).floor().max(1.) as usize
}

fn color(cell: &Cell, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match cell {
		Cell::Answered(step) => tokens.status.ramp[(*step).min(4)],
		Cell::Studied => tokens.text.four,
		Cell::NotStudied => tokens.surface.track,
	}
}

/// Maps a window-space pointer position inside `bounds` to its fact index, rejecting the 3 pt gaps
/// and trailing empty space on the last row.
fn hit_cell(pos: Point<Pixels>, bounds: Bounds<Pixels>, cols: usize, count: usize) -> Option<usize> {
	let dx = f32::from(pos.x - bounds.origin.x);
	let dy = f32::from(pos.y - bounds.origin.y);
	if dx < 0. || dy < 0. || cols == 0 {
		return None;
	}
	let col = (dx / STEP).floor() as usize;
	let row = (dy / STEP).floor() as usize;
	if col >= cols || dx - (col as f32) * STEP >= SQUARE || dy - (row as f32) * STEP >= SQUARE {
		return None;
	}
	let idx = row * cols + col;
	(idx < count).then_some(idx)
}

fn build_tooltip(cell: &RenderedCell, index: usize, pos: Point<Pixels>, state: &Rc<RefCell<GridHoverState>>, window: &mut Window, cx: &mut App) -> AnyTooltip {
	let (name, right) = (cell.name.clone(), cell.right.clone());
	let view = Tooltip::element(move |_, cx| {
		let tokens = &cx.look().tokens;
		v_flex()
			.max_w(px(280.))
			.child(Words::new(name.clone(), Role::Body, tokens.text.one).wraps())
			.children(right.clone().map(|right| Words::new(right, Role::Ui, tokens.text.two)))
	})
	.build(window, cx);
	let weak = Rc::downgrade(state);
	AnyTooltip {
		view,
		mouse_position: pos,
		check_visible_and_update: Rc::new(move |_, window, _| {
			let Some(state) = weak.upgrade() else { return false };
			let mut guard = state.borrow_mut();
			let keep = guard.hovered == Some(index) && guard.bounds.contains(&window.mouse_position());
			if !keep {
				guard.tooltip = None;
			}
			keep
		}),
	}
}

fn clear_tooltip(state: &Rc<RefCell<GridHoverState>>, window: &mut Window) {
	let was_visible = matches!(state.borrow_mut().tooltip.take(), Some(HoverTooltip::Visible { .. }));
	if was_visible {
		window.refresh();
	}
}

fn schedule_tooltip(idx: usize, pos: Point<Pixels>, state: &Rc<RefCell<GridHoverState>>, cells: &Rc<Vec<RenderedCell>>, window: &mut Window, cx: &mut App) -> Task<()> {
	let weak = Rc::downgrade(state);
	let cells = cells.clone();
	window.spawn(cx, async move |cx| {
		cx.background_executor().timer(TOOLTIP_SHOW_DELAY).await;
		let Some(state) = weak.upgrade() else { return };
		let _ = cx.update(|window, cx| {
			if state.borrow().hovered != Some(idx) {
				return;
			}
			let Some(cell) = cells.get(idx) else { return };
			let tooltip = build_tooltip(cell, idx, pos, &state, window, cx);
			state.borrow_mut().tooltip = Some(HoverTooltip::Visible { tooltip });
			window.refresh();
		});
	})
}

fn handle_hover_move(
	next: Option<usize>,
	pos: Point<Pixels>,
	state: &Rc<RefCell<GridHoverState>>,
	cells: &Rc<Vec<RenderedCell>>,
	window: &mut Window,
	cx: &mut App,
) {
	let prev = state.borrow().hovered;
	if next == prev {
		if next.is_none() {
			clear_tooltip(state, window);
		}
		return;
	}
	let was_visible = matches!(state.borrow().tooltip, Some(HoverTooltip::Visible { .. }));
	state.borrow_mut().hovered = next;
	match next {
		None => {
			state.borrow_mut().tooltip = None;
			if was_visible || prev.is_some() {
				window.refresh();
			}
		}
		Some(idx) if was_visible => {
			let tooltip = build_tooltip(&cells[idx], idx, pos, state, window, cx);
			state.borrow_mut().tooltip = Some(HoverTooltip::Visible { tooltip });
			window.refresh();
		}
		Some(idx) => {
			let task = schedule_tooltip(idx, pos, state, cells, window, cx);
			state.borrow_mut().tooltip = Some(HoverTooltip::Waiting { _task: task });
			if prev.is_none() {
				window.refresh();
			}
		}
	}
}

fn paint_visible_cells(bounds: Bounds<Pixels>, cols: usize, row_fills: &[f32], cells: &[RenderedCell], window: &mut Window) {
	let clip = window.content_mask().bounds.intersect(&bounds);
	if clip.size.width <= Pixels::ZERO || clip.size.height <= Pixels::ZERO || cells.is_empty() {
		return;
	}
	let first_row = (f32::from(clip.top() - bounds.top()) / STEP).floor().max(0.) as usize;
	let last_row = ((f32::from(clip.bottom() - bounds.top()) + GAP) / STEP).ceil().max(0.) as usize;
	let last_row = last_row.min(row_fills.len());
	window.paint_layer(|window| {
		for (row, &alpha) in row_fills.iter().enumerate().take(last_row).skip(first_row) {
			if alpha <= 0. {
				continue;
			}
			let y = bounds.origin.y + px((row as f32) * STEP);
			let start = row * cols;
			let end = (start + cols).min(cells.len());
			for (col, cell) in cells[start..end].iter().enumerate() {
				let x = bounds.origin.x + px((col as f32) * STEP);
				let rect = Bounds::new(point(x, y), size(px(SQUARE), px(SQUARE)));
				window.paint_quad(fill(rect, cell.color.opacity(alpha)));
			}
		}
	});
}

#[derive(Default)]
struct RenderedCellsCache {
	key: (u64, usize),
	cells: Rc<Vec<RenderedCell>>,
}

fn hash_hsla(color: Hsla, hasher: &mut impl Hasher) {
	color.h.to_bits().hash(hasher);
	color.s.to_bits().hash(hasher);
	color.l.to_bits().hash(hasher);
	color.a.to_bits().hash(hasher);
}

fn cells_fingerprint(cells: &[FactCell], cx: &App) -> (u64, usize) {
	let mut hasher = DefaultHasher::new();
	let tokens = &cx.look().tokens;
	hash_hsla(tokens.surface.track, &mut hasher);
	hash_hsla(tokens.text.four, &mut hasher);
	for tone in tokens.status.ramp {
		hash_hsla(tone, &mut hasher);
	}
	for cell in cells {
		match cell.cell {
			Cell::Answered(step) => (0u8, step).hash(&mut hasher),
			Cell::Studied => (1u8, 0usize).hash(&mut hasher),
			Cell::NotStudied => (2u8, 0usize).hash(&mut hasher),
		}
		cell.name.as_ref().hash(&mut hasher);
		cell.right.hash(&mut hasher);
	}
	(hasher.finish(), cells.len())
}

fn cached_rendered_cells(page: &str, cells: &[FactCell], window: &mut Window, cx: &mut App) -> Rc<Vec<RenderedCell>> {
	let key = cells_fingerprint(cells, cx);
	let cache = window.use_keyed_state(ElementId::Name(format!("fact-grid-cells:{page}").into()), cx, |_, _| RenderedCellsCache::default());
	if cache.read(cx).key == key {
		return cache.read(cx).cells.clone();
	}
	let built: Rc<Vec<RenderedCell>> = Rc::new(cells.iter().map(|cell| RenderedCell { color: color(&cell.cell, cx), name: cell.name.clone(), right: cell.right.clone() }).collect());
	cache.update(cx, |slot, _| {
		slot.key = key;
		slot.cells = built.clone();
	});
	built
}

/// The grid of `cells`, `width` wide, then what its colors mean. Each square takes `open` on a
/// click.
pub(crate) fn fact_grid(page: &str, cells: &[FactCell], width: Pixels, open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let open: Open = Rc::new(open);
	let cols = per_row(width);
	let count = cells.len();
	let rows = count.div_ceil(cols);
	let grid_h = if rows == 0 { 0. } else { (rows as f32) * SQUARE + ((rows - 1) as f32) * GAP };

	let shown = Moment::first_drawn(ElementId::Name(format!("facts:{page}").into()), window, cx);
	let moves = cx.look().moves.meter;
	// Cap stagger at 8 rows (160 ms) so large fact grids finish promptly instead of running for seconds.
	let row_fills: Vec<f32> = (0..rows).map(|row| shown.at(moves.first, moves.apart * u32::try_from(row.min(8)).unwrap_or(0), Travel::Tone, window, cx)).collect();
	let rendered = cached_rendered_cells(page, cells, window, cx);
	let state: Rc<RefCell<GridHoverState>> = window.use_keyed_state(ElementId::Name(format!("fact-grid-state:{page}").into()), cx, |_, _| Rc::new(RefCell::new(GridHoverState::default()))).read(cx).clone();

	let prepaint_state = state.clone();
	let paint_state = state.clone();
	let paint_cells = rendered.clone();
	let grid_canvas = canvas(
		move |bounds, window, _| {
			let mut guard = prepaint_state.borrow_mut();
			guard.bounds = bounds;
			let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
			if let Some(HoverTooltip::Visible { tooltip }) = &guard.tooltip {
				// `window.set_tooltip` asserts the prepaint phase.
				window.set_tooltip(tooltip.clone());
			}
			hitbox
		},
		move |bounds, hitbox, window, _| {
			if hit_cell(window.mouse_position(), bounds, cols, paint_cells.len()).is_some() {
				window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
			}
			paint_visible_cells(bounds, cols, &row_fills, &paint_cells, window);

			let move_state = paint_state.clone();
			let move_cells = paint_cells.clone();
			let move_hitbox = hitbox.clone();
			window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
				if phase == DispatchPhase::Bubble {
					let next = if move_hitbox.is_hovered(window) { hit_cell(event.position, bounds, cols, move_cells.len()) } else { None };
					handle_hover_move(next, event.position, &move_state, &move_cells, window, cx);
				}
			});
			let down_state = paint_state.clone();
			window.on_mouse_event(move |_: &MouseDownEvent, _, window, _| clear_tooltip(&down_state, window));
			let scroll_state = paint_state;
			window.on_mouse_event(move |_: &ScrollEvent, _, window, _| clear_tooltip(&scroll_state, window));
		},
	)
	.size_full();

	// Keep a single 12×12 anchor over cell 0 so existing layout checks targeting `ctl(page, "fact-0")`
	// continue to locate and click the first fact square without creating 578 stateful divs.
	let first_anchor = (count > 0).then(|| {
		let open_first = open.clone();
		div()
			.id(ctl(page, "fact-0"))
			.absolute()
			.left_0()
			.top_0()
			.size(px(SQUARE))
			.cursor_pointer()
			.on_click(move |event, window, cx| {
				cx.stop_propagation();
				open_first(event, window, cx);
			})
			.test_support()
	});

	let click_state = state;
	let grid = div()
		.id(ElementId::Name(format!("fact-grid:{page}").into()))
		.relative()
		.w(width)
		.h(px(grid_h))
		.on_click(move |event, window, cx| {
			let bounds = click_state.borrow().bounds;
			if hit_cell(event.position(), bounds, cols, count).is_some() {
				open(event, window, cx);
			}
		})
		.child(grid_canvas)
		.children(first_anchor);

	v_flex().w(width).gap(px(16.)).child(grid).child(fact_key(page, cx)).into_any_element()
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

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hit_cell_maps_squares_and_rejects_gaps_and_trailing_space() {
		let bounds = Bounds::new(point(px(10.), px(20.)), size(px(57.), px(27.)));
		assert_eq!(hit_cell(point(px(10.), px(20.)), bounds, 4, 6), Some(0));
		assert_eq!(hit_cell(point(px(21.5), px(31.5)), bounds, 4, 6), Some(0));
		assert_eq!(hit_cell(point(px(22.), px(25.)), bounds, 4, 6), None, "3 pt horizontal gap");
		assert_eq!(hit_cell(point(px(15.), px(32.)), bounds, 4, 6), None, "3 pt vertical gap");
		assert_eq!(hit_cell(point(px(25.), px(35.)), bounds, 4, 6), Some(5));
		assert_eq!(hit_cell(point(px(40.), px(35.)), bounds, 4, 6), None, "empty slot past last fact");
	}
}
