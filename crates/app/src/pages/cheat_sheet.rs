//! Cheat Sheet Studio page state (`/space/deadline/:id/cheat-sheet`): loads `SheetStudioView`
//! through `records::cheat_sheet`, subscribes to `EventKind::CheatSheetChanged` and
//! `EventKind::SpacesChanged`, caches natively rendered PDF page PNGs and `TeacherText` entities,
//! manages version selection, zoom, interactive region pointing, and owns the `WritingBox`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, AppContext as _, Bounds, Context, Entity, Pixels, ScrollHandle, SharedString, Subscription, Task, Window};
use gs_base::events::EventKind;

use super::lesson_approvals::ApprovalUi;
use crate::bridge;
use crate::derive::cheat_sheet::{PointedRegion, SheetRegion, clamp_region, page_caption, sheet_box_placeholder, zoom_step};
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::cheat_sheet::{SheetMessageRecord, SheetStudioView, load_chat_picture, load_studio, render_sheet_png};
use crate::records::feed::Feed;
use crate::writing::{BoxEvent, WritingBox};

/// Maximum cached rendered PDF page PNGs held on `CheatSheetPage` at once.
const MAX_RENDERED_PAGES: usize = 24;

/// Active pointer drag box on a specific version page while Point-at-the-sheet is on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ActiveDrag {
	pub(crate) version: usize,
	pub(crate) page: usize,
	pub(crate) start: (f32, f32),
	pub(crate) end: (f32, f32),
	pub(crate) page_size: (f32, f32),
}

/// Live state for Cheat Sheet Studio.
pub(crate) struct CheatSheetPage {
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(crate) deadline_id: Option<SharedString>,
	pub(crate) view: Read<SheetStudioView>,
	/// Which version number `n` is currently focused on the canvas (`None` => newest).
	pub(crate) shown_version: Option<usize>,
	pub(crate) zoom: f32,
	pub(crate) pointing: bool,
	pub(crate) drag: Option<ActiveDrag>,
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
	/// Bounds of each rendered PDF page `(version, page_1based)` updated during prepaint for drag pointing.
	pub(crate) page_bounds: HashMap<(usize, usize), Bounds<Pixels>>,
	pub(crate) approvals: ApprovalUi,
	pub(crate) canvas_scroll: ScrollHandle,
	pub(crate) chat_scroll: ScrollHandle,
	pub(super) _events: Task<()>,
	pub(super) _load: Task<()>,
	pub(super) _action: Task<()>,
	pub(super) _point: Task<()>,
	pub(super) _writing: Subscription,
}

/// Snapshot model passed to Quiet's `look::quiet::cheat_sheet` composer.
pub(crate) struct CheatSheetModel {
	pub(crate) page: Entity<CheatSheetPage>,
	pub(crate) teacher: SharedString,
	pub(crate) view: Read<SheetStudioView>,
	pub(crate) shown_version: Option<usize>,
	pub(crate) zoom: f32,
	pub(crate) pointing: bool,
	pub(crate) drag: Option<ActiveDrag>,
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
	pub(crate) canvas_scroll: ScrollHandle,
	pub(crate) chat_scroll: ScrollHandle,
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
			shown_version: state.shown_version,
			zoom: state.zoom,
			pointing: state.pointing,
			drag: state.drag,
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
			canvas_scroll: state.canvas_scroll.clone(),
			chat_scroll: state.chat_scroll.clone(),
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
			shown_version: None,
			zoom: 1.0,
			pointing: false,
			drag: None,
			point_error: None,
			pointed: None,
			rules_open: true,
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
			page_bounds: HashMap::new(),
			approvals: ApprovalUi::new(),
			canvas_scroll: ScrollHandle::new(),
			chat_scroll: ScrollHandle::new(),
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
			self.shown_version = None;
			self.zoom = 1.0;
			self.pointing = false;
			self.drag = None;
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
			self.page_bounds.clear();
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
		self.drag = None;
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
		let prev_newest = self.view.ready().and_then(|v| v.current()).map(|v| v.n);
		let next_newest = view.current().map(|v| v.n);
		if next_newest != prev_newest || self.shown_version.is_some_and(|n| view.version(n).is_none()) {
			self.shown_version = next_newest;
		}
		let live_ids: Vec<SharedString> = view.approvals.iter().map(|a| a.id.clone()).collect();
		self.approvals.prune(&live_ids);
		self.sync_teacher_texts(&view, cx);
		self.view = Read::Ready(view);
		self.sync_writing_box(cx);
		self.ensure_pages_rendered(cx);
		self.ensure_chat_pictures_loaded(cx);
		self.scroll_chat_to_end(cx);
		cx.notify();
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

	/// Renders every page of the active version via `gs_services::cheat_sheets::render_sheet_page`.
	pub(super) fn ensure_pages_rendered(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(view)) = (self.app.clone(), self.view.ready()) else { return };
		let Some(ver) = self.active_version_in(view) else { return };
		let (space_id, deadline_id, n, count) = (view.space_id.to_string(), view.deadline_id.to_string(), ver.n, ver.pages.len());
		let width = (960.0 * self.zoom).round().clamp(480.0, 1920.0) as u32;
		for page_num in 1..=count {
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

	pub(crate) fn active_version_in<'a>(&self, view: &'a SheetStudioView) -> Option<&'a crate::records::cheat_sheet::SheetVersionRecord> {
		self.shown_version.and_then(|n| view.version(n)).or_else(|| view.current())
	}

	/// Switches the canvas to version `n` (from version pills or `"Made version N · Show"`).
	pub(crate) fn show_version(&mut self, n: usize, cx: &mut Context<Self>) {
		if self.view.ready().is_some_and(|v| v.version(n).is_some()) {
			self.shown_version = Some(n);
			self.ensure_pages_rendered(cx);
			cx.notify();
		}
	}

	pub(crate) fn zoom_by(&mut self, dir: i8, cx: &mut Context<Self>) {
		self.zoom = zoom_step(self.zoom, dir);
		cx.notify();
	}

	pub(crate) fn zoom_reset(&mut self, cx: &mut Context<Self>) {
		self.zoom = 1.0;
		cx.notify();
	}

	pub(crate) fn toggle_rules(&mut self, cx: &mut Context<Self>) {
		self.rules_open = !self.rules_open;
		cx.notify();
	}

	pub(crate) fn toggle_pointing(&mut self, cx: &mut Context<Self>) {
		self.pointing = !self.pointing;
		self.drag = None;
		self.point_error = None;
		cx.notify();
	}

	pub(crate) fn cancel_pointing(&mut self, cx: &mut Context<Self>) {
		if self.pointing || self.drag.is_some() {
			self.pointing = false;
			self.drag = None;
			self.point_error = None;
			cx.notify();
		}
	}

	pub(crate) fn clear_pointed(&mut self, cx: &mut Context<Self>) {
		if self.pointed.take().is_some() {
			cx.notify();
		}
	}

	/// Records a rendered PDF page's window bounds during prepaint so drag-to-point maps window
	/// pointer positions into local page fractions.
	pub(crate) fn record_page_bounds(&mut self, version: usize, page: usize, bounds: Bounds<Pixels>) {
		self.page_bounds.insert((version, page), bounds);
	}

	pub(crate) fn start_point_drag(&mut self, version: usize, page: usize, window_pos: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
		if !self.pointing {
			return;
		}
		let Some(bounds) = self.page_bounds.get(&(version, page)).copied() else { return };
		let local = (f32::from(window_pos.x - bounds.origin.x), f32::from(window_pos.y - bounds.origin.y));
		let page_size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
		self.point_error = None;
		self.drag = Some(ActiveDrag { version, page, start: local, end: local, page_size });
		cx.notify();
	}

	pub(crate) fn move_point_drag(&mut self, window_pos: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
		let Some(mut drag) = self.drag else { return };
		let Some(bounds) = self.page_bounds.get(&(drag.version, drag.page)).copied() else { return };
		drag.end = (f32::from(window_pos.x - bounds.origin.x), f32::from(window_pos.y - bounds.origin.y));
		self.drag = Some(drag);
		cx.notify();
	}

	pub(crate) fn finish_point_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(drag) = self.drag.take() else { return };
		let Some((x, y, w, h)) = clamp_region(drag.start, drag.end, drag.page_size) else {
			self.point_error = Some(SharedString::from("Drag a larger box on the page."));
			cx.notify();
			return;
		};
		let region = SheetRegion { n: drag.version, page: drag.page, x, y, w, h };
		let Some(view) = self.view.ready() else { return };
		let pages = view.pages_of(drag.version);
		let caption = page_caption(drag.page.saturating_sub(1), pages);
		let file_name = SharedString::from(format!("Version {}, {caption}.png", drag.version));
		let Some(app) = self.app.clone() else {
			let png = self.pages_png.get(&(drag.version, drag.page)).cloned().unwrap_or_else(|| Arc::from(&[][..]));
			self.pointed = Some(PointedRegion { region, png, file_name });
			self.pointing = false;
			self.writing.update(cx, |box_, cx| box_.focus(window, cx));
			cx.notify();
			return;
		};
		let (sp, dl, expected_dl) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone());
		let crop = [f64::from(x), f64::from(y), f64::from((x + w).min(1.0)), f64::from((y + h).min(1.0))];
		let win = window.window_handle();
		self._point = bridge::run(
			cx,
			"cheat-sheet-point-crop",
			async move { render_sheet_png(&app, &sp, &dl, drag.version, drag.page, Some(crop), 1400).await },
			move |page, result, cx| {
				if page.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				match result {
					Ok(Ok(png)) => {
						page.pointed = Some(PointedRegion { region, png, file_name });
						page.pointing = false;
						page.point_error = None;
						let writing = page.writing.clone();
						let _ = win.update(cx, |_, window, cx| writing.update(cx, |box_, cx| box_.focus(window, cx)));
						cx.notify();
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[cheat-sheet] could not crop pointed region: {why}");
						page.point_error = Some(SharedString::from("Couldn't draw that part. Try again."));
						cx.notify();
					}
				}
			},
		);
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
		self.shown_version = view.current().map(|v| v.n);
		self.pages_png = pages;
		self.pointed = pointed;
		self.pointing = false;
		self.drag = None;
		self.point_error = None;
		self.action_error = None;
		self.busy_send = false;
		self.sync_teacher_texts(&view, cx);
		self.view = Read::Ready(view);
		self.sync_writing_box(cx);
		self.scroll_chat_to_end(cx);
		cx.notify();
	}
}
