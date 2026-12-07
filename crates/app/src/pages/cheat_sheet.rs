//! Cheat Sheet Studio page state (`/space/deadline/:id/cheat-sheet`): loads `SheetStudioView`
//! through `records::cheat_sheet`, subscribes to `EventKind::CheatSheetChanged` and
//! `EventKind::SpacesChanged`, caches natively rendered PDF page PNGs and `TeacherText` entities,
//! keeps the canvas's camera and pointing (`cheat_sheet_canvas`), and owns the `WritingBox`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, Window};
use gs_base::events::EventKind;
use gs_core::study::cheat_sheet::space_id_from_sheet_key;

use super::lesson_approvals::ApprovalUi;
use crate::bridge;
use super::cheat_sheet_canvas::SheetCamera;
use crate::derive::cheat_sheet::{PointedRegion, sheet_box_placeholder};
use crate::derive::sheet_canvas::PX_PER_PT;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::cheat_sheet::{SheetMessageRecord, SheetStudioView, SheetVersionRecord, load_chat_picture, load_studio, render_sheet_png};
use crate::records::feed::Feed;
use crate::writing::{BoxEvent, WritingBox};

/// Maximum cached rendered PDF page PNGs held on `CheatSheetPage` at once.
const MAX_RENDERED_PAGES: usize = 40;

/// Live state for Cheat Sheet Studio.
pub(crate) struct CheatSheetPage {
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(crate) deadline_id: Option<SharedString>,
	pub(crate) view: Read<SheetStudioView>,
	pub(crate) canvas: SheetCamera,
	pub(crate) pointing: bool,
	pub(crate) point_error: Option<SharedString>,
	pub(crate) pointed: Option<PointedRegion>,
	pub(crate) rules_open: bool,
	/// Currently stepped version number in the inline middle-sheet view (`None` = newest version).
	pub(crate) viewing_version: Option<usize>,
	/// Explicit zoom scale in the inline middle-sheet view (`None` = fit to sheet width).
	pub(crate) inline_zoom: Option<f32>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) action_error: Option<SharedString>,
	pub(crate) busy_send: bool,
	pub(crate) printing: bool,
	pub(crate) pages_png: HashMap<(usize, usize), Arc<[u8]>>,
	pub(crate) page_errors: HashMap<(usize, usize), SharedString>,
	pub(super) pages_order: Vec<(usize, usize)>,
	pub(super) page_tasks: HashMap<(usize, usize), Task<()>>,
	pub(crate) chat_pictures: HashMap<SharedString, Arc<[u8]>>,
	pub(super) picture_tasks: HashMap<SharedString, Task<()>>,
	pub(crate) teacher_texts: HashMap<SharedString, Entity<TeacherText>>,
	pub(crate) approvals: ApprovalUi,
	pub(crate) chat_scroll: ScrollHandle,
	pub(crate) rules_scroll: ScrollHandle,
	pub(super) _events: Task<()>,
	pub(super) _load: Task<()>,
	pub(super) _action: Task<()>,
	pub(crate) _point: Task<()>,
	pub(super) _writing: Subscription,
}

/// Snapshot model passed to Quiet's `look::quiet::cheat_sheet` composer.
pub(crate) struct CheatSheetModel {
	pub(crate) page: Entity<CheatSheetPage>,
	pub(crate) teacher: SharedString,
	pub(crate) view: Read<SheetStudioView>,
	pub(crate) pointing: bool,
	pub(crate) point_error: Option<SharedString>,
	pub(crate) pointed: Option<PointedRegion>,
	pub(crate) rules_open: bool,
	pub(crate) viewing_version: Option<usize>,
	pub(crate) inline_zoom: Option<f32>,
	pub(crate) action_error: Option<SharedString>,
	pub(crate) can_send: bool,
	pub(crate) busy_send: bool,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) pages_png: HashMap<(usize, usize), Arc<[u8]>>,
	pub(crate) page_errors: HashMap<(usize, usize), SharedString>,
	pub(crate) chat_pictures: HashMap<SharedString, Arc<[u8]>>,
	pub(crate) teacher_texts: HashMap<SharedString, Entity<TeacherText>>,
	pub(crate) chat_scroll: ScrollHandle,
	pub(crate) rules_scroll: ScrollHandle,
}

impl CheatSheetModel {
	pub(crate) fn new(feed: &Feed, page: Entity<CheatSheetPage>, cx: &App) -> Self {
		let state = page.read(cx);
		let teacher = feed.data().teacher_name();
		let writing = state.writing.read(cx);
		let has_text = writing.has_text(cx);
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		let blocked = state.busy_send || loading_files || state.view.ready().is_none_or(|v| v.running.is_some() || v.newer);
		let can_send = !blocked && (has_text || has_files || state.pointed.is_some());
		Self {
			page: page.clone(),
			teacher,
			view: state.view.clone(),
			pointing: state.pointing,
			point_error: state.point_error.clone(),
			pointed: state.pointed.clone(),
			rules_open: state.rules_open,
			viewing_version: state.viewing_version,
			inline_zoom: state.inline_zoom,
			action_error: state.action_error.clone(),
			can_send,
			busy_send: state.busy_send,
			writing: state.writing.clone(),
			pages_png: state.pages_png.clone(),
			page_errors: state.page_errors.clone(),
			chat_pictures: state.chat_pictures.clone(),
			teacher_texts: state.teacher_texts.clone(),
			chat_scroll: state.chat_scroll.clone(),
			rules_scroll: state.rules_scroll.clone(),
		}
	}
}

impl CheatSheetPage {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let writing = cx.new(|cx| WritingBox::new(window, cx));
		let _writing = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => cx.notify(),
			BoxEvent::Enter => page.submit_box(cx),
		});
		Self {
			app,
			deadline_id: None,
			view: Read::Waiting { since: Instant::now() },
			canvas: SheetCamera::new(),
			pointing: false,
			point_error: None,
			pointed: None,
			rules_open: false,
			viewing_version: None,
			inline_zoom: None,
			writing,
			action_error: None,
			busy_send: false,
			printing: false,
			pages_png: HashMap::new(),
			page_errors: HashMap::new(),
			pages_order: Vec::new(),
			page_tasks: HashMap::new(),
			chat_pictures: HashMap::new(),
			picture_tasks: HashMap::new(),
			teacher_texts: HashMap::new(),
			approvals: ApprovalUi::new(),
			chat_scroll: ScrollHandle::new(),
			rules_scroll: ScrollHandle::new(),
			_events: Task::ready(()),
			_load: Task::ready(()),
			_action: Task::ready(()),
			_point: Task::ready(()),
			_writing,
		}
	}

	/// Header metadata read by `Frame::head` (`<deadline or space> › Cheat sheet`, Show in Finder, Print).
	pub(crate) fn head_info(&self) -> (SharedString, SharedString, bool, bool) {
		let id = self.deadline_id.clone().unwrap_or_default();
		let is_space = space_id_from_sheet_key(&id).is_some();
		match &self.view {
			Read::Ready(view) => {
				let name = if is_space {
					if view.space_name.is_empty() { SharedString::from("Progress") } else { view.space_name.clone() }
				} else if view.deadline_name.is_empty() {
					SharedString::from("Deadline")
				} else {
					view.deadline_name.clone()
				};
				(id, name, view.current().is_some(), self.printing)
			}
			_ => (id, SharedString::from(if is_space { "Progress" } else { "Deadline" }), false, false),
		}
	}

	/// Opens `deadline_id` in Cheat Sheet Studio, resetting cached pages when switching deadlines.
	pub(crate) fn open_deadline(&mut self, deadline_id: SharedString, cx: &mut Context<Self>) {
		if self.deadline_id.as_ref() == Some(&deadline_id) && self.app.is_none() {
			return;
		}
		if self.deadline_id.as_ref() != Some(&deadline_id) {
			self.deadline_id = Some(deadline_id.clone());
			self.canvas = SheetCamera::new();
			self.pointing = false;
			self.point_error = None;
			self.pointed = None;
			self.viewing_version = None;
			self.inline_zoom = None;
			self.action_error = None;
			self.busy_send = false;
			self.printing = false;
			self.pages_png.clear();
			self.page_errors.clear();
			self.pages_order.clear();
			self.page_tasks.clear();
			self.chat_pictures.clear();
			self.picture_tasks.clear();
			self.teacher_texts.clear();
			self.approvals.reset();
			self.writing.update(cx, |box_, cx| box_.clear(cx));
		}
		if self.app.is_some() {
			self.view = Read::Waiting { since: Instant::now() };
			self.watch_events(deadline_id.clone(), cx);
			self.reload(cx);
		}
		self.sync_writing_box(cx);
		cx.notify();
	}

	/// Detaches event listeners, cancels in-flight renders, and releases live page caches when
	/// navigating away from Cheat Sheet Studio.
	pub(crate) fn leave_sheet(&mut self) {
		self._events = Task::ready(());
		self._load = Task::ready(());
		self._point = Task::ready(());
		self.page_tasks.clear();
		self.picture_tasks.clear();
		if self.app.is_some() {
			self.pages_png.clear();
			self.pages_order.clear();
			self.page_errors.clear();
			self.chat_pictures.clear();
			self.teacher_texts.clear();
		}
		self.pointing = false;
		self.viewing_version = None;
		self.inline_zoom = None;
		self.canvas.drawn = None;
	}

	fn watch_events(&mut self, deadline_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self._events = bridge::on_event(&app.events, &[EventKind::CheatSheetChanged, EventKind::SpacesChanged], cx, move |page, event, cx| {
			if page.deadline_id.as_ref() != Some(&deadline_id) {
				return;
			}
			if event.kind == EventKind::CheatSheetChanged
				&& let Some(changed_id) = event.payload["deadlineId"].as_str()
				&& changed_id != deadline_id.as_ref()
			{
				return;
			}
			page.reload(cx);
		});
	}

	/// Reloads `SheetStudioView` from `gs_services` off the UI thread.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(deadline_id)) = (self.app.clone(), self.deadline_id.clone()) else { return };
		let id = deadline_id.to_string();
		self._load = bridge::run(
			cx,
			"cheat-sheet-view",
			async move { load_studio(&app, &id).await },
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&deadline_id) {
					return;
				}
				match result {
					Ok(Ok(view)) => page.apply_view(view, cx),
					Ok(Err(why)) | Err(why) => {
						eprintln!("[cheat-sheet] load failed for {deadline_id}: {why}");
						page.view = Read::Failed(why);
						cx.notify();
					}
				}
			},
		);
	}

	fn apply_view(&mut self, view: SheetStudioView, cx: &mut Context<Self>) {
		let live_ids: Vec<SharedString> = view.approvals.iter().map(|a| a.id.clone()).collect();
		self.approvals.prune(&live_ids);
		self.fold_rules_when_the_turn_moves(&view);
		let prev_len = self.view.ready().map_or(0, |v| v.versions.len());
		if view.versions.len() > prev_len {
			self.viewing_version = None;
		}
		self.sync_teacher_texts(&view, cx);
		self.view = Read::Ready(view);
		self.sync_writing_box(cx);
		self.ensure_pages_rendered(cx);
		self.ensure_chat_pictures_loaded(cx);
		self.scroll_chat_to_end(cx);
		cx.notify();
	}

	/// What the teacher's turn shows next (a send starting, a new question, a failure, a new version)
	/// is never hidden behind open rules, which in a short panel take the thread's room.
	fn fold_rules_when_the_turn_moves(&mut self, next: &SheetStudioView) {
		let Some(old) = self.view.ready() else { return };
		let asked = next.approvals.iter().any(|a| !old.approvals.iter().any(|seen| seen.id == a.id));
		let started = next.running.is_some() && next.running != old.running;
		let failed = next.error.is_some() && next.error != old.error;
		let made = next.versions.len() > old.versions.len();
		if asked || started || failed || made {
			self.rules_open = false;
		}
	}

	fn scroll_chat_to_end(&self, cx: &mut Context<Self>) {
		self.chat_scroll.scroll_to_bottom();
		let scroll = self.chat_scroll.clone();
		cx.defer(move |_| scroll.scroll_to_bottom());
	}

	pub(super) fn sync_writing_box(&self, cx: &mut Context<Self>) {
		let made = self.view.ready().is_some_and(|v| !v.versions.is_empty());
		let placeholder = SharedString::from(sheet_box_placeholder(made));
		self.writing.update(cx, |box_, cx| box_.set_state(placeholder, false, true, cx));
	}

	fn sync_teacher_texts(&mut self, view: &SheetStudioView, cx: &mut Context<Self>) {
		let live: HashSet<SharedString> = view
			.messages
			.iter()
			.filter_map(|m| match m {
				SheetMessageRecord::Agent { id, .. } => Some(id.clone()),
				SheetMessageRecord::You { .. } => None,
			})
			.collect();
		self.teacher_texts.retain(|id, _| live.contains(id));
		for msg in &view.messages {
			if let SheetMessageRecord::Agent { id, text, .. } = msg
				&& !self.teacher_texts.contains_key(id)
			{
				let body = text.to_string();
				let entity = cx.new(|cx| TeacherText::new(&body, None, cx));
				self.teacher_texts.insert(id.clone(), entity);
			}
		}
	}

	/// Clears any render failure for `(version_n, page_num)` and triggers a fresh render.
	pub(crate) fn retry_page_render(&mut self, version_n: usize, page_num: usize, cx: &mut Context<Self>) {
		self.page_errors.remove(&(version_n, page_num));
		self.ensure_pages_rendered(cx);
		cx.notify();
	}

	/// Renders up to `MAX_RENDERED_PAGES` pages prioritizing the newest versions so the working
	/// set never evicts and re-renders itself, at twice a page's width at 100% for Retina sharpness.
	pub(super) fn ensure_pages_rendered(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(view)) = (self.app.clone(), self.view.ready()) else { return };
		let (space_id, deadline_id) = (view.space_id.to_string(), view.deadline_id.to_string());
		let pages = planned_sheet_pages(&view.versions);
		let wanted: HashSet<(usize, usize)> = pages.iter().map(|&(n, p, _)| (n, p)).collect();
		self.page_tasks.retain(|key, _| wanted.contains(key));
		for (n, page_num, width) in pages {
			let key = (n, page_num);
			if self.pages_png.contains_key(&key) || self.page_errors.contains_key(&key) || self.page_tasks.contains_key(&key) {
				continue;
			}
			let (app, sp, dl, expected_dl) = (app.clone(), space_id.clone(), deadline_id.clone(), deadline_id.clone());
			let task = bridge::run(
				cx,
				"cheat-sheet-render-page",
				async move { render_sheet_png(&app, &sp, &dl, n, page_num, None, width).await },
				move |page, result, cx| {
					page.page_tasks.remove(&key);
					if page.deadline_id.as_deref() != Some(expected_dl.as_str()) {
						return;
					}
					match result {
						Ok(Ok(png)) => {
							page.page_errors.remove(&key);
							page.cache_page_png(key, png);
							cx.notify();
						}
						Ok(Err(why)) | Err(why) => {
							eprintln!("[cheat-sheet] could not render v{n} page {page_num}: {why}");
							page.page_errors.insert(key, SharedString::from(why));
							cx.notify();
						}
					}
				},
			);
			self.page_tasks.insert(key, task);
		}
	}

	fn cache_page_png(&mut self, key: (usize, usize), png: Arc<[u8]>) {
		if !self.pages_png.contains_key(&key) {
			while self.pages_order.len() >= MAX_RENDERED_PAGES {
				let oldest = self.pages_order.remove(0);
				self.pages_png.remove(&oldest);
			}
			self.pages_order.push(key);
		}
		self.pages_png.insert(key, png);
	}

	fn ensure_chat_pictures_loaded(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(view)) = (self.app.clone(), self.view.ready()) else { return };
		let (space_id, deadline_id) = (view.space_id.to_string(), view.deadline_id.to_string());
		let files: Vec<SharedString> = view
			.messages
			.iter()
			.flat_map(|m| match m {
				SheetMessageRecord::You { files, .. } => files.iter().filter(|f| !f.is_pdf).filter_map(|f| f.file.clone()).collect::<Vec<_>>(),
				SheetMessageRecord::Agent { .. } => Vec::new(),
			})
			.collect();
		let wanted: HashSet<SharedString> = files.iter().cloned().collect();
		self.picture_tasks.retain(|file, _| wanted.contains(file));
		for file in files {
			if self.chat_pictures.contains_key(&file) || self.picture_tasks.contains_key(&file) {
				continue;
			}
			let (app, sp, dl, expected_dl, name, done_file) = (app.clone(), space_id.clone(), deadline_id.clone(), deadline_id.clone(), file.to_string(), file.clone());
			let task = bridge::read(
				cx,
				"cheat-sheet-picture",
				move || load_chat_picture(&app, &sp, &dl, &name),
				move |page, result, cx| {
					page.picture_tasks.remove(&done_file);
					if page.deadline_id.as_deref() != Some(expected_dl.as_str()) {
						return;
					}
					match result {
						Ok(Some(bytes)) => {
							page.chat_pictures.insert(done_file, bytes);
							cx.notify();
						}
						Ok(None) => {}
						Err(why) => eprintln!("[cheat-sheet] could not read picture {done_file}: {why}"),
					}
				},
			);
			self.picture_tasks.insert(file, task);
		}
	}

	pub(crate) fn toggle_rules(&mut self, cx: &mut Context<Self>) {
		self.rules_open = !self.rules_open;
		cx.notify();
	}

	/// The version currently displayed in the inline sheet view (falls back to newest).
	pub(crate) fn active_version(&self) -> Option<&SheetVersionRecord> {
		let view = self.view.ready()?;
		self.viewing_version.and_then(|n| view.version(n)).or_else(|| view.current())
	}

	/// Steps to an older (`-1`) or newer (`+1`) kept version in the inline sheet view.
	pub(crate) fn step_version(&mut self, delta: isize, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready() else { return };
		if view.versions.len() <= 1 {
			return;
		}
		let current_n = self.viewing_version.or_else(|| view.current().map(|v| v.n));
		let idx = current_n.and_then(|n| view.versions.iter().position(|v| v.n == n)).unwrap_or(view.versions.len() - 1);
		let next_idx = idx.saturating_add_signed(delta).min(view.versions.len() - 1);
		if let Some(next) = view.versions.get(next_idx) {
			let n = next.n;
			self.viewing_version = Some(n);
			self.show_version(n, cx);
		}
	}

	/// Steps inline zoom out (`-1`) or in (`+1`) from the current effective zoom.
	pub(crate) fn step_inline_zoom(&mut self, dir: i8, base_fit: f32, cx: &mut Context<Self>) {
		let current = self.inline_zoom.unwrap_or(base_fit);
		let next = crate::derive::sheet_canvas::zoom_step(current, dir).clamp(0.25, 2.0);
		self.inline_zoom = Some(next);
		cx.notify();
	}

	/// Resets inline zoom to fit the sheet width cleanly.
	pub(crate) fn fit_inline_zoom(&mut self, cx: &mut Context<Self>) {
		self.inline_zoom = None;
		cx.notify();
	}

	pub(crate) fn toggle_pointing(&mut self, cx: &mut Context<Self>) {
		self.pointing = !self.pointing;
		self.canvas.drawn = None;
		self.point_error = None;
		cx.notify();
	}

	pub(crate) fn cancel_pointing(&mut self, cx: &mut Context<Self>) {
		if self.pointing || self.canvas.drawn.is_some() {
			self.pointing = false;
			self.canvas.drawn = None;
			self.point_error = None;
			cx.notify();
		}
	}

	pub(crate) fn clear_pointed(&mut self, cx: &mut Context<Self>) {
		if self.pointed.take().is_some() {
			cx.notify();
		}
	}

	/// Test-only helper: seeds Cheat Sheet Studio with a fixed view, page PNGs, and optional pointed region.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		view: SheetStudioView,
		pages: HashMap<(usize, usize), Arc<[u8]>>,
		pointed: Option<PointedRegion>,
		cx: &mut Context<Self>,
	) {
		self.deadline_id = Some(view.deadline_id.clone());
		self.pages_png = pages;
		self.pointed = pointed;
		self.pointing = false;
		self.viewing_version = None;
		self.inline_zoom = None;
		self.canvas.drawn = None;
		self.point_error = None;
		self.action_error = None;
		self.busy_send = false;
		self.fold_rules_when_the_turn_moves(&view);
		let prev_len = self.view.ready().map_or(0, |v| v.versions.len());
		if view.versions.len() > prev_len {
			self.viewing_version = None;
		}
		self.sync_teacher_texts(&view, cx);
		self.view = Read::Ready(view);
		self.sync_writing_box(cx);
		self.scroll_chat_to_end(cx);
		cx.notify();
	}
}

/// Prioritizes the newest versions first and caps the render list to `MAX_RENDERED_PAGES` so
/// `cache_page_png` never evicts pages that `ensure_pages_rendered` would immediately queue again.
fn planned_sheet_pages(versions: &[SheetVersionRecord]) -> Vec<(usize, usize, u32)> {
	versions
		.iter()
		.rev()
		.flat_map(|v| v.pages.iter().enumerate().map(move |(at, size)| (v.n, at + 1, (size.width_pt * PX_PER_PT * 2.).round().clamp(480., 1800.) as u32)))
		.take(MAX_RENDERED_PAGES)
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::derive::cheat_sheet::SheetPageSize;

	#[test]
	fn planned_sheet_pages_caps_at_limit_newest_first() {
		let versions: Vec<SheetVersionRecord> = (1..=25)
			.map(|n| SheetVersionRecord {
				n,
				prompt: SharedString::default(),
				at: SharedString::default(),
				pages: vec![SheetPageSize { width_pt: 612., height_pt: 792. }; 2],
				from_folder: false,
			})
			.collect();
		let planned = planned_sheet_pages(&versions);
		assert_eq!(planned.len(), MAX_RENDERED_PAGES);
		assert_eq!(planned[0].0, 25);
		assert_eq!(planned[0].1, 1);
		assert_eq!(planned.last().map(|p| p.0), Some(6));
	}
}
