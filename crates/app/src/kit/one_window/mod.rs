//! Shared One Window layout shell and column widgets used by both Space and Home:
//! 3-column layout (`296 px` collapsible left column, elevated `flex_1` middle sheet with `2 px`
//! space bottom accent line on dark, `336 px` right column), plus clean single-column stacking
//! when the room is narrower than `THREE_COL_AT`.

pub(crate) mod files_column;
pub(crate) mod inline_file;
pub(crate) mod inline_sheet;
mod inline_sheet_foot;
pub(crate) mod middle_sheet;
pub(crate) mod right_column;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, ScrollHandle, TestSupportExt as _, Window, div, px};

use crate::kit::corner_room;
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::{self, Travel};

/// Left column width (`Files` on Space).
pub(crate) const LEFT_COL_W: f32 = 296.;
/// Right column width on 3-column rooms (`>= 1120 px`).
pub(crate) const RIGHT_COL_W: f32 = 336.;
/// Right column width on 2-column rooms (`760..1120 px`, e.g. `900 px`).
const RIGHT_COL_MEDIUM_W: f32 = 300.;
/// Horizontal gap between adjacent columns in the workspace.
pub(crate) const COL_GAP: f32 = 16.;
/// Minimum room width for the full 3-column One Window layout; below this the left column folds.
pub(crate) const THREE_COL_AT: f32 = 1120.;
/// Minimum room width for the 2-column One Window layout (middle + right); below this columns stack.
pub(crate) const TWO_COL_AT: f32 = 760.;
/// Horizontal scroll body padding (`px(28.)` on each side) inside inline middle-sheet views.
const INLINE_BODY_PAD_X: f32 = 56.;
/// Outer padding around `three_column_shell` (`p(px(12.))` on each side).
const SHELL_PAD_X: f32 = 24.;

/// Computes the effective page room width (excluding the right teacher strip and any docked
/// Activity panel) so every 3-column decision agrees across `Frame`, `frame.rs`, and `progress.rs`.
pub(crate) fn effective_page_width(viewport_w: Pixels, activity_open: bool, activity_width: Option<f32>, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let page_room = (viewport_w - tokens.size.strip_w).max(px(0.));
	if !activity_open {
		return page_room;
	}
	let beside = activity_width.map(px).unwrap_or(tokens.size.activity);
	match crate::pages::activity::ActivityRoom::of(page_room, beside, px(0.)) {
		crate::pages::activity::ActivityRoom::Beside { page } => page,
		crate::pages::activity::ActivityRoom::TakesPage => px(0.),
	}
}

/// True when `page_room_w` is wide enough for the 3-column One Window layout.
pub(crate) fn fits_three_columns(page_room_w: Pixels) -> bool {
	page_room_w >= px(THREE_COL_AT)
}

/// Computes the available inner content width inside Space's middle sheet for inline file / cheat
/// sheet previews so cards never clip horizontally across 640-1440+ px windows.
pub(crate) fn middle_inner_width(room: Room, left_open: bool) -> f32 {
	let room_w = f32::from(room.size.width);
	let sheet_w = if fits_three_columns(room.size.width) {
		let left_w = if left_open { LEFT_COL_W + COL_GAP } else { 0. };
		room_w - SHELL_PAD_X - left_w - (RIGHT_COL_W + COL_GAP)
	} else if room_w >= TWO_COL_AT {
		room_w - SHELL_PAD_X - (RIGHT_COL_MEDIUM_W + COL_GAP)
	} else {
		room_w - SHELL_PAD_X
	};
	(sheet_w - INLINE_BODY_PAD_X).max(240.)
}

/// Computes the available inner content width inside a folderless Space's centered `860 px` sheet.
pub(crate) fn folderless_inner_width(room: Room) -> f32 {
	((f32::from(room.size.width) - SHELL_PAD_X).min(860.) - INLINE_BODY_PAD_X).max(240.)
}

/// Inputs for the 3-column One Window workspace shell.
pub(crate) struct ThreeColSpec {
	/// Namespace key for animating the collapsible left column (`"space"` or `"home"`).
	pub(crate) id: &'static str,
	pub(crate) room: Room,
	/// Optional outer max width when centered without a left column (e.g. Home's 2-column view).
	pub(crate) max_w: Option<Pixels>,
	/// Whether the left column is currently open (slides smoothly to 0 in `220 ms` when false).
	pub(crate) left_open: bool,
	pub(crate) left: Option<AnyElement>,
	pub(crate) middle: AnyElement,
	pub(crate) right: Option<AnyElement>,
}

fn stacked_shell(spec: ThreeColSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	let scroll = window
		.use_keyed_state(ElementId::Name(format!("ow-stack-scroll:{}", spec.id).into()), cx, |_, _| ScrollHandle::new())
		.read(cx)
		.clone();
	let page_bg = cx.look().tokens.surface.page;
	let side_pad = px(SHELL_PAD_X / 2.);
	let corner_h = corner_room::height(cx);
	let stack = v_flex()
		.w_full()
		.px(side_pad)
		.pt(px(12.))
		.pb(px(48.) + corner_h)
		.gap(px(16.))
		.child(spec.middle)
		.children(spec.right);
	let room = EndRoom { top: px(0.), bottom: corner_h };
	let scroller = div()
		.id(reg(&format!("scroll:{}:{}", spec.id, spec.room.width.name())))
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(stack)
		.test_support();
	with_edge_fades_past(scroller, &scroll, page_bg, room).size_full().into_any_element()
}

/// Renders the One Window workspace shell:
/// - `>= 1120 px`: 3 columns (`left` gliding in `220 ms`, `middle`, `right` `336 px`)
/// - `760..1120 px`: 2 columns (`left` auto-folded, `middle`, `right` `300 px`)
/// - `< 760 px`: single stacked vertical scroll (`middle` above `right`)
pub(crate) fn three_column_shell(spec: ThreeColSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	let three_col = fits_three_columns(spec.room.size.width);
	if spec.room.size.width < px(TWO_COL_AT) {
		return stacked_shell(spec, window, cx);
	}

	let left_slot = if three_col {
		let moves = &cx.look().moves;
		let mv = if spec.left_open { moves.activity.width } else { moves.column_close };
		let target_w: Pixels = if spec.left.is_some() && spec.left_open { px(LEFT_COL_W) } else { px(0.) };
		let anim_w = window.with_element_namespace(format!("ow-left:{}", spec.id), |window| {
			motion::to("width", target_w, mv, Travel::Place, window, cx)
		});
		let shown_w = f32::from(anim_w).clamp(0., LEFT_COL_W);
		let share = shown_w / LEFT_COL_W;

		(shown_w > 0.5).then(|| {
			spec.left.map(|el| {
				let sliding = shown_w < LEFT_COL_W - 0.5;
				let inner = div()
					.w(px(LEFT_COL_W))
					.when(sliding, |d| d.ml(px(shown_w - LEFT_COL_W)))
					.h_full()
					.flex_none()
					.child(el);
				let content: AnyElement = if sliding {
					div()
						.id(gpui_kit::ElementId::Name(format!("glide:ow-left:{}", spec.id).into()))
						.size_full()
						.overflow_hidden()
						.child(inner)
						.test_support()
						.into_any_element()
				} else {
					inner.into_any_element()
				};
				let clip = div()
					.id(reg_fills(&format!("ow:{}:left", spec.id), "left column fills window height beside the center sheet"))
					.w(px(shown_w))
					.h_full()
					.flex_none()
					.overflow_hidden()
					.child(content)
					.test_support();
				let gap_w = px(COL_GAP * share);
				let wrapped = h_flex().flex_none().h_full().child(clip).child(div().w(gap_w).flex_none());
				if spec.left_open { wrapped } else { motion::inert(wrapped) }.into_any_element()
			})
		}).flatten()
	} else {
		None
	};

	let right_w = if three_col { RIGHT_COL_W } else { RIGHT_COL_MEDIUM_W };
	let right_slot = spec.right.map(|el| {
		h_flex()
			.flex_none()
			.h_full()
			.child(div().w(px(COL_GAP)).flex_none())
			.child(
				div()
					.id(reg_fills(&format!("ow:{}:right", spec.id), "right column fills window height beside the center sheet"))
					.w(px(right_w))
					.h_full()
					.flex_none()
					.child(el)
					.test_support(),
			)
	});

	let middle_slot = div()
		.id(reg_fills(&format!("ow:{}:middle", spec.id), "center sheet fills workspace width and height between side columns"))
		.flex_1()
		.min_w_0()
		.h_full()
		.child(spec.middle)
		.test_support();

	h_flex()
		.id(reg_fills(&format!("ow:{}:{}", spec.id, spec.room.width.name()), "One Window workspace fills canvas under top bar"))
		.size_full()
		.when_some(spec.max_w, |d, w| d.max_w(w).mx_auto())
		.p(px(12.))
		.items_stretch()
		.children(left_slot)
		.child(middle_slot)
		.children(right_slot)
		.test_support()
		.into_any_element()
}
