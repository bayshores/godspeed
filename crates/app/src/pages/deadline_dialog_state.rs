//! Shared GPUI entity state for the Add / Edit deadline dialog, reused by both `Frame`
//! (opened from Home or Space) and `DeadlineDetailPage` (Deadline detail).

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{HourCycle, TimeFieldEvent, TimeFieldState, TimePrecision};
use gpui_kit::component::date_picker::{DatePickerEvent, DatePickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Context, Entity, SharedString, Subscription, Task, Window};
use jiff::civil::Time;

use crate::later::update_later;
use crate::bridge;
use crate::kit::date::{format_date, format_time, parse_date, parse_time};
use crate::kit::deadlines::model::{
	DeadlineDraft, DeadlineSeed, add_body_json, draft_changed, draft_from, draft_from_seed, draft_problem, kind_takes_mocks, toggle_file_id, update_body_json,
};
use crate::kit::dialog;
use crate::records::deadlines_page::{SpaceDeadlineRecord, add_deadline_now, count_deadline_mocks, remove_deadline_now, update_deadline_now};
use crate::records::files::SpaceFile;

/// Inline confirmation question in the dialog footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogAsk {
	Discard,
	Remove,
}

type VoidAppCb = Rc<dyn Fn(&mut App)>;

/// Opening configuration for the Add / Edit deadline dialog.
pub(crate) struct DeadlineDialogInit {
	pub(crate) app: Option<Arc<gs_services::App>>,
	pub(crate) space_id: SharedString,
	pub(crate) space_color: Option<usize>,
	pub(crate) saved: Option<SpaceDeadlineRecord>,
	pub(crate) seed: Option<DeadlineSeed>,
	pub(crate) files: Vec<SpaceFile>,
	pub(crate) on_saved: VoidAppCb,
	pub(crate) on_removed: VoidAppCb,
}

/// Live state of an open Add / Edit deadline modal.
pub(crate) struct DeadlineDialogState {
	app: Option<Arc<gs_services::App>>,
	pub(crate) space_id: SharedString,
	pub(crate) space_color: Option<usize>,
	pub(crate) saved: Option<SpaceDeadlineRecord>,
	pub(crate) seed_data: Option<DeadlineSeed>,
	pub(crate) seed_draft: DeadlineDraft,
	pub(crate) draft: DeadlineDraft,
	pub(crate) files: Vec<SpaceFile>,
	pub(crate) name_input: Entity<InputState>,
	pub(crate) filter_input: Entity<InputState>,
	pub(crate) filter_query: String,
	pub(crate) date_picker: Entity<DatePickerState>,
	pub(crate) time_state: Entity<TimeFieldState>,
	pub(crate) time_enabled: bool,
	pub(crate) open: Option<dialog::Open>,
	pub(crate) asking: Option<DialogAsk>,
	pub(crate) mock_count: usize,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	on_saved: VoidAppCb,
	on_removed: VoidAppCb,
	_mutate: Task<()>,
	_subs: Vec<Subscription>,
}

impl DeadlineDialogState {
	pub(crate) fn new(init: DeadlineDialogInit, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let seed_draft = match (&init.saved, &init.seed) {
			(Some(saved), _) => draft_from(saved),
			(None, Some(seed)) => draft_from_seed(seed),
			(None, None) => DeadlineDraft::default(),
		};
		let draft = seed_draft.clone();
		let initial_name = draft.name.clone();
		let initial_date = parse_date(&draft.date);
		let initial_time = parse_time(&draft.time);
		let time_enabled = initial_time.is_some();
		let placeholder = crate::kit::deadlines::model::name_placeholder(&draft.kind);

		let name_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(initial_name));
		let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
		let date_picker = cx.new(|cx| {
			let mut state = DatePickerState::new(window, cx);
			if let Some(d) = initial_date {
				state.set_date(d, window, cx);
			}
			state
		});
		let time_state = cx.new(|cx| {
			let mut state = TimeFieldState::new(window, cx).precision(TimePrecision::Minute).hour_cycle(HourCycle::H23);
			if let Some(t) = initial_time {
				state.set_time(t, window, cx);
			}
			state
		});

		let back = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let open = dialog::Open::new(back, window, cx);
		if init.saved.is_none() {
			name_input.update(cx, |input, cx| input.focus(window, cx));
		}

		let sub_name = cx.subscribe_in(&name_input, window, |this, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				this.draft.name = input.read(cx).value().to_string();
				this.error = None;
				cx.notify();
			}
		});
		let sub_filter = cx.subscribe_in(&filter_input, window, |this, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				this.filter_query = input.read(cx).value().to_string();
				cx.notify();
			}
		});
		let sub_date = cx.subscribe(&date_picker, |this, _, event: &DatePickerEvent, cx| {
			let DatePickerEvent::Change(value) = event;
			if let Some(d) = value.start() {
				this.draft.date = format_date(d.into());
			} else {
				this.draft.date.clear();
			}
			this.error = None;
			cx.notify();
		});
		let sub_time = cx.subscribe(&time_state, |this, _, event: &TimeFieldEvent, cx| {
			let TimeFieldEvent::Change(time) = event;
			this.time_enabled = true;
			this.draft.time = format_time(*time, TimePrecision::Minute, HourCycle::H23);
			this.error = None;
			cx.notify();
		});

		Self {
			app: init.app,
			space_id: init.space_id,
			space_color: init.space_color,
			saved: init.saved,
			seed_data: init.seed,
			seed_draft,
			draft,
			files: init.files,
			name_input,
			filter_input,
			filter_query: String::new(),
			date_picker,
			time_state,
			time_enabled,
			open: Some(open),
			asking: None,
			mock_count: 0,
			busy: false,
			error: None,
			on_saved: init.on_saved,
			on_removed: init.on_removed,
			_mutate: Task::ready(()),
			_subs: vec![sub_name, sub_filter, sub_date, sub_time],
		}
	}

	pub(crate) fn unsaved(&self) -> bool {
		draft_changed(self.saved.as_ref(), &self.draft, &self.seed_draft)
	}

	pub(crate) fn set_kind(&mut self, kind: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy || self.draft.kind == kind {
			return;
		}
		self.draft.kind = kind.clone();
		let placeholder = crate::kit::deadlines::model::name_placeholder(&kind);
		self.name_input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
		self.error = None;
		cx.notify();
	}

	pub(crate) fn toggle_time(&mut self, enable: bool, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.time_enabled = enable;
		if enable {
			let default_time = parse_time(&self.draft.time).unwrap_or_else(|| Time::constant(23, 59, 0, 0));
			self.time_state.update(cx, |state, cx| state.set_time(default_time, window, cx));
			self.draft.time = format_time(default_time, TimePrecision::Minute, HourCycle::H23);
		} else {
			self.draft.time.clear();
		}
		self.error = None;
		cx.notify();
	}

	pub(crate) fn toggle_file(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let order: Vec<SharedString> = self.files.iter().map(|f| f.id.clone()).collect();
		self.draft.file_ids = toggle_file_id(&self.draft.file_ids, &file_id, &order);
		cx.notify();
	}

	pub(crate) fn toggle_done(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.draft.done = !self.draft.done;
		cx.notify();
	}

	pub(crate) fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		if self.asking.is_some() {
			self.asking = None;
			cx.notify();
		} else if self.unsaved() {
			self.asking = Some(DialogAsk::Discard);
			cx.notify();
		} else {
			if let Some(open) = &mut self.open {
				open.close(window, cx);
			}
			cx.notify();
		}
	}

	pub(crate) fn force_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.asking = None;
		if let Some(open) = &mut self.open {
			open.close(window, cx);
		}
		cx.notify();
	}

	pub(crate) fn ask_remove(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.asking = Some(DialogAsk::Remove);
		self.mock_count = 0;
		if let (Some(app), Some(saved)) = (self.app.clone(), self.saved.as_ref())
			&& kind_takes_mocks(&saved.kind)
		{
			let (space, deadline_id) = (self.space_id.to_string(), saved.id.to_string());
			self._mutate = bridge::read(cx, "count-deadline-mocks", move || count_deadline_mocks(&app, &space, &deadline_id), |this, result, cx| {
				if let Ok(count) = result {
					this.mock_count = count;
					cx.notify();
				}
			});
		}
		cx.notify();
	}

	pub(crate) fn cancel_ask(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.asking = None;
		cx.notify();
	}

	pub(crate) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		if let Some(problem) = draft_problem(&self.draft) {
			self.error = Some(problem.into());
			cx.notify();
			return;
		}
		if self.saved.is_some() && !self.unsaved() {
			if let Some(open) = &mut self.open {
				open.close(window, cx);
			}
			cx.notify();
			return;
		}
		let Some(app) = self.app.clone() else {
			if let Some(open) = &mut self.open {
				open.close(window, cx);
			}
			(self.on_saved)(cx);
			cx.notify();
			return;
		};
		let space = self.space_id.to_string();
		let window_handle = window.window_handle();
		let saved = self.saved.clone();
		let payload = match &saved {
			Some(s) => update_body_json(s, &self.draft),
			None => add_body_json(&self.draft, self.seed_data.as_ref()),
		};
		self.busy = true;
		self.error = None;
		cx.notify();
		self._mutate = bridge::read(
			cx,
			"save-deadline",
			move || match &saved {
				Some(s) => update_deadline_now(&app, &space, &s.id, &payload).map(|_| ()),
				None => add_deadline_now(&app, &space, &payload).map(|_| ()),
			},
			move |this, result, cx| {
				this.busy = false;
				match result {
					Ok(Ok(())) => {
						defer_close_dialog(window_handle, cx.entity(), cx);
						let cb = this.on_saved.clone();
						cb(cx);
					}
					Ok(Err(err)) => {
						let msg = if let Some(saved) = this.saved.as_ref().filter(|_| err.is_not_found()) {
							format!("{} was removed while you were editing it, so your changes weren't saved.", saved.name)
						} else {
							err.message
						};
						this.error = Some(msg.into());
					}
					Err(why) => this.error = Some(why.into()),
				}
				cx.notify();
			},
		);
	}

	pub(crate) fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(saved) = self.saved.clone() else { return };
		let Some(app) = self.app.clone() else {
			if let Some(open) = &mut self.open {
				open.close(window, cx);
			}
			(self.on_removed)(cx);
			cx.notify();
			return;
		};
		let (space, deadline_id) = (self.space_id.to_string(), saved.id.to_string());
		let window_handle = window.window_handle();
		self.busy = true;
		self.error = None;
		cx.notify();
		self._mutate = bridge::read(cx, "remove-deadline", move || remove_deadline_now(&app, &space, &deadline_id), move |this, result, cx| {
			this.busy = false;
			match result {
				Ok(Ok(_)) => {
					defer_close_dialog(window_handle, cx.entity(), cx);
					let cb = this.on_removed.clone();
					cb(cx);
				}
				Ok(Err(err)) if err.is_not_found() => {
					defer_close_dialog(window_handle, cx.entity(), cx);
					let cb = this.on_removed.clone();
					cb(cx);
				}
				Ok(Err(err)) => {
					this.asking = None;
					this.error = Some(err.message.into());
				}
				Err(why) => {
					this.asking = None;
					this.error = Some(why.into());
				}
			}
			cx.notify();
		});
	}
}

fn defer_close_dialog(window: AnyWindowHandle, entity: Entity<DeadlineDialogState>, cx: &mut App) {
	update_later(window, entity, cx, |dialog, window, cx| {
		if let Some(open) = &mut dialog.open {
			open.close(window, cx);
		}
		cx.notify();
	});
}
