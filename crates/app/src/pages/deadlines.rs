//! State and service actions for the Space Deadlines tab (`Place::Space { page: SpacePage::Deadlines }`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;
use gs_json::json;

use crate::bridge;
use crate::frame::Frame;
use crate::kit::deadlines::model::{ComingRow, DeadlineSeed, coming_rows, deadline_lists, update_deadlines_line};
use crate::kit::notice::NoticeSpec;
use crate::pages::deadline_dialog_state::{DeadlineDialogInit, DeadlineDialogState};
use crate::records::Read;
use crate::records::deadlines_page::{SpaceDeadlinesData, answer_gap_now, read_space_deadlines, update_deadline_now};

const DEADLINE_EVENTS: &[EventKind] = &[
	EventKind::SpacesChanged,
	EventKind::FilesAdded,
	EventKind::FilesRemoved,
	EventKind::CheatSheetChanged,
	EventKind::RecordChanged,
];

/// Cached row index into `SpaceDeadlinesData::deadlines` or `SpaceDeadlinesData::gaps`.
#[derive(Clone, Copy)]
pub(crate) enum ComingIndex {
	Deadline(usize),
	Gap(usize),
}

/// Cached sorted indices for the Deadlines tab's Coming up and Done or past sections.
pub(crate) struct DeadlinesOrder {
	pub(crate) coming: Vec<ComingIndex>,
	pub(crate) past: Vec<usize>,
}

struct DeadlinesOrderCache {
	version: u64,
	bucket: i64,
	order: Rc<DeadlinesOrder>,
}

pub(crate) struct DeadlinesPage {
	app: Option<Arc<gs_services::App>>,
	frame: WeakEntity<Frame>,
	pub(crate) space_id: Option<SharedString>,
	active: bool,
	pub(crate) record: Read<Rc<SpaceDeadlinesData>>,
	data_version: u64,
	order_cache: RefCell<Option<DeadlinesOrderCache>>,
	pub(crate) dialog: Option<Entity<DeadlineDialogState>>,
	pub(crate) scroll: ScrollHandle,
	_dialog_sub: Option<Subscription>,
	pub(crate) gap_busy: Option<SharedString>,
	pub(crate) gap_errors: HashMap<SharedString, SharedString>,
	pub(crate) done_busy: Option<SharedString>,
	_events: Task<()>,
	_read: Task<()>,
	_mutate: Task<()>,
	_done_task: Task<()>,
}

impl DeadlinesPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, cx: &mut Context<Self>) -> Self {
		let events = app
			.as_ref()
			.map(|app| {
				bridge::on_event(&app.events, DEADLINE_EVENTS, cx, |page, _, cx| {
					if page.active {
						page.reload(cx);
					}
				})
			})
			.unwrap_or_else(|| Task::ready(()));
		Self {
			app,
			frame,
			space_id: None,
			active: false,
			record: Read::Waiting { since: cx.background_executor().now() },
			data_version: 0,
			order_cache: RefCell::new(None),
			dialog: None,
			scroll: ScrollHandle::new(),
			_dialog_sub: None,
			gap_busy: None,
			gap_errors: HashMap::new(),
			done_busy: None,
			_events: events,
			_read: Task::ready(()),
			_mutate: Task::ready(()),
			_done_task: Task::ready(()),
		}
	}

	pub(crate) fn open_space(&mut self, space_id: &SharedString, cx: &mut Context<Self>) {
		let same = self.space_id.as_ref() == Some(space_id);
		let was_active = self.active;
		self.active = true;
		if same {
			if !was_active && self.app.is_some() {
				self.reload(cx);
			}
			return;
		}
		self.space_id = Some(space_id.clone());
		self.dialog = None;
		self._dialog_sub = None;
		self.gap_busy = None;
		self.gap_errors.clear();
		self.done_busy = None;
		if self.app.is_some() {
			self.record = Read::Waiting { since: cx.background_executor().now() };
			self.data_version = self.data_version.wrapping_add(1);
			self.reload(cx);
		}
		cx.notify();
	}

	/// Stops background reloads and closes any open deadline dialog when leaving the tab.
	pub(crate) fn leave(&mut self) {
		self.active = false;
		self.dialog = None;
		self._dialog_sub = None;
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		self._read = bridge::read(cx, "space-deadlines", move || read_space_deadlines(&app, &space), move |page, result, cx| {
			if page.space_id.as_ref() != Some(&space_id) {
				return;
			}
			match result.and_then(|r| r) {
				Ok(data) => page.record = Read::Ready(Rc::new(data)),
				Err(why) => {
					eprintln!("[deadlines] couldn't read space deadlines for {space_id}: {why}");
					page.record = Read::Failed(why);
				}
			}
			page.data_version = page.data_version.wrapping_add(1);
			cx.notify();
		});
	}

	pub(crate) fn open_add(&mut self, seed: Option<DeadlineSeed>, window: &mut Window, cx: &mut Context<Self>) {
		let Some(data) = self.record.ready() else { return };
		let this = cx.weak_entity();
		let on_saved = Rc::new({
			let this = this.clone();
			move |cx: &mut gpui_kit::App| {
				let _ = this.update(cx, |page, cx| page.reload(cx));
			}
		});
		let init = DeadlineDialogInit {
			app: self.app.clone(),
			space_id: data.space_id.clone(),
			saved: None,
			seed,
			files: data.files.clone(),
			on_saved: on_saved.clone(),
			on_removed: on_saved,
		};
		let entity = cx.new(|cx| DeadlineDialogState::new(init, window, cx));
		self._dialog_sub = Some(cx.observe(&entity, |_, _, cx| cx.notify()));
		self.dialog = Some(entity);
		cx.notify();
	}

	pub(crate) fn answer_gap(&mut self, key: SharedString, cx: &mut Context<Self>) {
		if self.gap_busy.is_some() {
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else {
			if let Read::Ready(data) = &mut self.record {
				Rc::make_mut(data).gaps.retain(|g| g.key != key.as_ref());
				self.data_version = self.data_version.wrapping_add(1);
				cx.notify();
			}
			return;
		};
		self.gap_busy = Some(key.clone());
		self.gap_errors.remove(&key);
		cx.notify();
		let (space, gap_key) = (space_id.to_string(), key.to_string());
		self._mutate = bridge::read(cx, "answer-deadline-gap", move || answer_gap_now(&app, &space, &gap_key), move |page, result, cx| {
			if page.space_id.as_ref() != Some(&space_id) {
				return;
			}
			page.gap_busy = None;
			match result.and_then(|r| r) {
				Ok(()) => page.reload(cx),
				Err(why) => {
					page.gap_errors.insert(key, why.into());
				}
			}
			cx.notify();
		});
	}

	pub(crate) fn ask_update(&mut self, space_name: &str, cx: &mut Context<Self>) {
		let line = update_deadlines_line(space_name);
		let _ = self.frame.update(cx, |frame, cx| frame.ask_teacher(line.into(), cx));
	}

	pub(crate) fn toggle_done(&mut self, deadline_id: SharedString, done: bool, cx: &mut Context<Self>) {
		if self.done_busy.is_some() {
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else {
			if let Read::Ready(data) = &mut self.record
				&& let Some(dl) = Rc::make_mut(data).deadlines.iter_mut().find(|d| d.id == deadline_id)
			{
				dl.done = done;
				self.data_version = self.data_version.wrapping_add(1);
				cx.notify();
			}
			return;
		};
		self.done_busy = Some(deadline_id.clone());
		cx.notify();
		let (space, id) = (space_id.to_string(), deadline_id.to_string());
		let patch = json!({ "done": done });
		self._done_task = bridge::read(cx, "toggle-deadline-done", move || update_deadline_now(&app, &space, &id, &patch).map(|_| ()), move |page, result, cx| {
			if page.space_id.as_ref() != Some(&space_id) {
				return;
			}
			page.done_busy = None;
			match result {
				Ok(Ok(())) => {
					if done {
						let _ = page.frame.update(cx, |frame, _| frame.play_done());
					}
					page.reload(cx);
				}
				Ok(Err(err)) => {
					eprintln!("[deadlines] couldn't toggle done on {deadline_id}: {}", err.message);
					let _ = page.frame.update(cx, |frame, cx| {
						frame.notify_notice(NoticeSpec { space_color: None, words: err.message.into(), error: true, undo: None }, cx);
					});
				}
				Err(why) => {
					eprintln!("[deadlines] toggle done task failed for {deadline_id}: {why}");
					let _ = page.frame.update(cx, |frame, cx| {
						frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't save that. Try again.".into(), error: true, undo: None }, cx);
					});
				}
			}
			cx.notify();
		});
	}

	/// Cached sorted Coming-up and Past indices, recomputed only when data changes or the minute ticks.
	pub(crate) fn cached_order(&self, data: &SpaceDeadlinesData, now_ms: i64) -> Rc<DeadlinesOrder> {
		let bucket = now_ms / 60_000;
		let mut cache = self.order_cache.borrow_mut();
		if let Some(hit) = cache.as_ref()
			&& hit.version == self.data_version
			&& hit.bucket == bucket
		{
			return Rc::clone(&hit.order);
		}
		let (coming, past_refs) = deadline_lists(&data.deadlines, now_ms);
		let rows = coming_rows(&coming, &data.gaps);
		let coming_idx = rows
			.into_iter()
			.filter_map(|row| match row {
				ComingRow::Deadline(d) => data.deadlines.iter().position(|x| std::ptr::eq(x, d)).map(ComingIndex::Deadline),
				ComingRow::Gap(g) => data.gaps.iter().position(|x| std::ptr::eq(x, g)).map(ComingIndex::Gap),
			})
			.collect();
		let past_idx = past_refs
			.into_iter()
			.filter_map(|d| data.deadlines.iter().position(|x| std::ptr::eq(x, d)))
			.collect();
		let order = Rc::new(DeadlinesOrder { coming: coming_idx, past: past_idx });
		*cache = Some(DeadlinesOrderCache { version: self.data_version, bucket, order: Rc::clone(&order) });
		order
	}

	/// Seeds deterministic Deadlines-tab state for Mac headless layout checks and screenshots.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(&mut self, space_id: SharedString, data: SpaceDeadlinesData, cx: &mut Context<Self>) {
		self.space_id = Some(space_id);
		self.record = Read::Ready(Rc::new(data));
		self.data_version = self.data_version.wrapping_add(1);
		self.dialog = None;
		self._dialog_sub = None;
		self.gap_busy = None;
		self.gap_errors.clear();
		self.done_busy = None;
		cx.notify();
	}
}
