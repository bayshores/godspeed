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
pub(crate) mod spaces_column;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, TestSupportExt as _, Window, div, px};

use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::{self, Travel};

/// Left column width (`Files` on Space, `Spaces` on Home).
pub(crate) const LEFT_COL_W: f32 = 296.;
/// Right column width (teacher question + featured deadline + later deadlines + Made).
pub(crate) const RIGHT_COL_W: f32 = 336.;
/// Horizontal gap between adjacent columns in the 3-column workspace.
pub(crate) const COL_GAP: f32 = 16.;
/// Minimum room width for the full 3-column One Window layout; below this the page stacks cleanly.
pub(crate) const THREE_COL_AT: f32 = 1120.;
/// Horizontal scroll body padding (`px(28.)` on each side) inside inline middle-sheet views.
const INLINE_BODY_PAD_X: f32 = 56.;
/// Outer padding around `three_column_shell` (`p(px(12.))` on each side).
const SHELL_PAD_X: f32 = 24.;

/// Computes the available inner content width inside Space's middle sheet for inline file / cheat
/// sheet previews so cards never clip horizontally on 1120-1360 px windows.
pub(crate) fn middle_inner_width(room: Room, left_open: bool, cx: &App) -> f32 {
	let room_w = f32::from(room.size.width);
	let sheet_w = if room_w >= THREE_COL_AT {
		let left_w = if left_open { LEFT_COL_W + COL_GAP } else { 0. };
		room_w - SHELL_PAD_X - left_w - (RIGHT_COL_W + COL_GAP)
	} else {
		let side_pad = f32::from(cx.look().tokens.space.page_side.at(room.width));
		room_w - 2. * side_pad
	};
	(sheet_w - INLINE_BODY_PAD_X).max(240.)
}

/// Inputs for the 3-column One Window workspace shell.
pub(crate) struct ThreeColSpec {
	/// Namespace key for animating the collapsible left column (`"space"` or `"home"`).
	pub(crate) id: &'static str,
	pub(crate) room: Room,
	/// Whether the left column is currently open (slides smoothly to 0 in `220 ms` when false).
	pub(crate) left_open: bool,
	pub(crate) left: Option<AnyElement>,
	pub(crate) middle: AnyElement,
	pub(crate) right: Option<AnyElement>,
}

/// Renders the One Window 3-column shell on wide rooms (`>= 1120 px`) with a smooth `220 ms`
/// left-column collapse glide, or stacks middle -> right -> left in a clean vertical scroll on
/// narrower rooms so the middle workspace is never starved.
pub(crate) fn three_column_shell(spec: ThreeColSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	let wide = spec.room.size.width >= px(THREE_COL_AT);
	if !wide {
		let side_pad = cx.look().tokens.space.page_side.at(spec.room.width);
		let stack = v_flex()
			.w_full()
			.px(side_pad)
			.pt(px(16.))
			.pb(px(48.))
			.gap(px(24.))
			.child(spec.middle)
			.children(spec.right)
			.children(spec.left.filter(|_| spec.left_open));
		return div()
			.id(reg(&format!("scroll:{}:{}", spec.id, spec.room.width.name())))
			.size_full()
			.overflow_y_scroll()
			.child(stack)
			.test_support()
			.into_any_element();
	}

	let moves = &cx.look().moves;
	let mv = if spec.left_open { moves.activity.width } else { moves.column_close };
	let target_w: Pixels = if spec.left.is_some() && spec.left_open { px(LEFT_COL_W) } else { px(0.) };
	let anim_w = window.with_element_namespace(format!("ow-left:{}", spec.id), |window| {
		motion::to("width", target_w, mv, Travel::Place, window, cx)
	});
	let shown_w = f32::from(anim_w).clamp(0., LEFT_COL_W);
	let share = shown_w / LEFT_COL_W;

	let left_slot = (shown_w > 0.5).then(|| {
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
	}).flatten();

	let right_slot = spec.right.map(|el| {
		h_flex()
			.flex_none()
			.h_full()
			.child(div().w(px(COL_GAP)).flex_none())
			.child(
				div()
					.id(reg_fills(&format!("ow:{}:right", spec.id), "right column fills window height beside the center sheet"))
					.w(px(RIGHT_COL_W))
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
		.id(reg_fills(&format!("ow:{}:{}", spec.id, spec.room.width.name()), "three-column One Window workspace fills canvas under top bar"))
		.size_full()
		.p(px(12.))
		.items_stretch()
		.children(left_slot)
		.child(middle_slot)
		.children(right_slot)
		.test_support()
		.into_any_element()
}
