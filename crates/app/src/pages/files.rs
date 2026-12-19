//! Inline file preview state for Space's middle sheet: loads file preview payloads (PDF, Markdown,
//! plain text/code, images, audio/binary), caches rendered PDF pages, reveals files in the OS file
//! browser and prints a PDF.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Task, WeakEntity, Window};

use crate::bridge;
use crate::frame::Frame;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::records::files_ops::{fetch_tree_pdf_page, read_file_preview, reveal_or_open_path, space_file_place};

/// Maximum rendered PDF preview pages kept in memory.
const MAX_PREVIEW_PDF_PAGES: usize = 16;
/// Timeout in milliseconds for rendering a single PDF preview page before surfacing an error.
const PDF_PAGE_LOAD_TIMEOUT_MS: i64 = 10_000;

pub(crate) struct FilesPage {
	app: Option<Arc<gs_services::App>>,
	pub(crate) frame: WeakEntity<Frame>,
	space_id: Option<SharedString>,
	pub(crate) preview: Option<Read<FilePreviewData>>,
	pub(crate) preview_target: Option<SharedString>,
	pub(crate) preview_md_raw: bool,
	pub(crate) preview_pdf_page: usize,
	pub(crate) preview_pdf_pages: HashMap<(SharedString, usize), Arc<[u8]>>,
	preview_pdf_order: Vec<(SharedString, usize)>,
	pub(crate) preview_pdf_error: Option<SharedString>,
	pub(crate) preview_md_view: Option<Entity<TeacherText>>,
	pub(crate) error: Option<SharedString>,
	/// True from Print until the print dialog closes.
	pub(crate) printing: bool,
	_read_preview: Task<()>,
	preview_pdf_loading: HashMap<(SharedString, usize), Task<()>>,
}

impl FilesPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>) -> Self {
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
			printing: false,
			_read_preview: Task::ready(()),
			preview_pdf_loading: HashMap::new(),
		}
	}

	/// Cancels in-flight preview or PDF page loads when closing the inline preview or leaving Space.
	pub(crate) fn leave(&mut self) {
		self._read_preview = Task::ready(());
		self.preview_pdf_loading.clear();
		if matches!(self.preview, Some(Read::Waiting { .. })) {
			self.preview = None;
		}
	}

	/// Opens inline preview for a space file at `page` (1-based) in the right-column `File` tab.
	pub(crate) fn preview_space_file_at(&mut self, space_id: &SharedString, file_id: SharedString, page: usize, cx: &mut Context<Self>) {
		let target_page = page.max(1);
		if self.space_id.as_ref() != Some(space_id) {
			self.space_id = Some(space_id.clone());
			self.preview_pdf_pages.clear();
			self.preview_pdf_order.clear();
			self.preview = None;
			self.preview_target = None;
			self.preview_md_view = None;
		}
		self.error = None;
		if self.preview_target.as_ref() == Some(&file_id) && matches!(self.preview, Some(Read::Ready(_))) {
			if matches!(self.preview, Some(Read::Ready(FilePreviewData::Pdf { .. }))) {
				self.set_preview_pdf_page(target_page, cx);
			} else {
				cx.notify();
			}
			return;
		}
		self.preview_md_raw = false;
		self.preview_pdf_page = target_page;
		self.preview_pdf_error = None;
		self.preview_pdf_loading.clear();
		self.load_preview(file_id, cx);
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
		pdf_pages: HashMap<(SharedString, usize), Arc<[u8]>>,
		cx: &mut Context<Self>,
	) {
		self.space_id = Some(space_id);
		self.preview_md_view = match &data {
			FilePreviewData::Markdown { text, .. } => Some(cx.new(|cx| TeacherText::new(text, None, cx))),
			_ => None,
		};
		self.preview_target = Some(file_id);
		self.preview = Some(Read::Ready(data));
		self.preview_pdf_page = pdf_page.max(1);
		self.preview_pdf_pages = pdf_pages;
		self.preview_pdf_loading.clear();
		self.preview_pdf_error = None;
		cx.notify();
	}

	fn load_preview(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		self.preview_target = Some(file_id.clone());
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		self.preview = Some(Read::Waiting { since: cx.background_executor().now() });
		let space = space_id.to_string();
		let load_id = file_id.clone();
		self._read_preview = bridge::run(cx, "file-preview", async move { read_file_preview(&app, &space, &load_id).await }, move |page, result, cx| {
			if page.preview_target.as_ref() != Some(&file_id) {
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
						page.load_pdf_page(file_id, page.preview_pdf_page, cx);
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
		let clamped = match self.preview.as_ref() {
			Some(Read::Ready(FilePreviewData::Pdf { page_count, .. })) => next.clamp(1, (*page_count).max(1)),
			Some(Read::Waiting { .. }) => next.max(1),
			_ => 1,
		};
		self.preview_pdf_page = clamped;
		self.preview_pdf_error = None;
		if matches!(self.preview, Some(Read::Ready(FilePreviewData::Pdf { .. })))
			&& let Some(target) = self.preview_target.clone()
		{
			self.load_pdf_page(target, clamped, cx);
		}
		cx.notify();
	}

	/// Returns true while `page_num` for `file_id` is currently rendering in the background.
	pub(crate) fn is_pdf_page_loading(&self, file_id: &SharedString, page_num: usize) -> bool {
		self.preview_pdf_loading.contains_key(&(file_id.clone(), page_num))
	}

	/// Returns true when at least one page in `pages` can and should be loaded into the cache.
	pub(crate) fn needs_pdf_pages(&self, file_id: &SharedString, pages: &[usize]) -> bool {
		if self.app.is_none() || self.space_id.is_none() || self.preview_target.as_ref() != Some(file_id) {
			return false;
		}
		let Some(Read::Ready(FilePreviewData::Pdf { page_count, .. })) = self.preview.as_ref() else {
			return false;
		};
		let total = (*page_count).max(1);
		pages.iter().any(|&p| {
			p >= 1
				&& p <= total
				&& !self.preview_pdf_pages.contains_key(&(file_id.clone(), p))
				&& !self.preview_pdf_loading.contains_key(&(file_id.clone(), p))
		})
	}

	/// Lazily loads any uncached, non-in-flight PDF pages in `pages` for `file_id` (used by
	/// continuous scroll mode so visible pages and their overscan neighbors load concurrently).
	pub(crate) fn ensure_pdf_pages(&mut self, file_id: SharedString, pages: &[usize], cx: &mut Context<Self>) {
		if self.preview_target.as_ref() != Some(&file_id) {
			return;
		}
		let Some(Read::Ready(FilePreviewData::Pdf { page_count, .. })) = self.preview.as_ref() else {
			return;
		};
		let total = (*page_count).max(1);
		let to_load = missing_pdf_pages(
			pages,
			total,
			|p| self.preview_pdf_pages.contains_key(&(file_id.clone(), p)),
			|p| self.preview_pdf_loading.contains_key(&(file_id.clone(), p)),
		);
		for page_num in to_load {
			self.load_pdf_page(file_id.clone(), page_num, cx);
		}
	}

	fn load_pdf_page(&mut self, file_id: SharedString, page_num: usize, cx: &mut Context<Self>) {
		let cache_key = (file_id.clone(), page_num);
		if self.preview_pdf_pages.contains_key(&cache_key) {
			self.preview_pdf_order.retain(|k| k != &cache_key);
			self.preview_pdf_order.push(cache_key);
			return;
		}
		if self.preview_pdf_loading.contains_key(&cache_key) {
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		let load_id = file_id.clone();
		self.preview_pdf_error = None;
		let task = bridge::run(
			cx,
			"tree-pdf-page",
			async move {
				tokio::select! {
					res = fetch_tree_pdf_page(&app, &space, &load_id, page_num) => res,
					() = gs_base::clock::sleep(PDF_PAGE_LOAD_TIMEOUT_MS) => Err(format!("Timed out loading page {page_num}.")),
				}
			},
			move |page, result, cx| {
			page.preview_pdf_loading.remove(&(file_id.clone(), page_num));
			if page.preview_target.as_ref() != Some(&file_id) {
				return;
			}
			match result.and_then(|r| r) {
				Ok(bytes) => {
					page.preview_pdf_error = None;
					cache_preview_pdf_entry(&mut page.preview_pdf_pages, &mut page.preview_pdf_order, (file_id, page_num), bytes);
				}
				Err(err) => {
					eprintln!("[files] couldn't render PDF page {page_num}: {err}");
					page.preview_pdf_error = Some(err.into());
				}
			}
			cx.notify();
		});
		self.preview_pdf_loading.insert(cache_key, task);
	}

	pub(crate) fn reveal_space_file(&mut self, file_id: &str, cx: &mut Context<Self>) {
		let Some((path, _)) = self.app.as_ref().and_then(|app| space_file_place(app, self.space_id.as_deref()?, file_id)) else {
			self.error = Some("Can't find this file on your computer.".into());
			cx.notify();
			return;
		};
		if let Err(why) = reveal_or_open_path(&path, true) {
			self.error = Some(why.into());
			cx.notify();
		}
	}

	/// Prints the space file `file_id` with the system's print dialog. Print stays busy until the
	/// dialog closes.
	pub(crate) fn print_space_file(&mut self, file_id: &SharedString, window: &Window, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		if self.printing {
			return;
		}
		self.printing = true;
		self.error = None;
		cx.notify();
		let window_handle = window.window_handle();
		let (printer, file_id) = (app.clone(), file_id.clone());
		bridge::read(
			cx,
			"file-print",
			move || crate::os::print::printable(&app, &space_id, &file_id),
			move |page, result, cx| {
				let started = result.and_then(|r| r).and_then(|pdf| {
					window_handle
						.update(cx, |_, window, cx| crate::os::print::print_pdf(window, &printer, &pdf, cx))
						.map_err(|err| format!("The window is no longer open: {err}"))
				});
				match started {
					Ok(printing) => cx
						.spawn(async move |page, cx| {
							let printed = printing.await;
							// A page that is gone has no one to tell.
							let _ = page.update(cx, |page, cx| page.printed(printed, cx));
						})
						.detach(),
					Err(why) => page.printed(Err(why), cx),
				}
			},
		)
		.detach();
	}

	fn printed(&mut self, printed: Result<(), String>, cx: &mut Context<Self>) {
		self.printing = false;
		if let Err(why) = printed {
			eprintln!("[files] print failed: {why}");
			self.error = Some(SharedString::from(format!("Couldn't print: {why}")));
		}
		cx.notify();
	}
}

fn missing_pdf_pages(
	requested: &[usize],
	total: usize,
	is_cached: impl Fn(usize) -> bool,
	is_loading: impl Fn(usize) -> bool,
) -> Vec<usize> {
	let mut seen = HashSet::new();
	let mut out = Vec::new();
	for &page in requested {
		if page < 1 || page > total || !seen.insert(page) {
			continue;
		}
		if !is_cached(page) && !is_loading(page) {
			out.push(page);
		}
	}
	out
}

fn cache_preview_pdf_entry(
	pages: &mut HashMap<(SharedString, usize), Arc<[u8]>>,
	order: &mut Vec<(SharedString, usize)>,
	key: (SharedString, usize),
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
		let mut pages: HashMap<(SharedString, usize), Arc<[u8]>> = HashMap::new();
		let mut order: Vec<(SharedString, usize)> = Vec::new();
		let target: SharedString = "pdf-1".into();
		for page in 1..=(MAX_PREVIEW_PDF_PAGES + 4) {
			cache_preview_pdf_entry(&mut pages, &mut order, (target.clone(), page), Arc::from(&[page as u8][..]));
		}
		assert_eq!(pages.len(), MAX_PREVIEW_PDF_PAGES);
		assert!(!pages.contains_key(&(target.clone(), 1)));
		assert!(pages.contains_key(&(target, MAX_PREVIEW_PDF_PAGES + 4)));
	}

	#[test]
	fn missing_pdf_pages_deduplicates_cached_and_in_flight_pages() {
		let cached = HashSet::from([1usize, 3]);
		let loading = HashSet::from([2usize, 5]);
		let to_load = missing_pdf_pages(
			&[0, 1, 2, 3, 4, 4, 5, 6, 7],
			6,
			|p| cached.contains(&p),
			|p| loading.contains(&p),
		);
		assert_eq!(to_load, vec![4, 6]);
	}
}
