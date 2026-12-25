//! State and service calls for the Edit space dialog,
//! owned by `Frame` while open or leaving.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::contracts::space::Replies;
use gs_core::records::teaching_areas::{RULES_MAX, rule_line};
use gs_json::Json;

use crate::later::update_later;
use crate::bridge;
use crate::derive::space_dialog::{
	SignatureKind, SpaceFields, SpaceSignatureDraft, add_rule, changed_fields, has_unsaved_edit, saved_rule_times, validate_signature, validate_space_name,
};
use crate::derive::unsaved::{kept_edit, with_unsaved};
use crate::frame::Frame;
use crate::kit::dialog::Open;
use crate::kit::field::on_left;
use crate::records::spaces::Space;
use crate::view_state::space_edit_key;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpaceDialogAsk {
	Discard,
}

pub(crate) struct SpaceDialogState {
	frame: WeakEntity<Frame>,
	app: Option<Arc<gs_services::App>>,
	fallback: Option<Space>,
	pub(crate) open: Open,
	space_id: SharedString,
	pub(crate) loading: bool,
	pub(crate) load_failed: bool,
	pub(crate) seeded: Option<SpaceFields>,
	/// The edit left unsaved as the window last closed, until the space is read and it can go in.
	pub(crate) kept: Option<Json>,
	pub(crate) name_input: Entity<InputState>,
	pub(crate) desc_input: Entity<TextareaState>,
	pub(crate) sig_kind: SignatureKind,
	pub(crate) sig_input: Entity<InputState>,
	pub(crate) icon: Option<SharedString>,
	pub(crate) rules: Vec<String>,
	pub(crate) rule_input: Entity<InputState>,
	pub(crate) saved_rules: HashMap<String, String>,
	pub(crate) replies: Replies,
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
		space_id: SharedString,
		fallback: Option<Space>,
		open: Open,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example Spanish, Calculus or Guitar"));
		let desc_input = cx.new(|cx| {
			TextareaState::new(window, cx)
				.auto_grow(2, 6)
				.placeholder("Your level, source, and what you are working toward")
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
			InputEvent::PressEnter { .. } => {
				state.commit_rule(window, cx);
			}
			InputEvent::Change => {
				state.error = None;
				cx.notify();
			}
			_ => {}
		});
		let left_rule = on_left(&rule_input, window, cx, |state, window, cx| {
			state.commit_rule(window, cx);
		});

		name_input.update(cx, |input, cx| input.focus(window, cx));

		Self {
			frame,
			app,
			fallback,
			open,
			space_id,
			loading: true,
			load_failed: false,
			seeded: None,
			kept: None,
			name_input,
			desc_input,
			sig_kind: SignatureKind::Math,
			sig_input,
			icon: None,
			rules: Vec::new(),
			rule_input,
			saved_rules: HashMap::new(),
			replies: Replies::Short,
			saving: false,
			error: None,
			asking: None,
			scroll: ScrollHandle::new(),
			_load: Task::ready(()),
			_save: Task::ready(()),
			_subs: vec![sub_name, sub_desc, sub_sig, sub_rule, left_rule],
		}
	}

	/// Loads the full space record and agent-saved rule marks.
	pub(crate) fn reload_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let space_id = self.space_id.clone();
		let Some(app) = self.app.clone() else {
			// Fixed-snapshot frame: seed basic fields from the space summary captured on open.
			if let Some(space) = self.fallback.clone() {
				let fields = SpaceFields {
					name: space.name.to_string(),
					description: String::new(),
					signature: None,
					icon: None,
					rules: Vec::new(),
					replies: Replies::Short,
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
					update_later(win, entity, cx, move |s, window, cx| s.apply_seed(fields, times, window, cx));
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

	/// Applies a loaded space snapshot, with the kept edit on it, into the dialog inputs (only once
	/// per open). One read as the dialog closes is let go, so the kept edit waits for the next opening.
	pub(crate) fn apply_seed(&mut self, fields: SpaceFields, saved_rules: HashMap<String, String>, window: &mut Window, cx: &mut Context<Self>) {
		if self.open.closing() {
			return;
		}
		self.loading = false;
		self.load_failed = false;
		self.saved_rules = saved_rules;
		if self.seeded.is_some() {
			cx.notify();
			return;
		}
		let record = with_unsaved(&fields.to_record(), &self.kept.take().unwrap_or_default());
		let shown = SpaceFields::from_record(&record);
		self.rule_input.update(cx, |input, cx| input.set_value(record["rule"].str_or_empty().to_owned(), window, cx));
		self.name_input.update(cx, |input, cx| input.set_value(shown.name, window, cx));
		self.desc_input.update(cx, |input, cx| input.set_value(shown.description, window, cx));
		if let Some(sig) = shown.signature {
			self.sig_kind = sig.kind;
			self.sig_input.update(cx, |input, cx| {
				input.set_placeholder(sig.kind.placeholder(), window, cx);
				input.set_value(sig.value, window, cx);
			});
		}
		self.icon = shown.icon.map(SharedString::from);
		self.rules = shown.rules;
		self.replies = shown.replies;
		self.seeded = Some(fields);
		cx.notify();
	}

	pub(crate) fn current_fields(&self, cx: &App) -> SpaceFields {
		let name = self.name_input.read(cx).value().to_string();
		let description = self.desc_input.read(cx).value().to_string();
		let sig_val = self.sig_input.read(cx).value().to_string();
		let signature = (!sig_val.trim().is_empty()).then_some(SpaceSignatureDraft { kind: self.sig_kind, value: sig_val });
		SpaceFields { name, description, signature, icon: self.icon.as_ref().map(ToString::to_string), rules: self.rules.clone(), replies: self.replies }
	}

	pub(crate) fn has_unsaved(&self, cx: &App) -> bool {
		self.seeded.as_ref().is_some_and(|seed| has_unsaved_edit(seed, &self.current_fields(cx)))
	}

	/// The key an edit left here is kept under as the window closes, and what is unsaved, if anything.
	/// None until the space is read, while an edit kept before still waits.
	pub(crate) fn unsaved_edit(&self, cx: &App) -> Option<(String, Option<Json>)> {
		let seed = self.seeded.as_ref()?;
		let mut now = self.current_fields(cx).to_record();
		// The list takes a rule only once the learner leaves its field.
		let rule = self.rule_input.read(cx).value();
		if !rule.trim().is_empty()
			&& let Some(fields) = now.as_obj_mut()
		{
			fields.insert("rule", rule.as_ref());
		}
		let unsaved = !self.open.closing() && (self.has_unsaved(cx) || !rule.trim().is_empty());
		Some((space_edit_key(&self.space_id), unsaved.then(|| kept_edit(&seed.to_record(), &now))))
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
			return;
		}
		// Esc and a press on the dim leave the cursor in the field, so a typed rule is not yet in the list.
		if !self.commit_rule(window, cx) || self.has_unsaved(cx) {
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

	pub(crate) fn set_replies(&mut self, replies: Replies, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.replies = replies;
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

	/// Moves the typed rule into the list. False for one too long or with no room in the list: its
	/// words stay in the field, and the dialog says why.
	pub(crate) fn commit_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
		let draft = self.rule_input.read(cx).value().to_string();
		if draft.trim().is_empty() {
			return true;
		}
		let room = if self.rules.len() < RULES_MAX { Ok(()) } else { Err(format!("A space holds at most {RULES_MAX} rules. Remove one first.")) };
		let rule = match room.and_then(|()| rule_line(&draft)) {
			Ok(rule) => rule,
			Err(why) => {
				self.error = Some(why.into());
				cx.notify();
				return false;
			}
		};
		if add_rule(&mut self.rules, rule) {
			self.error = None;
		}
		self.rule_input.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
		true
	}

	pub(crate) fn remove_rule(&mut self, rule: &str, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.rules.retain(|existing| existing != rule);
		self.error = None;
		cx.notify();
	}

	pub(crate) fn cancel_ask(&mut self, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		self.asking = None;
		cx.notify();
	}

	/// Saves only the changed fields of the space.
	pub(crate) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.saving || self.loading || self.load_failed || self.open.closing() {
			return;
		}
		if !self.commit_rule(window, cx) {
			return;
		}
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
		self.run_edit(fields, false, window, cx);
	}

	/// Validates and saves any edits before closing the space and leaving it with an Undo notice.
	pub(crate) fn close_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.saving || self.loading || self.load_failed || self.open.closing() {
			return;
		}
		if !self.commit_rule(window, cx) {
			return;
		}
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
		self.run_edit(fields, true, window, cx);
	}

	fn run_edit(&mut self, fields: SpaceFields, also_close: bool, window: &mut Window, cx: &mut Context<Self>) {
		let space_id = self.space_id.clone();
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
		let (id_str, space_name, color_idx) = (space_id.to_string(), SharedString::from(fields.name.trim().to_owned()), self.fallback.as_ref().map_or(0, |space| space.color_index));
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
						update_later(win, entity, cx, SpaceDialogState::close_now);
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
		frame.update(cx, |frame, cx| frame.finish_closed_space(space_id, space_name, color_idx, cx));
	});
}
