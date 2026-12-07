//! Inline file preview state for Space's middle sheet: loads file preview payloads (PDF, Markdown,
//! plain text/code, images, audio/binary), caches rendered PDF pages, and reveals files in the OS
//! file browser.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Task, WeakEntity, Window};

use crate::bridge;
use crate::frame::Frame;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::{FilePreviewData, PreviewTarget};
use crate::records::files_ops::{fetch_tree_pdf_page, read_file_preview, resolved_file_path};

/// Maximum rendered PDF preview pages kept in memory.
const MAX_PREVIEW_PDF_PAGES: usize = 16;

pub(crate) struct FilesPage {
	app: Option<Arc<gs_services::App>>,
	pub(crate) frame: WeakEntity<Frame>,
	space_id: Option<SharedString>,
	pub(crate) preview: Option<Read<FilePreviewData>>,
	pub(crate) preview_target: Option<PreviewTarget>,
	pub(crate) preview_md_raw: bool,
	pub(crate) preview_pdf_page: usize,
	pub(crate) preview_pdf_pages: HashMap<(PreviewTarget, usize), Arc<[u8]>>,
	preview_pdf_order: Vec<(PreviewTarget, usize)>,
	pub(crate) preview_pdf_error: Option<SharedString>,
	pub(crate) preview_md_view: Option<Entity<TeacherText>>,
	pub(crate) error: Option<SharedString>,
	_read_preview: Task<()>,
	_read_pdf_page: Task<()>,
}

impl FilesPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
		Self {
			app,
			frame,
			space_id: None,
			preview: None,
			preview_target: None,
			preview_md_raw: false,
			preview_pdf_page: 1,
			preview_pdf_pages: HashMap::new(),
			preview_pdf_order: Vec::new(),
			preview_pdf_error: None,
			preview_md_view: None,
			error: None,
			_read_preview: Task::ready(()),
			_read_pdf_page: Task::ready(()),
		}
	}

	/// Cancels in-flight preview or PDF page loads when closing the inline preview or leaving Space.
	pub(crate) fn leave(&mut self) {
		self._read_preview = Task::ready(());
		self._read_pdf_page = Task::ready(());
	}

	/// Opens inline preview for a space file from Space's left `Files` column or a Graph file chip.
	pub(crate) fn preview_space_file(&mut self, space_id: &SharedString, file_id: SharedString, cx: &mut Context<Self>) {
		if self.space_id.as_ref() != Some(space_id) {
			self.space_id = Some(space_id.clone());
			self.preview_pdf_pages.clear();
			self.preview_pdf_order.clear();
			self.preview = None;
			self.preview_target = None;
			self.preview_md_view = None;
		}
		self.error = None;
		let target = PreviewTarget::FileId(file_id);
		if self.preview_target.as_ref() == Some(&target) && matches!(self.preview, Some(Read::Ready(_))) {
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

	/// Seeds deterministic inline preview state for Mac layout checks and screenshots.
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

	fn load_preview(&mut self, target: PreviewTarget, cx: &mut Context<Self>) {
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

	fn load_pdf_page(&mut self, target: PreviewTarget, page_num: usize, cx: &mut Context<Self>) {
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
