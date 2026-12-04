//! The Study page (`/new`): typed topic box with graph fact picks and file attachments, "Coming
//! up" deadlines (up to 3 + "All N"), and "Suggested for <space>" (Continue, Next up, Work on
//! next). Calls `gs_services::graph::graph::graph_view` for the facts picker and routes lesson
//! starts through `Frame`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::study::homework::has_problems;
use gs_core::study::progress::TopicStatus;
use gs_json::{Json, json};
use gs_services::graph::graph::graph_view;

use super::Place;
use super::home::SpaceRef;
use crate::bridge;
use crate::derive::home::{due_this_week, due_words, progress_words};
use crate::derive::study_suggestions::{COMING_UP_ROWS, Suggestion, coming_up, study_page_suggestions};
use crate::derive::time_left::calendar_days;
use crate::frame::Frame;
use crate::kit::dialog;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::records::feed::Feed;
use crate::records::progress::{Count, SpaceProgress};
use crate::records::spaces::Space;
use crate::writing::attachments::{AttachmentTray, DraftAttachment, read_attachment_paths};

/// One proposition picked from the space's graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FactPick {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) statement: SharedString,
}

impl FactPick {
	pub(crate) fn to_json(&self) -> Json {
		json!({ "id": self.id.as_ref(), "name": self.name.as_ref(), "statement": self.statement.as_ref() })
	}
}

/// One deadline row in "Coming up" on the Study page.
#[derive(Clone, Debug)]
pub(crate) struct StudyDeadlineRow {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) has_problems: bool,
	pub(crate) count_num: SharedString,
	pub(crate) count_unit: SharedString,
	pub(crate) pale: bool,
	pub(crate) due_line: SharedString,
	pub(crate) progress_line: Option<SharedString>,
	pub(crate) problems: Option<Count>,
	pub(crate) statuses: Vec<TopicStatus>,
	pub(crate) has_continue: bool,
}

pub(crate) struct StudyPage {
	frame: WeakEntity<Frame>,
	app: Option<Arc<gs_services::App>>,
	pub(crate) field: Entity<TextareaState>,
	pub(crate) picker_query: Entity<InputState>,
	pub(crate) attachments: AttachmentTray,
	pub(crate) space: Option<SharedString>,
	pub(crate) facts: Vec<FactPick>,
	pub(crate) facts_version: u64,
	pub(crate) picks: Vec<FactPick>,
	pub(crate) picker: Option<dialog::Open>,
	pub(crate) scroll: ScrollHandle,
	pub(crate) picker_scroll: ScrollHandle,
	pending_drafts: Vec<DraftAttachment>,
	attach_seq: u64,
	attach_tasks: HashMap<u64, Task<()>>,
	_facts_load: Task<()>,
	_field_sub: Subscription,
	_query_sub: Subscription,
}

impl StudyPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).submit_on_enter(true).placeholder("A topic, a homework method, or a question you're stuck on"));
		let _field_sub = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => page.start_typed(window, cx),
			InputEvent::Change => {
				if let Some(frame) = page.frame.upgrade() {
					cx.defer(move |cx| frame.update(cx, Frame::clear_lesson_start_error));
				}
				cx.notify();
			}
			_ => {}
		});
		let picker_query = cx.new(|cx| InputState::new(window, cx).placeholder("Filter facts by name or statement"));
		let _query_sub = cx.subscribe(&picker_query, |_, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				cx.notify();
			}
		});
		Self {
			frame,
			app,
			field,
			picker_query,
			attachments: AttachmentTray::default(),
			space: None,
			facts: Vec::new(),
			facts_version: 0,
			picks: Vec::new(),
			picker: None,
			scroll: ScrollHandle::new(),
			picker_scroll: ScrollHandle::new(),
			pending_drafts: Vec::new(),
			attach_seq: 0,
			attach_tasks: HashMap::new(),
			_facts_load: Task::ready(()),
			_field_sub,
			_query_sub,
		}
	}

	/// Opens the Study page on `space`, clearing fact picks and stale facts whenever switching to
	/// a different space and loading that space's graph propositions for "Start from facts".
	pub(crate) fn open(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		let changed = self.space != space;
		self.space = space.clone();
		if changed {
			self.facts.clear();
			self.facts_version = self.facts_version.wrapping_add(1);
			self.picks.clear();
			self.picker = None;
		}
		self.reload_facts(space, cx);
		cx.notify();
	}

	/// Switches the active space on Study, clearing picked and loaded facts since facts belong to
	/// one graph.
	pub(crate) fn choose_space(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		if self.space == space {
			return;
		}
		self.space = space.clone();
		self.facts.clear();
		self.facts_version = self.facts_version.wrapping_add(1);
		self.picks.clear();
		self.picker = None;
		if let Some(frame) = self.frame.upgrade() {
			let chosen = space.clone();
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| {
					frame.clear_lesson_start_error(cx);
					frame.set_active_space(chosen, cx);
				});
			});
		}
		self.reload_facts(space, cx);
		cx.notify();
	}

	fn reload_facts(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let scope = space.as_ref().map(ToString::to_string);
		self._facts_load = bridge::read(
			cx,
			"study-graph-facts",
			move || graph_view(&app, scope.as_deref()),
			move |page, result, cx| {
				if page.space != space {
					return;
				}
				match result {
					Ok(Ok(snapshot)) => {
						page.facts = parse_graph_facts(&snapshot);
						page.facts_version = page.facts_version.wrapping_add(1);
						cx.notify();
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[study] couldn't load graph facts: {why}");
					}
				}
			},
		);
	}

	pub(crate) fn focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.field.update(cx, |input, cx| input.focus(window, cx));
	}

	fn is_starting(&self, cx: &App) -> bool {
		self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy())
	}

	/// Starts a lesson from the typed topic, any picked graph facts, and any attached files.
	pub(crate) fn start_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.is_starting(cx) || !self.attach_tasks.is_empty() {
			return;
		}
		let title = self.field.read(cx).value().trim().to_owned();
		if title.is_empty() && self.picks.is_empty() {
			self.focus_field(window, cx);
			return;
		}
		let picks: Vec<Json> = self.picks.iter().map(FactPick::to_json).collect();
		let drafts = self.attachments.take_drafts();
		let attachments = drafts.iter().map(|d| d.attachment.clone()).collect();
		self.pending_drafts = drafts;
		let space = self.space.clone();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.study_topic_with(space, title, picks, attachments, cx));
			});
		}
		cx.notify();
	}

	/// Clears the typed topic, picks, and pending drafts once a started lesson opens.
	pub(crate) fn clear_after_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.picks.clear();
		self.pending_drafts.clear();
		self.field.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	/// Restores waiting attachment drafts if lesson creation fails or is rejected as busy.
	pub(crate) fn restore_pending_drafts(&mut self, cx: &mut Context<Self>) {
		if !self.pending_drafts.is_empty() {
			let drafts = std::mem::take(&mut self.pending_drafts);
			self.attachments.restore_drafts(drafts);
			cx.notify();
		}
	}

	pub(crate) fn start_deadline(&mut self, deadline_id: SharedString, homework: bool, cx: &mut Context<Self>) {
		if self.is_starting(cx) {
			return;
		}
		let Some(space) = self.space.clone() else { return };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_deadline_lesson(space, deadline_id, homework, cx)));
		}
		cx.notify();
	}

	pub(crate) fn start_file(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		if self.is_starting(cx) {
			return;
		}
		let space = self.space.clone();
		let id = file_id.to_string();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_files_lesson(space, vec![id], None, cx)));
		}
		cx.notify();
	}

	pub(crate) fn start_path(&mut self, topic_id: SharedString, cx: &mut Context<Self>) {
		if self.is_starting(cx) {
			return;
		}
		let Some(space) = self.space.clone() else { return };
		let id = topic_id.to_string();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_path_lesson(space, id, cx)));
		}
		cx.notify();
	}

	pub(crate) fn start_topic(&mut self, topic_id: SharedString, cx: &mut Context<Self>) {
		if self.is_starting(cx) {
			return;
		}
		let space = self.space.clone();
		let id = topic_id.to_string();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_topics_lesson(space, vec![id], cx)));
		}
		cx.notify();
	}

	pub(crate) fn open_lesson(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(chat_id), cx)));
		}
	}

	pub(crate) fn is_picker_open(&self) -> bool {
		self.picker.as_ref().is_some_and(|open| !open.closing())
	}

	pub(crate) fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.is_picker_open() {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.picker_query.update(cx, |input, cx| input.set_value("", window, cx));
		self.picker = Some(dialog::Open::new(back_to, window, cx));
		self.picker_query.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	pub(crate) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(open) = &mut self.picker {
			open.close(window, cx);
			cx.notify();
		}
	}

	pub(crate) fn prune_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.picker.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.picker = None;
		}
	}

	pub(crate) fn toggle_pick(&mut self, fact: FactPick, cx: &mut Context<Self>) {
		if let Some(at) = self.picks.iter().position(|p| p.id == fact.id) {
			self.picks.remove(at);
		} else {
			self.picks.push(fact);
		}
		cx.notify();
	}

	pub(crate) fn clear_picks(&mut self, cx: &mut Context<Self>) {
		if !self.picks.is_empty() {
			self.picks.clear();
			cx.notify();
		}
	}

	pub(crate) fn pick_attachments(&mut self, cx: &mut Context<Self>) {
		let page = cx.entity();
		let _task = pick_paths(
			PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add pictures or PDFs".into()) },
			Rc::new(move |paths, cx| page.update(cx, |page, cx| page.add_paths(&paths, cx))),
			cx,
		);
		_task.detach();
	}

	pub(crate) fn add_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		self.attach_seq = self.attach_seq.wrapping_add(1);
		let id = self.attach_seq;
		let paths = paths.to_vec();
		let existing = self.attachments.files().len();
		let task = cx.spawn(async move |this, cx| {
			let (loaded, refusal) = cx.background_executor().spawn(async move { read_attachment_paths(&paths, existing) }).await;
			let _ = this.update(cx, |page, cx| {
				page.attach_tasks.remove(&id);
				page.attachments.apply_loaded(loaded, refusal);
				cx.notify();
			});
		});
		self.attach_tasks.insert(id, task);
		cx.notify();
	}

	pub(crate) fn remove_attachment(&mut self, id: u64, cx: &mut Context<Self>) {
		self.attachments.remove(id);
		cx.notify();
	}
}

/// Parses `{ propositions: [{ id, name, statement }] }` from `gs_services::graph::graph::graph_view`.
pub(crate) fn parse_graph_facts(snapshot: &Json) -> Vec<FactPick> {
	snapshot["propositions"]
		.items()
		.iter()
		.filter_map(|node| {
			let id = node["id"].as_str().filter(|s| !s.is_empty())?;
			let name = node["name"].as_str().map(str::trim).filter(|s| !s.is_empty())?;
			let statement = node["statement"].as_str().map(str::trim).unwrap_or("");
			Some(FactPick { id: SharedString::from(id.to_owned()), name: SharedString::from(name.to_owned()), statement: SharedString::from(statement.to_owned()) })
		})
		.collect()
}

/// What Quiet's Study page draws from for one frame.
pub(crate) struct StudyModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<StudyPage>,
	pub(crate) active_space: Option<Space>,
	pub(crate) open_spaces: Vec<SpaceRef>,
	pub(crate) deadlines: Vec<StudyDeadlineRow>,
	pub(crate) total_deadlines: usize,
	pub(crate) suggestions: Vec<Suggestion>,
	pub(crate) facts: Vec<FactPick>,
}

impl StudyModel {
	pub(crate) fn new(feed: &Feed, now_ms: i64, frame: Entity<Frame>, page: Entity<StudyPage>, cx: &App) -> Self {
		let data = feed.data();
		let open: Vec<Space> = data.spaces.ready().map(|all| all.iter().filter(|s| !s.closed).cloned().collect()).unwrap_or_default();
		let space_id = page.read(cx).space.clone();
		let active_space = space_id.as_ref().and_then(|id| open.iter().find(|s| &s.id == id).cloned());
		let open_spaces: Vec<SpaceRef> = open.iter().map(SpaceRef::of).collect();
		let progress: Option<&SpaceProgress> = active_space.as_ref().and_then(|s| data.progress.get(&s.id)?.ready());
		let up = progress.map(coming_up).unwrap_or_default();
		let total_deadlines = up.len();
		let shown_slice: Vec<_> = up.iter().copied().take(COMING_UP_ROWS).collect();
		let suggestions = progress.map(|p| study_page_suggestions(p, &shown_slice)).unwrap_or_default();

		let raw_deadlines = data.deadlines.ready().map(|d| d.open.as_slice()).unwrap_or(&[]);
		let deadlines = shown_slice
			.iter()
			.map(|dp| {
				let record = raw_deadlines.iter().find(|d| d.id == dp.id);
				let name = record.map_or_else(|| dp.id.clone(), |d| d.name.clone());
				let kind = record.map_or("exam", |d| d.kind.as_str());
				let (count_num, count_unit) = count_block_words(dp.days_until, record.and_then(|d| d.due_ms), now_ms);
				let pale = record.map_or(dp.days_until > 6, |d| !due_this_week(d, now_ms));
				let due_line = record.map(|d| due_words(d, now_ms, true)).unwrap_or_else(|| dp.date.clone());
				StudyDeadlineRow {
					id: dp.id.clone(),
					name,
					has_problems: has_problems(kind),
					count_num,
					count_unit,
					pale,
					due_line: SharedString::from(due_line),
					progress_line: progress_words(dp).map(SharedString::from),
					problems: dp.problems,
					statuses: dp.statuses(),
					has_continue: dp.continue_study.is_some(),
				}
			})
			.collect();

		let (page_facts, is_fixed_snapshot) = {
			let state = page.read(cx);
			(state.facts.clone(), state.app.is_none())
		};
		let facts = if !page_facts.is_empty() || !is_fixed_snapshot {
			page_facts
		} else {
			// Fixed-snapshot fallback only: expose progress facts when no live graph store exists.
			progress
				.map(|p| {
					p.facts
						.iter()
						.enumerate()
						.map(|(i, f)| FactPick { id: SharedString::from(format!("fact_{i}")), name: f.name.clone(), statement: SharedString::default() })
						.collect()
				})
				.unwrap_or_default()
		};

		Self { frame, page, active_space, open_spaces, deadlines, total_deadlines, suggestions, facts }
	}
}

fn count_block_words(days_until: i64, due_ms: Option<i64>, now_ms: i64) -> (SharedString, SharedString) {
	let days = due_ms.map_or(days_until, |due| calendar_days(now_ms, due));
	if days <= 0 {
		(SharedString::from("Today"), SharedString::default())
	} else if days == 1 {
		(SharedString::from("1"), SharedString::from("day"))
	} else {
		(SharedString::from(days.to_string()), SharedString::from("days"))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn parse_graph_facts_reads_propositions_and_skips_nameless_rows() {
		let snap = json!({
			"propositions": [
				{ "id": "p1", "name": "Bayes' rule", "statement": "P(A|B) = P(B|A)P(A)/P(B)" },
				{ "id": "", "name": "Ignored" },
				{ "id": "p2", "name": "Base rate", "statement": "" }
			]
		});
		assert_eq!(
			parse_graph_facts(&snap),
			vec![
				FactPick { id: "p1".into(), name: "Bayes' rule".into(), statement: "P(A|B) = P(B|A)P(A)/P(B)".into() },
				FactPick { id: "p2".into(), name: "Base rate".into(), statement: "".into() },
			]
		);
	}
}
