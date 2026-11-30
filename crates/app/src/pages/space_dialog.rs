//! State and service calls for the Add space and Edit space dialogs (`space-dialog.tsx`),
//! owned by `Frame` while open or leaving.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_json::{Json, Obj};

use crate::bridge;
use crate::derive::space_dialog::{
	SignatureKind, SpaceFields, SpaceSignatureDraft, add_rule, changed_fields, has_unsaved_create, has_unsaved_edit, saved_rule_times, validate_signature, validate_space_name,
};
use crate::frame::Frame;
use crate::kit::dialog::Open;
use crate::kit::notice::NoticeSpec;
use crate::kit::popup::OnAction;
use crate::pages::Place;
use crate::records::spaces::Space;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SpaceDialogMode {
	Create,
	Edit { space_id: SharedString },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpaceDialogAsk {
	Discard,
	Delete,
}

pub(crate) struct SpaceDialogState {
	frame: WeakEntity<Frame>,
	app: Option<Arc<gs_services::App>>,
	fallback: Option<Space>,
	pub(crate) open: Open,
	pub(crate) mode: SpaceDialogMode,
	pub(crate) loading: bool,
	pub(crate) load_failed: bool,
	pub(crate) seeded: Option<SpaceFields>,
	pub(crate) name_input: Entity<InputState>,
	pub(crate) desc_input: Entity<TextareaState>,
	pub(crate) sig_kind: SignatureKind,
	pub(crate) sig_input: Entity<InputState>,
	pub(crate) icon: Option<SharedString>,
	/// Stored space color number, 1 to 8.
	pub(crate) color: usize,
	pub(crate) rules: Vec<String>,
	pub(crate) rule_input: Entity<InputState>,
	pub(crate) saved_rules: HashMap<String, String>,
	pub(crate) saving: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) asking: Option<SpaceDialogAsk>,
	pub(crate) scroll: ScrollHandle,
	_load: Task<()>,
	_save: Task<()>,
	_subs: Vec<Subscription>,
}

impl SpaceDialogState {
	pub(crate) fn new(
		frame: WeakEntity<Frame>,
		app: Option<Arc<gs_services::App>>,
		mode: SpaceDialogMode,
		fallback: Option<Space>,
		open: Open,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example MATH 20C, Calculus III"));
		let desc_input = cx.new(|cx| {
			TextareaState::new(window, cx)
				.auto_grow(3, 6)
				.placeholder("Your level, the book or source you follow, what you are working toward (a course's exams, a job interview). The teacher reads this.")
		});
		let sig_input = cx.new(|cx| InputState::new(window, cx).placeholder(SignatureKind::Math.placeholder()));
		let rule_input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a rule"));

		let sub_name = cx.subscribe(&name_input, |state, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				state.error = None;
				cx.notify();
			}
		});
		let sub_desc = cx.subscribe(&desc_input, |state, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				state.error = None;
				cx.notify();
			}
		});
		let sub_sig = cx.subscribe(&sig_input, |state, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				state.error = None;
				cx.notify();
			}
		});
		let sub_rule = cx.subscribe_in(&rule_input, window, |state, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } | InputEvent::Blur => state.commit_rule(window, cx),
			_ => {}
		});

		let is_edit = matches!(mode, SpaceDialogMode::Edit { .. });
		name_input.update(cx, |input, cx| input.focus(window, cx));

		let mut state = Self {
			frame,
			app,
			fallback,
			open,
			mode,
			loading: is_edit,
			load_failed: false,
			seeded: None,
			name_input,
			desc_input,
			sig_kind: SignatureKind::Math,
			sig_input,
			icon: None,
			color: 1,
			rules: Vec::new(),
			rule_input,
			saved_rules: HashMap::new(),
			saving: false,
			error: None,
			asking: None,
			scroll: ScrollHandle::new(),
			_load: Task::ready(()),
			_save: Task::ready(()),
			_subs: vec![sub_name, sub_desc, sub_sig, sub_rule],
		};
		if is_edit {
			state.reload_edit(window, cx);
		}
		state
	}

	/// Loads the full space record and agent-saved rule marks for Edit mode.
	pub(crate) fn reload_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let SpaceDialogMode::Edit { space_id } = &self.mode else { return };
		let space_id = space_id.clone();
		let Some(app) = self.app.clone() else {
			// Fixed-snapshot frame: seed basic fields from the space summary captured on open.
			if let Some(space) = self.fallback.clone() {
				let fields = SpaceFields {
					name: space.name.to_string(),
					description: String::new(),
					signature: None,
					icon: None,
					color: (space.color_index + 1).clamp(1, 8),
					rules: Vec::new(),
				};
				self.apply_seed(fields, HashMap::new(), window, cx);
				return;
			}
			self.loading = false;
			self.load_failed = true;
			cx.notify();
			return;
		};
		self.loading = true;
		self.load_failed = false;
		let id_str = space_id.to_string();
		let win = window.window_handle();
		self._load = bridge::read(
			cx,
			"load-edit-space",
			move || {
				let record = app.stores.spaces.get_space(&id_str);
				let marks = gs_services::app::agent_rules::agent_saved_rules(&app).unwrap_or_else(|why| {
					eprintln!("[space-dialog] couldn't read saved rule times: {why}");
					Vec::new()
				});
				(record, marks)
			},
			move |state, result, cx| match result {
				Ok((Some(record), marks)) => {
					let fields = SpaceFields::from_record(&record);
					let times = saved_rule_times(&marks, space_id.as_ref());
					let entity = cx.entity();
					let _ = win.update(cx, |_, window, cx| {
						entity.update(cx, |s, cx| s.apply_seed(fields, times, window, cx));
					});
				}
				Ok((None, _)) | Err(_) => {
					state.loading = false;
					state.load_failed = true;
					cx.notify();
				}
			},
		);
		cx.notify();
	}

	/// Applies a loaded space snapshot into the dialog inputs (only once per open).
	pub(crate) fn apply_seed(&mut self, fields: SpaceFields, saved_rules: HashMap<String, String>, window: &mut Window, cx: &mut Context<Self>) {
		self.loading = false;
		self.load_failed = false;
		self.saved_rules = saved_rules;
		if self.seeded.is_some() {
			cx.notify();
			return;
		}
		self.name_input.update(cx, |input, cx| input.set_value(fields.name.clone(), window, cx));
		self.desc_input.update(cx, |input, cx| input.set_value(fields.description.clone(), window, cx));
		if let Some(sig) = &fields.signature {
			self.sig_kind = sig.kind;
			self.sig_input.update(cx, |input, cx| {
				input.set_placeholder(sig.kind.placeholder(), window, cx);
				input.set_value(sig.value.clone(), window, cx);
			});
		}
		self.icon = fields.icon.clone().map(SharedString::from);
		self.color = fields.color.clamp(1, 8);
		self.rules = fields.rules.clone();
		self.seeded = Some(fields);
		cx.notify();
	}

	pub(crate) fn current_fields(&self, cx: &App) -> SpaceFields {
		let name = self.name_input.read(cx).value().to_string();
		let description = self.desc_input.read(cx).value().to_string();
		let sig_val = self.sig_input.read(cx).value().to_string();
		let signature = (!sig_val.trim().is_empty()).then_some(SpaceSignatureDraft { kind: self.sig_kind, value: sig_val });
		SpaceFields { name, description, signature, icon: self.icon.as_ref().map(ToString::to_string), color: self.color, rules: self.rules.clone() }
	}

	pub(crate) fn has_unsaved(&self, cx: &App) -> bool {
		match self.mode {
			SpaceDialogMode::Create => has_unsaved_create(&self.name_input.read(cx).value(), &self.desc_input.read(cx).value()),
			SpaceDialogMode::Edit { .. } => self.seeded.as_ref().is_some_and(|seed| has_unsaved_edit(seed, &self.current_fields(cx))),
		}
	}

	/// Close button, Esc, or outside dim press: stays open while saving, backs out of Discard/Delete
	/// questions, prompts "Discard your changes?" when dirty, else closes cleanly.
	pub(crate) fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.saving || self.open.closing() {
			return;
		}
		if self.asking.is_some() {
			self.asking = None;
			cx.notify();
		} else if self.has_unsaved(cx) {
			self.asking = Some(SpaceDialogAsk::Discard);
			cx.notify();
		} else {
			self.close_now(window, cx);
		}
	}

	pub(crate) fn close_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.asking = None;
		self.open.close(window, cx);
		cx.notify();
	}

	pub(crate) fn set_sig_kind(&mut self, kind: SignatureKind, window: &mut Window, cx: &mut Context<Self>) {
		if self.saving || self.sig_kind == kind {
			return;
		}
		self.sig_kind = kind;
		self.sig_input.update(cx, |input, cx| input.set_placeholder(kind.placeholder(), window, cx));
		self.error = None;
		cx.notify();
	}

	pub(crate) fn set_icon(&mut self, icon: SharedString, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.icon = Some(icon);
		self.error = None;
		cx.notify();
	}

	pub(crate) fn set_color(&mut self, color: usize, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.color = color.clamp(1, 8);
		self.error = None;
		cx.notify();
	}

	pub(crate) fn commit_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let draft = self.rule_input.read(cx).value().to_string();
		if draft.trim().is_empty() {
			return;
		}
		if add_rule(&mut self.rules, &draft) {
			self.error = None;
		}
		self.rule_input.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	pub(crate) fn remove_rule(&mut self, rule: &str, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.rules.retain(|existing| existing != rule);
		cx.notify();
	}

	pub(crate) fn ask_delete(&mut self, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.error = None;
		self.asking = Some(SpaceDialogAsk::Delete);
		cx.notify();
	}

	pub(crate) fn cancel_ask(&mut self, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.asking = None;
		cx.notify();
	}

	/// Creates a new space or saves only the changed fields of an edited space.
	pub(crate) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.saving || self.loading || self.load_failed || self.open.closing() {
			return;
		}
		self.commit_rule(window, cx);
		let fields = self.current_fields(cx);
		if let Err(msg) = validate_space_name(&fields.name) {
			self.error = Some(SharedString::from(msg));
			cx.notify();
			return;
		}
		if let Err(msg) = validate_signature(fields.signature.as_ref()) {
			self.error = Some(SharedString::from(msg));
			cx.notify();
			return;
		}
		match self.mode.clone() {
			SpaceDialogMode::Create => self.run_create(fields, window, cx),
			SpaceDialogMode::Edit { space_id } => self.run_edit(space_id, fields, false, window, cx),
		}
	}

	/// Validates and saves any edits before closing the space and navigating Home with an Undo notice.
	pub(crate) fn close_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.saving || self.loading || self.load_failed || self.open.closing() {
			return;
		}
		let SpaceDialogMode::Edit { space_id } = self.mode.clone() else { return };
		self.commit_rule(window, cx);
		let fields = self.current_fields(cx);
		if let Err(msg) = validate_space_name(&fields.name) {
			self.error = Some(SharedString::from(msg));
			cx.notify();
			return;
		}
		if let Err(msg) = validate_signature(fields.signature.as_ref()) {
			self.error = Some(SharedString::from(msg));
			cx.notify();
			return;
		}
		self.run_edit(space_id, fields, true, window, cx);
	}

	fn run_create(&mut self, fields: SpaceFields, window: &mut Window, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.close_now(window, cx);
			return;
		};
		self.saving = true;
		self.error = None;
		let mut init = Obj::new();
		init.insert("name", fields.name.trim());
		if !fields.description.is_empty() {
			init.insert("description", fields.description.as_str());
		}
		let win = window.window_handle();
		self._save = bridge::read(
			cx,
			"create-space",
			move || app.stores.spaces.create_space(&Json::Obj(init)),
			move |state, result, cx| {
				state.saving = false;
				match result.and_then(|saved| saved) {
					Ok(space) => {
						let new_id = SharedString::from(space["id"].str_or_empty().to_owned());
						let entity = cx.entity();
						let _ = win.update(cx, |_, window, cx| entity.update(cx, |s, cx| s.close_now(window, cx)));
						if !new_id.is_empty()
							&& let Some(frame) = state.frame.upgrade()
						{
							cx.defer(move |cx| frame.update(cx, |frame, cx| frame.open_when_space_ready(new_id, cx)));
						}
					}
					Err(why) => {
						eprintln!("[space-dialog] couldn't create space: {why}");
						state.error = Some(SharedString::from(why));
						cx.notify();
					}
				}
			},
		);
		cx.notify();
	}

	fn run_edit(&mut self, space_id: SharedString, fields: SpaceFields, also_close: bool, window: &mut Window, cx: &mut Context<Self>) {
		let Some(seed) = self.seeded.clone() else { return };
		let mut patch = changed_fields(&seed, &fields);
		if also_close {
			patch.insert("closed", true);
		}
		if patch.is_empty() {
			self.close_now(window, cx);
			return;
		}
		let Some(app) = self.app.clone() else {
			self.close_now(window, cx);
			return;
		};
		self.saving = true;
		self.error = None;
		let (id_str, space_name, color_idx) = (space_id.to_string(), SharedString::from(fields.name.trim().to_owned()), fields.color.saturating_sub(1));
		let win = window.window_handle();
		self._save = bridge::read(
			cx,
			"update-space",
			move || gs_services::spaces::update_space(&app, &id_str, &Json::Obj(patch)).map(|_| ()).map_err(|f| f.error),
			move |state, result, cx| {
				state.saving = false;
				match result.and_then(|saved| saved) {
					Ok(()) => {
						let entity = cx.entity();
						let _ = win.update(cx, |_, window, cx| entity.update(cx, |s, cx| s.close_now(window, cx)));
						if also_close {
							notify_space_closed(&state.frame, space_id, space_name, color_idx, cx);
						}
					}
					Err(why) => {
						eprintln!("[space-dialog] couldn't update space {space_id}: {why}");
						state.error = Some(SharedString::from(why));
						cx.notify();
					}
				}
			},
		);
		cx.notify();
	}

	/// Permanently deletes the edited space, forgets its lesson drafts, and returns Home.
	pub(crate) fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.saving || self.open.closing() {
			return;
		}
		let SpaceDialogMode::Edit { space_id } = self.mode.clone() else { return };
		let Some(app) = self.app.clone() else {
			self.close_now(window, cx);
			return;
		};
		self.saving = true;
		self.error = None;
		let id_str = space_id.to_string();
		let win = window.window_handle();
		self._save = bridge::run(
			cx,
			"delete-space",
			async move { gs_services::spaces::delete_space(&app, &id_str).await.map_err(|f| f.error) },
			move |state, result, cx| {
				state.saving = false;
				match result.and_then(|saved| saved) {
					Ok(lesson_ids) => {
						let entity = cx.entity();
						let _ = win.update(cx, |_, window, cx| entity.update(cx, |s, cx| s.close_now(window, cx)));
						notify_space_deleted(&state.frame, space_id, lesson_ids, cx);
					}
					Err(why) => {
						eprintln!("[space-dialog] couldn't delete space {space_id}: {why}");
						state.error = Some(SharedString::from(why));
						state.asking = None;
						cx.notify();
					}
				}
			},
		);
		cx.notify();
	}

	/// Seeds Edit space with rich test data in headless Mac layout tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn seed_fixture(&mut self, fields: SpaceFields, saved_rules: HashMap<String, String>, window: &mut Window, cx: &mut Context<Self>) {
		self.seeded = None;
		self.apply_seed(fields, saved_rules, window, cx);
	}
}

fn notify_space_closed(frame: &WeakEntity<Frame>, space_id: SharedString, space_name: SharedString, color_idx: usize, cx: &mut Context<SpaceDialogState>) {
	let Some(frame) = frame.upgrade() else { return };
	cx.defer(move |cx| {
		frame.update(cx, |frame, cx| {
			if frame.place().space() == Some(&space_id) {
				frame.go(Place::Home, cx);
			}
			let reopen_frame = cx.entity();
			let reopen_id = space_id.clone();
			let undo: OnAction = Rc::new(move |_, cx| {
				reopen_frame.update(cx, |frame, cx| frame.reopen_space(reopen_id.clone(), cx));
			});
			frame.notify_notice(NoticeSpec { space_color: Some(color_idx), words: format!("Closed {space_name}.").into(), error: false, undo: Some(undo) }, cx);
		});
	});
}

fn notify_space_deleted(frame: &WeakEntity<Frame>, space_id: SharedString, lesson_ids: Vec<String>, cx: &mut Context<SpaceDialogState>) {
	let Some(frame) = frame.upgrade() else { return };
	cx.defer(move |cx| {
		frame.update(cx, |frame, cx| {
			frame.drop_lesson_drafts(&lesson_ids, cx);
			if frame.place().space() == Some(&space_id) {
				frame.go(Place::Home, cx);
			}
		});
	});
}
