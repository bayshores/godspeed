//! Right-hand Inspector and live inline File Preview for the Files tab's Folders split view:
//! - Selected file: notched type badge, metadata line, Pick to study, Open, Show in Finder, Mention
//!   in chat, Copy path, linked Topics & Related chips, and inline preview (rendered Markdown with
//!   Raw toggle, plain text/code with Copy text, PDF page viewer via `figure_image::inked_image`, or
//!   binary note).
//! - Selected folder (or root): breadcrumbs, Copy path / Show in Finder, subfolder buttons, tracked
//!   space file rows, and other files in the folder.

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::linked_folder::folder_name;

use super::model::{EntryRow, RowPick, file_badge_label, file_browser_name, file_type, kind_title, pick_of};
use super::preview_body::inline_preview;
use super::rows::{PAGE, RowContext, RowMeta, ext_badge, file_row};
use super::tree_model::{find_dir_node, format_file_size, full_path_for, path_breadcrumbs};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::files::FilesPage;
use crate::records::files::{SpaceFile, SpaceFilesData, SpaceTreeData, TreeDirNode, TreeFileNode, TreeNode};

#[derive(Clone, Copy)]
struct InspectorEnv<'a> {
	ctx: RowContext<'a>,
	record: &'a SpaceFilesData,
	tree: &'a SpaceTreeData,
	by_id: &'a HashMap<SharedString, SpaceFile>,
	root_label: &'a str,
}

/// Draws the right-hand inspector pane for `selected` (or the folder root when `None`).
pub(crate) fn file_inspector(
	ctx: RowContext<'_>,
	record: &SpaceFilesData,
	by_id: &HashMap<SharedString, SpaceFile>,
	tree: &SpaceTreeData,
	selected: Option<&TreeNode>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let root_label = tree.linked_root.as_deref().map(folder_name).unwrap_or_else(|| "Files".to_owned());
	let env = InspectorEnv { ctx, record, tree, by_id, root_label: &root_label };
	match selected {
		Some(TreeNode::File(file)) => file_view(env, file, window, cx),
		Some(TreeNode::Dir(dir)) => folder_view(env, Some(dir), window, cx),
		None => folder_view(env, None, window, cx),
	}
}

fn file_view(env: InspectorEnv<'_>, file: &TreeFileNode, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = env.ctx.page;
	let full_path = file.full_path.as_ref().map(|s| s.to_string()).unwrap_or_else(|| full_path_for(env.tree.linked_root.as_deref(), &file.rel_path));
	let tracked = file.file_id.as_deref().and_then(|id| env.by_id.get(id));
	let pick_state = tracked.map(|f| page.read(cx).pick_state(&f.id));
	let cov = tracked.and_then(|f| env.record.coverage.get(&f.id).copied());
	let disabled = page.read(cx).busy;
	let preview_el = inline_preview(page, window, cx);
	let actions = file_action_bar(page, file, full_path, tracked, pick_state, disabled, cx);
	let tokens = &cx.look().tokens;

	let ext = file_type(&file.name);
	let badge = ext_badge(if ext.is_empty() { "TXT" } else { &ext }, file.space_kind == Some(FileKind::Study), "insp-ext", cx);
	let mut meta_parts = Vec::new();
	if !file.copied
		&& let Some((parent, _)) = file.rel_path.rsplit_once('/')
		&& !parent.is_empty()
	{
		meta_parts.push(parent.to_owned());
	}
	meta_parts.push(format_file_size(file.size));
	if let Some(kind) = file.space_kind.filter(|_| file.supported) {
		meta_parts.push(kind_title(kind).to_owned());
	} else if !file.supported {
		meta_parts.push("Not indexed".to_owned());
	}
	if let Some(c) = cov.filter(|c| c.facts > 0) {
		meta_parts.push(format!("{} of {} facts studied", c.in_lessons, c.facts));
	}

	let links_strip = tracked.and_then(|f| {
		let topics = env.record.file_topics.get(&f.id).map(Vec::as_slice).unwrap_or(&[]);
		let related = env.record.related_files.get(&f.id).map(Vec::as_slice).unwrap_or(&[]);
		if topics.is_empty() && related.is_empty() {
			return None;
		}
		let mut block = v_flex().w_full().gap(px(8.));
		if !topics.is_empty() {
			let mut row = h_flex().w_full().flex_wrap().items_center().gap(px(6.)).child(Words::new("Topics", Role::Ui, tokens.text.two).named(PAGE, "insp-topics-label"));
			for (i, t) in topics.iter().enumerate() {
				let p = page.clone();
				let tid = t.topic_id.clone();
				row = row.child(
					Key::new(ctl(PAGE, &format!("insp-topic-{i}")), KeyKind::OnRaised)
						.h(tokens.size.bar_key)
						.px(px(10.))
						.child(Words::new(t.topic_name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("insp-topic-name-{i}")))
						.on_click(move |_, _, cx| p.update(cx, |p, cx| p.open_topic_on_graph(tid.clone(), cx))),
				);
			}
			block = block.child(row);
		}
		if !related.is_empty() {
			let mut row = h_flex().w_full().flex_wrap().items_center().gap(px(6.)).child(Words::new("Related", Role::Ui, tokens.text.two).named(PAGE, "insp-related-label"));
			for (i, rel) in related.iter().enumerate() {
				let p = page.clone();
				let fid = rel.file_id.clone();
				row = row.child(
					Key::new(ctl(PAGE, &format!("insp-rel-{i}")), KeyKind::OnRaised)
						.h(tokens.size.bar_key)
						.max_w(px(220.))
						.px(px(10.))
						.gap(px(6.))
						.child(PixelIcon::new(PixelGlyph::Pages).size(px(12.)).color(tokens.text.two))
						.child(div().min_w_0().child(Words::new(rel.file_name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("insp-rel-name-{i}")).cut()))
						.on_click(move |_, _, cx| p.update(cx, |p, cx| p.jump_to_file(fid.clone(), cx))),
				);
			}
			block = block.child(row);
		}
		Some(block)
	});

	sheet(Some(env.ctx.color_index), cx)
		.id(reg("files:inspector"))
		.flex()
		.flex_col()
		.w_full()
		.min_w_0()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(
			h_flex()
				.w_full()
				.min_w_0()
				.items_center()
				.gap(px(12.))
				.child(badge)
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(2.))
						.child(Words::new(file.name.clone(), Role::Title, tokens.text.one).named(PAGE, "insp-name").wraps())
						.child(Words::new(meta_parts.join(", "), Role::Ui, tokens.text.two).named(PAGE, "insp-meta").wraps()),
				),
		)
		.child(actions)
		.children(links_strip)
		.child(preview_el)
		.test_support()
		.into_any_element()
}

fn file_action_bar(
	page: &Entity<FilesPage>,
	file: &TreeFileNode,
	full_path: String,
	tracked: Option<&SpaceFile>,
	pick_state: Option<RowPick>,
	disabled: bool,
	cx: &App,
) -> AnyElement {
	let key_h = cx.look().tokens.size.bar_key;
	let (p_name, fname) = (page.clone(), file.name.to_string());
	let copy_name = keys::quiet(PAGE, "insp-copy-name", "Copy name", cx).h(key_h).on_click(move |_, _, cx| {
		let frame = p_name.read(cx).frame.clone();
		crate::pages::files_state::copy_with_notice(&frame, fname.clone(), "Copied name", cx);
	});
	let (p_full, full_copy) = (page.clone(), full_path.clone());
	let copy_full = keys::quiet(PAGE, "insp-copy-full", "Copy path", cx).h(key_h).on_click(move |_, _, cx| {
		let frame = p_full.read(cx).frame.clone();
		crate::pages::files_state::copy_with_notice(&frame, full_copy.clone(), "Copied path", cx);
	});
	let (p_mention, rel_mention) = (page.clone(), file.rel_path.to_string());
	let mention = keys::quiet(PAGE, "insp-mention", "Mention in chat", cx).h(key_h).on_click(move |_, _, cx| {
		let frame = p_mention.read(cx).frame.clone();
		crate::pages::files_state::mention_in_chat(&frame, &rel_mention, cx);
	});
	let (p_show, show_path) = (page.clone(), full_path.clone());
	let show_btn = keys::quiet(PAGE, "insp-show", format!("Show in {}", file_browser_name()), cx).h(key_h).on_click(move |_, _, cx| {
		p_show.update(cx, |p, cx| {
			if crate::pages::files_state::launch_or_report(&show_path, true, &mut p.error) {
				cx.notify();
			}
		});
	});
	let (p_open, open_path) = (page.clone(), full_path);
	let open_btn = keys::plain(PAGE, "insp-open", "Open", cx).h(key_h).on_click(move |_, _, cx| {
		p_open.update(cx, |p, cx| {
			if crate::pages::files_state::launch_or_report(&open_path, false, &mut p.error) {
				cx.notify();
			}
		});
	});
	let pick_btn = tracked.map(|f| {
		let (p_pick, fid) = (page.clone(), f.id.clone());
		let is_picked = pick_state == Some(RowPick::Picked);
		let is_held = pick_state == Some(RowPick::Held);
		let label = if is_picked { "Picked to study" } else { "Pick to study" };
		let mut btn = keys::plain(PAGE, "insp-pick", label, cx).h(key_h).selected(is_picked);
		if !disabled {
			btn = btn.on_click(move |_, _, cx| p_pick.update(cx, |p, cx| p.toggle_file_pick(fid.clone(), is_held, cx)));
		}
		btn
	});
	h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.children(pick_btn)
		.child(open_btn)
		.child(show_btn)
		.child(mention)
		.child(copy_name)
		.child(copy_full)
		.into_any_element()
}

fn folder_view(env: InspectorEnv<'_>, dir: Option<&TreeDirNode>, window: &mut Window, cx: &mut App) -> AnyElement {
	let entries: Vec<&TreeNode> = match dir {
		Some(d) => d.children.iter().collect(),
		None => env.tree.tree.iter().chain(&env.tree.copied_files).collect(),
	};
	let child_dirs: Vec<&TreeDirNode> = entries.iter().filter_map(|e| if let TreeNode::Dir(d) = e { Some(d) } else { None }).collect();
	let child_files: Vec<&TreeFileNode> = entries.iter().filter_map(|e| if let TreeNode::File(f) = e { Some(f) } else { None }).collect();
	let tracked_files: Vec<&SpaceFile> = child_files.iter().filter_map(|f| f.file_id.as_deref().and_then(|id| env.by_id.get(id))).collect();
	let other_files: Vec<&TreeFileNode> = child_files.iter().copied().filter(|f| f.file_id.as_deref().is_none_or(|id| !env.by_id.contains_key(id))).collect();
	let folder_full = match dir {
		Some(d) => Some(full_path_for(env.tree.linked_root.as_deref(), &d.rel_path)),
		None => env.tree.linked_root.as_ref().map(|s| s.to_string()),
	};

	let crumbs = dir.map(|d| breadcrumbs(env.ctx.page, env.tree, env.root_label, &d.rel_path, cx));
	let folder_actions = folder_full.map(|full| {
		let (p_copy, p_open, f1, f2) = (env.ctx.page.clone(), env.ctx.page.clone(), full.clone(), full);
		h_flex()
			.flex_wrap()
			.gap(px(6.))
			.child(keys::plain(PAGE, "insp-folder-copy", "Copy path", cx).h(px(28.)).on_click(move |_, _, cx| {
				let frame = p_copy.read(cx).frame.clone();
				crate::pages::files_state::copy_with_notice(&frame, f1.clone(), "Copied folder path", cx);
			}))
			.child(keys::plain(PAGE, "insp-folder-open", format!("Show in {}", file_browser_name()), cx).h(px(28.)).on_click(move |_, _, cx| {
				p_open.update(cx, |p, cx| {
					if crate::pages::files_state::launch_or_report(&f2, false, &mut p.error) {
						cx.notify();
					}
				});
			}))
	});
	let dirs_section = (!child_dirs.is_empty()).then(|| folder_dirs_section(env.ctx.page, &child_dirs, cx));
	let tracked_section = (!tracked_files.is_empty()).then(|| folder_tracked_section(env, &tracked_files, window, cx));
	let other_section = (!other_files.is_empty()).then(|| folder_other_section(env.ctx.page, env.tree, &other_files, cx));
	let tokens = &cx.look().tokens;
	let empty_el = entries.is_empty().then(|| {
		Words::new("This folder is empty. Drop files onto a folder in the tree or click New folder to get started.", Role::Ui, tokens.text.two)
			.named(PAGE, "insp-empty")
			.wraps()
	});
	let heading = dir.map_or_else(|| env.root_label.to_owned(), |d| d.name.to_string());
	sheet(Some(env.ctx.color_index), cx)
		.id(reg("files:inspector"))
		.flex()
		.flex_col()
		.w_full()
		.min_w_0()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(
			h_flex()
				.w_full()
				.flex_wrap()
				.items_start()
				.justify_between()
				.gap(px(10.))
				.child(v_flex().min_w_0().gap(px(4.)).children(crumbs).child(Words::new(heading, Role::Display, tokens.text.one).named(PAGE, "insp-folder-title").wraps()))
				.children(folder_actions),
		)
		.children(dirs_section)
		.children(tracked_section)
		.children(other_section)
		.children(empty_el)
		.test_support()
		.into_any_element()
}

fn folder_dirs_section(page: &Entity<FilesPage>, child_dirs: &[&TreeDirNode], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let chips: Vec<AnyElement> = child_dirs
		.iter()
		.map(|d| {
			let (p, node) = (page.clone(), TreeNode::Dir((*d).clone()));
			let safe = d.rel_path.replace(['/', ' '], "-");
			Key::new(ctl(PAGE, &format!("insp-dir-{safe}")), KeyKind::Plain)
				.h(px(30.))
				.px(px(10.))
				.gap(px(6.))
				.child(Icon::new(IconName::FolderOpen).size(px(14.)).text_color(tokens.text.two))
				.child(Words::new(d.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("insp-dir-lbl-{safe}")))
				.child(Words::new(d.children.len().to_string(), Role::Ui, tokens.text.three).named(PAGE, &format!("insp-dir-cnt-{safe}")))
				.on_click(move |_, _, cx| p.update(cx, |p, cx| p.select_tree_node(Some(node.clone()), cx)))
				.into_any_element()
		})
		.collect();
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new("Folders", Role::Ui, tokens.text.two).named(PAGE, "insp-dirs-head"))
		.child(h_flex().w_full().flex_wrap().gap(px(8.)).children(chips))
		.into_any_element()
}

fn folder_tracked_section(env: InspectorEnv<'_>, tracked_files: &[&SpaceFile], window: &mut Window, cx: &mut App) -> AnyElement {
	let (boxes, disabled, picked) = {
		let state = env.ctx.page.read(cx);
		(state.boxes_shown(), state.busy, state.picked.clone())
	};
	let rows: Vec<AnyElement> = tracked_files
		.iter()
		.map(|f| {
			let entry = EntryRow { ext: file_badge_label(&f.name), file: (*f).clone(), has_tex_source: false };
			let pick = pick_of(&picked, &f.id);
			let meta = RowMeta {
				coverage: env.record.coverage.get(&f.id).copied(),
				work: env.record.work.get(&f.id),
				top_topic: env.record.file_topics.get(&f.id).and_then(|v| v.first()),
				pick,
				boxes,
				disabled,
			};
			file_row(env.ctx, &entry, meta, window, cx)
		})
		.collect();
	let text_two = cx.look().tokens.text.two;
	v_flex().w_full().gap(px(4.)).child(Words::new("Space files", Role::Ui, text_two).named(PAGE, "insp-tracked-head")).children(rows).into_any_element()
}

fn folder_other_section(page: &Entity<FilesPage>, tree: &SpaceTreeData, other_files: &[&TreeFileNode], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let rows: Vec<AnyElement> = other_files
		.iter()
		.map(|f| {
			let (p_sel, p_copy, node) = (page.clone(), page.clone(), TreeNode::File((*f).clone()));
			let safe = f.rel_path.replace(['/', ' ', '.'], "-");
			let full = f.full_path.as_ref().map(|s| s.to_string()).unwrap_or_else(|| full_path_for(tree.linked_root.as_deref(), &f.rel_path));
			h_flex()
				.w_full()
				.min_w_0()
				.items_center()
				.gap(px(8.))
				.child(
					Key::new(ctl(PAGE, &format!("insp-other-{safe}")), KeyKind::Flat)
						.flex_1()
						.min_w_0()
						.h(px(32.))
						.px(px(8.))
						.gap(px(8.))
						.child(div().flex_1().min_w_0().child(Words::new(f.name.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("insp-other-lbl-{safe}")).cut().tip_place(TipPlace::AboveWithin)))
						.child(Words::new(format_file_size(f.size), Role::Ui, tokens.text.three).named(PAGE, &format!("insp-other-sz-{safe}")))
						.on_click(move |_, _, cx| p_sel.update(cx, |p, cx| p.select_tree_node(Some(node.clone()), cx))),
				)
				.child(keys::quiet(PAGE, &format!("insp-other-cp-{safe}"), "Copy path", cx).h(px(26.)).on_click(move |_, _, cx| {
					let frame = p_copy.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, full.clone(), "Copied path", cx);
				}))
				.into_any_element()
		})
		.collect();
	v_flex().w_full().gap(px(4.)).child(Words::new("Other files in this folder", Role::Ui, tokens.text.two).named(PAGE, "insp-other-head")).children(rows).into_any_element()
}

fn breadcrumbs(page: &Entity<FilesPage>, tree: &SpaceTreeData, root_label: &str, rel_path: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let crumbs = path_breadcrumbs(rel_path);
	let p_root = page.clone();
	let mut items: Vec<AnyElement> = vec![
		Key::new(ctl(PAGE, "crumb-root"), KeyKind::Flat)
			.h(px(24.))
			.px(px(4.))
			.child(Words::new(root_label.to_owned(), Role::Ui, tokens.text.two).named(PAGE, "crumb-root"))
			.on_click(move |_, _, cx| p_root.update(cx, |p, cx| p.select_tree_node(None, cx)))
			.into_any_element(),
	];
	let last_idx = crumbs.len().saturating_sub(1);
	for (i, (label, path)) in crumbs.into_iter().enumerate() {
		items.push(Words::new("›", Role::Ui, tokens.text.three).named(PAGE, &format!("crumb-sep-{i}")).into_any_element());
		if i == last_idx {
			items.push(Words::new(label, Role::Ui, tokens.text.one).named(PAGE, &format!("crumb-{i}")).into_any_element());
		} else {
			let p = page.clone();
			let target = find_dir_node(&tree.tree, &path).cloned().map(TreeNode::Dir);
			items.push(
				Key::new(ctl(PAGE, &format!("crumb-{i}")), KeyKind::Flat)
					.h(px(24.))
					.px(px(4.))
					.child(Words::new(label, Role::Ui, tokens.text.two).named(PAGE, &format!("crumb-lbl-{i}")))
					.on_click(move |_, _, cx| {
						if let Some(node) = target.clone() {
							p.update(cx, |p, cx| p.select_tree_node(Some(node), cx));
						}
					})
					.into_any_element(),
			);
		}
	}
	h_flex().w_full().flex_wrap().items_center().gap(px(4.)).children(items).into_any_element()
}

/// Wires `TreeCallbacks` for the full Space Files tab Folders split view.
pub(crate) fn page_tree_callbacks(page: &Entity<FilesPage>) -> super::tree::TreeCallbacks {
	use std::rc::Rc;

	use super::model::FileConfirm;
	use super::tree::TreeCallbacks;
	use crate::pages::files_state::{copy_with_notice, launch_or_report, mention_in_chat};

	let cp = || page.clone();
	TreeCallbacks {
		on_select: Rc::new({ let p = cp(); move |node, _, cx| p.update(cx, |p, cx| p.select_tree_node(node, cx)) }),
		on_toggle_dir: Rc::new({ let p = cp(); move |rel, _, cx| p.update(cx, |p, cx| { p.browse.toggle_dir(rel); p.browse.keep_open(&p.frame, p.space_id.as_ref(), cx); cx.notify(); }) }),
		on_toggle_all: Rc::new({ let p = cp(); move |_, cx| p.update(cx, |p, cx| { p.browse.toggle_all_dirs(p.tree.ready().map(Rc::as_ref)); p.browse.keep_open(&p.frame, p.space_id.as_ref(), cx); cx.notify(); }) }),
		on_start_new_folder: Rc::new({ let p = cp(); move |parent, window, cx| p.update(cx, |p, cx| p.start_new_folder(parent, window, cx)) }),
		on_start_rename: Rc::new({ let p = cp(); move |rel, cur, window, cx| p.update(cx, |p, cx| p.start_rename(rel, &cur, window, cx)) }),
		on_commit_edit: Rc::new({ let p = cp(); move |_, cx| p.update(cx, FilesPage::commit_tree_edit) }),
		on_cancel_edit: Rc::new({ let p = cp(); move |_, cx| p.update(cx, |p, cx| { p.browse.cancel_edit(); cx.notify(); }) }),
		on_copy: Rc::new({ let p = cp(); move |text, label, _, cx| { let frame = p.read(cx).frame.clone(); copy_with_notice(&frame, text, label, cx); } }),
		on_mention: Rc::new({ let p = cp(); move |rel, _, cx| { let frame = p.read(cx).frame.clone(); mention_in_chat(&frame, &rel, cx); } }),
		on_open: Rc::new({ let p = cp(); move |path, reveal, _, cx| p.update(cx, |p, cx| { if launch_or_report(&path, reveal, &mut p.error) { cx.notify(); } }) }),
		on_trash: Rc::new({
			let p = cp();
			move |node, window, cx| {
				let change = FileConfirm::TrashTree {
					name: node.name().to_owned().into(),
					rel_path: node.rel_path().to_owned().into(),
					is_dir: node.is_dir(),
					supported: matches!(node, TreeNode::File(f) if f.supported),
				};
				p.update(cx, |p, cx| p.ask_confirm(change, window, cx));
			}
		}),
		on_drop_files: Some(Rc::new({ let p = cp(); move |parent, paths, cx| p.update(cx, |p, cx| p.upload_paths_to_tree_dir(parent, paths, cx)) })),
		on_move_kind: Some(Rc::new({
			let p = cp();
			move |fid, kind, window, cx| {
				if let Some(file) = p.read(cx).file_by_id(&fid) {
					p.update(cx, |p, cx| p.set_kind(file, kind, window, cx));
				}
			}
		})),
		on_remove_copied: Some(Rc::new({
			let p = cp();
			move |fid, window, cx| {
				if let Some(file) = p.read(cx).file_by_id(&fid) {
					p.update(cx, |p, cx| p.ask_confirm(FileConfirm::Remove(file), window, cx));
				}
			}
		})),
		on_move: Rc::new({ let p = cp(); move |from, into, cx| p.update(cx, |p, cx| p.move_into(from, into, cx)) }),
	}
}
