//! Cheat Sheet Studio page state (`/space/deadline/:id/cheat-sheet`): loads `SheetStudioView`
//! through `records::cheat_sheet`, subscribes to `EventKind::CheatSheetChanged` and
//! `EventKind::SpacesChanged`, caches natively rendered PDF page PNGs and `TeacherText` entities,
//! keeps the canvas's camera and pointing (`cheat_sheet_canvas`), and owns the `WritingBox`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, Window};
use gs_base::events::EventKind;

use super::lesson_approvals::ApprovalUi;
use crate::bridge;
use super::cheat_sheet_canvas::SheetCamera;
use crate::derive::cheat_sheet::{PointedRegion, sheet_box_placeholder};
use crate::derive::sheet_canvas::PX_PER_PT;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::cheat_sheet::{SheetMessageRecord, SheetStudioView, load_chat_picture, load_studio, render_sheet_png};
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
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) action_error: Option<SharedString>,
	pub(crate) busy_send: bool,
	pub(crate) printing: bool,
	pub(crate) pages_png: HashMap<(usize, usize), Arc<[u8]>>,
	pub(crate) page_errors: HashMap<(usize, usize), SharedString>,
	pub(super) pages_order: Vec<(usize, usize)>,
	pub(super) pages_loading: HashSet<(usize, usize)>,
	pub(crate) chat_pictures: HashMap<SharedString, Arc<[u8]>>,
	pub(super) pictures_loading: HashSet<SharedString>,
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
		let has_text = !state.writing.read(cx).text(cx).trim().is_empty();
		let has_files = state.writing.read(cx).has_files();
		let blocked = state.busy_send || state.view.ready().is_none_or(|v| v.running.is_some() || v.newer);
		let can_send = !blocked && (has_text || has_files || state.pointed.is_some());
		Self {
			page: page.clone(),
			teacher,
			view: state.view.clone(),
			pointing: state.pointing,
			point_error: state.point_error.clone(),
			pointed: state.pointed.clone(),
			rules_open: state.rules_open,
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
			writing,
			action_error: None,
			busy_send: false,
			printing: false,
			pages_png: HashMap::new(),
			page_errors: HashMap::new(),
			pages_order: Vec::new(),
			pages_loading: HashSet::new(),
			chat_pictures: HashMap::new(),
			pictures_loading: HashSet::new(),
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

	/// Header metadata read by `Frame::head` (`<deadline> › Cheat sheet`, Show in Finder, Print).
	pub(crate) fn head_info(&self) -> (SharedString, SharedString, bool, bool) {
		let id = self.deadline_id.clone().unwrap_or_default();
		match &self.view {
			Read::Ready(view) => {
				let name = if view.deadline_name.is_empty() { SharedString::from("Deadline") } else { view.deadline_name.clone() };
				(id, name, view.current().is_some(), self.printing)
			}
			_ => (id, SharedString::from("Deadline"), false, false),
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
			self.action_error = None;
			self.busy_send = false;
			self.printing = false;
			self.pages_png.clear();
			self.page_errors.clear();
			self.pages_order.clear();
			self.pages_loading.clear();
			self.chat_pictures.clear();
			self.pictures_loading.clear();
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

	/// Detaches event listeners and background tasks when navigating away from Cheat Sheet Studio.
	pub(crate) fn leave_sheet(&mut self) {
		self._events = Task::ready(());
		self._load = Task::ready(());
		self._point = Task::ready(());
		self.pointing = false;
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

	/// Renders every page of every kept version via `gs_services::cheat_sheets::render_sheet_page`,
	/// twice a page's width at 100% so it stays sharp there on a Retina screen.
	pub(super) fn ensure_pages_rendered(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(view)) = (self.app.clone(), self.view.ready()) else { return };
		let (space_id, deadline_id) = (view.space_id.to_string(), view.deadline_id.to_string());
		let pages: Vec<(usize, usize, u32)> = view
			.versions
			.iter()
			.flat_map(|v| v.pages.iter().enumerate().map(move |(at, size)| (v.n, at + 1, (size.width_pt * PX_PER_PT * 2.).round().clamp(480., 1800.) as u32)))
			.collect();
		for (n, page_num, width) in pages {
			let key = (n, page_num);
			if self.pages_png.contains_key(&key) || self.page_errors.contains_key(&key) || !self.pages_loading.insert(key) {
				continue;
			}
			let (app, sp, dl, expected_dl) = (app.clone(), space_id.clone(), deadline_id.clone(), deadline_id.clone());
			bridge::run(
				cx,
				"cheat-sheet-render-page",
				async move { render_sheet_png(&app, &sp, &dl, n, page_num, None, width).await },
				move |page, result, cx| {
					if page.deadline_id.as_deref() != Some(expected_dl.as_str()) {
						return;
					}
					page.pages_loading.remove(&key);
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
			)
			.detach();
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
		for file in files {
			if self.chat_pictures.contains_key(&file) || !self.pictures_loading.insert(file.clone()) {
				continue;
			}
			let (app, sp, dl, expected_dl, name) = (app.clone(), space_id.clone(), deadline_id.clone(), deadline_id.clone(), file.to_string());
			bridge::read(
				cx,
				"cheat-sheet-picture",
				move || load_chat_picture(&app, &sp, &dl, &name),
				move |page, result, cx| {
					if page.deadline_id.as_deref() != Some(expected_dl.as_str()) {
						return;
					}
					page.pictures_loading.remove(&file);
					match result {
						Ok(Some(bytes)) => {
							page.chat_pictures.insert(file, bytes);
							cx.notify();
						}
						Ok(None) => {}
						Err(why) => eprintln!("[cheat-sheet] could not read picture {file}: {why}"),
					}
				},
			)
			.detach();
		}
	}

	pub(crate) fn toggle_rules(&mut self, cx: &mut Context<Self>) {
		self.rules_open = !self.rules_open;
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
		self.canvas.drawn = None;
		self.point_error = None;
		self.action_error = None;
		self.busy_send = false;
		self.fold_rules_when_the_turn_moves(&view);
		self.sync_teacher_texts(&view, cx);
		self.view = Read::Ready(view);
		self.sync_writing_box(cx);
		self.scroll_chat_to_end(cx);
		cx.notify();
	}
}
