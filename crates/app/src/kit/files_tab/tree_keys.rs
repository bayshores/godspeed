//! The folder tree's keys and its drag to move, as file-tree.tsx has them: the arrows, Enter, F2
//! and ⌘C act on the picked row, and a row dragged onto a folder moves into it, the folder
//! opening after a short hover.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{App, Context, DragMoveEvent, ElementId, KeyDownEvent, MouseButton, Render, SharedString, Stateful, Task, Window, div, px};

use super::tree::TreeCallbacks;
use super::tree_model::{FlatTreeRow, TreeKey, full_path_for, tree_key};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::records::files::TreeNode;

/// How long a dragged row hovers a shut folder before it opens, as tree-row.tsx waits.
const HOVER_OPEN: Duration = Duration::from_millis(550);

/// What the tree's keys act on.
pub(super) struct KeyedTree {
	pub(super) page: &'static str,
	pub(super) rows: Rc<Vec<FlatTreeRow>>,
	pub(super) selected: Option<SharedString>,
	pub(super) linked_root: Option<String>,
	/// A new folder or rename field is open, which takes the keys itself.
	pub(super) editing: bool,
}

/// Gives the tree's list the keys: a press anywhere in it brings them there.
pub(super) fn keyed<E: InteractiveElement>(list: E, tree: KeyedTree, cb: &TreeCallbacks, window: &mut Window, cx: &mut App) -> E {
	let keys = window.use_keyed_state(ElementId::Name(format!("{}-tree-keys", tree.page).into()), cx, |_, cx| cx.focus_handle()).read(cx).clone();
	let (on_select, on_toggle, on_rename, on_copy) = (cb.on_select.clone(), cb.on_toggle_dir.clone(), cb.on_start_rename.clone(), cb.on_copy.clone());
	let take_keys = keys.clone();
	list.track_focus(&keys).on_mouse_down(MouseButton::Left, move |_, window, cx| window.focus(&take_keys, cx)).on_key_down(move |event: &KeyDownEvent, window, cx| {
		if tree.editing {
			return;
		}
		let stroke = &event.keystroke;
		let cmd = stroke.modifiers.platform || stroke.modifiers.control;
		let Some(act) = tree_key(&tree.rows, tree.selected.as_deref(), stroke.key.as_str(), cmd, tree.linked_root.is_some()) else { return };
		cx.stop_propagation();
		match act {
			TreeKey::Select(at) => on_select(Some(tree.rows[at].node.clone()), window, cx),
			TreeKey::Toggle(at) => on_toggle(tree.rows[at].node.rel_path().to_owned().into(), window, cx),
			TreeKey::Rename(at) => on_rename(tree.rows[at].node.rel_path().to_owned().into(), tree.rows[at].node.name().to_owned(), window, cx),
			TreeKey::CopyPath(at) => {
				let full = match &tree.rows[at].node {
					TreeNode::File(file) => file.full_path.as_ref().map(ToString::to_string).unwrap_or_else(|| full_path_for(tree.linked_root.as_deref(), &file.rel_path)),
					TreeNode::Dir(dir) => full_path_for(tree.linked_root.as_deref(), &dir.rel_path),
				};
				on_copy(full, "Copied full path", window, cx);
			}
		}
	})
}

/// A row on its way to another folder, drawn under the pointer as its name.
#[derive(Clone)]
pub(super) struct TreeDrag {
	rel_path: SharedString,
	name: SharedString,
}

impl Render for TreeDrag {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let tokens = &cx.look().tokens;
		div().px(px(8.)).py(px(4.)).rounded(tokens.radius.key).bg(tokens.surface.raised).border_1().border_color(tokens.surface.border).child(Words::new(self.name.clone(), Role::Ui, tokens.text.one))
	}
}

/// Lets a row be dragged; a folder row also takes a dragged row, and opens when one hovers it.
pub(super) fn dragged_and_dropped(line: Stateful<gpui_kit::Div>, row: &FlatTreeRow, page: &'static str, cb: &TreeCallbacks, window: &mut Window, cx: &mut App) -> Stateful<gpui_kit::Div> {
	let drag = TreeDrag { rel_path: row.node.rel_path().to_owned().into(), name: row.node.name().to_owned().into() };
	let copied = matches!(&row.node, TreeNode::File(file) if file.copied);
	let line = if copied { line } else { line.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone())) };
	let TreeNode::Dir(dir) = &row.node else { return line };
	let hover = window.use_keyed_state(ElementId::Name(format!("{page}-tree-hover").into()), cx, |_, _| HoverOpen::default());
	let (into, shut, on_toggle) = (dir.rel_path.clone(), !row.expanded, cb.on_toggle_dir.clone());
	let opens = into.clone();
	drop_target(line, into, cb, cx).on_drag_move(move |event: &DragMoveEvent<TreeDrag>, window, cx| {
		let over = event.bounds.contains(&event.event.position);
		let waiting = hover.read(cx).dir.as_ref() == Some(&opens);
		if over && shut && !waiting {
			let (dir, hover_done, on_toggle) = (opens.clone(), hover.clone(), on_toggle.clone());
			let wait = window.spawn(cx, async move |cx| {
				cx.background_executor().timer(HOVER_OPEN).await;
				cx.update(|window, cx| {
					if hover_done.read(cx).dir.as_ref() == Some(&dir) {
						hover_done.update(cx, |hover, _| hover.dir = None);
						on_toggle(dir.clone(), window, cx);
					}
				})
				.unwrap_or_default();
			});
			hover.update(cx, |hover, _| *hover = HoverOpen { dir: Some(opens.clone()), _wait: Some(wait) });
		} else if !over && waiting {
			hover.update(cx, |hover, _| *hover = HoverOpen::default());
		}
	})
}

/// Lets `target` take a dragged row into folder `into`, "" for the linked folder itself.
pub(super) fn drop_target(target: Stateful<gpui_kit::Div>, into: SharedString, cb: &TreeCallbacks, cx: &App) -> Stateful<gpui_kit::Div> {
	let (on_move, fill) = (cb.on_move.clone(), cx.look().tokens.drop.fill);
	target.drag_over::<TreeDrag>(move |style, _, _, _| style.bg(fill.opacity(0.5))).on_drop(move |drag: &TreeDrag, _, cx| on_move(drag.rel_path.clone(), into.clone(), cx))
}

/// The shut folder a dragged row hovers, and the wait before it opens.
#[derive(Default)]
struct HoverOpen {
	dir: Option<SharedString>,
	_wait: Option<Task<()>>,
}
