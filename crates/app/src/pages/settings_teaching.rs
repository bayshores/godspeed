//! State for how the teacher teaches, on Settings → Teacher: the teaching switches, the Tavily
//! key, the rules for every lesson, the remembered notes and the full instructions.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, Focusable as _, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::records::teaching_areas::{DEFAULT_RULE_AREA, rule_line};
use gs_core::session::jobs::JobKind;
use gs_json::{Json, Obj, json};
use gs_services::app::merge_changes;

pub(crate) use super::settings_instructions::InstructionsAsk;
use crate::bridge;
use crate::derive::settings_agent::{add_rule_line, quiz_style_patch, rules_patch, tool_patch};
use crate::frame::Frame;
use crate::records::Read;
use crate::records::settings_agent::{
	PromptSegmentRecord, RememberedNoteRecord, TeachingSettingsView, WebSearchRecord, delete_remembered_note, read_prompt_segments, read_remembered_notes,
	read_teaching_settings, read_web_search, remove_tavily_key, save_agent_patch, save_graph_enabled, save_tavily_key,
};

/// The card a failed save shows its line on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TeachingCard {
	Teaching,
	Rules,
	Remembered,
}

/// What to clear once a `commit_agent` save succeeds.
enum CommitAfter {
	None,
	ClearRuleInput(AnyWindowHandle),
	/// Close the field of the rule with this area and these old words.
	CloseRuleEdit(&'static str, String),
}

/// A rule being changed: its area, its saved words and the field that holds the new ones.
struct RuleEdit {
	area_id: &'static str,
	rule: String,
	input: Entity<InputState>,
	_sub: Subscription,
}

impl RuleEdit {
	fn is(&self, area_id: &str, rule: &str) -> bool {
		self.area_id == area_id && self.rule == rule
	}
}

/// Live state for the teaching half of Settings → Teacher.
pub(crate) struct SettingsTeachingPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(crate) settings: Read<TeachingSettingsView>,
	pub(crate) segments: Read<Vec<PromptSegmentRecord>>,
	pub(crate) notes: Read<Vec<RememberedNoteRecord>>,
	pub(crate) web_search: Read<WebSearchRecord>,
	pub(crate) rule_input: Entity<InputState>,
	/// The rules being changed, the last opened last.
	rule_edits: Vec<RuleEdit>,
	pub(crate) tavily_input: Entity<InputState>,
	pub(crate) changing_tavily: bool,
	pub(crate) instructions_open: bool,
	pub(crate) active_part: String,
	pub(crate) part_drafts: HashMap<String, String>,
	pub(crate) instructions_input: Entity<TextareaState>,
	pub(crate) instructions_ask: Option<InstructionsAsk>,
	pub(crate) asking_note_delete: Option<String>,
	pub(crate) busy: bool,
	/// The search key is being checked online or removed. The check can take half a minute, so it
	/// locks only the key's own controls.
	pub(crate) checking_key: bool,
	pub(crate) error: Option<(TeachingCard, SharedString)>,
	pub(crate) tavily_error: Option<SharedString>,
	pub(crate) instructions_error: Option<SharedString>,
	pub(crate) instructions_scroll: ScrollHandle,
	read_gen: u64,
	/// Saves started. A read begun before or during one leaves the saved settings alone.
	saves: u64,
	pub(crate) search_gen: u64,
	_read: Option<Task<()>>,
	_search_read: Option<Task<()>>,
	pub(super) _action: Option<Task<()>>,
	_key_action: Option<Task<()>>,
	_subs: Vec<Subscription>,
}

impl SettingsTeachingPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let rule_input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a rule"));
		let tavily_input = cx.new(|cx| InputState::new(window, cx).placeholder("tvly-..."));
		let instructions_input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Instructions…"));
		let rule_sub = cx.subscribe_in(&rule_input, window, |this, _, event: &InputEvent, window, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.add_rule(window, cx);
			}
		});
		let tavily_sub = cx.subscribe_in(&tavily_input, window, |this, _, event: &InputEvent, window, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.save_tavily(window, cx);
			}
		});
		let instructions_sub = cx.subscribe(&instructions_input, |_, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				cx.notify();
			}
		});
		let now = Instant::now();
		Self {
			frame,
			app,
			settings: Read::Waiting { since: now },
			segments: Read::Waiting { since: now },
			notes: Read::Waiting { since: now },
			web_search: Read::Waiting { since: now },
			rule_input,
			rule_edits: Vec::new(),
			tavily_input,
			changing_tavily: false,
			instructions_open: false,
			active_part: String::new(),
			part_drafts: HashMap::new(),
			instructions_input,
			instructions_ask: None,
			asking_note_delete: None,
			busy: false,
			checking_key: false,
			error: None,
			tavily_error: None,
			instructions_error: None,
			instructions_scroll: ScrollHandle::new(),
			read_gen: 0,
			saves: 0,
			search_gen: 0,
			_read: None,
			_search_read: None,
			_action: None,
			_key_action: None,
			_subs: vec![rule_sub, tavily_sub, instructions_sub],
		}
	}

	/// Reloads local teaching settings/segments/notes and remote Tavily status independently so
	/// slow or offline web-search lookups never block the tab.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		self.reload_local(cx);
		self.reload_web_search(cx);
	}

	pub(crate) fn reload_local(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.read_gen = self.read_gen.wrapping_add(1);
		let token = self.read_gen;
		let saves = (!self.busy).then_some(self.saves);
		self._read = Some(bridge::read(
			cx,
			"load teaching settings",
			move || (read_teaching_settings(&app), read_prompt_segments(&app), read_remembered_notes(&app)),
			move |this, res, cx| {
				if this.read_gen != token {
					return;
				}
				match res {
					Ok((s, seg, notes)) => {
						if saves == Some(this.saves) {
							this.settings = match s {
								Ok(v) => Read::Ready(v),
								Err(e) => Read::Failed(e),
							};
						}
						this.segments = Read::Ready(seg);
						this.notes = Read::Ready(notes);
					}
					Err(err) if saves == Some(this.saves) => {
						this.settings = Read::Failed(err);
					}
					Err(err) => eprintln!("[settings] teaching settings read dropped after a save: {err}"),
				}
				cx.notify();
			},
		));
	}

	fn reload_web_search(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.search_gen = self.search_gen.wrapping_add(1);
		let token = self.search_gen;
		self._search_read = Some(bridge::run(
			cx,
			"load web search",
			async move { read_web_search(app).await },
			move |this, res, cx| this.land_web_search(token, res.and_then(|read| read), cx),
		));
	}

	/// Shows a lookup's answer, unless a later lookup or key change replaced it.
	pub(crate) fn land_web_search(&mut self, token: u64, res: Result<WebSearchRecord, String>, cx: &mut Context<Self>) {
		if self.search_gen != token {
			return;
		}
		self.web_search = match res {
			Ok(v) => Read::Ready(v),
			Err(e) => Read::Failed(e),
		};
		cx.notify();
	}

	/// Shows the key just saved or removed. A lookup still out holds the old key, so it is dropped.
	fn key_changed(&mut self, view: WebSearchRecord) {
		self.search_gen = self.search_gen.wrapping_add(1);
		self.web_search = Read::Ready(view);
		self.changing_tavily = false;
	}

	pub(crate) fn open_tavily_signup(&mut self, url: &str, cx: &mut Context<Self>) {
		self.tavily_error = crate::os::open::open_external_url(url).err().map(SharedString::from);
		cx.notify();
	}

	/// Marks a save as started: no second one until it lands, and reads begun before it leave the
	/// settings it saves alone.
	fn begin_save(&mut self) {
		self.busy = true;
		self.saves = self.saves.wrapping_add(1);
		self.error = None;
	}

	/// The failed save's line, for the card it belongs on.
	pub(crate) fn error_on(&self, card: TeachingCard) -> Option<SharedString> {
		self.error.as_ref().filter(|(at, _)| *at == card).map(|(_, line)| line.clone())
	}

	/// Saves the fields `patch` names, showing them at once. A failure shows on `card`.
	fn commit_agent(&mut self, card: TeachingCard, patch: Json, after: CommitAfter, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let prev = self.settings.ready().map(|v| v.agent_raw.clone());
		self.begin_save();
		if let Read::Ready(view) = &mut self.settings
			&& let Some(changes) = patch.as_obj()
		{
			let mut fields = view.agent_raw.as_obj().cloned().unwrap_or_else(Obj::new);
			merge_changes(&mut fields, changes);
			view.agent_raw = Json::Obj(fields);
		}
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"save teaching settings",
			move || {
				save_agent_patch(&app, &patch)?;
				read_teaching_settings(&app)
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(view)) => {
						this.settings = Read::Ready(view);
						match after {
							CommitAfter::None => {}
							CommitAfter::ClearRuleInput(win) => {
								let _ = win.update(cx, |_, window, cx| {
									this.rule_input.update(cx, |input, cx| input.set_value("", window, cx));
								});
							}
							CommitAfter::CloseRuleEdit(area_id, rule) => this.close_rule_edit(area_id, &rule),
						}
					}
					Ok(Err(err)) | Err(err) => {
						if let (Read::Ready(view), Some(prev_raw)) = (&mut this.settings, prev) {
							view.agent_raw = prev_raw;
						}
						this.error = Some((card, err.into()));
					}
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn toggle_web_search(&mut self, on: bool, cx: &mut Context<Self>) {
		if !on && !self.busy {
			self.changing_tavily = false;
			self.tavily_error = None;
		}
		self.commit_agent(TeachingCard::Teaching, tool_patch(JobKind::Research.name(), on), CommitAfter::None, cx);
	}

	/// Whether lessons and chats load the learner's own agent skills, plugins and MCP servers.
	pub(crate) fn toggle_own_tools(&mut self, on: bool, cx: &mut Context<Self>) {
		self.commit_agent(TeachingCard::Teaching, json!({ "useOwnTools": on }), CommitAfter::None, cx);
	}

	pub(crate) fn set_quiz_style(&mut self, free_recall: bool, cx: &mut Context<Self>) {
		self.commit_agent(TeachingCard::Teaching, quiz_style_patch(free_recall), CommitAfter::None, cx);
	}

	pub(crate) fn toggle_graph_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let prev = self.settings.ready().map(|v| v.graph_enabled);
		self.begin_save();
		if let Read::Ready(view) = &mut self.settings {
			view.graph_enabled = enabled;
		}
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"save graph enabled",
			move || {
				save_graph_enabled(&app, enabled)?;
				read_teaching_settings(&app)
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(view)) => this.settings = Read::Ready(view),
					Ok(Err(err)) | Err(err) => {
						if let (Read::Ready(view), Some(prev_on)) = (&mut this.settings, prev) {
							view.graph_enabled = prev_on;
						}
						this.error = Some((TeachingCard::Teaching, err.into()));
					}
				}
				cx.notify();
			},
		));
	}

	/// The rule typed in `input` as one clean line. One too long stays in its field, and its card
	/// says why.
	fn typed_rule(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) -> Option<String> {
		match rule_line(&input.read(cx).value()) {
			Ok(rule) => Some(rule),
			Err(why) => {
				self.error = Some((TeachingCard::Rules, why.into()));
				cx.notify();
				None
			}
		}
	}

	/// Adds the typed rule to the rules for every lesson.
	pub(crate) fn add_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(typed) = self.typed_rule(&self.rule_input.clone(), cx) else { return };
		let Some(view) = self.settings.ready() else { return };
		if view.rules().iter().any(|(_, rule)| *rule == typed) {
			self.error = Some((TeachingCard::Rules, "You already have that rule.".into()));
			cx.notify();
			return;
		}
		match add_rule_line(&view.rules_for(DEFAULT_RULE_AREA), typed) {
			Ok(next_rules) => {
				let next = rules_patch(DEFAULT_RULE_AREA, &next_rules);
				self.commit_agent(TeachingCard::Rules, next, CommitAfter::ClearRuleInput(window.window_handle()), cx);
			}
			Err(msg) => {
				self.error = Some((TeachingCard::Rules, msg.into()));
				cx.notify();
			}
		}
	}

	pub(crate) fn remove_rule(&mut self, area_id: &str, rule: &str, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(view) = self.settings.ready() else { return };
		let next_rules: Vec<String> = view.rules_for(area_id).into_iter().filter(|r| r != rule).collect();
		let next = rules_patch(area_id, &next_rules);
		self.commit_agent(TeachingCard::Rules, next, CommitAfter::None, cx);
	}

	pub(crate) fn begin_edit_rule(&mut self, area_id: &'static str, rule: String, window: &mut Window, cx: &mut Context<Self>) {
		// A field with nothing new in it closes; one with typed words stays open beside this one.
		self.rule_edits.retain(|edit| edit.input.read(cx).value().trim() != edit.rule);
		let value = rule.clone();
		let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
		let old = rule.clone();
		let _sub = cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.save_edit_rule(area_id, &old, cx);
			}
		});
		self.rule_edits.push(RuleEdit { area_id, rule, input, _sub });
		self.error = None;
		cx.notify();
	}

	/// The field that changes `rule` of the area `area_id`, while it is open.
	pub(crate) fn rule_edit(&self, area_id: &str, rule: &str) -> Option<&Entity<InputState>> {
		self.rule_edits.iter().find(|edit| edit.is(area_id, rule)).map(|edit| &edit.input)
	}

	fn close_rule_edit(&mut self, area_id: &str, rule: &str) {
		self.rule_edits.retain(|edit| !edit.is(area_id, rule));
	}

	pub(crate) fn cancel_edit_rule(&mut self, area_id: &str, rule: &str, cx: &mut Context<Self>) {
		self.close_rule_edit(area_id, rule);
		self.error = None;
		cx.notify();
	}

	/// The rule whose field Esc closes: the one typed in, else the last opened. A field whose rule is
	/// gone is not drawn, so it does not count.
	fn rule_edit_on_top(&self, window: &Window, cx: &App) -> Option<(&'static str, String)> {
		let rules = self.settings.ready()?.rules();
		let shown: Vec<&RuleEdit> = self.rule_edits.iter().rev().filter(|edit| rules.iter().any(|(area_id, rule)| edit.is(area_id, rule))).collect();
		let typed_in = shown.iter().find(|edit| edit.input.read(cx).focus_handle(cx).is_focused(window));
		typed_in.or(shown.first()).map(|edit| (edit.area_id, edit.rule.clone()))
	}

	pub(crate) fn save_edit_rule(&mut self, area_id: &'static str, old: &str, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(input) = self.rule_edit(area_id, old).cloned() else { return };
		let Some(cleaned) = self.typed_rule(&input, cx) else { return };
		let Some(view) = self.settings.ready() else { return };
		let mut rules = view.rules_for(area_id);
		if cleaned.is_empty() {
			rules.retain(|r| r != old);
			let next = rules_patch(area_id, &rules);
			self.commit_agent(TeachingCard::Rules, next, CommitAfter::CloseRuleEdit(area_id, old.to_owned()), cx);
			return;
		}
		if cleaned != old && view.rules().iter().any(|(_, rule)| *rule == cleaned) {
			self.error = Some((TeachingCard::Rules, "You already have that rule.".into()));
			cx.notify();
			return;
		}
		for item in &mut rules {
			if *item == old {
				*item = cleaned.clone();
			}
		}
		let next = rules_patch(area_id, &rules);
		self.commit_agent(TeachingCard::Rules, next, CommitAfter::CloseRuleEdit(area_id, old.to_owned()), cx);
	}

	pub(crate) fn save_tavily(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.checking_key {
			return;
		}
		let key = self.tavily_input.read(cx).value().trim().to_owned();
		let Some(app) = self.app.clone() else { return };
		self.checking_key = true;
		self.tavily_error = None;
		cx.notify();
		let window_handle = window.window_handle();
		self._key_action = Some(bridge::run(
			cx,
			"save tavily key",
			async move { save_tavily_key(app, key).await },
			move |this, res, cx| {
				this.checking_key = false;
				match res {
					Ok(Ok(view)) => {
						this.key_changed(view);
						let _ = window_handle.update(cx, |_, window, cx| {
							this.tavily_input.update(cx, |input, cx| input.set_value("", window, cx));
						});
					}
					Ok(Err(err)) | Err(err) => this.tavily_error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn remove_tavily(&mut self, cx: &mut Context<Self>) {
		if self.checking_key {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.checking_key = true;
		self.tavily_error = None;
		cx.notify();
		self._key_action = Some(bridge::read(
			cx,
			"remove tavily key",
			move || remove_tavily_key(&app),
			|this, res, cx| {
				this.checking_key = false;
				match res {
					Ok(Ok(view)) => this.key_changed(view),
					Ok(Err(err)) | Err(err) => this.tavily_error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn confirm_delete_note(&mut self, id: String, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"delete agent note",
			move || delete_remembered_note(&app, &id),
			|this, res, cx| {
				this.busy = false;
				this.asking_note_delete = None;
				match res {
					Ok(Ok(notes)) => this.notes = Read::Ready(notes),
					Ok(Err(err)) | Err(err) => this.error = Some((TeachingCard::Remembered, err.into())),
				}
				cx.notify();
			},
		));
	}

	/// Closes the top open confirmation, inline editor, or the full instructions.
	pub(crate) fn escape(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
		if self.instructions_open {
			if self.instructions_ask.is_some() {
				self.instructions_ask = None;
				cx.notify();
			} else {
				self.request_close_instructions(cx);
			}
			return true;
		}
		if self.asking_note_delete.is_some() {
			self.asking_note_delete = None;
			cx.notify();
			return true;
		}
		if let Some((area_id, rule)) = self.rule_edit_on_top(window, cx) {
			self.cancel_edit_rule(area_id, &rule, cx);
			return true;
		}
		if self.changing_tavily {
			// A check under way can't be called back and saves the key it accepts, so the editor
			// stays until it ends.
			if !self.checking_key {
				self.changing_tavily = false;
				self.tavily_error = None;
				cx.notify();
			}
			return true;
		}
		false
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		settings: TeachingSettingsView,
		segments: Vec<PromptSegmentRecord>,
		notes: Vec<RememberedNoteRecord>,
		web_search: WebSearchRecord,
		cx: &mut Context<Self>,
	) {
		self.settings = Read::Ready(settings);
		self.segments = Read::Ready(segments);
		self.notes = Read::Ready(notes);
		self.web_search = Read::Ready(web_search);
		self.instructions_open = false;
		self.changing_tavily = false;
		self.checking_key = false;
		self.rule_edits.clear();
		self.asking_note_delete = None;
		self.error = None;
		self.tavily_error = None;
		self.instructions_error = None;
		cx.notify();
	}
}
