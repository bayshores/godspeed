//! Settings → Teaching page state: six teaching areas (tool switches, Tavily web search key and
//! usage, graph toggles, custom rules, full prompt segment overrides) plus Remembered notes.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, Window};
use gs_core::records::teaching_areas::{RULE_MAX_CHARS, clean_line};
use gs_json::{Json, Obj};
use gs_services::app::merge_changes;

use crate::bridge;
use crate::derive::settings_agent::{
	add_rule_line, area_parts, graph_tools_patch, quiz_style_patch, rules_patch, teaching_areas, tool_patch,
};
use crate::records::Read;
use crate::records::settings_agent::{
	PromptSegmentRecord, RememberedNoteRecord, TeachingSettingsView, WebSearchRecord, delete_remembered_note, read_prompt_segments, read_remembered_notes,
	read_teaching_settings, read_web_search, remove_tavily_key, reset_prompt_override, save_agent_patch, save_graph_enabled, save_prompt_override, save_tavily_key,
};

/// Inline confirmation shown in the full-instructions footer before resetting or discarding edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstructionsAsk {
	Reset,
	Discard,
}

/// What to clear once a `commit_agent` save succeeds.
enum CommitAfter {
	None,
	ClearRuleInput(AnyWindowHandle),
	ClearEditRule,
}

/// Live state for Settings → Teaching.
pub(crate) struct SettingsTeachingPage {
	app: Option<Arc<gs_services::App>>,
	pub(crate) pick: String,
	pub(crate) settings: Read<TeachingSettingsView>,
	pub(crate) segments: Read<Vec<PromptSegmentRecord>>,
	pub(crate) notes: Read<Vec<RememberedNoteRecord>>,
	pub(crate) web_search: Read<WebSearchRecord>,
	pub(crate) rule_input: Entity<InputState>,
	pub(crate) editing_rule: Option<(String, Entity<InputState>)>,
	pub(crate) tavily_input: Entity<InputState>,
	pub(crate) changing_tavily: bool,
	pub(crate) open_instructions_area: Option<&'static str>,
	pub(crate) active_part: String,
	pub(crate) part_drafts: HashMap<String, String>,
	pub(crate) instructions_input: Entity<TextareaState>,
	pub(crate) instructions_ask: Option<InstructionsAsk>,
	pub(crate) asking_note_delete: Option<String>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) tavily_error: Option<SharedString>,
	pub(crate) instructions_error: Option<SharedString>,
	pub(crate) scroll: ScrollHandle,
	pub(crate) instructions_scroll: ScrollHandle,
	read_gen: u64,
	/// Teaching saves started. A read begun before or during one leaves the saved settings alone.
	saves: u64,
	search_gen: u64,
	_read: Option<Task<()>>,
	_search_read: Option<Task<()>>,
	_action: Option<Task<()>>,
	_subs: Vec<Subscription>,
	_edit_sub: Option<Subscription>,
}

impl SettingsTeachingPage {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let rule_input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a rule for your teacher"));
		let tavily_input = cx.new(|cx| InputState::new(window, cx).placeholder("tvly-..."));
		let instructions_input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Instructions..."));
		let rule_sub = cx.subscribe_in(&rule_input, window, |this, _, event: &InputEvent, window, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) && this.pick != "remembered" {
				let area = this.pick.clone();
				this.add_rule(&area, window, cx);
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
			app,
			pick: "voice".to_owned(),
			settings: Read::Waiting { since: now },
			segments: Read::Waiting { since: now },
			notes: Read::Waiting { since: now },
			web_search: Read::Waiting { since: now },
			rule_input,
			editing_rule: None,
			tavily_input,
			changing_tavily: false,
			open_instructions_area: None,
			active_part: String::new(),
			part_drafts: HashMap::new(),
			instructions_input,
			instructions_ask: None,
			asking_note_delete: None,
			busy: false,
			error: None,
			tavily_error: None,
			instructions_error: None,
			scroll: ScrollHandle::new(),
			instructions_scroll: ScrollHandle::new(),
			read_gen: 0,
			saves: 0,
			search_gen: 0,
			_read: None,
			_search_read: None,
			_action: None,
			_subs: vec![rule_sub, tavily_sub, instructions_sub],
			_edit_sub: None,
		}
	}

	/// Reloads local teaching settings/segments/notes and remote Tavily status independently so
	/// slow or offline web-search lookups never block the Teaching tab.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		self.reload_local(cx);
		self.reload_web_search(cx);
	}

	pub(crate) fn reload_local(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.read_gen = self.read_gen.wrapping_add(1);
		let token = self.read_gen;
		let saves = (!self.busy).then_some(self.saves);
		self._read = Some(bridge::run(
			cx,
			"load teaching settings",
			async move {
				let settings = read_teaching_settings(app.clone()).await;
				let segments = read_prompt_segments(app.clone()).await;
				let notes = read_remembered_notes(app).await;
				(settings, segments, notes)
			},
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
						this.segments = match seg {
							Ok(v) => Read::Ready(v),
							Err(e) => Read::Failed(e),
						};
						this.notes = match notes {
							Ok(v) => Read::Ready(v),
							Err(e) => Read::Failed(e),
						};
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
			move |this, res, cx| {
				if this.search_gen != token {
					return;
				}
				this.web_search = match res {
					Ok(Ok(v)) => Read::Ready(v),
					Ok(Err(e)) | Err(e) => Read::Failed(e),
				};
				cx.notify();
			},
		));
	}

	pub(crate) fn open_tavily_signup(&mut self, url: &str, cx: &mut Context<Self>) {
		if let Err(err) = crate::os::open::open_external_url(url) {
			self.tavily_error = Some(err.into());
			cx.notify();
		}
	}

	pub(crate) fn select_item(&mut self, id: &str, cx: &mut Context<Self>) {
		self.pick = id.to_owned();
		self.editing_rule = None;
		self.asking_note_delete = None;
		self.error = None;
		cx.notify();
	}

	/// Marks a save as started: no second one until it lands, and reads begun before it leave the
	/// settings it saves alone.
	fn begin_save(&mut self) {
		self.busy = true;
		self.saves = self.saves.wrapping_add(1);
		self.error = None;
	}

	/// Saves the Teaching fields `patch` names, showing them at once.
	fn commit_agent(&mut self, patch: Json, after: CommitAfter, cx: &mut Context<Self>) {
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
		self._action = Some(bridge::run(
			cx,
			"save teaching settings",
			async move {
				save_agent_patch(app.clone(), patch).await?;
				read_teaching_settings(app).await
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
							CommitAfter::ClearEditRule => {
								this.editing_rule = None;
								this._edit_sub = None;
							}
						}
					}
					Ok(Err(err)) | Err(err) => {
						if let (Read::Ready(view), Some(prev_raw)) = (&mut this.settings, prev) {
							view.agent_raw = prev_raw;
						}
						this.error = Some(err.into());
					}
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn toggle_tool(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
		self.commit_agent(tool_patch(id, on), CommitAfter::None, cx);
	}

	pub(crate) fn set_quiz_style(&mut self, free_recall: bool, cx: &mut Context<Self>) {
		self.commit_agent(quiz_style_patch(free_recall), CommitAfter::None, cx);
	}

	pub(crate) fn toggle_graph_tools(&mut self, on: bool, cx: &mut Context<Self>) {
		self.commit_agent(graph_tools_patch(on), CommitAfter::None, cx);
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
		self._action = Some(bridge::run(
			cx,
			"save graph enabled",
			async move {
				save_graph_enabled(app.clone(), enabled).await?;
				read_teaching_settings(app).await
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(view)) => this.settings = Read::Ready(view),
					Ok(Err(err)) | Err(err) => {
						if let (Read::Ready(view), Some(prev_on)) = (&mut this.settings, prev) {
							view.graph_enabled = prev_on;
						}
						this.error = Some(err.into());
					}
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn add_rule(&mut self, area_id: &str, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let raw = self.rule_input.read(cx).value().to_string();
		let Some(view) = self.settings.ready() else { return };
		let current = view.rules_for(area_id);
		match add_rule_line(&current, &raw) {
			Ok(next_rules) => {
				let next = rules_patch(area_id, &next_rules);
				self.commit_agent(next, CommitAfter::ClearRuleInput(window.window_handle()), cx);
			}
			Err(msg) => {
				self.error = Some(msg.into());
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
		self.commit_agent(next, CommitAfter::None, cx);
	}

	pub(crate) fn begin_edit_rule(&mut self, rule: String, window: &mut Window, cx: &mut Context<Self>) {
		let value = rule.clone();
		let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
		let sub = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				let area = this.pick.clone();
				this.save_edit_rule(&area, cx);
			}
		});
		self.editing_rule = Some((rule, input));
		self._edit_sub = Some(sub);
		self.error = None;
		cx.notify();
	}

	pub(crate) fn cancel_edit_rule(&mut self, cx: &mut Context<Self>) {
		self.editing_rule = None;
		self._edit_sub = None;
		self.error = None;
		cx.notify();
	}

	pub(crate) fn save_edit_rule(&mut self, area_id: &str, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some((old, input)) = self.editing_rule.clone() else { return };
		let cleaned = clean_line(&input.read(cx).value(), RULE_MAX_CHARS);
		let Some(view) = self.settings.ready() else { return };
		let mut rules = view.rules_for(area_id);
		if cleaned.is_empty() {
			rules.retain(|r| r != &old);
			let next = rules_patch(area_id, &rules);
			self.commit_agent(next, CommitAfter::ClearEditRule, cx);
			return;
		}
		if cleaned != old && rules.contains(&cleaned) {
			self.error = Some("You already have that rule.".into());
			cx.notify();
			return;
		}
		for item in &mut rules {
			if *item == old {
				*item = cleaned.clone();
			}
		}
		let next = rules_patch(area_id, &rules);
		self.commit_agent(next, CommitAfter::ClearEditRule, cx);
	}

	pub(crate) fn save_tavily(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let key = self.tavily_input.read(cx).value().trim().to_owned();
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.tavily_error = None;
		cx.notify();
		let window_handle = window.window_handle();
		self._action = Some(bridge::run(
			cx,
			"save tavily key",
			async move { save_tavily_key(app, key).await },
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(view)) => {
						this.web_search = Read::Ready(view);
						this.changing_tavily = false;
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
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.tavily_error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"remove tavily key",
			async move { remove_tavily_key(app).await },
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(view)) => {
						this.web_search = Read::Ready(view);
						this.changing_tavily = false;
					}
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
		self._action = Some(bridge::run(
			cx,
			"delete agent note",
			async move { delete_remembered_note(app, id).await },
			|this, res, cx| {
				this.busy = false;
				this.asking_note_delete = None;
				match res {
					Ok(Ok(notes)) => this.notes = Read::Ready(notes),
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	// ─── Full instructions panel ─────────────────────────────────────────────

	pub(crate) fn open_instructions(&mut self, area_id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
		let areas = teaching_areas();
		let Some(area) = areas.iter().find(|a| a.id == area_id) else { return };
		let parts = self.segments.ready().map(|s| area_parts(area, s)).unwrap_or_default();
		let first_path = parts.first().map(|p| p.path.clone()).unwrap_or_default();
		let first_text = parts.first().map(|p| p.override_text.as_deref().unwrap_or(&p.source_text).to_owned()).unwrap_or_default();
		self.open_instructions_area = Some(area_id);
		self.active_part = first_path;
		self.part_drafts.clear();
		self.instructions_ask = None;
		self.instructions_error = None;
		self.instructions_input.update(cx, |input, cx| input.set_value(first_text, window, cx));
		cx.notify();
	}

	fn sync_active_draft(&mut self, cx: &App) {
		if self.active_part.is_empty() {
			return;
		}
		let text = self.instructions_input.read(cx).value().to_string();
		self.part_drafts.insert(self.active_part.clone(), text);
	}

	pub(crate) fn switch_part(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
		if self.active_part == path {
			return;
		}
		self.sync_active_draft(cx);
		let next_text = self.part_drafts.remove(&path).unwrap_or_else(|| {
			self.segments
				.ready()
				.and_then(|segs| segs.iter().find(|s| s.path == path))
				.map(|s| s.override_text.as_deref().unwrap_or(&s.source_text).to_owned())
				.unwrap_or_default()
		});
		self.active_part = path;
		self.instructions_ask = None;
		self.instructions_error = None;
		self.instructions_input.update(cx, |input, cx| input.set_value(next_text, window, cx));
		cx.notify();
	}

	/// True when the active prompt part differs from its saved text (override or source).
	pub(crate) fn active_part_dirty(&self, cx: &App) -> bool {
		let Some(seg) = self.segments.ready().and_then(|segs| segs.iter().find(|s| s.path == self.active_part)) else {
			return false;
		};
		let saved = seg.override_text.as_deref().unwrap_or(&seg.source_text);
		self.instructions_input.read(cx).value().as_ref() != saved
	}

	pub(crate) fn has_any_unsaved_part(&self, cx: &App) -> bool {
		if self.active_part_dirty(cx) {
			return true;
		}
		let Some(segs) = self.segments.ready() else { return false };
		self.part_drafts.iter().any(|(path, draft)| {
			path != &self.active_part
				&& segs
					.iter()
					.find(|s| s.path == *path)
					.is_some_and(|s| draft.as_str() != s.override_text.as_deref().unwrap_or(&s.source_text))
		})
	}

	pub(crate) fn request_close_instructions(&mut self, cx: &mut Context<Self>) {
		if self.has_any_unsaved_part(cx) {
			self.instructions_ask = Some(InstructionsAsk::Discard);
			cx.notify();
		} else {
			self.close_instructions_now(cx);
		}
	}

	pub(crate) fn close_instructions_now(&mut self, cx: &mut Context<Self>) {
		self.open_instructions_area = None;
		self.part_drafts.clear();
		self.instructions_ask = None;
		self.instructions_error = None;
		cx.notify();
	}

	pub(crate) fn save_active_part(&mut self, cx: &mut Context<Self>) {
		if self.busy || self.active_part.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let saved_path = self.active_part.clone();
		let path = saved_path.clone();
		let text = self.instructions_input.read(cx).value().to_string();
		self.busy = true;
		self.instructions_error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"save prompt segment",
			async move {
				save_prompt_override(app.clone(), path, text).await?;
				read_prompt_segments(app).await
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(segs)) => {
						this.part_drafts.remove(&saved_path);
						this.segments = Read::Ready(segs);
					}
					Ok(Err(err)) | Err(err) => this.instructions_error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn reset_active_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy || self.active_part.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let reset_path = self.active_part.clone();
		let path = reset_path.clone();
		self.busy = true;
		self.instructions_ask = None;
		self.instructions_error = None;
		cx.notify();
		let window_handle = window.window_handle();
		self._action = Some(bridge::run(
			cx,
			"reset prompt segment",
			async move {
				reset_prompt_override(app.clone(), path).await?;
				read_prompt_segments(app).await
			},
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(segs)) => {
						this.part_drafts.remove(&reset_path);
						let source = segs.iter().find(|s| s.path == reset_path).map(|s| s.source_text.clone()).unwrap_or_default();
						this.segments = Read::Ready(segs);
						if this.active_part == reset_path {
							let _ = window_handle.update(cx, |_, window, cx| {
								this.instructions_input.update(cx, |input, cx| input.set_value(source, window, cx));
							});
						}
					}
					Ok(Err(err)) | Err(err) => this.instructions_error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		pick: &str,
		settings: TeachingSettingsView,
		segments: Vec<PromptSegmentRecord>,
		notes: Vec<RememberedNoteRecord>,
		web_search: WebSearchRecord,
		cx: &mut Context<Self>,
	) {
		self.pick = pick.to_owned();
		self.settings = Read::Ready(settings);
		self.segments = Read::Ready(segments);
		self.notes = Read::Ready(notes);
		self.web_search = Read::Ready(web_search);
		self.open_instructions_area = None;
		self.asking_note_delete = None;
		self.error = None;
		self.tavily_error = None;
		self.instructions_error = None;
		cx.notify();
	}
}
