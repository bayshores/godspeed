//! Live folder tree selection, inline preview loading, PDF page rendering, and folder editing
//! methods on `FilesPage`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, Task, Window};

/// Maximum rendered PDF preview pages kept in memory on `FilesPage`.
const MAX_PREVIEW_PDF_PAGES: usize = 16;

use crate::bridge;
use crate::kit::files_tab::tree_model::{full_path_for, join_tree_path, parent_of_path};
use crate::pages::files::FilesPage;
use crate::pages::files_state::SelectedNode;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::{FileOrigin, FilePreviewData, PreviewTarget, SpaceFile, TreeNode};
use crate::records::files_ops::{create_folder_now, fetch_tree_pdf_page, move_entry_now, read_file_preview, resolved_file_path, upload_paths_to_folder};

impl FilesPage {
	pub(crate) fn select_tree_node(&mut self, node: Option<TreeNode>, cx: &mut Context<Self>) {
		self.browse.cancel_edit();
		self.preview_pdf_error = None;
		match node {
			None => {
				self.browse.selected = None;
				self.preview = None;
				self.preview_target = None;
				self.preview_md_view = None;
				self._read_preview = Task::ready(());
				self._read_pdf_page = Task::ready(());
			}
			Some(TreeNode::Dir(dir)) => {
				self.browse.selected = Some(SelectedNode::Dir(dir.rel_path));
				self.preview = None;
				self.preview_target = None;
				self.preview_md_view = None;
				self._read_preview = Task::ready(());
				self._read_pdf_page = Task::ready(());
			}
			Some(TreeNode::File(file)) => {
				let target = if file.copied
					&& let Some(id) = file.file_id.clone()
				{
					self.browse.selected = Some(SelectedNode::File { rel_path: file.rel_path, copied_id: Some(id.clone()) });
					PreviewTarget::FileId(id)
				} else {
					self.browse.selected = Some(SelectedNode::File { rel_path: file.rel_path.clone(), copied_id: None });
					PreviewTarget::RelPath(file.rel_path)
				};
				self.preview_md_raw = false;
				self.preview_pdf_page = 1;
				self._read_pdf_page = Task::ready(());
				self.load_preview(target, cx);
			}
		}
		cx.notify();
	}

	/// Opens inline preview for a space file directly from One Window's left `Files` column or a
	/// Graph file chip, reusing `FilesPage`'s preview loader and PDF page cache.
	pub(crate) fn preview_space_file(&mut self, space_id: &SharedString, file_id: SharedString, cx: &mut Context<Self>) {
		if self.space_id.as_ref() != Some(space_id) {
			self.space_id = Some(space_id.clone());
			self.preview_pdf_pages.clear();
			self.preview_pdf_order.clear();
		}
		let target = PreviewTarget::FileId(file_id);
		if self.preview_target.as_ref() == Some(&target) && self.preview.is_some() {
			cx.notify();
			return;
		}
		self.preview_md_raw = false;
		self.preview_pdf_page = 1;
		self.preview_pdf_error = None;
		self._read_pdf_page = Task::ready(());
		self.load_preview(target, cx);
		cx.notify();
	}

	/// Retries the active file preview after a load error.
	pub(crate) fn retry_preview(&mut self, cx: &mut Context<Self>) {
		if let Some(target) = self.preview_target.clone() {
			self.preview_pdf_error = None;
			self.load_preview(target, cx);
			cx.notify();
		}
	}

	/// Seeds deterministic inline preview state for One Window Mac layout checks and screenshots.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_preview_fixture(
		&mut self,
		space_id: SharedString,
		file_id: SharedString,
		data: FilePreviewData,
		pdf_page: usize,
		pdf_pages: HashMap<(PreviewTarget, usize), Arc<[u8]>>,
		cx: &mut Context<Self>,
	) {
		self.space_id = Some(space_id);
		self.preview_md_view = match &data {
			FilePreviewData::Markdown { text, .. } => Some(cx.new(|cx| TeacherText::new(text, None, cx))),
			_ => None,
		};
		self.preview_target = Some(PreviewTarget::FileId(file_id));
		self.preview = Some(Read::Ready(data));
		self.preview_pdf_page = pdf_page.max(1);
		self.preview_pdf_pages = pdf_pages;
		self.preview_pdf_error = None;
		cx.notify();
	}

	/// Restarts any preview or PDF page load that `FilesPage::leave` cancelled when returning to the same space.
	pub(super) fn resume_preview(&mut self, cx: &mut Context<Self>) {
		let Some(target) = self.preview_target.clone() else { return };
		if matches!(self.preview, Some(Read::Waiting { .. })) {
			self.load_preview(target, cx);
		} else if matches!(self.preview, Some(Read::Ready(FilePreviewData::Pdf { .. }))) {
			self.load_pdf_page(target, self.preview_pdf_page, cx);
		}
	}

	pub(super) fn load_preview(&mut self, target: PreviewTarget, cx: &mut Context<Self>) {
		self.preview_target = Some(target.clone());
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		self.preview = Some(Read::Waiting { since: cx.background_executor().now() });
		let space = space_id.to_string();
		let load_target = target.clone();
		self._read_preview = bridge::run(cx, "file-preview", async move { read_file_preview(&app, &space, &load_target).await }, move |page, result, cx| {
			if page.preview_target.as_ref() != Some(&target) {
				return;
			}
			match result.and_then(|r| r) {
				Ok(data) => {
					page.preview_md_view = match &data {
						FilePreviewData::Markdown { text, .. } => Some(cx.new(|cx| TeacherText::new(text, None, cx))),
						_ => None,
					};
					let pdf_pages = match &data {
						FilePreviewData::Pdf { page_count, .. } => Some((*page_count).max(1)),
						_ => None,
					};
					page.preview = Some(Read::Ready(data));
					if let Some(max_pages) = pdf_pages {
						page.preview_pdf_page = page.preview_pdf_page.clamp(1, max_pages);
						page.load_pdf_page(target, page.preview_pdf_page, cx);
					}
				}
				Err(why) => page.preview = Some(Read::Failed(why)),
			}
			cx.notify();
		});
	}

	pub(crate) fn set_preview_md_raw(&mut self, raw: bool, cx: &mut Context<Self>) {
		self.preview_md_raw = raw;
		cx.notify();
	}

	pub(crate) fn set_preview_pdf_page(&mut self, next: usize, cx: &mut Context<Self>) {
		let max = match self.preview.as_ref().and_then(Read::ready) {
			Some(FilePreviewData::Pdf { page_count, .. }) => (*page_count).max(1),
			_ => 1,
		};
		let clamped = next.clamp(1, max);
		self.preview_pdf_page = clamped;
		self.preview_pdf_error = None;
		if let Some(target) = self.preview_target.clone() {
			self.load_pdf_page(target, clamped, cx);
		}
		cx.notify();
	}

	pub(super) fn load_pdf_page(&mut self, target: PreviewTarget, page_num: usize, cx: &mut Context<Self>) {
		let cache_key = (target.clone(), page_num);
		if self.preview_pdf_pages.contains_key(&cache_key) {
			self.preview_pdf_order.retain(|k| k != &cache_key);
			self.preview_pdf_order.push(cache_key);
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		let load_target = target.clone();
		self.preview_pdf_error = None;
		self._read_pdf_page = bridge::run(cx, "tree-pdf-page", async move { fetch_tree_pdf_page(&app, &space, &load_target, page_num).await }, move |page, result, cx| {
			if page.preview_target.as_ref() != Some(&target) {
				return;
			}
			match result.and_then(|r| r) {
				Ok(bytes) => {
					page.preview_pdf_error = None;
					cache_preview_pdf_entry(&mut page.preview_pdf_pages, &mut page.preview_pdf_order, (target, page_num), bytes);
				}
				Err(err) => {
					eprintln!("[files] couldn't render PDF page {page_num}: {err}");
					page.preview_pdf_error = Some(err.into());
				}
			}
			cx.notify();
		});
	}

	pub(crate) fn upload_paths_to_tree_dir(&mut self, parent_rel: SharedString, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let (space, parent) = (space_id.to_string(), parent_rel.to_string());
		if !parent_rel.is_empty() {
			self.browse.expanded.insert(parent_rel);
		}
		self.run_mutation(cx, "upload-tree-files", move || upload_paths_to_folder(&app, &space, &parent, &paths).map(|_| ()));
	}

	/// A row dragged onto folder `into` moves there, and the folder opens.
	pub(crate) fn move_into(&mut self, from_rel: SharedString, into: SharedString, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let Some(dest) = self.browse.begin_move((&from_rel, into), self.busy, (&self.frame, Some(&space_id)), cx) else { return };
		let (space, from) = (space_id.to_string(), from_rel.to_string());
		self.run_mutation(cx, "move-entry", move || move_entry_now(&app, &space, &from, &dest));
	}

	pub(crate) fn start_new_folder(&mut self, parent_rel: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		if !parent_rel.is_empty() {
			self.browse.expanded.insert(parent_rel.clone());
		}
		self.browse.renaming = None;
		self.browse.creating_in = Some(parent_rel);
		self.tree_edit_input.update(cx, |input, cx| {
			input.set_value("", window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn start_rename(&mut self, rel_path: SharedString, current_name: &str, window: &mut Window, cx: &mut Context<Self>) {
		self.browse.creating_in = None;
		self.browse.renaming = Some(rel_path);
		self.tree_edit_input.update(cx, |input, cx| {
			input.set_value(current_name.to_owned(), window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn commit_tree_edit(&mut self, cx: &mut Context<Self>) {
		let name = self.tree_edit_input.read(cx).value().trim().to_owned();
		let creating = self.browse.creating_in.take();
		let renaming = self.browse.renaming.take();
		if name.is_empty() {
			cx.notify();
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else {
			cx.notify();
			return;
		};
		let space = space_id.to_string();
		if let Some(parent) = creating {
			let parent_str = parent.to_string();
			self.run_mutation(cx, "create-folder", move || create_folder_now(&app, &space, &parent_str, &name));
		} else if let Some(from_rel) = renaming {
			let dest = join_tree_path(&parent_of_path(&from_rel), &name);
			let from = from_rel.to_string();
			self.run_mutation(cx, "rename-entry", move || move_entry_now(&app, &space, &from, &dest));
		}
	}

	pub(crate) fn copy_file_path(&mut self, file: &SpaceFile, cx: &mut Context<Self>) {
		let path = if file.origin == FileOrigin::Linked {
			let root = self.record.ready().and_then(|r| r.linked_folder.as_deref());
			full_path_for(root, &file.path)
		} else if let (Some(app), Some(space_id)) = (self.app.as_ref(), self.space_id.as_deref()) {
			resolved_file_path(app, space_id, &file.id).unwrap_or_else(|| file.path.to_string())
		} else {
			file.path.to_string()
		};
		crate::pages::files_state::copy_with_notice(&self.frame, path, "Copied path", cx);
	}

	pub(crate) fn reveal_space_file(&mut self, file_id: &str, cx: &mut Context<Self>) {
		let Some(path) = self.app.as_ref().and_then(|app| resolved_file_path(app, self.space_id.as_deref()?, file_id)) else {
			self.error = Some("Can't find this file on your computer.".into());
			cx.notify();
			return;
		};
		if crate::pages::files_state::launch_or_report(&path, true, &mut self.error) {
			cx.notify();
		}
	}

	/// Seeds deterministic Files-tab state for Mac headless layout checks and screenshots.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		space_id: SharedString,
		record: crate::records::files::SpaceFilesData,
		tree: crate::records::files::SpaceTreeData,
		preview: Option<crate::pages::files_state::PreviewFixture>,
		cx: &mut Context<Self>,
	) {
		self.space_id = Some(space_id);
		self.record = Read::Ready(std::rc::Rc::new(record));
		self.tree = Read::Ready(std::rc::Rc::new(tree));
		self.record_version = self.record_version.wrapping_add(1);
		self.tree_version = self.tree_version.wrapping_add(1);
		self.error = None;
		if let Some(crate::pages::files_state::PreviewFixture { selected, target, data, pdf_pages }) = preview {
			self.preview_md_view = match &data {
				FilePreviewData::Markdown { text, .. } => Some(cx.new(|cx| TeacherText::new(text, None, cx))),
				_ => None,
			};
			self.browse.selected = Some(selected);
			self.preview_target = Some(target);
			self.preview = Some(Read::Ready(data));
			self.preview_pdf_pages = pdf_pages;
		}
		cx.notify();
	}
}

fn cache_preview_pdf_entry(
	pages: &mut HashMap<(PreviewTarget, usize), Arc<[u8]>>,
	order: &mut Vec<(PreviewTarget, usize)>,
	key: (PreviewTarget, usize),
	bytes: Arc<[u8]>,
) {
	order.retain(|k| k != &key);
	while order.len() >= MAX_PREVIEW_PDF_PAGES {
		let oldest = order.remove(0);
		pages.remove(&oldest);
	}
	order.push(key.clone());
	pages.insert(key, bytes);
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn preview_pdf_cache_evicts_oldest_past_cap() {
		let mut pages: HashMap<(PreviewTarget, usize), Arc<[u8]>> = HashMap::new();
		let mut order: Vec<(PreviewTarget, usize)> = Vec::new();
		let target = PreviewTarget::FileId("pdf-1".into());
		for page in 1..=(MAX_PREVIEW_PDF_PAGES + 4) {
			cache_preview_pdf_entry(&mut pages, &mut order, (target.clone(), page), Arc::from(&[page as u8][..]));
		}
		assert_eq!(pages.len(), MAX_PREVIEW_PDF_PAGES);
		assert!(!pages.contains_key(&(target.clone(), 1)));
		assert!(pages.contains_key(&(target, MAX_PREVIEW_PDF_PAGES + 4)));
	}
}
