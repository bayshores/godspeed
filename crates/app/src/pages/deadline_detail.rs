//! State and service actions for the Deadline detail page (`Place::Deadline(id)`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_json::{Json, json};

use crate::bridge;
use crate::frame::{Frame, keep_later};
use crate::kit::deadlines::material::{DeadlineMaterial, deadline_material};
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE, clamp_step};
use crate::pages::deadline_dialog_state::{DeadlineDialogInit, DeadlineDialogState};
use crate::pages::Place;
use crate::records::Read;
use crate::records::deadlines_page::{
	DeadlineDetailData, create_mock_now, delete_mock_now, read_deadline_detail, request_deadline_now, update_deadline_now,
};
use crate::records::files_ops::{reveal_or_open_path, space_file_place};
use crate::view_state::deadline_edit_key;

const DETAIL_EVENTS: &[EventKind] = &[
	EventKind::SpacesChanged,
	EventKind::FilesAdded,
	EventKind::FilesRemoved,
	EventKind::RecordChanged,
	EventKind::DeadlineRequestChanged,
	EventKind::MocksChanged,
	EventKind::GraphChanged,
	EventKind::ProposalsChanged,
];

pub(crate) struct DeadlineDetailPage {
	app: Option<Arc<gs_services::App>>,
	frame: WeakEntity<Frame>,
	pub(crate) deadline_id: Option<SharedString>,
	active: bool,
	pub(crate) record: Read<Option<Rc<DeadlineDetailData>>>,
	/// The space of every deadline this page has read, by the deadline's id. It outlasts the record,
	/// which a read after the space was deleted finds gone, and the visit, as Back and Forward ask
	/// for the space of a deadline before they stop at it.
	spaces: HashMap<SharedString, SharedString>,
	data_version: u64,
	material_cache: RefCell<Option<(u64, Rc<DeadlineMaterial>)>>,
	pub(crate) show_left_out: bool,
	pub(crate) saving: bool,
	pub(crate) save_error: Option<SharedString>,
	pub(crate) request_busy: bool,
	pub(crate) ask_error: Option<(RequestKind, SharedString)>,
	pub(crate) mock_box_open: bool,
	pub(crate) mock_questions: i64,
	pub(crate) mock_limited: bool,
	pub(crate) mock_minutes: i64,
	pub(crate) mock_busy: bool,
	pub(crate) mock_error: Option<SharedString>,
	pub(crate) removing_mock: Option<SharedString>,
	pub(crate) dialog: Option<Entity<DeadlineDialogState>>,
	_dialog_sub: Option<Subscription>,
	_events: Task<()>,
	_read: Task<()>,
	_mutate: Task<()>,
	_request_task: Task<()>,
	_mock_task: Task<()>,
}

impl DeadlineDetailPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, cx: &mut Context<Self>) -> Self {
		let events = app
			.as_ref()
			.map(|app| {
				bridge::on_event(&app.events, DETAIL_EVENTS, cx, |page: &mut Self, event, cx| {
					// A request that the space's check refused can be made again.
					if event.payload["checkEnded"] == Json::Bool(true) && page.ask_error.take().is_some() {
						cx.notify();
					}
					page.reload_shown(cx);
				})
			})
			.unwrap_or_else(|| Task::ready(()));
		Self {
			app,
			frame,
			deadline_id: None,
			active: false,
			record: Read::Waiting { since: cx.background_executor().now() },
			spaces: HashMap::new(),
			data_version: 0,
			material_cache: RefCell::new(None),
			show_left_out: false,
			saving: false,
			save_error: None,
			request_busy: false,
			ask_error: None,
			mock_box_open: false,
			mock_questions: QUESTIONS_RANGE.start,
			mock_limited: false,
			mock_minutes: MINUTES_RANGE.start,
			mock_busy: false,
			mock_error: None,
			removing_mock: None,
			dialog: None,
			_dialog_sub: None,
			_events: events,
			_read: Task::ready(()),
			_mutate: Task::ready(()),
			_request_task: Task::ready(()),
			_mock_task: Task::ready(()),
		}
	}

	pub(crate) fn open_deadline(&mut self, deadline_id: &SharedString, cx: &mut Context<Self>) {
		let same = self.deadline_id.as_ref() == Some(deadline_id);
		let was_active = self.active;
		self.active = true;
		if same {
			if !was_active && self.app.is_some() {
				self.reload(cx);
			}
			return;
		}
		self.deadline_id = Some(deadline_id.clone());
		self.show_left_out = false;
		self.saving = false;
		self.save_error = None;
		self.request_busy = false;
		self.ask_error = None;
		self.mock_box_open = false;
		self.mock_busy = false;
		self.mock_error = None;
		self.removing_mock = None;
		self.dialog = None;
		self._dialog_sub = None;
		if self.app.is_some() {
			self.record = Read::Waiting { since: cx.background_executor().now() };
			self.data_version = self.data_version.wrapping_add(1);
			self.reload(cx);
		}
		cx.notify();
	}

	/// Stops background reloads and closes any open deadline dialog when leaving detail view. What
	/// failed on this visit goes with it, so a later visit starts clean.
	pub(crate) fn leave_detail(&mut self) {
		self.active = false;
		self.save_error = None;
		self.ask_error = None;
		self.mock_error = None;
		self.dialog = None;
		self._dialog_sub = None;
		self._read = Task::ready(());
	}

	/// Reads the deadline again while its page is the one shown.
	pub(crate) fn reload_shown(&mut self, cx: &mut Context<Self>) {
		if self.active {
			self.reload(cx);
		}
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(deadline_id)) = (self.app.clone(), self.deadline_id.clone()) else { return };
		let id = deadline_id.to_string();
		self._read = bridge::read(cx, "deadline-detail", move || read_deadline_detail(&app, &id), move |page, result, cx| {
			if page.deadline_id.as_ref() != Some(&deadline_id) {
				return;
			}
			match result.and_then(|r| r) {
				Ok(data) => {
					if let Some(data) = &data {
						page.spaces.insert(deadline_id.clone(), data.space_id.clone());
					}
					page.record = Read::Ready(data.map(Rc::new));
				}
				Err(why) => {
					eprintln!("[deadlines] couldn't read deadline {deadline_id}: {why}");
					page.record = Read::Failed(why);
				}
			}
			page.data_version = page.data_version.wrapping_add(1);
			cx.notify();
		});
	}

	pub(crate) fn detail(&self) -> Option<&DeadlineDetailData> {
		self.record.ready().and_then(|opt| opt.as_deref())
	}

	/// The space the deadline `id` is in, once this page has read it.
	pub(crate) fn space_of(&self, id: &SharedString) -> Option<&SharedString> {
		self.spaces.get(id)
	}

	/// Cached "What's on it" material grouping, recomputed only when the deadline record changes.
	pub(crate) fn cached_material(&self, detail: &DeadlineDetailData) -> Rc<DeadlineMaterial> {
		let mut cache = self.material_cache.borrow_mut();
		if let Some((ver, mat)) = cache.as_ref()
			&& *ver == self.data_version
		{
			return Rc::clone(mat);
		}
		let mat = Rc::new(deadline_material(&detail.files, &detail.deadline, &detail.all_deadlines));
		*cache = Some((self.data_version, Rc::clone(&mat)));
		mat
	}

	pub(crate) fn toggle_left_out(&mut self, cx: &mut Context<Self>) {
		self.show_left_out = !self.show_left_out;
		cx.notify();
	}

	/// Adds the files to the deadline, or leaves them out of it. Only the pressed files are sent: the
	/// lists on screen may be older than the saved ones.
	pub(crate) fn save_files(&mut self, file_ids: Vec<SharedString>, add: bool, cx: &mut Context<Self>) {
		if file_ids.is_empty() {
			return;
		}
		let ids: Vec<&str> = file_ids.iter().map(SharedString::as_ref).collect();
		let patch = if add { json!({ "addFileIds": ids }) } else { json!({ "addLeftOutIds": ids }) };
		self.save_patch(patch, cx);
	}

	pub(crate) fn set_assignment_file(&mut self, file_id: Option<SharedString>, cx: &mut Context<Self>) {
		let patch = match file_id {
			Some(id) => json!({ "assignmentFileId": id.as_ref() }),
			None => json!({ "assignmentFileId": null }),
		};
		self.save_patch(patch, cx);
	}

	pub(crate) fn open_assignment_file(&mut self, cx: &mut Context<Self>) {
		let Some(detail) = self.detail() else { return };
		let Some(file_id) = detail.deadline.assignment_file_id.as_deref() else { return };
		let Some((path, _)) = self.app.as_ref().and_then(|app| space_file_place(app, &detail.space_id, file_id)) else {
			self.save_error = Some("Can't find that assignment file on your computer.".into());
			cx.notify();
			return;
		};
		self.save_error = reveal_or_open_path(&path, false).err().map(SharedString::from);
		cx.notify();
	}

	pub(crate) fn toggle_done(&mut self, done: bool, cx: &mut Context<Self>) {
		if self.app.is_none() {
			if let Read::Ready(Some(d)) = &mut self.record {
				let d = Rc::make_mut(d);
				d.deadline.done = done;
				d.progress.done = done;
				self.data_version = self.data_version.wrapping_add(1);
			}
			cx.notify();
			return;
		}
		self.save_patch_with_sound(json!({ "done": done }), done, cx);
	}

	fn save_patch(&mut self, patch: Json, cx: &mut Context<Self>) {
		self.save_patch_with_sound(patch, false, cx);
	}

	fn save_patch_with_sound(&mut self, patch: Json, play_done_on_ok: bool, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		let Some(detail) = self.detail() else { return };
		let (space_id, deadline_id) = (detail.space_id.to_string(), detail.deadline.id.to_string());
		let expected = detail.deadline.id.clone();
		let Some(app) = self.app.clone() else { return };
		self.saving = true;
		self.save_error = None;
		cx.notify();
		self._mutate = bridge::read(cx, "patch-deadline", move || update_deadline_now(&app, &space_id, &deadline_id, &patch).map(|_| ()), move |page, result, cx| {
			if page.deadline_id.as_ref() != Some(&expected) {
				return;
			}
			page.saving = false;
			match result {
				Ok(Ok(())) => {
					if play_done_on_ok {
						let _ = page.frame.update(cx, |frame, _| frame.play_done());
					}
					page.reload(cx);
				}
				Ok(Err(err)) => {
					eprintln!("[deadlines] couldn't save deadline patch: {}", err.message);
					page.save_error = Some("Couldn't save that. Try again.".into());
				}
				Err(why) => {
					eprintln!("[deadlines] deadline patch task failed: {why}");
					page.save_error = Some("Couldn't save that. Try again.".into());
				}
			}
			cx.notify();
		});
	}

	pub(crate) fn request(&mut self, kind: RequestKind, cx: &mut Context<Self>) {
		let Some(detail) = self.detail() else { return };
		if self.request_busy || detail.request.running.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let (space_id, deadline_id) = (detail.space_id.to_string(), detail.deadline.id.to_string());
		let expected = detail.deadline.id.clone();
		self.request_busy = true;
		self.ask_error = None;
		cx.notify();
		self._request_task = bridge::read(cx, "request-deadline", move || request_deadline_now(&app, &space_id, &deadline_id, kind), move |page, result, cx| {
			if page.deadline_id.as_ref() != Some(&expected) {
				return;
			}
			page.request_busy = false;
			match result.and_then(|r| r) {
				Ok(()) => page.reload(cx),
				Err(why) => page.ask_error = Some((kind, why.into())),
			}
			cx.notify();
		});
	}

	pub(crate) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(detail) = self.detail() else { return };
		let this = cx.weak_entity();
		let frame = self.frame.clone();
		let space_id = detail.space_id.clone();
		let on_saved = Rc::new(move |cx: &mut gpui_kit::App| {
			let _ = this.update(cx, |page, cx| {
				// The deadline is saved now, so an earlier press that failed is no longer true.
				page.save_error = None;
				page.reload(cx);
				cx.notify();
			});
		});
		// The deadline's mocks go with it. They are noted now, since the page may have reloaded
		// without them once it is removed.
		let edit_key = deadline_edit_key(&space_id, &detail.deadline.id);
		// The frame is gone only once its window has closed.
		let kept = self.frame.read_with(cx, |frame, _| frame.view_state().kept(&edit_key).cloned()).unwrap_or_default();
		let mocks: Rc<[SharedString]> = detail.mocks.iter().map(|mock| mock.id.clone()).collect();
		let on_removed = Rc::new(move |cx: &mut gpui_kit::App| {
			let Some(frame) = frame.upgrade() else { return };
			let (space_id, mocks, edit_key) = (space_id.clone(), mocks.clone(), edit_key.clone());
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| {
					frame.keep(edit_key, None);
					frame.open_space(&space_id, cx);
					frame.forget_removed(|id| mocks.iter().any(|mock| *mock == *id), cx);
				});
			});
		});
		let init = DeadlineDialogInit {
			app: self.app.clone(),
			space_id: detail.space_id.clone(),
			saved: detail.deadline.clone(),
			files: detail.files.clone(),
			kept,
			on_saved,
			on_removed,
		};
		let entity = cx.new(|cx| DeadlineDialogState::new(init, window, cx));
		self._dialog_sub = Some(cx.observe(&entity, |page, dialog, cx| {
			if let (key, None) = dialog.read(cx).unsaved_edit() {
				keep_later(&page.frame, key, None, cx);
			}
			cx.notify();
		}));
		self.dialog = Some(entity);
		cx.notify();
	}

	/// Opens the mock box, when it is not open; its Cancel key, Esc and a second Take a mock close it.
	pub(crate) fn open_mock_box(&mut self, cx: &mut Context<Self>) {
		if !self.mock_box_open {
			self.mock_box_open = true;
			self.mock_error = None;
			cx.notify();
		}
	}

	/// Closes the mock box, and a refusal it says goes with it.
	pub(crate) fn close_mock_box(&mut self, cx: &mut Context<Self>) {
		self.mock_box_open = false;
		self.mock_error = None;
		cx.notify();
	}

	pub(crate) fn step_mock_questions(&mut self, delta: i64, cx: &mut Context<Self>) {
		self.mock_questions = clamp_step(QUESTIONS_RANGE, self.mock_questions + delta);
		cx.notify();
	}

	pub(crate) fn set_mock_limited(&mut self, limited: bool, cx: &mut Context<Self>) {
		self.mock_limited = limited;
		cx.notify();
	}

	pub(crate) fn step_mock_minutes(&mut self, delta: i64, cx: &mut Context<Self>) {
		self.mock_minutes = clamp_step(MINUTES_RANGE, self.mock_minutes + delta);
		cx.notify();
	}

	pub(crate) fn write_mock(&mut self, cx: &mut Context<Self>) {
		if self.mock_busy {
			return;
		}
		let Some(detail) = self.detail() else { return };
		let (space_id, deadline_id) = (detail.space_id.clone(), detail.deadline.id.to_string());
		let expected = detail.deadline.id.clone();
		let (questions, minutes) = (self.mock_questions, self.mock_limited.then_some(self.mock_minutes));
		let Some(app) = self.app.clone() else {
			self.mock_box_open = false;
			cx.notify();
			return;
		};
		self.mock_busy = true;
		self.mock_error = None;
		cx.notify();
		let space = space_id.to_string();
		self._mock_task = bridge::read(cx, "create-mock", move || create_mock_now(&app, &space, &deadline_id, questions, minutes), move |page, result, cx| {
			if page.deadline_id.as_ref() != Some(&expected) {
				return;
			}
			page.mock_busy = false;
			match result.and_then(|r| r) {
				Ok(mock_id) => {
					page.mock_box_open = false;
					if let Some(frame) = page.frame.upgrade() {
						let space = space_id.clone();
						cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(Place::Mock { space, mock: mock_id.into() }, cx)));
					}
				}
				Err(why) => page.mock_error = Some(why.into()),
			}
			cx.notify();
		});
	}

	pub(crate) fn ask_remove_mock(&mut self, mock_id: Option<SharedString>, cx: &mut Context<Self>) {
		self.removing_mock = mock_id;
		cx.notify();
	}

	pub(crate) fn confirm_remove_mock(&mut self, mock_id: SharedString, cx: &mut Context<Self>) {
		if self.mock_busy {
			return;
		}
		let Some(detail) = self.detail() else { return };
		let Some(app) = self.app.clone() else {
			if let Read::Ready(Some(d)) = &mut self.record {
				Rc::make_mut(d).mocks.retain(|m| m.id != mock_id);
				self.data_version = self.data_version.wrapping_add(1);
			}
			self.removing_mock = None;
			cx.notify();
			return;
		};
		let (space, id) = (detail.space_id.to_string(), mock_id.to_string());
		let expected = detail.deadline.id.clone();
		self.mock_busy = true;
		self.mock_error = None;
		cx.notify();
		self._mock_task = bridge::read(cx, "delete-mock", move || delete_mock_now(&app, &space, &id), move |page, result, cx| {
			if page.deadline_id.as_ref() != Some(&expected) {
				return;
			}
			page.mock_busy = false;
			page.removing_mock = None;
			match result.and_then(|r| r) {
				Ok(()) => {
					if let Some(frame) = page.frame.upgrade() {
						cx.defer(move |cx| frame.update(cx, |frame, cx| frame.forget_removed(|id| mock_id == *id, cx)));
					}
					page.reload(cx);
				}
				Err(why) => page.mock_error = Some(why.into()),
			}
			cx.notify();
		});
	}

	/// Seeds deterministic Deadline-detail state for Mac headless layout checks and screenshots.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(&mut self, data: DeadlineDetailData, cx: &mut Context<Self>) {
		self.deadline_id = Some(data.deadline.id.clone());
		self.spaces.insert(data.deadline.id.clone(), data.space_id.clone());
		self.record = Read::Ready(Some(Rc::new(data)));
		self.data_version = self.data_version.wrapping_add(1);
		self.show_left_out = false;
		self.saving = false;
		self.save_error = None;
		self.request_busy = false;
		self.ask_error = None;
		self.mock_box_open = false;
		self.mock_busy = false;
		self.mock_error = None;
		self.removing_mock = None;
		self.dialog = None;
		cx.notify();
	}
}
