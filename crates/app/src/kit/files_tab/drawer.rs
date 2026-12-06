//! Global Quick File Tree drawer (`⌘B` / `toggle-file-tree`), docked seamlessly on the LEFT
//! window edge as a bar-dark `.lh-dock-left` panel (`tokens.bar.fill` / `tokens.bar.ink`) with a
//! trailing right-edge drag & keyboard resize handle (`ctl:file-drawer:resize`).

use std::rc::Rc;

use gpui_kit::base::{InteractiveElementExt as _, ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, resize_handle};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Axis, Context, Div, DragMoveEvent, ElementId, Empty, Entity, KeyDownEvent, MouseButton, Render, SharedString, TestSupportExt as _, Window, div, px};

use super::model::{DRAWER_WIDTH_KEY, confirm_copy};
use super::tree::{TreeCallbacks, TreeViewSpec, file_tree};
use super::tree_model::tree_node_key;
use crate::frame::Frame;
use crate::kit::choice::{ChoiceOption, SelectSpec, select};
use crate::kit::dialog::{self, AskFirst};
use crate::kit::field::field;
use crate::kit::focus;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pane::{KEY_STEP, OnResize, PaneBounds, PaneDrag, clamp_width};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::file_tree::FileTreeDrawerPage;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::spaces::Space;

const DRAWER_PAGE: &str = "file-drawer";
pub(crate) const DRAWER_BOUNDS: PaneBounds = PaneBounds { initial: 320., min: 260., max: 520. };

/// Rendering inputs for the global Quick File Tree drawer.
pub(crate) struct DrawerSpec<'a> {
	pub(crate) drawer: &'a Entity<FileTreeDrawerPage>,
	pub(crate) spaces: &'a [Space],
	pub(crate) place: &'a Place,
	pub(crate) saved_width: Option<f32>,
	pub(crate) takes_page: bool,
	/// Keeps the drawer rendered while its 110 ms slide-out animation finishes.
	pub(crate) force_render: bool,
}

struct DrawerDragGhost;

impl Render for DrawerDragGhost {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		Empty
	}
}

/// Draws the seamless bar-dark Left Quick File Tree drawer (`.lh-dock-left`) when open or closing.
pub(crate) fn quick_file_tree_drawer(spec: DrawerSpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if !spec.drawer.read(cx).open && !spec.force_render {
		return None;
	}
	let (space_id, selected, selected_full, filter_input, filter_query) = {
		let state = spec.drawer.read(cx);
		(
			state.space_id.clone(),
			state.browse.selected_node(state.tree.ready()),
			state.selected_full_path(),
			state.filter_input.clone(),
			state.filter_query.clone(),
		)
	};

	let header = drawer_header(spec.drawer, space_id.is_some(), spec.place, cx);
	let space_picker = drawer_space_picker(spec.drawer, spec.spaces, space_id.as_ref(), window, cx);
	let filter_row = space_id.is_some().then(|| drawer_filter_row(spec.drawer, &filter_input, &filter_query, window, cx));
	let body = drawer_body(spec.drawer, space_id.is_some(), selected.as_ref(), window, cx);
	let quick_bar = selected.zip(selected_full).map(|(node, full)| drawer_quick_bar(spec.drawer, &node, full, cx));
	let bar_fill = cx.look().tokens.bar.fill;

	let inner = v_flex()
		.id(reg_fills("file-drawer", "quick file tree drawer fills the panel height"))
		.size_full()
		.min_h_0()
		.bg(bar_fill)
		.overflow_hidden()
		.child(header)
		.children(space_picker)
		.children(filter_row)
		.child(body)
		.children(quick_bar)
		.test_support();

	if spec.takes_page {
		return Some(inner.into_any_element());
	}
	let width = spec.saved_width.unwrap_or(DRAWER_BOUNDS.initial).clamp(DRAWER_BOUNDS.min, DRAWER_BOUNDS.max);
	Some(div().relative().w(px(width)).h_full().flex_none().child(inner).into_any_element())
}

fn seam_appearance(id: ElementId) -> ResizeHandleRenderer {
	Rc::new(move |ctx: &ResizeHandleContext, window: &mut Window, cx: &mut App| {
		let active = !matches!(ctx.state(), ResizeHandleState::Idle);
		let (hover_moves, grab, rest, hover) = {
			let look = cx.look();
			(look.moves.hover, look.tokens.pane_edge.grab, look.tokens.bar.border.opacity(0.), look.tokens.bar.edge)
		};
		let mv = if active { hover_moves.enter } else { hover_moves.leave };
		let tone = window.with_element_namespace(id.clone(), |window| motion::to("edge-tone", if active { hover } else { rest }, mv, Travel::Tone, window, cx));
		let line_w = (grab / 3.).max(px(2.));
		Some(div().relative().left(px(-0.5)).flex_none().h_full().w(line_w).rounded(px(1.)).bg(tone).into_any_element())
	})
}

/// Attaches the drawer's straddling right-edge resize handle (`ctl:file-drawer:resize`) and
/// window-wide drag listeners to the enclosing frame `body`, so hovering either side of the seam
/// shows the horizontal resize cursor and dragging left or right resizes smoothly without ever
/// colliding with row `...` menus or clipping at the drawer's previous width.
pub(crate) fn attach_drawer_resize(body: Div, width: f32, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> Div {
	let id = ctl(DRAWER_PAGE, "resize");
	let drag_id: SharedString = format!("{DRAWER_PAGE}:resize").into();
	let on_resize: OnResize = {
		let f = frame.clone();
		Rc::new(move |next, _, cx| f.update(cx, |frame, cx| frame.set_pane_width(DRAWER_WIDTH_KEY, next, cx)))
	};
	let drag_start = window.use_keyed_state(ElementId::Name("pane-drag:file-drawer:resize".into()), cx, |_, _| None::<(f32, f32)>);
	let (drag_start_on, drag_start_move, drag_start_up) = (drag_start.clone(), drag_start.clone(), drag_start);
	let (reset, on_key, on_drag) = (on_resize.clone(), on_resize.clone(), on_resize);
	let handle = resize_handle(ElementId::Name("pane-handle:file-drawer:resize".into()), Axis::Horizontal)
		.with_appearance(seam_appearance(id.clone()))
		.on_drag(PaneDrag { id: drag_id.clone(), start_width: width }, move |drag, _, window, cx| {
			drag_start_on.update(cx, |slot, _| *slot = Some((drag.start_width, f32::from(window.mouse_position().x))));
			cx.new(|_| DrawerDragGhost)
		})
		.on_double_click(move |_, window, cx| reset(DRAWER_BOUNDS.initial, window, cx));
	let keys = focus::handle(&id, window, cx);
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, px(2.), window, cx);
	// `resize_handle` without `.inside(...)` spans `-4..+5` (9 px) around its parent's left edge;
	// placing an anchor at `left(4)` inside a 9 px box at `width - 4` aligns both hit boxes on
	// `width - 4 .. width + 5`, centered directly on the drawer/page seam.
	let edge_box = div()
		.id(id)
		.absolute()
		.top(px(2.))
		.bottom(px(2.))
		.left(px(width - 4.))
		.w(px(9.))
		.cursor_col_resize()
		.test_support()
		.track_focus(&keys)
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			let next = match event.keystroke.key.as_str() {
				"home" => Some(DRAWER_BOUNDS.min),
				"end" => Some(DRAWER_BOUNDS.max),
				"left" => Some(clamp_width(width - KEY_STEP, DRAWER_BOUNDS)),
				"right" => Some(clamp_width(width + KEY_STEP, DRAWER_BOUNDS)),
				_ => None,
			};
			if let Some(next) = next {
				cx.stop_propagation();
				window.prevent_default();
				on_key(next, window, cx);
			}
		})
		.child(div().relative().left(px(4.)).h_full().child(handle))
		.children(ring);
	body.on_drag_move(move |event: &DragMoveEvent<PaneDrag>, window, cx| {
		if event.drag(cx).id != drag_id {
			return;
		}
		let x = f32::from(event.event.position.x);
		let (start_width, start_x) = match *drag_start_move.read(cx) {
			Some(pair) => pair,
			None => {
				let pair = (event.drag(cx).start_width, x);
				drag_start_move.update(cx, |slot, _| *slot = Some(pair));
				pair
			}
		};
		on_drag(clamp_width(start_width + x - start_x, DRAWER_BOUNDS), window, cx);
	})
	.capture_any_mouse_up(move |event, _, cx| {
		if event.button == MouseButton::Left && drag_start_up.read(cx).is_some() {
			drag_start_up.update(cx, |slot, _| *slot = None);
		}
	})
	.child(edge_box)
}

fn drawer_header(drawer: &Entity<FileTreeDrawerPage>, has_space: bool, place: &Place, cx: &App) -> AnyElement {
	let on_files_tab = matches!(place, Place::Space { page: SpacePage::Files, .. });
	let full_view_h = (cx.look().tokens.type_.key.line + px(6.)).max(cx.look().tokens.size.bar_key);
	let full_view_btn = (has_space && !on_files_tab).then(|| {
		let d = drawer.clone();
		dialog::quiet_key(DRAWER_PAGE, "full-view", "Full view", cx)
			.h(full_view_h)
			.on_click(move |_, _, cx| d.update(cx, FileTreeDrawerPage::open_full_files_tab))
	});
	let d_close = drawer.clone();
	let close_btn = dialog::icon_key(DRAWER_PAGE, "close", PixelGlyph::Close, "Close file tree", cx).on_click(move |_, _, cx| d_close.update(cx, FileTreeDrawerPage::close));
	let bar = cx.look().tokens.bar;
	h_flex()
		.w_full()
		.flex_none()
		.items_center()
		.gap(px(8.))
		.px(px(14.))
		.py(px(10.))
		.child(PixelIcon::new(PixelGlyph::Tree).color(bar.muted))
		.child(div().flex_1().min_w_0().child(Words::new("Files", Role::Section, bar.ink).named(DRAWER_PAGE, "title")))
		.children(full_view_btn)
		.child(close_btn)
		.into_any_element()
}

fn drawer_space_picker(drawer: &Entity<FileTreeDrawerPage>, spaces: &[Space], space_id: Option<&SharedString>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if spaces.len() <= 1 {
		return None;
	}
	let picked = space_id.and_then(|id| spaces.iter().position(|s| &s.id == id));
	let ids: Vec<SharedString> = spaces.iter().map(|s| s.id.clone()).collect();
	let options: Vec<ChoiceOption> = spaces.iter().map(|s| ChoiceOption { id: format!("drawer-sp-{}", s.id).into(), label: s.name.clone() }).collect();
	let d = drawer.clone();
	Some(
		div()
			.w_full()
			.flex_none()
			.pl(px(12.))
			.pr(px(14.))
			.pb(px(8.))
			.child(select(
				SelectSpec { id: "drawer-space".into(), page: DRAWER_PAGE, thing: "space".into(), placeholder: "Choose space".into(), options, picked },
				Rc::new(move |idx, _, cx| {
					if let Some(id) = ids.get(idx).cloned() {
						d.update(cx, |drawer, cx| drawer.pick_space(id, cx));
					}
				}),
				window,
				cx,
			))
			.into_any_element(),
	)
}

fn drawer_filter_row(drawer: &Entity<FileTreeDrawerPage>, filter_input: &Entity<gpui_kit::component::input::InputState>, query: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let clear_btn = (!query.is_empty()).then(|| {
		let d = drawer.clone();
		dialog::icon_key(DRAWER_PAGE, "clear-filter", PixelGlyph::Close, "Clear filter", cx).on_click(move |_, window, cx| d.update(cx, |drawer, cx| drawer.clear_filter(window, cx)))
	});
	h_flex()
		.w_full()
		.flex_none()
		.pl(px(12.))
		.pr(px(14.))
		.pb(px(8.))
		.gap(px(6.))
		.items_center()
		.child(div().flex_1().min_w_0().child(field(DRAWER_PAGE, "filter", filter_input, None, window, cx)))
		.children(clear_btn)
		.into_any_element()
}

fn drawer_body(drawer: &Entity<FileTreeDrawerPage>, has_space: bool, selected: Option<&crate::records::files::TreeNode>, window: &mut Window, cx: &mut App) -> AnyElement {
	let bar = cx.look().tokens.bar;
	if !has_space {
		return div()
			.flex_1()
			.px(px(14.))
			.py(px(8.))
			.child(Words::new("Create a space to browse its files here.", Role::Ui, bar.muted).named(DRAWER_PAGE, "no-space").wraps())
			.into_any_element();
	}
	let (tree_read, expanded, filter_query, creating_in, renaming, edit_input, error, busy) = {
		let state = drawer.read(cx);
		(
			state.tree.clone(),
			state.browse.expanded.clone(),
			state.filter_query.clone(),
			state.browse.creating_in.clone(),
			state.browse.renaming.clone(),
			state.edit_input.clone(),
			state.error.clone(),
			state.busy,
		)
	};
	match &tree_read {
		Read::Waiting { .. } => div().flex_1().px(px(14.)).py(px(8.)).child(Words::new("Loading files...", Role::Ui, bar.muted).named(DRAWER_PAGE, "loading")).into_any_element(),
		Read::Failed(why) => div().flex_1().px(px(14.)).py(px(8.)).child(Words::new(why.clone(), Role::Ui, bar.wrong).named(DRAWER_PAGE, "failed").wraps()).into_any_element(),
		Read::Ready(tree) => {
			let selected_key = selected.map(tree_node_key);
			let cb = drawer_tree_callbacks(drawer);
			let is_light = cx.look().tokens.is_light;
			let light_well = cx.look().tokens.surface.page;
			let block_radius = cx.look().tokens.radius.block;
			// On Paper light, shared `file_tree` renders dark ink; set it on a paper well inside the bar-dark drawer.
			// Keep 14 px right clearance so row `...` buttons stay well clear of the seam resize handle.
			div()
				.flex_1()
				.min_h_0()
				.pl(px(8.))
				.pr(px(14.))
				.when(is_light, |el| el.ml(px(8.)).mr(px(14.)).mb(px(8.)).px(px(6.)).py(px(6.)).rounded(block_radius).bg(light_well))
				.flex()
				.flex_col()
				.child(file_tree(
					TreeViewSpec {
						page: DRAWER_PAGE,
						tree,
						selected_key,
						expanded: &expanded,
						filter_query: &filter_query,
						creating_in: creating_in.as_ref(),
						renaming: renaming.as_ref(),
						edit_input: &edit_input,
						error: error.as_ref(),
						busy,
					},
					cb,
					window,
					cx,
				))
				.into_any_element()
		}
	}
}

fn drawer_quick_bar(drawer: &Entity<FileTreeDrawerPage>, node: &crate::records::files::TreeNode, full: String, cx: &App) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let (d1, d2, d3, d4) = (drawer.clone(), drawer.clone(), drawer.clone(), drawer.clone());
	let (name, rel, f_copy, f_open) = (node.name().to_owned(), node.rel_path().to_owned(), full.clone(), full);
	let rel_display = rel.clone();
	let quick_btn = |thing: &str, label: &'static str| {
		Key::new(ctl(DRAWER_PAGE, thing), KeyKind::Bar)
			.h(px(26.))
			.px(px(10.))
			.fill(bar.hover)
			.child(Words::new(label, Role::Key, bar.ink).named(DRAWER_PAGE, thing))
	};
	v_flex()
		.id(reg("file-drawer:quick-bar"))
		.w_full()
		.flex_none()
		.pl(px(12.))
		.pr(px(14.))
		.py(px(12.))
		.gap(px(8.))
		.bg(bar.card)
		.child(Words::new(rel_display, Role::Ui, bar.ink).named(DRAWER_PAGE, "sel-path").cut().tip_place(TipPlace::AboveWithin))
		.child(
			h_flex()
				.w_full()
				.flex_wrap()
				.gap(px(6.))
				.child(quick_btn("copy-name", "Name").on_click(move |_, _, cx| {
					let frame = d1.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, name.clone(), "Copied name", cx);
				}))
				.child(quick_btn("copy-path", "Path").on_click(move |_, _, cx| {
					let frame = d2.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, f_copy.clone(), "Copied path", cx);
				}))
				.child(quick_btn("mention", "Mention").on_click(move |_, _, cx| {
					let frame = d3.read(cx).frame.clone();
					crate::pages::files_state::mention_in_chat(&frame, &rel, cx);
				}))
				.child(quick_btn("open", "Open").on_click(move |_, _, cx| {
					d4.update(cx, |d, cx| {
						if crate::pages::files_state::launch_or_report(&f_open, false, &mut d.error) {
							cx.notify();
						}
					});
				})),
		)
		.test_support()
		.into_any_element()
}

/// Modal confirmation dialog for Trash actions started from the Quick File Tree drawer.
pub(crate) fn drawer_confirm_dialog(drawer: &Entity<FileTreeDrawerPage>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let gone = drawer.read(cx).browse.confirm.as_ref().is_some_and(|m| m.open.gone(window, cx));
	if gone {
		drawer.update(cx, |d, _| d.browse.confirm = None);
		return None;
	}
	let modal = drawer.update(cx, |d, _| d.browse.confirm.take())?;
	let empty = std::collections::HashMap::new();
	let copy = confirm_copy(&modal.change, "this space", &[], &empty);
	let (d_cancel, d_confirm) = (drawer.clone(), drawer.clone());
	let rendered = dialog::ask_first(
		&modal.open,
		AskFirst { name: "drawer-confirm", title: copy.title, body: copy.body, action: copy.action, danger: copy.danger, busy: modal.busy, error: modal.error.clone() },
		move |window, cx| {
			d_cancel.update(cx, |d, cx| {
				d.browse.close_confirm(window, cx);
				cx.notify();
			});
		},
		move |window, cx| d_confirm.update(cx, |d, cx| d.finish_confirm(window, cx)),
		window,
		cx,
	);
	drawer.update(cx, |d, _| d.browse.confirm = Some(modal));
	Some(rendered)
}

fn drawer_tree_callbacks(drawer: &Entity<FileTreeDrawerPage>) -> TreeCallbacks {
	let (d1, d2, d3, d4, d5, d6, d7, d8, d9, d10, d11) = (
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
		drawer.clone(),
	);
	TreeCallbacks {
		on_select: Rc::new(move |node, _, cx| d1.update(cx, |d, cx| d.select_node(node, cx))),
		on_toggle_dir: Rc::new(move |rel, _, cx| {
			d2.update(cx, |d, cx| {
				d.browse.toggle_dir(rel);
				d.browse.keep_open(&d.frame, d.space_id.as_ref(), cx);
				cx.notify();
			});
		}),
		on_toggle_all: Rc::new(move |_, cx| {
			d3.update(cx, |d, cx| {
				d.browse.toggle_all_dirs(d.tree.ready());
				d.browse.keep_open(&d.frame, d.space_id.as_ref(), cx);
				cx.notify();
			});
		}),
		on_start_new_folder: Rc::new(move |parent, window, cx| d4.update(cx, |d, cx| d.start_new_folder(parent, window, cx))),
		on_start_rename: Rc::new(move |rel, cur, window, cx| d5.update(cx, |d, cx| d.start_rename(rel, &cur, window, cx))),
		on_commit_edit: Rc::new(move |_, cx| d6.update(cx, FileTreeDrawerPage::commit_edit)),
		on_cancel_edit: Rc::new(move |_, cx| {
			d7.update(cx, |d, cx| {
				d.browse.cancel_edit();
				cx.notify();
			});
		}),
		on_copy: Rc::new(move |text, label, _, cx| {
			let frame = d8.read(cx).frame.clone();
			crate::pages::files_state::copy_with_notice(&frame, text, label, cx);
		}),
		on_mention: Rc::new(move |rel, _, cx| {
			let frame = d9.read(cx).frame.clone();
			crate::pages::files_state::mention_in_chat(&frame, &rel, cx);
		}),
		on_open: Rc::new(move |path, reveal, _, cx| {
			d10.update(cx, |d, cx| {
				if crate::pages::files_state::launch_or_report(&path, reveal, &mut d.error) {
					cx.notify();
				}
			});
		}),
		on_trash: Rc::new(move |node, window, cx| d11.update(cx, |d, cx| d.ask_trash(&node, window, cx))),
		on_drop_files: None,
		on_move_kind: None,
		on_remove_copied: None,
		on_move: Rc::new({
			let d = drawer.clone();
			move |from, into, cx| d.update(cx, |d, cx| d.move_into(from, into, cx))
		}),
	}
}
