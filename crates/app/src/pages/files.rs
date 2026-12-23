//! Inline file preview state for Space's middle sheet: loads file preview payloads (PDF, Markdown,
//! plain text/code, images, audio/binary), caches rendered PDF pages, reveals files in the OS file
//! browser and prints a PDF.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};

use crate::bridge;
use crate::frame::Frame;
use crate::pages::space_files::tell;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::records::files_ops::{fetch_tree_pdf_page, read_file_preview, reveal_or_open_path, space_file_place};

/// Maximum rendered PDF preview pages kept in memory.
const MAX_PREVIEW_PDF_PAGES: usize = 16;

/// The longest a changed file's old words stay on show while its new ones are parsed.
const PARSE_WAIT: Duration = Duration::from_secs(2);

/// What a read of a file gave: the file, and when it was last changed on disk.
type Answer = Result<(FilePreviewData, SharedString), String>;

/// The words of a file that changed while its old ones are on show. They take over once they are
/// parsed: until then they have no height, and the learner's place in the file would be lost.
struct NextText {
	data: FilePreviewData,
	view: Entity<TeacherText>,
	_parsed: Subscription,
	limit: Task<()>,
}

pub(crate) struct FilesPage {
	app: Option<Arc<gs_services::App>>,
	pub(crate) frame: WeakEntity<Frame>,
	space_id: Option<SharedString>,
	pub(crate) preview: Option<Read<FilePreviewData>>,
	pub(crate) preview_target: Option<SharedString>,
	/// When the previewed file was last changed on disk, as of what is shown.
	preview_modified_at: SharedString,
	pub(crate) preview_md_raw: bool,
	pub(crate) preview_pdf_page: usize,
	pub(crate) preview_pdf_pages: HashMap<(SharedString, usize), Arc<[u8]>>,
	preview_pdf_order: Vec<(SharedString, usize)>,
	pub(crate) preview_pdf_error: Option<SharedString>,
	pub(crate) preview_md_view: Option<Entity<TeacherText>>,
	next_text: Option<NextText>,
	pub(crate) error: Option<SharedString>,
	/// True from Print until the print dialog closes.
	pub(crate) printing: bool,
	_read_preview: Task<()>,
	_read_pdf_page: Task<()>,
}

impl FilesPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>) -> Self {
		Self {
			app,
			frame,
			space_id: None,
			preview: None,
			preview_target: None,
			preview_modified_at: SharedString::default(),
			preview_md_raw: false,
			preview_pdf_page: 1,
			preview_pdf_pages: HashMap::new(),
			preview_pdf_order: Vec::new(),
			preview_pdf_error: None,
			preview_md_view: None,
			next_text: None,
			error: None,
			printing: false,
			_read_preview: Task::ready(()),
			_read_pdf_page: Task::ready(()),
		}
	}

	/// Cancels in-flight preview or PDF page loads when closing the inline preview or leaving Space.
	pub(crate) fn leave(&mut self) {
		self._read_preview = Task::ready(());
		self._read_pdf_page = Task::ready(());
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
			// The file may have been changed on disk since it was read.
			self.read_preview(file_id, Self::preview_read, cx);
			return;
		}
		self.preview_md_raw = false;
		self.preview_pdf_page = target_page;
		self.preview_pdf_error = None;
		self._read_pdf_page = Task::ready(());
		self.load_preview(file_id, cx);
		cx.notify();
	}

	/// Retries the active file preview after a load error.
	pub(crate) fn retry_preview(&mut self, cx: &mut Context<Self>) {
		if let Some(target) = self.preview_target.clone() {
			self.preview_pdf_error = None;
			self.error = None;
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
		self.preview_pdf_error = None;
		cx.notify();
	}

	fn load_preview(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		self.preview_target = Some(file_id.clone());
		self.next_text = None;
		if self.app.is_some() {
			self.preview = Some(Read::Waiting { since: cx.background_executor().now() });
		}
		self.read_preview(file_id, Self::preview_read, cx);
	}

	/// Reads the open file `file_id` of `space_id` again, as something in the space changed.
	pub(crate) fn read_again(&mut self, space_id: &SharedString, file_id: &SharedString, cx: &mut Context<Self>) {
		if self.space_id.as_ref() == Some(space_id) && self.preview_target.as_ref() == Some(file_id) && matches!(self.preview, Some(Read::Ready(_))) {
			self.read_preview(file_id.clone(), Self::preview_read_again, cx);
		}
	}

	/// Reads the file in the background, and hands the answer to `land`. A preview already shown stays
	/// until the answer lands, and is replaced only when the file changed on disk.
	fn read_preview(&mut self, file_id: SharedString, land: fn(&mut Self, SharedString, Answer, &mut Context<Self>), cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		let load_id = file_id.clone();
		let shown_at = matches!(self.preview, Some(Read::Ready(_))).then(|| self.preview_modified_at.clone());
		let read = async move { read_file_preview(&app, &space, &load_id, shown_at.as_deref()).await };
		self._read_preview = bridge::run(cx, "file-preview", read, move |page, result, cx| {
			if let Some(answer) = result.and_then(|r| r).transpose() {
				land(page, file_id, answer, cx);
			}
		});
	}

	/// The learner did not ask for this read, so one that finds no file to show leaves what they are
	/// reading. A file can be gone or half written for a moment while a program saves it.
	fn preview_read_again(&mut self, file_id: SharedString, result: Answer, cx: &mut Context<Self>) {
		let why = match &result {
			Err(why) => why.as_str(),
			Ok((FilePreviewData::Binary { reason, .. }, _)) if !matches!(self.preview, Some(Read::Ready(FilePreviewData::Binary { .. }))) => reason.as_ref(),
			Ok(_) => return self.preview_read(file_id, result, cx),
		};
		eprintln!("[files] the open file could not be read again: {why}");
	}

	fn preview_read(&mut self, file_id: SharedString, result: Answer, cx: &mut Context<Self>) {
		if self.preview_target.as_ref() != Some(&file_id) {
			return;
		}
		match result {
			// The learner may be reading the pages on screen, and the PDF itself is as it was.
			Err(why) if gs_pdf::may_open_later(&why) && matches!(self.preview, Some(Read::Ready(FilePreviewData::Pdf { .. }))) => return,
			Ok((data, modified_at)) => {
				self.preview_modified_at = modified_at;
				// The kept pages were drawn from the file as it was.
				self.preview_pdf_pages.retain(|(id, _), _| id != &file_id);
				self.preview_pdf_order.retain(|(id, _)| id != &file_id);
				let view = match &data {
					FilePreviewData::Markdown { text, .. } => Some(cx.new(|cx| TeacherText::new(text, None, cx))),
					_ => None,
				};
				if let Some(view) = &view
					&& matches!(self.preview, Some(Read::Ready(FilePreviewData::Markdown { .. })))
					&& !view.read(cx).is_parsed(cx)
				{
					self.wait_for_parse(data, view.clone(), cx);
					return;
				}
				self.next_text = None;
				self.preview_md_view = view;
				let pdf_pages = match &data {
					FilePreviewData::Pdf { page_count, .. } => Some((*page_count).max(1)),
					_ => None,
				};
				self.preview = Some(Read::Ready(data));
				if let Some(max_pages) = pdf_pages {
					self.preview_pdf_page = self.preview_pdf_page.clamp(1, max_pages);
					self.load_pdf_page(file_id, self.preview_pdf_page, cx);
				}
			}
			Err(why) => {
				self.next_text = None;
				self.preview = Some(Read::Failed(why));
			}
		}
		cx.notify();
	}

	/// Shows `view` of the changed file once it is parsed. Newer words take the place of ones still
	/// waiting, and of what is left of their time.
	fn wait_for_parse(&mut self, data: FilePreviewData, view: Entity<TeacherText>, cx: &mut Context<Self>) {
		let limit = self.next_text.take().map_or_else(
			|| {
				cx.spawn(async move |page, cx| {
					cx.background_executor().timer(PARSE_WAIT).await;
					// A page that is gone shows no file.
					let _ = page.update(cx, Self::show_next_text);
				})
			},
			|waiting| waiting.limit,
		);
		let _parsed = cx.observe(&view, |page, view, cx| {
			if view.read(cx).is_parsed(cx) {
				page.show_next_text(cx);
			}
		});
		self.next_text = Some(NextText { data, view, _parsed, limit });
	}

	fn show_next_text(&mut self, cx: &mut Context<Self>) {
		let Some(next) = self.next_text.take() else { return };
		self.preview = Some(Read::Ready(next.data));
		self.preview_md_view = Some(next.view);
		cx.notify();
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

	fn load_pdf_page(&mut self, file_id: SharedString, page_num: usize, cx: &mut Context<Self>) {
		let cache_key = (file_id.clone(), page_num);
		if self.preview_pdf_pages.contains_key(&cache_key) {
			self.preview_pdf_order.retain(|k| k != &cache_key);
			self.preview_pdf_order.push(cache_key);
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		let load_id = file_id.clone();
		self.preview_pdf_error = None;
		self._read_pdf_page = bridge::run(cx, "tree-pdf-page", async move { fetch_tree_pdf_page(&app, &space, &load_id, page_num).await }, move |page, result, cx| {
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
	}

	/// Shows the space file `file_id` in the OS file browser. The page says only how the last press went.
	pub(crate) fn reveal_space_file(&mut self, file_id: &str, cx: &mut Context<Self>) {
		self.error = None;
		cx.notify();
		let Some((path, _)) = self.app.as_ref().and_then(|app| space_file_place(app, self.space_id.as_deref()?, file_id)) else {
			self.error = Some("Can't find this file on your computer.".into());
			return;
		};
		if let Err(why) = reveal_or_open_path(&path, true) {
			self.error = Some(why.into());
		}
	}

	/// Prints the space file `file_id`, called `name`, with the system's print dialog. Print stays busy
	/// until the dialog closes.
	pub(crate) fn print_space_file(&mut self, file_id: &SharedString, name: SharedString, window: &Window, cx: &mut Context<Self>) {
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
							let _ = page.update(cx, |page, cx| page.printed(&name, printed, cx));
						})
						.detach(),
					Err(why) => page.printed(&name, Err(why), cx),
				}
			},
		)
		.detach();
	}

	/// The print of the file called `name` ended. A failure is a notice, since another file or page may
	/// be open by now.
	fn printed(&mut self, name: &str, printed: Result<(), String>, cx: &mut Context<Self>) {
		self.printing = false;
		if let Err(why) = printed {
			eprintln!("[files] print failed: {why}");
			tell(&self.frame, format!("Couldn't print {name}: {why}").into(), true, cx);
		}
		cx.notify();
	}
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
	use std::path::{Path, PathBuf};
	use std::time::UNIX_EPOCH;

	use gpui_kit::TestAppContext;
	use gs_base::fsx::write_atomic;
	use gs_json::json;

	use super::*;
	use crate::records::feed::tests::scratch_app;

	/// A space with one file copied into it, called `name`, and where that file goes on the disk.
	fn space_with_file(app: &gs_services::App, name: &str) -> (SharedString, PathBuf) {
		let space_id: SharedString = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned().into();
		let place = format!("f_note/{name}");
		let entry = json!({ "id": "f_note", "origin": "copied", "name": name, "path": place.as_str(), "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "t" });
		app.stores.spaces.save_files(&space_id, vec![entry], &[]).unwrap();
		let path = app.stores.spaces.files_dir(&space_id).unwrap().join(place);
		(space_id, path)
	}

	/// Writes `text` with a time of its own, so two writes never share one on a coarse clock.
	fn write_at(path: &Path, text: &str, secs: u64) {
		write_atomic(path, text.as_bytes(), None).unwrap();
		std::fs::File::options().write(true).open(path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
	}

	/// Whether the page shows the file, with `wanted` in its words.
	fn shows(page: &FilesPage, wanted: &str) -> bool {
		matches!(&page.preview, Some(Read::Ready(FilePreviewData::Text { text, .. } | FilePreviewData::Markdown { text, .. })) if text.contains(wanted))
	}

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

	/// The print's file may no longer be the open one, so its failure is never said on the page.
	#[cfg(target_os = "macos")]
	#[test]
	fn a_failed_print_says_which_file_it_was_in_a_notice() {
		use crate::{headless, records::feed::Snapshot};
		let mut cx = headless::context();
		let (_window, frame) = headless::open(&mut cx, gpui_kit::size(gpui_kit::px(1440.), gpui_kit::px(900.)), |window, cx| {
			cx.new(|cx| Frame::fixed(Snapshot::waiting(cx.background_executor().now()), window, cx))
		});
		cx.update(|cx| {
			let files = frame.read(cx).files().clone();
			files.update(cx, |page, cx| {
				page.printing = true;
				page.preview_target = Some("f_open".into());
				page.printed("Notes.pdf", Err("The printer is off.".to_owned()), cx);
				assert_eq!(page.error, None, "the open file says another file's print failed");
				assert!(!page.printing, "Print stays busy after a failed print");
			});
			assert_eq!(frame.read(cx).notice_words(), ["Couldn't print Notes.pdf: The printer is off."]);
		});
	}

	#[gpui_kit::test]
	fn a_pdf_on_screen_stays_when_its_file_goes_online_only(cx: &mut TestAppContext) {
		let page = cx.new(|_| FilesPage::new(WeakEntity::new_invalid(), None));
		page.update(cx, |page, cx| {
			let gone = || Err(gs_base::fsx::DATALESS_FILE_ERROR.to_owned());
			page.preview_target = Some("f_pdf".into());
			page.preview_read("f_pdf".into(), gone(), cx);
			assert!(matches!(&page.preview, Some(Read::Failed(why)) if why == gs_base::fsx::DATALESS_FILE_ERROR), "nothing was shown yet, so the reason is");
			page.preview = Some(Read::Ready(FilePreviewData::Pdf { name: "Lecture 1.pdf".into(), page_count: 3, aspect: 0.75 }));
			page.preview_read("f_pdf".into(), gone(), cx);
			assert!(matches!(page.preview, Some(Read::Ready(FilePreviewData::Pdf { .. }))), "the pages being read are gone");
			page.preview_read("f_pdf".into(), Err("No such file".to_owned()), cx);
			assert!(matches!(page.preview, Some(Read::Failed(_))), "a file that went is said");
		});
	}

	#[gpui_kit::test]
	fn a_file_that_is_back_on_disk_is_no_longer_said_to_be_gone(cx: &mut TestAppContext) {
		let (_scratch, app) = scratch_app();
		let (space_id, path) = space_with_file(&app, "note.txt");
		let page = cx.new(|_| FilesPage::new(WeakEntity::new_invalid(), Some(app.clone())));
		page.update(cx, |page, cx| {
			page.space_id = Some(space_id.clone());
			page.reveal_space_file("f_note", cx);
			assert_eq!(page.error.as_deref(), Some("Can't find this file on your computer."));
			write_atomic(&path, b"back", None).unwrap();
			page.reveal_space_file("f_note", cx);
			assert_eq!(page.error, None, "the file manager shows the file, and the page still says it is gone");
		});
	}

	#[gpui_kit::test]
	async fn a_file_changed_on_disk_shows_its_new_text_when_opened_again(cx: &mut TestAppContext) {
		let (_scratch, app) = scratch_app();
		// The services answer from tokio's threads, which wake this test's executor from outside it.
		cx.executor().allow_parking();
		let (space_id, path) = space_with_file(&app, "note.txt");
		let page = cx.new(|_| FilesPage::new(WeakEntity::new_invalid(), Some(app.clone())));
		let open = |page: &mut FilesPage, cx: &mut Context<FilesPage>| page.preview_space_file_at(&space_id, "f_note".into(), 1, cx);

		write_at(&path, "old text", 1_700_000_000);
		page.update(cx, open);
		cx.condition(&page, |page, _| shows(page, "old text")).await;

		write_at(&path, "new text", 1_700_000_060);
		page.update(cx, |page, cx| {
			page.preview_pdf_pages.insert(("f_note".into(), 1), Arc::from(&[1_u8][..]));
			open(page, cx);
			assert!(shows(page, "old text"), "what is shown stays until the file is read again");
		});
		cx.condition(&page, |page, _| shows(page, "new text")).await;
		assert!(page.read_with(cx, |page, _| page.preview_pdf_pages.is_empty()), "a page drawn from the old file is kept");
	}

	/// Runs the app until `ready` says so of the page, for at most about three seconds.
	#[cfg(target_os = "macos")]
	fn wait_for(cx: &mut gpui_kit::HeadlessAppContext, page: &Entity<FilesPage>, what: &str, ready: impl Fn(&FilesPage, &gpui_kit::App) -> bool) {
		for _ in 0..200 {
			cx.run_until_parked();
			if cx.update(|cx| ready(page.read(cx), cx)) {
				return;
			}
			std::thread::sleep(Duration::from_millis(15));
		}
		panic!("timed out waiting for {what}");
	}

	/// The new words take over only once they are parsed: a view with no height yet would lose the
	/// learner's place in the file.
	#[cfg(target_os = "macos")]
	#[test]
	fn an_open_file_shows_the_words_written_to_it_with_no_empty_moment() {
		let (_scratch, app) = scratch_app();
		let mut cx = crate::headless::context();
		cx.allow_parking();
		let (space_id, path) = space_with_file(&app, "notes.md");
		// Long enough to be parsed in the background.
		let notes = |title: &str| format!("# {title}\n\n{}", "Every eigenvalue is a root.\n\n".repeat(400));
		write_at(&path, &notes("Old title"), 1_700_000_000);
		let page = cx.update(|cx| cx.new(|_| FilesPage::new(WeakEntity::new_invalid(), Some(app.clone()))));
		cx.update(|cx| page.update(cx, |page, cx| page.preview_space_file_at(&space_id, "f_note".into(), 1, cx)));
		let parsed = |page: &FilesPage, cx: &gpui_kit::App| page.preview_md_view.as_ref().is_some_and(|view| view.read(cx).is_parsed(cx));
		wait_for(&mut cx, &page, "the first words", |page, cx| shows(page, "Old title") && parsed(page, cx));

		let emptied = std::rc::Rc::new(std::cell::Cell::new(false));
		let seen = emptied.clone();
		let _watch = cx.update(|cx| {
			cx.observe(&page, move |page, cx| {
				let page = page.read(cx);
				seen.set(seen.get() || !matches!(page.preview, Some(Read::Ready(_))) || !parsed(page, cx));
			})
		});
		write_at(&path, &notes("New title"), 1_700_000_060);
		cx.update(|cx| page.update(cx, |page, cx| page.read_again(&space_id, &"f_note".into(), cx)));
		wait_for(&mut cx, &page, "the new words", |page, _| shows(page, "New title"));
		assert!(!emptied.get(), "the file was drawn with no words between the old ones and the new");
	}

	/// Words whose parse does not land show after a limit, which a newer change does not start over.
	#[cfg(target_os = "macos")]
	#[test]
	fn the_newest_words_show_within_a_limit() {
		let mut cx = crate::headless::context();
		let page = cx.update(|cx| cx.new(|_| FilesPage::new(WeakEntity::new_invalid(), None)));
		let note = |words: &str| FilePreviewData::Markdown { name: "notes.md".into(), text: words.to_owned().into() };
		// A short text is parsed as its view is made, so its view never tells the page that it is.
		let wait = |cx: &mut gpui_kit::HeadlessAppContext, words: &str| {
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					let view = cx.new(|cx| TeacherText::new(words, None, cx));
					page.wait_for_parse(note(words), view, cx);
				});
			});
			cx.run_until_parked();
			cx.background_executor.advance_clock(PARSE_WAIT * 3 / 5);
			cx.run_until_parked();
		};
		cx.update(|cx| page.update(cx, |page, _| page.preview = Some(Read::Ready(note("first")))));
		wait(&mut cx, "second");
		assert!(cx.update(|cx| shows(page.read(cx), "first")), "words with no height yet took over");
		wait(&mut cx, "third");
		assert!(cx.update(|cx| shows(page.read(cx), "third")), "the newest words did not show once the limit was over");
	}

	/// A program that saves a file can leave it gone or half written for a moment.
	#[gpui_kit::test]
	async fn what_is_read_stays_while_its_file_cannot_be_read_again(cx: &mut TestAppContext) {
		let (_scratch, app) = scratch_app();
		cx.executor().allow_parking();
		let (space_id, path) = space_with_file(&app, "note.txt");
		write_at(&path, "old text", 1_700_000_000);
		let page = cx.new(|_| FilesPage::new(WeakEntity::new_invalid(), Some(app.clone())));
		page.update(cx, |page, cx| page.preview_space_file_at(&space_id, "f_note".into(), 1, cx));
		cx.condition(&page, |page, _| shows(page, "old text")).await;

		page.update(cx, |page, cx| {
			page.preview_read_again("f_note".into(), Err("No such file".to_owned()), cx);
			assert!(shows(page, "old text"), "a file gone for a moment took its words off the page");
			let pdf = |page_count| FilePreviewData::Pdf { name: "Lecture 1.pdf".into(), page_count, aspect: 0.75 };
			page.preview = Some(Read::Ready(pdf(3)));
			page.preview_pdf_pages.insert(("f_note".into(), 1), Arc::from(&[1_u8][..]));
			let half = FilePreviewData::Binary { name: "Lecture 1.pdf".into(), reason: "This PDF is empty.".into() };
			page.preview_read_again("f_note".into(), Ok((half, "half written".into())), cx);
			assert_eq!(page.preview.as_ref().and_then(Read::ready), Some(&pdf(3)), "a half written PDF took the pages off the page");
			assert_eq!(page.preview_pdf_pages.len(), 1);
			page.preview_read_again("f_note".into(), Ok((pdf(5), "whole again".into())), cx);
			assert_eq!(page.preview.as_ref().and_then(Read::ready), Some(&pdf(5)));
			assert!(page.preview_pdf_pages.is_empty(), "a page drawn from the old PDF is kept");
		});

		write_at(&path, "new text", 1_700_000_060);
		page.update(cx, |page, cx| page.read_again(&space_id, &"f_note".into(), cx));
		cx.condition(&page, |page, _| shows(page, "new text")).await;
	}
}
