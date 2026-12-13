//! Shared interactive live folder tree component used by both the Files tab split view and the
//! global Quick File Tree drawer (`⌘B`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ElementId, Entity, Pixels, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::linked_folder::folder_name;

use super::model::{file_browser_name, file_type, kind_title};
use super::tree_keys::{KeyedTree, dragged_and_dropped, drop_target, keyed};
use super::tree_model::{FlatTreeRow, all_dir_paths, flatten_visible_tree, full_path_for};
use crate::kit::field::field;
use crate::kit::files_in::{DropSpec, drop_zone};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::records::files::{SpaceTreeData, TreeDirNode, TreeFileNode, TreeNode};

/// A tree row's least height: rows stay compact, though a key in the root's line is a key high.
const ROW_MIN: Pixels = px(30.);

type SelectNodeCb = Rc<dyn Fn(Option<TreeNode>, &mut Window, &mut App)>;
type PathCb = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;
type VoidCb = Rc<dyn Fn(&mut Window, &mut App)>;
type RenameCb = Rc<dyn Fn(SharedString, String, &mut Window, &mut App)>;
type CopyCb = Rc<dyn Fn(String, &'static str, &mut Window, &mut App)>;
type MentionCb = Rc<dyn Fn(String, &mut Window, &mut App)>;
type OpenPathCb = Rc<dyn Fn(String, bool, &mut Window, &mut App)>;
type TrashCb = Rc<dyn Fn(TreeNode, &mut Window, &mut App)>;
type DropFilesCb = Rc<dyn Fn(SharedString, Vec<PathBuf>, &mut App)>;
type MoveKindCb = Rc<dyn Fn(SharedString, FileKind, &mut Window, &mut App)>;
/// A row's path and the folder it was dropped into.
type MoveCb = Rc<dyn Fn(SharedString, SharedString, &mut App)>;

/// Callbacks wired by the tree's host (either `FilesPage` or `FileTreeDrawerPage`).
pub(crate) struct TreeCallbacks {
	pub(crate) on_select: SelectNodeCb,
	pub(crate) on_toggle_dir: PathCb,
	pub(crate) on_toggle_all: VoidCb,
	pub(crate) on_start_new_folder: PathCb,
	pub(crate) on_start_rename: RenameCb,
	pub(crate) on_commit_edit: VoidCb,
	pub(crate) on_cancel_edit: VoidCb,
	pub(crate) on_copy: CopyCb,
	pub(crate) on_mention: MentionCb,
	pub(crate) on_open: OpenPathCb,
	pub(crate) on_trash: TrashCb,
	pub(crate) on_drop_files: Option<DropFilesCb>,
	pub(crate) on_move_kind: Option<MoveKindCb>,
	pub(crate) on_remove_copied: Option<PathCb>,
	pub(crate) on_move: MoveCb,
}

/// Shared row rendering context so `tree_row` and `tree_row_menu` stay concise.
#[derive(Clone, Copy)]
struct TreeRowEnv<'a> {
	page: &'static str,
	linked_root: Option<&'a SharedString>,
	busy: bool,
	cb: &'a Rc<TreeCallbacks>,
}

/// Rendering inputs for the shared `file_tree` component.
pub(crate) struct TreeViewSpec<'a> {
	pub(crate) page: &'static str,
	pub(crate) tree: &'a SpaceTreeData,
	pub(crate) selected_key: Option<SharedString>,
	pub(crate) expanded: &'a HashSet<SharedString>,
	pub(crate) filter_query: &'a str,
	pub(crate) creating_in: Option<&'a SharedString>,
	pub(crate) renaming: Option<&'a SharedString>,
	pub(crate) edit_input: &'a Entity<InputState>,
	pub(crate) error: Option<&'a SharedString>,
	pub(crate) busy: bool,
}

/// Draws the interactive folder tree: root bar with live dot / New folder / Fold-Open, linked
/// folder hierarchy, inline New folder / Rename input, and "Added to space" copied files section.
pub(crate) fn file_tree(spec: TreeViewSpec<'_>, cb: TreeCallbacks, window: &mut Window, cx: &mut App) -> AnyElement {
	let mut all_rows = flatten_visible_tree(&spec.tree.tree, spec.expanded, spec.filter_query);
	let linked_len = all_rows.len();
	all_rows.extend(flatten_visible_tree(&spec.tree.copied_files, spec.expanded, spec.filter_query));
	let all_dirs = all_dir_paths(&spec.tree.tree);
	let has_dirs = !all_dirs.is_empty();
	let any_expanded = all_dirs.iter().any(|d| spec.expanded.contains(d));
	file_tree_inner(spec, (Rc::new(all_rows), linked_len), (has_dirs, any_expanded), cb, window, cx)
}

fn file_tree_inner(
	spec: TreeViewSpec<'_>,
	(all_rows, linked_len): (Rc<Vec<FlatTreeRow>>, usize),
	(has_dirs, any_expanded): (bool, bool),
	cb: TreeCallbacks,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let cb = Rc::new(cb);
	let (linked_rows, copied_rows) = all_rows.split_at(linked_len);
	let root_bar = spec.tree.linked_root.as_deref().map(|root| {
		let parsed = folder_name(root);
		let label = if parsed.trim().is_empty() { root.trim() } else { parsed.as_str() };
		tree_root_bar(spec.page, label, has_dirs, any_expanded, &cb, cx)
	});
	let err_el = spec.error.map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.status.wrong).named(spec.page, "tree-error").wraps());
	let env = TreeRowEnv { page: spec.page, linked_root: spec.tree.linked_root.as_ref(), busy: spec.busy, cb: &cb };
	let (picked_tone, picked_radius) = (cx.look().tokens.choice.picked, cx.look().tokens.radius.key);

	let (mut list_items, mut picked) = build_linked_items(&spec, linked_rows, env, window, cx);
	append_copied_items(&spec, copied_rows, env, (&mut list_items, &mut picked), window, cx);
	if spec.tree.linked_root.is_none() && copied_rows.is_empty() {
		let text_two = cx.look().tokens.text.two;
		list_items.push(
			div()
				.px(px(8.))
				.py(px(10.))
				.child(Words::new("Link a folder or add files to browse them here.", Role::Ui, text_two).named(spec.page, "tree-none").wraps())
				.into_any_element(),
		);
	}
	if spec.tree.truncated {
		let text_three = cx.look().tokens.text.three;
		list_items.push(
			div()
				.px(px(8.))
				.pt(px(8.))
				.child(Words::new(format!("Showing the first {} items in this folder.", spec.tree.max_entries), Role::Ui, text_three).named(spec.page, "tree-trunc").wraps())
				.into_any_element(),
		);
	}

	v_flex()
		.w_full()
		.flex_1()
		.min_h_0()
		.gap(px(6.))
		.children(root_bar)
		.children(err_el)
		.child(
			keyed(
				v_flex()
					.id(reg(&format!("scroll:{}:tree", spec.page)))
					.w_full()
					.flex_1()
					.min_h_0()
					.overflow_y_scroll()
					.child(sliding(&format!("{}-tree", spec.page), v_flex().w_full().gap(px(2.)).children(list_items), picked, picked_tone, picked_radius, window, cx))
					.test_support(),
				KeyedTree {
					page: spec.page,
					rows: all_rows,
					selected: spec.selected_key.clone(),
					linked_root: spec.tree.linked_root.clone().map(String::from),
					editing: spec.renaming.is_some() || spec.creating_in.is_some(),
				},
				&cb,
				window,
				cx,
			),
		)
		.into_any_element()
}

fn tree_root_bar(page: &'static str, name: &str, has_dirs: bool, any_expanded: bool, cb: &TreeCallbacks, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (on_sel, on_new, on_all) = (cb.on_select.clone(), cb.on_start_new_folder.clone(), cb.on_toggle_all.clone());
	let new_btn = keys::icon(page, "tree-new-folder", PixelGlyph::FolderPlus, "New folder", cx).on_click(move |_, window, cx| on_new("".into(), window, cx));
	let fold_btn = has_dirs.then(|| {
		let label = if any_expanded { "Fold" } else { "Open" };
		keys::quiet(page, "tree-toggle-all", label, cx).on_click(move |_, window, cx| on_all(window, cx))
	});
	let bar = h_flex()
		.id(ElementId::Name(format!("{page}-tree-root-line").into()))
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(6.))
		.child(div().size(px(8.)).flex_none().rounded(px(2.)).bg(tokens.status.right))
		.child(
			Key::new(ctl(page, "tree-root"), KeyKind::Row)
				.list_row()
				.flex_1()
				.min_w_0()
				.overflow_hidden()
				.h(row_h(cx))
				.px(px(6.))
				.child(
					div()
						.flex_1()
						.min_w_0()
						.flex()
						.overflow_hidden()
						.child(Words::new(name.to_owned(), Role::Key, tokens.text.one).named(page, "tree-root").cut().tip_place(TipPlace::AboveWithin)),
				)
				.on_click(move |_, window, cx| on_sel(None, window, cx)),
		)
		.child(new_btn)
		.children(fold_btn);
	let bar = drop_target(bar, "".into(), cb, cx);
	if let Some(on_drop) = cb.on_drop_files.clone() {
		drop_zone(
			DropSpec { id: ElementId::Name(format!("{page}-tree-root-drop").into()), page, thing: "tree-root".into(), label: "Drop files into folder".into() },
			bar,
			Rc::new(move |paths, cx| on_drop("".into(), paths, cx)),
			cx,
		)
	} else {
		bar.into_any_element()
	}
}

/// The linked folder's lines, and which of them is the picked row.
fn build_linked_items(spec: &TreeViewSpec<'_>, linked_rows: &[FlatTreeRow], env: TreeRowEnv<'_>, window: &mut Window, cx: &mut App) -> (Vec<AnyElement>, Option<usize>) {
	let mut items = Vec::new();
	let mut picked = None;
	if spec.tree.linked_root.is_none() {
		return (items, picked);
	}
	if spec.creating_in.is_some_and(|p| p.is_empty()) {
		items.push(inline_edit_row(spec.page, "new-root", 0, spec.edit_input, env.cb, window, cx));
	}
	for row in linked_rows {
		let selected = spec.selected_key.as_ref() == Some(&row.key);
		if spec.renaming.is_some_and(|r| r.as_ref() == row.node.rel_path()) {
			items.push(inline_edit_row(spec.page, "rename", row.depth, spec.edit_input, env.cb, window, cx));
		} else {
			picked = picked.or(selected.then_some(items.len()));
			items.push(tree_row(env, row, selected, window, cx));
		}
		if let TreeNode::Dir(dir) = &row.node
			&& spec.creating_in == Some(&dir.rel_path)
		{
			items.push(inline_edit_row(spec.page, "new-child", row.depth + 1, spec.edit_input, env.cb, window, cx));
		}
	}
	if linked_rows.is_empty() && spec.creating_in.is_none() {
		let tokens = &cx.look().tokens;
		let msg = if let Some(err) = &spec.tree.read_error {
			Words::new(err.clone(), Role::Ui, tokens.status.wrong).named(spec.page, "tree-empty").wraps()
		} else if !spec.filter_query.trim().is_empty() {
			Words::new(format!("No matches for \"{}\".", spec.filter_query.trim()), Role::Ui, tokens.text.two).named(spec.page, "tree-empty").wraps()
		} else {
			Words::new("This folder is empty.", Role::Ui, tokens.text.two).named(spec.page, "tree-empty").wraps()
		};
		items.push(div().px(px(8.)).py(px(8.)).child(msg).into_any_element());
	}
	(items, picked)
}

/// The lines of the files added to the space after `items`, noting in `picked` the picked row.
fn append_copied_items(
	spec: &TreeViewSpec<'_>,
	copied_rows: &[FlatTreeRow],
	env: TreeRowEnv<'_>,
	(items, picked): (&mut Vec<AnyElement>, &mut Option<usize>),
	window: &mut Window,
	cx: &mut App,
) {
	if copied_rows.is_empty() {
		return;
	}
	let text_three = cx.look().tokens.text.three;
	items.push(
		div()
			.pt(if spec.tree.linked_root.is_some() { px(12.) } else { px(0.) })
			.px(px(8.))
			.pb(px(4.))
			.child(Words::new("Added to space", Role::Ui, text_three).named(spec.page, "tree-copied-head"))
			.into_any_element(),
	);
	for row in copied_rows {
		let selected = spec.selected_key.as_ref() == Some(&row.key);
		*picked = picked.or(selected.then_some(items.len()));
		items.push(tree_row(env, row, selected, window, cx));
	}
}

fn inline_edit_row(
	page: &'static str,
	thing: &str,
	depth: usize,
	input: &Entity<InputState>,
	cb: &TreeCallbacks,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (on_ok, on_cancel) = (cb.on_commit_edit.clone(), cb.on_cancel_edit.clone());
	h_flex()
		.w_full()
		.min_w_0()
		.pl(px((depth as f32 * 14.0) + 6.0))
		.gap(px(6.))
		.items_center()
		.child(div().flex_1().min_w_0().child(field(page, &format!("tree-{thing}-input"), input, None, window, cx)))
		.child(keys::icon(page, &format!("tree-{thing}-ok"), PixelGlyph::Check, "Save", cx).on_click(move |_, window, cx| on_ok(window, cx)))
		.child(keys::close(page, &format!("tree-{thing}-cancel"), cx).tip("Cancel").aria_label("Cancel").on_click(move |_, window, cx| on_cancel(window, cx)))
		.into_any_element()
}

/// A file or folder row's height: compact, though at least its words' line.
fn row_h(cx: &App) -> Pixels {
	(cx.look().tokens.type_.ui.line + px(6.)).max(ROW_MIN)
}

fn tree_row(env: TreeRowEnv<'_>, row: &FlatTreeRow, selected: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let TreeRowEnv { page, cb, .. } = env;
	let safe_id: SharedString = row.key.replace(['/', ':', ' ', '.'], "-").into();
	let main_key = {
		let tokens = &cx.look().tokens;
		let indent = px((row.depth as f32 * 14.0) + 4.0);
		let lead_icon: AnyElement = match &row.node {
			TreeNode::Dir(_) => {
				let deg = if row.expanded { 90 } else { 0 };
				let folder_glyph = if row.expanded { PixelGlyph::FolderOpen } else { PixelGlyph::Folder };
				h_flex()
					.flex_none()
					.items_center()
					.gap(px(4.))
					.child(PixelIcon::new(PixelGlyph::Chevron).rotate(deg).color(tokens.text.three))
					.child(PixelIcon::new(folder_glyph).size(px(12.)).color(tokens.text.two))
					.into_any_element()
			}
			TreeNode::File(f) => {
				let color = if f.supported { tokens.text.two } else { tokens.text.three };
				let glyph = if file_type(&f.name) == "MD" { PixelGlyph::Pages } else { PixelGlyph::File };
				PixelIcon::new(glyph).size(px(12.)).color(color).into_any_element()
			}
		};
		let text_color = match &row.node {
			TreeNode::Dir(_) => tokens.text.one,
			TreeNode::File(f) if f.supported => tokens.text.one,
			TreeNode::File(_) => tokens.text.three,
		};
		let (on_sel, on_tog, node_click) = (cb.on_select.clone(), cb.on_toggle_dir.clone(), row.node.clone());
		Key::new(ctl(page, &format!("tree-row-{safe_id}")), KeyKind::Row)
			.list_row()
			.flex_1()
			.min_w_0()
			.overflow_hidden()
			.h(row_h(cx))
			.pl(indent)
			.pr(px(6.))
			.gap(px(6.))
			.corner(tokens.radius.key)
			.slid(selected)
			.child(lead_icon)
			.child(
				div()
					.flex_1()
					.min_w_0()
					.flex()
					.overflow_hidden()
					.child(Words::new(row.node.name().to_owned(), Role::Ui, text_color).named(page, &format!("tree-lbl-{safe_id}")).cut().tip_place(TipPlace::AboveWithin)),
			)
			.on_click(move |_, window, cx| {
				if let TreeNode::Dir(dir) = &node_click {
					on_tog(dir.rel_path.clone(), window, cx);
				}
				on_sel(Some(node_click.clone()), window, cx);
			})
	};

	let menu_el = div().flex_none().child(tree_row_menu(env, &safe_id, &row.node, window, cx));
	let line = h_flex().id(ElementId::Name(format!("{page}-tree-line-{safe_id}").into())).w_full().min_w_0().items_center().gap(px(2.)).child(main_key).child(menu_el);
	let line = dragged_and_dropped(line, row, page, cb, window, cx);
	if let TreeNode::Dir(dir) = &row.node
		&& let Some(on_drop) = cb.on_drop_files.clone()
	{
		let target_rel = dir.rel_path.clone();
		return drop_zone(
			DropSpec { id: ElementId::Name(format!("{page}-tree-drop-{safe_id}").into()), page, thing: format!("tree-drop-{safe_id}").into(), label: format!("Drop into {}", dir.name).into() },
			line,
			Rc::new(move |paths, cx| on_drop(target_rel.clone(), paths, cx)),
			cx,
		);
	}
	line.into_any_element()
}

fn tree_row_menu(env: TreeRowEnv<'_>, safe_id: &SharedString, node: &TreeNode, window: &mut Window, cx: &mut App) -> AnyElement {
	let TreeRowEnv { page, linked_root, busy, cb } = env;
	// Inside its row: the row's height, and a key wide; it is counted with its row.
	let trigger = keys::icon(page, &format!("tree-more-{safe_id}"), PixelGlyph::More, "More", cx).list_row().h(row_h(cx)).disabled(busy);
	if busy {
		return trigger.into_any_element();
	}
	let cb = Rc::clone(cb);
	let safe = safe_id.clone();
	let linked_root = linked_root.cloned();
	let (name, rel_path, full_path, is_dir, is_copied, supported, file_id, space_kind) = match node {
		TreeNode::Dir(d) => (d.name.clone(), d.rel_path.clone(), None, true, false, false, None, None),
		TreeNode::File(f) => (f.name.clone(), f.rel_path.clone(), f.full_path.clone(), false, f.copied, f.supported, f.file_id.clone(), f.space_kind),
	};
	menu::menu_lazy(
		SharedString::from(format!("tree-menu:{page}:{safe_id}")),
		trigger,
		Anchor::TopRight,
		move |_| {
			let full = full_path.as_ref().map(|s| s.to_string()).unwrap_or_else(|| full_path_for(linked_root.as_deref(), &rel_path));
			let mut items = Vec::with_capacity(8);
			{
				let (copy, name_s) = (cb.on_copy.clone(), name.to_string());
				items.push(MenuItem { id: format!("t-cname-{safe}").into(), square: None, label: "Copy name".into(), end: None, danger: false, on_pick: Rc::new(move |window, cx| copy(name_s.clone(), "Copied name", window, cx)) });
			}
			{
				let (copy, path) = (cb.on_copy.clone(), full.clone());
				items.push(MenuItem { id: format!("t-cpath-{safe}").into(), square: None, label: "Copy full path".into(), end: None, danger: false, on_pick: Rc::new(move |window, cx| copy(path.clone(), "Copied path", window, cx)) });
			}
			{
				let (mention, rel) = (cb.on_mention.clone(), rel_path.to_string());
				items.push(MenuItem { id: format!("t-mention-{safe}").into(), square: None, label: "Mention in chat".into(), end: None, danger: false, on_pick: Rc::new(move |window, cx| mention(rel.clone(), window, cx)) });
			}
			{
				let (open, path) = (cb.on_open.clone(), full);
				items.push(MenuItem { id: format!("t-show-{safe}").into(), square: None, label: format!("Show in {}", file_browser_name()).into(), end: None, danger: false, on_pick: Rc::new(move |window, cx| open(path.clone(), true, window, cx)) });
			}
			if is_dir {
				let (new_dir, rel) = (cb.on_start_new_folder.clone(), rel_path.clone());
				items.push(MenuItem { id: format!("t-newdir-{safe}").into(), square: None, label: "New folder".into(), end: None, danger: false, on_pick: Rc::new(move |window, cx| new_dir(rel.clone(), window, cx)) });
			}
			if !is_copied && linked_root.is_some() {
				let (rename, rel, cur) = (cb.on_start_rename.clone(), rel_path.clone(), name.to_string());
				items.push(MenuItem { id: format!("t-rename-{safe}").into(), square: None, label: "Rename".into(), end: None, danger: false, on_pick: Rc::new(move |window, cx| rename(rel.clone(), cur.clone(), window, cx)) });
			}
			if !is_dir
				&& let (Some(fid), Some(kind), Some(move_kind)) = (file_id.clone(), space_kind, cb.on_move_kind.clone())
			{
				let other = if kind == FileKind::Study { FileKind::Info } else { FileKind::Study };
				items.push(MenuItem { id: format!("t-kind-{safe}").into(), square: None, label: format!("Move to {}", kind_title(other)).into(), end: None, danger: false, on_pick: Rc::new(move |window, cx| move_kind(fid.clone(), other, window, cx)) });
			}
			if is_copied {
				if !is_dir
					&& let (Some(fid), Some(remove_cb)) = (file_id, cb.on_remove_copied.clone())
				{
					items.push(MenuItem { id: format!("t-remove-{safe}").into(), square: None, label: "Remove".into(), end: None, danger: true, on_pick: Rc::new(move |window, cx| remove_cb(fid.clone(), window, cx)) });
				}
			} else if linked_root.is_some() {
				let trash = cb.on_trash.clone();
				let target = if is_dir {
					TreeNode::Dir(TreeDirNode { name, rel_path, children: Vec::new() })
				} else {
					TreeNode::File(TreeFileNode { name, rel_path, full_path, size: 0, supported, copied: false, file_id: None, space_kind, status: None })
				};
				items.push(MenuItem { id: format!("t-trash-{safe}").into(), square: None, label: "Move to Trash".into(), end: None, danger: true, on_pick: Rc::new(move |window, cx| trash(target.clone(), window, cx)) });
			}
			items
		},
		window,
		cx,
	)
}
