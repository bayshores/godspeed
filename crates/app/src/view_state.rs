//! One owner for the app's remembered window and view state in `<data>/view-state.json`.
//!
//! Stores the window's bounds and mode, dragged pane widths, unsent lesson
//! drafts, Follow, text size, the views the learner picked and the edits left unsaved as the window
//! closed, under a version stamp. A file that is missing, damaged or unreadable falls back to safe
//! defaults, and one that is there is set aside first, so the next save never overwrites it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gs_base::fsx;
use gpui_kit::SharedString;
use gs_json::{Json, Obj};

use crate::derive::plan_window::{DEFAULT_COMPACT_ROWS, PlanCardSize};

const FILE_NAME: &str = "view-state.json";
const VERSION: i64 = 1;
/// Panes the app no longer draws: a width saved for one is dropped on read.
const GONE_PANES: [&str; 1] = ["activity"];
/// Views of parts the app no longer draws (the folder browser's open folders) or no longer lets the
/// learner open and shut (the right column), dropped on read.
const GONE_KEPT: [&str; 2] = ["tree-open:", "right-open:"];
/// The draft of the box that starts a new chat. The draft of a chat goes by the chat's id.
pub(crate) const NEW_CHAT_DRAFT: &str = "study:new";

/// The app's text-size stops.
pub(crate) const TEXT_SIZES: [f32; 8] = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
pub(crate) const DEFAULT_TEXT_SIZE: f32 = 1.0;

/// How the window was placed when last saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowMode {
	Windowed,
	Maximized,
	Fullscreen,
}

impl WindowMode {
	fn as_str(self) -> &'static str {
		match self {
			WindowMode::Windowed => "windowed",
			WindowMode::Maximized => "maximized",
			WindowMode::Fullscreen => "fullscreen",
		}
	}

	fn parse(raw: &str) -> Option<WindowMode> {
		match raw {
			"windowed" => Some(WindowMode::Windowed),
			"maximized" => Some(WindowMode::Maximized),
			"fullscreen" => Some(WindowMode::Fullscreen),
			_ => None,
		}
	}
}

/// The window's saved restore rectangle and mode.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedWindow {
	pub(crate) mode: WindowMode,
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) width: f32,
	pub(crate) height: f32,
	/// The id of the screen the window was on, since the Mac counts the place from that screen's own
	/// corner. `None` in a file from before screens were saved, or when the screen gave no id.
	pub(crate) screen: Option<String>,
}

/// Unsent picks for one open question inside a lesson.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuestionDraft {
	pub(crate) selected: Vec<usize>,
	pub(crate) confidence_index: Option<usize>,
	pub(crate) code: Option<String>,
	pub(crate) written: Option<String>,
}

impl QuestionDraft {
	/// True when the question draft holds no choices, no confidence pick, no non-blank code and no non-blank written answer.
	pub(crate) fn is_empty(&self) -> bool {
		self.selected.is_empty()
			&& self.confidence_index.is_none()
			&& self.code.as_deref().is_none_or(|code| code.trim().is_empty())
			&& self.written.as_deref().is_none_or(|text| text.trim().is_empty())
	}
}

/// Active tab inside a workspace's right column (`Plan`, `File`, or `Deadlines`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RightTab {
	Plan,
	File,
	#[default]
	Deadlines,
}

/// Open file currently inspected inside a workspace's right-column `File` tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenRightFile {
	pub(crate) file_id: SharedString,
	pub(crate) page: usize,
	pub(crate) opened_from_chat: bool,
}

/// Unsent composer text and waiting question picks for one lesson.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LessonDraft {
	pub(crate) composer: String,
	pub(crate) questions: BTreeMap<String, QuestionDraft>,
}

impl LessonDraft {
	/// True when the lesson draft has no non-blank text and no non-empty question picks.
	pub(crate) fn is_empty(&self) -> bool {
		self.composer.trim().is_empty() && self.questions.values().all(QuestionDraft::is_empty)
	}

	/// Takes back what was sent and never reached the chat: the words go ahead of any typed since,
	/// and the answer waits under its question unless a newer one is begun.
	fn put_back(&mut self, words: Option<String>, answer: Option<(SharedString, QuestionDraft)>) {
		if let Some(words) = words {
			self.composer = words_before(words, &self.composer);
		}
		if let Some((call_id, held)) = answer {
			self.questions.entry(call_id.to_string()).or_insert(held);
		}
	}
}

/// The `words` put back in a box that may hold `newer` ones, so that neither is lost.
pub(crate) fn words_before(words: String, newer: &str) -> String {
	if newer.trim().is_empty() { words } else { format!("{words}\n\n{newer}") }
}

/// The persisted state of the window and its views.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewState {
	pub(crate) window: Option<SavedWindow>,
	pub(crate) panes: BTreeMap<String, f32>,
	pub(crate) drafts: BTreeMap<String, LessonDraft>,
	pub(crate) follow: bool,
	pub(crate) text_size: f32,
	/// Views the learner picked, under the keys below: a space's Files view and open folders, a
	/// lesson's panel, the plan row open, and the mock code language.
	pub(crate) kept: BTreeMap<String, Json>,
	/// Active right-column tab per space, by its id.
	right_tabs: BTreeMap<String, RightTab>,
	/// File currently open in the right-column `File` tab per space, by its id.
	open_right_files: BTreeMap<String, OpenRightFile>,
}

impl Default for ViewState {
	fn default() -> Self {
		ViewState {
			window: None,
			panes: BTreeMap::new(),
			drafts: BTreeMap::new(),
			follow: true,
			text_size: DEFAULT_TEXT_SIZE,
			kept: BTreeMap::new(),
			right_tabs: BTreeMap::new(),
			open_right_files: BTreeMap::new(),
		}
	}
}

impl ViewState {
	/// Reads a saved pane width clamped to `[min, max]`, or `None` when none is saved.
	pub(crate) fn pane_width(&self, key: &str, min: f32, max: f32) -> Option<f32> {
		self.panes.get(key).copied().filter(|width| width.is_finite()).map(|width| width.clamp(min, max))
	}

	/// A view the learner picked under `key`, if any.
	pub(crate) fn kept(&self, key: &str) -> Option<&Json> {
		self.kept.get(key)
	}

	/// Whether the space's sidebar is open beside the page: as the learner left it, else `unpicked`.
	pub(crate) fn sidebar_open(&self, key: &str, unpicked: impl FnOnce() -> bool) -> bool {
		self.kept(&sidebar_open_key(key)).and_then(Json::as_bool).unwrap_or_else(unpicked)
	}

	/// Whether the right-column Plan card is compacted and how many rows it shows when compacted.
	pub(crate) fn plan_card_size(&self) -> PlanCardSize {
		let compact = self.kept(PLAN_COMPACT_KEY).and_then(Json::as_bool).unwrap_or(false);
		let rows = self.kept(PLAN_COMPACT_ROWS_KEY).and_then(as_usize).filter(|&n| n >= 1).unwrap_or(DEFAULT_COMPACT_ROWS);
		PlanCardSize::new(compact, rows)
	}

	/// Active right-column tab for `key` (defaults to `RightTab::Deadlines`).
	pub(crate) fn right_tab(&self, key: &str) -> RightTab {
		self.right_tabs.get(key).copied().unwrap_or_default()
	}

	/// Sets the active right-column tab for `key`.
	pub(crate) fn set_right_tab(&mut self, key: &str, tab: RightTab) {
		if tab == RightTab::default() {
			self.right_tabs.remove(key);
		} else {
			self.right_tabs.insert(key.to_owned(), tab);
		}
	}

	/// File currently open in the right-column `File` tab for `key`, if any.
	pub(crate) fn open_right_file(&self, key: &str) -> Option<&OpenRightFile> {
		self.open_right_files.get(key)
	}

	/// Sets or clears the file open in the right-column `File` tab for `key`.
	pub(crate) fn set_open_right_file(&mut self, key: &str, file: Option<OpenRightFile>) {
		match file {
			Some(file) => {
				self.open_right_files.insert(key.to_owned(), file);
			}
			None => {
				self.open_right_files.remove(key);
			}
		}
	}

	/// Stores a finite, positive pane width under `key`.
	pub(crate) fn set_pane_width(&mut self, key: impl Into<String>, width: f32) {
		if width.is_finite() && width > 0. {
			self.panes.insert(key.into(), width);
		}
	}

	/// Stores `draft` for `chat_id`, removing empty drafts so stale entries never linger.
	pub(crate) fn set_draft(&mut self, chat_id: impl Into<String>, mut draft: LessonDraft) {
		draft.questions.retain(|_, question| !question.is_empty());
		let chat_id = chat_id.into();
		if draft.is_empty() {
			self.drafts.remove(&chat_id);
		} else {
			self.drafts.insert(chat_id, draft);
		}
	}

	fn from_json(value: &Json) -> Option<ViewState> {
		let obj = value.as_obj()?;
		let mut state = ViewState {
			window: obj.get("window").and_then(parse_window),
			follow: obj.get("follow").and_then(Json::as_bool).unwrap_or(true),
			text_size: obj.get("text_size").and_then(as_finite_f32).map_or(DEFAULT_TEXT_SIZE, snap_text_size),
			..Default::default()
		};
		let panes = obj.get("panes").and_then(Json::as_obj).into_iter().flatten().filter(|(key, _)| !GONE_PANES.contains(&key.as_str()));
		for (key, width) in panes {
			if let Some(width) = as_finite_f32(width).filter(|w| *w > 0.) {
				state.panes.insert(key.clone(), width);
			}
		}
		if let Some(kept) = obj.get("kept").and_then(Json::as_obj) {
			state.kept = kept.iter().filter(|(key, _)| !GONE_KEPT.iter().any(|gone| key.starts_with(gone))).map(|(key, value)| (key.clone(), value.clone())).collect();
		}
		let mut renamed = Vec::new();
		for (key, raw) in obj.get("drafts").and_then(Json::as_obj).into_iter().flatten() {
			if let Some(draft) = parse_draft(raw).filter(|draft| !draft.is_empty()) {
				match draft_key_now(key) {
					Some((order, now)) => renamed.push((order, now, draft)),
					None => drop(state.drafts.insert(key.clone(), draft)),
				}
			}
		}
		// Words saved under an older name are the older words, so they never replace newer ones.
		renamed.sort_by_key(|(order, ..)| *order);
		for (_, now, draft) in renamed {
			state.drafts.entry(now).or_insert(draft);
		}
		Some(state)
	}

	fn to_json(&self) -> Json {
		let mut root = Obj::new();
		root.insert("version", VERSION);
		if let Some(window) = &self.window {
			let mut rect = Obj::new();
			rect.insert("mode", window.mode.as_str());
			rect.insert("x", f64::from(window.x));
			rect.insert("y", f64::from(window.y));
			rect.insert("width", f64::from(window.width));
			rect.insert("height", f64::from(window.height));
			if let Some(screen) = &window.screen {
				rect.insert("screen", screen.as_str());
			}
			root.insert("window", Json::Obj(rect));
		}
		let mut panes = Obj::new();
		for (key, width) in &self.panes {
			if width.is_finite() && *width > 0. {
				panes.insert(key.as_str(), f64::from(*width));
			}
		}
		if !panes.is_empty() {
			root.insert("panes", Json::Obj(panes));
		}
		let mut drafts = Obj::new();
		for (chat_id, draft) in &self.drafts {
			if let Some(encoded) = encode_draft(draft) {
				drafts.insert(chat_id.as_str(), encoded);
			}
		}
		if !drafts.is_empty() {
			root.insert("drafts", Json::Obj(drafts));
		}
		if !self.kept.is_empty() {
			let mut kept = Obj::new();
			for (key, value) in &self.kept {
				kept.insert(key.as_str(), value.clone());
			}
			root.insert("kept", Json::Obj(kept));
		}
		root.insert("follow", self.follow);
		root.insert("text_size", f64::from(snap_text_size(self.text_size)));
		Json::Obj(root)
	}
}

/// Holds the live `ViewState` and its optional file path under the data folder.
/// An in-memory store (`path: None`) never reads or writes disk.
pub(crate) struct ViewStateStore {
	path: Option<PathBuf>,
	state: ViewState,
	dirty: bool,
}

impl ViewStateStore {
	/// The path of the view-state file inside `data_dir`.
	pub(crate) fn path_in(data_dir: &Path) -> PathBuf {
		data_dir.join(FILE_NAME)
	}

	/// Loads `<path>`, giving defaults when it is missing. A file that is damaged or cannot be read
	/// may hold the only copy of a draft, so it is set aside. One that will not even move stays as
	/// it is, and this run saves nothing over it.
	pub(crate) fn load(path: PathBuf) -> ViewStateStore {
		let saved = match fsx::load_json(&path) {
			Ok(None) => Some(ViewState::default()),
			Ok(Some(parsed)) => ViewState::from_json(&parsed),
			Err(err) => {
				eprintln!("[view-state] could not read {}: {err}", path.display());
				None
			}
		};
		if saved.is_none() {
			fsx::set_aside_corrupt(&path);
			if path.exists() {
				return ViewStateStore::in_memory();
			}
		}
		let state = saved.unwrap_or_default();
		ViewStateStore { path: Some(path), state, dirty: false }
	}

	/// An in-memory store that never touches disk.
	pub(crate) fn in_memory() -> ViewStateStore {
		ViewStateStore { path: None, state: ViewState::default(), dirty: false }
	}

	pub(crate) fn has_path(&self) -> bool {
		self.path.is_some()
	}

	pub(crate) fn state(&self) -> &ViewState {
		&self.state
	}

	/// Updates the saved window bounds in memory and marks the store dirty for a debounced save.
	pub(crate) fn set_window(&mut self, window: SavedWindow) -> bool {
		if self.state.window.as_ref() == Some(&window) {
			return false;
		}
		self.state.window = Some(window);
		self.dirty = true;
		true
	}

	/// Updates one pane's dragged width and writes the file immediately.
	pub(crate) fn set_pane_width(&mut self, key: impl Into<String>, width: f32) {
		let key = key.into();
		if self.state.panes.get(&key) == Some(&width) {
			return;
		}
		self.state.set_pane_width(key, width);
		self.dirty = true;
		self.save();
	}

	/// Updates Follow and writes the file immediately.
	pub(crate) fn set_follow(&mut self, follow: bool) {
		if self.state.follow == follow {
			return;
		}
		self.state.follow = follow;
		self.dirty = true;
		self.save();
	}

	/// Updates the saved text-size zoom factor (snapped to `TEXT_SIZES`) and writes immediately.
	pub(crate) fn set_text_size(&mut self, value: f32) -> f32 {
		let snapped = snap_text_size(value);
		if (self.state.text_size - snapped).abs() < 0.001 {
			return snapped;
		}
		self.state.text_size = snapped;
		self.dirty = true;
		self.save();
		snapped
	}

	/// Keeps or, with None, forgets the view under `key`, and writes the file when it changed.
	pub(crate) fn set_kept(&mut self, key: String, value: Option<Json>) {
		if self.state.kept.get(&key) == value.as_ref() {
			return;
		}
		match value {
			Some(value) => self.state.kept.insert(key, value),
			None => self.state.kept.remove(&key),
		};
		self.dirty = true;
		self.save();
	}

	/// Persists whether the space's sidebar is open beside the page.
	pub(crate) fn set_sidebar_open(&mut self, key: &str, open: bool) {
		self.set_kept(sidebar_open_key(key), Some(Json::from(open)));
	}

	/// Toggles and persists whether the space's sidebar is open beside the page, `unpicked` until the
	/// learner picks, returning the new state.
	pub(crate) fn toggle_sidebar_open(&mut self, key: &str, unpicked: impl FnOnce() -> bool) -> bool {
		let next = !self.state.sidebar_open(key, unpicked);
		self.set_sidebar_open(key, next);
		next
	}

	/// Persists the right-column Plan card's compact state and preferred compact row count.
	pub(crate) fn set_plan_card_size(&mut self, size: PlanCardSize) {
		let compact = Json::from(size.compact);
		let rows = Json::from(size.compact_rows.max(1) as i64);
		if self.state.kept.get(PLAN_COMPACT_KEY) == Some(&compact) && self.state.kept.get(PLAN_COMPACT_ROWS_KEY) == Some(&rows) {
			return;
		}
		self.state.kept.insert(PLAN_COMPACT_KEY.to_owned(), compact);
		self.state.kept.insert(PLAN_COMPACT_ROWS_KEY.to_owned(), rows);
		self.dirty = true;
		self.save();
	}

	/// Updates the active right-column tab for `key`.
	pub(crate) fn set_right_tab(&mut self, key: &str, tab: RightTab) {
		self.state.set_right_tab(key, tab);
	}

	/// Updates the file open in the right-column `File` tab for `key`.
	pub(crate) fn set_open_right_file(&mut self, key: &str, file: Option<OpenRightFile>) {
		self.state.set_open_right_file(key, file);
	}

	/// Updates one lesson's saved draft and writes the file at once, also when these words are kept
	/// already and only their save still waited.
	pub(crate) fn set_draft(&mut self, chat_id: String, draft: LessonDraft) {
		self.set_typed_draft(chat_id, draft);
		self.flush();
	}

	/// Updates one lesson's draft in memory as the learner types, and tells whether it changed and
	/// so needs a `flush`.
	pub(crate) fn set_typed_draft(&mut self, chat_id: String, draft: LessonDraft) -> bool {
		let prev = self.state.drafts.get(&chat_id).cloned();
		self.state.set_draft(chat_id.clone(), draft);
		let changed = self.state.drafts.get(&chat_id) != prev.as_ref();
		self.dirty |= changed;
		changed
	}

	/// Puts what was sent to `chat_id` and never reached it back in that lesson's saved draft.
	pub(crate) fn put_back(&mut self, chat_id: &str, words: Option<String>, answer: Option<(SharedString, QuestionDraft)>) {
		let mut draft = self.state.drafts.get(chat_id).cloned().unwrap_or_default();
		draft.put_back(words, answer);
		self.set_draft(chat_id.to_owned(), draft);
	}

	/// Writes any pending in-memory changes synchronously.
	pub(crate) fn flush(&mut self) {
		if self.dirty {
			self.save();
		}
	}

	/// Atomically writes the current state to disk, logging any failure on stderr.
	pub(crate) fn save(&mut self) {
		let Some(path) = &self.path else {
			self.dirty = false;
			return;
		};
		let payload = self.state.to_json();
		if let Err(err) = fsx::write_json_atomic(path, &payload) {
			eprintln!("[view-state] could not save {}: {err}", path.display());
		} else {
			self.dirty = false;
		}
	}
}

/// The keys of the views kept in `ViewState::kept`.
pub(crate) const MOCK_LANGUAGE_KEY: &str = "mock-language";
pub(crate) const PLAN_COMPACT_KEY: &str = "plan-compact";
pub(crate) const PLAN_COMPACT_ROWS_KEY: &str = "plan-compact-rows";

/// The full instructions left changed and unsaved, each text under its path.
pub(crate) const INSTRUCTIONS_EDIT_KEY: &str = "instructions-edit";

/// What Edit space held changed and unsaved.
pub(crate) fn space_edit_key(space_id: &str) -> String {
	format!("space-edit:{space_id}")
}

/// What Edit deadline held changed and unsaved.
pub(crate) fn deadline_edit_key(space_id: &str, deadline_id: &str) -> String {
	format!("deadline-edit:{space_id}:{deadline_id}")
}

pub(crate) fn files_view_key(space_id: &str) -> String {
	format!("files-view:{space_id}")
}

pub(crate) fn files_collapsed_key(space_id: &str) -> String {
	format!("files-collapsed:{space_id}")
}

/// The newest file a scan found that the learner saw on the space's Files page.
pub(crate) fn files_seen_key(space_id: &str) -> String {
	format!("files-seen:{space_id}")
}

/// The newest file timestamp dismissed from the pinned "New files" sheet on a space's Files tab.
pub(crate) fn files_new_dismissed_key(space_id: &str) -> String {
	format!("files-new-dismissed:{space_id}")
}

pub(crate) fn dock_key(chat_id: &str) -> String {
	format!("dock:{chat_id}")
}

pub(crate) fn sidebar_open_key(key: &str) -> String {
	format!("left-open:{key}")
}

/// Snaps `value` to the nearest rung of `TEXT_SIZES`, falling back to `1.0` for non-finite or
/// non-positive numbers.
pub(crate) fn snap_text_size(value: f32) -> f32 {
	if !value.is_finite() || value <= 0. {
		return DEFAULT_TEXT_SIZE;
	}
	TEXT_SIZES[text_size_index(value)]
}

/// Moves one rung up (`dir > 0`) or down (`dir < 0`) along `TEXT_SIZES`, stopping at the ends.
pub(crate) fn step_text_size(from: f32, dir: i32) -> f32 {
	let at = text_size_index(snap_text_size(from));
	let next = match dir.cmp(&0) {
		std::cmp::Ordering::Greater => (at + 1).min(TEXT_SIZES.len() - 1),
		std::cmp::Ordering::Less => at.saturating_sub(1),
		std::cmp::Ordering::Equal => at,
	};
	TEXT_SIZES[next]
}

fn text_size_index(value: f32) -> usize {
	TEXT_SIZES.iter().enumerate().min_by(|(_, a), (_, b)| (**a - value).abs().total_cmp(&(**b - value).abs())).map_or(2, |(at, _)| at)
}

fn as_finite_f32(value: &Json) -> Option<f32> {
	let number = value.as_f64()? as f32;
	number.is_finite().then_some(number)
}

fn as_usize(value: &Json) -> Option<usize> {
	let n = value.as_i64()?;
	usize::try_from(n).ok()
}

fn parse_window(value: &Json) -> Option<SavedWindow> {
	let obj = value.as_obj()?;
	let mode = obj.get("mode").and_then(Json::as_str).and_then(WindowMode::parse)?;
	let screen = obj.get("screen").and_then(Json::as_str).map(str::to_owned);
	Some(SavedWindow { mode, x: as_finite_f32(obj.get("x")?)?, y: as_finite_f32(obj.get("y")?)?, width: as_finite_f32(obj.get("width")?)?, height: as_finite_f32(obj.get("height")?)?, screen })
}

/// Today's name of a draft saved by an app whose Ask page kept its own drafts, with its place in
/// line: the words under "study:" are newer than those under "ask:". None for a name still in use.
fn draft_key_now(key: &str) -> Option<(u8, String)> {
	if key == NEW_CHAT_DRAFT {
		return None;
	}
	let (order, chat) = key.strip_prefix("study:").map(|chat| (0, chat)).or_else(|| Some((1, key.strip_prefix("ask:")?)))?;
	Some((order, if chat == "new" { NEW_CHAT_DRAFT.to_owned() } else { chat.to_owned() }))
}

fn parse_draft(value: &Json) -> Option<LessonDraft> {
	let obj = value.as_obj()?;
	let composer = obj.get("composer").and_then(Json::as_str).unwrap_or_default().to_owned();
	let mut questions = BTreeMap::new();
	for (id, raw) in obj.get("questions").and_then(Json::as_obj).into_iter().flatten() {
		if let Some(question) = parse_question_draft(raw).filter(|q| !q.is_empty()) {
			questions.insert(id.clone(), question);
		}
	}
	Some(LessonDraft { composer, questions })
}

fn parse_question_draft(value: &Json) -> Option<QuestionDraft> {
	let obj = value.as_obj()?;
	let selected = obj.get("selected").map(|items| items.items().iter().filter_map(as_usize).collect()).unwrap_or_default();
	let confidence_index = obj.get("confidence_index").and_then(as_usize);
	let code = obj.get("code").and_then(Json::as_str).filter(|code| !code.trim().is_empty()).map(str::to_owned);
	let written = obj.get("written").and_then(Json::as_str).filter(|text| !text.trim().is_empty()).map(str::to_owned);
	Some(QuestionDraft { selected, confidence_index, code, written })
}

fn encode_draft(draft: &LessonDraft) -> Option<Json> {
	let mut questions = Obj::new();
	for (id, question) in &draft.questions {
		if question.is_empty() {
			continue;
		}
		let mut q = Obj::new();
		q.insert("selected", Json::Arr(question.selected.iter().map(|&index| Json::from(index as i64)).collect()));
		if let Some(confidence) = question.confidence_index {
			q.insert("confidence_index", confidence as i64);
		}
		if let Some(code) = question.code.as_deref().filter(|code| !code.trim().is_empty()) {
			q.insert("code", code);
		}
		if let Some(written) = question.written.as_deref().filter(|text| !text.trim().is_empty()) {
			q.insert("written", written);
		}
		questions.insert(id.as_str(), Json::Obj(q));
	}
	if draft.composer.trim().is_empty() && questions.is_empty() {
		return None;
	}
	let mut out = Obj::new();
	out.insert("composer", draft.composer.as_str());
	if !questions.is_empty() {
		out.insert("questions", Json::Obj(questions));
	}
	Some(Json::Obj(out))
}

#[cfg(test)]
mod tests {
	use gs_base::ids;
	use gs_json::json;

	use super::*;

	struct TempDir(PathBuf);

	impl TempDir {
		fn new(tag: &str) -> Self {
			let dir = std::env::temp_dir().join(format!("gs-view-state-{tag}-{}", ids::uuid()));
			std::fs::create_dir_all(&dir).unwrap();
			TempDir(dir)
		}
	}

	impl Drop for TempDir {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	/// What never reached its chat goes back ahead of newer words and never over a newer answer.
	#[test]
	fn what_was_not_sent_goes_back_beside_what_is_newer() {
		let answer = |at: usize| QuestionDraft { selected: vec![at], ..QuestionDraft::default() };
		let mut store = ViewStateStore::in_memory();
		store.put_back("chat_1", Some("What is a set?".to_owned()), Some((SharedString::from("q_1"), answer(0))));
		let draft = store.state().drafts["chat_1"].clone();
		assert_eq!((draft.composer.as_str(), &draft.questions["q_1"]), ("What is a set?", &answer(0)));

		store.put_back("chat_1", Some("Wait.".to_owned()), Some((SharedString::from("q_1"), answer(1))));
		let draft = &store.state().drafts["chat_1"];
		assert_eq!((draft.composer.as_str(), &draft.questions["q_1"]), ("Wait.\n\nWhat is a set?", &answer(0)));

		store.put_back("chat_2", None, None);
		assert!(!store.state().drafts.contains_key("chat_2"), "an empty draft was kept");
	}

	/// Words being typed wait in memory for a flush. A draft saved at once takes the disk with it,
	/// also when its words are the ones that waited, and a cleared draft is gone from the disk.
	#[test]
	fn typed_words_wait_for_a_flush_and_a_saved_draft_does_not() {
		let dir = TempDir::new("typed");
		let path = ViewStateStore::path_in(&dir.0);
		let on_disk = || ViewStateStore::load(path.clone()).state().drafts.get("chat_1").map(|draft| draft.composer.clone());
		let draft = |words: &str| LessonDraft { composer: words.to_owned(), questions: BTreeMap::new() };
		let mut store = ViewStateStore::load(path.clone());

		assert!(store.set_typed_draft("chat_1".to_owned(), draft("Why")));
		assert!(!store.set_typed_draft("chat_1".to_owned(), draft("Why")), "the same words need no save of their own");
		assert_eq!((store.state().drafts["chat_1"].composer.as_str(), on_disk()), ("Why", None));
		store.set_draft("chat_1".to_owned(), draft("Why"));
		assert_eq!(on_disk().as_deref(), Some("Why"), "words that still waited were taken for saved");

		store.set_typed_draft("chat_1".to_owned(), draft("Why so?"));
		store.flush();
		assert_eq!(on_disk().as_deref(), Some("Why so?"));
		store.set_typed_draft("chat_1".to_owned(), draft("Why so? And"));
		store.set_draft("chat_1".to_owned(), LessonDraft::default());
		assert_eq!(on_disk(), None, "a cleared draft stayed on the disk");
	}

	#[test]
	fn every_field_round_trips_and_empty_drafts_are_pruned_on_save() {
		let dir = TempDir::new("round-trip");
		let path = ViewStateStore::path_in(&dir.0);
		let mut store = ViewStateStore::load(path.clone());
		assert!(store.state().follow, "Follow defaults to on");
		assert_eq!(store.state().text_size, 1.0);

		store.state.window = Some(SavedWindow { mode: WindowMode::Maximized, x: 40., y: 60., width: 1440., height: 900., screen: Some("screen-2".to_owned()) });
		store.state.set_pane_width("lesson-dock", 380.);
		store.state.set_draft(
			"chat_active",
			LessonDraft {
				composer: "Checking Bayes' rule".to_owned(),
				questions: BTreeMap::from([
					("q_1".to_owned(), QuestionDraft { selected: vec![1, 3], confidence_index: Some(2), code: Some("return x * 2;".to_owned()), written: None }),
					("q_written".to_owned(), QuestionDraft { selected: Vec::new(), confidence_index: None, code: None, written: Some("P(A|B) = P(B|A)P(A)/P(B)".to_owned()) }),
					("q_empty".to_owned(), QuestionDraft { selected: Vec::new(), confidence_index: None, code: Some("   ".to_owned()), written: Some("  \n ".to_owned()) }),
				]),
			},
		);
		store.state.drafts.insert("chat_blank".to_owned(), LessonDraft { composer: "   \n ".to_owned(), questions: BTreeMap::new() });
		store.state.follow = false;
		store.state.text_size = 1.25;
		store.set_kept(MOCK_LANGUAGE_KEY.to_owned(), Some(Json::from("python")));
		store.set_kept(MOCK_LANGUAGE_KEY.to_owned(), None);
		store.save();

		let raw = fsx::read_json(&path).expect("saved JSON is readable");
		assert_eq!(raw["version"].as_i64(), Some(VERSION));
		assert!(raw["drafts"].as_obj().is_some_and(|drafts| !drafts.contains_key("chat_blank")));

		let reloaded = ViewStateStore::load(path);
		let got = reloaded.state();
		assert_eq!(got.window, Some(SavedWindow { mode: WindowMode::Maximized, x: 40., y: 60., width: 1440., height: 900., screen: Some("screen-2".to_owned()) }));
		assert_eq!(got.pane_width("lesson-dock", 260., 560.), Some(380.));
		assert_eq!(got.pane_width("lesson-dock", 260., 340.), Some(340.), "pane width clamps to caller bounds");
		assert!(!got.follow);
		assert_eq!(got.text_size, 1.25);
		assert_eq!(got.kept(MOCK_LANGUAGE_KEY), None, "a forgotten view stays forgotten");
		assert_eq!(got.drafts.len(), 1, "blank draft was pruned on save");
		let draft = got.drafts.get("chat_active").expect("active draft survives");
		assert_eq!(draft.composer, "Checking Bayes' rule");
		assert_eq!(draft.questions.len(), 2, "empty question draft was pruned while written draft survived");
		assert_eq!(
			draft.questions.get("q_1"),
			Some(&QuestionDraft { selected: vec![1, 3], confidence_index: Some(2), code: Some("return x * 2;".to_owned()), written: None })
		);
		assert_eq!(
			draft.questions.get("q_written"),
			Some(&QuestionDraft { selected: Vec::new(), confidence_index: None, code: None, written: Some("P(A|B) = P(B|A)P(A)/P(B)".to_owned()) })
		);
	}

	/// A file from before the window's screen was saved still opens the window at its size.
	#[test]
	fn a_saved_window_without_a_screen_loads() {
		let window = parse_window(&json!({ "mode": "windowed", "x": 40, "y": 60, "width": 1280, "height": 820 }));
		assert_eq!(window, Some(SavedWindow { mode: WindowMode::Windowed, x: 40., y: 60., width: 1280., height: 820., screen: None }));
	}

	#[test]
	fn legacy_question_draft_without_written_loads_and_workspace_panels_round_trip() {
		let dir = TempDir::new("legacy-and-panels");
		let path = ViewStateStore::path_in(&dir.0);
		let legacy = r#"{
			"version": 1,
			"drafts": {
				"chat_legacy": {
					"composer": "",
					"questions": {
						"q_old": { "selected": [0], "confidence_index": 1 }
					}
				}
			}
		}"#;
		fsx::write_text_atomic(&path, legacy).unwrap();

		let mut store = ViewStateStore::load(path.clone());
		let q_old = store.state().drafts.get("chat_legacy").and_then(|d| d.questions.get("q_old"));
		assert_eq!(q_old, Some(&QuestionDraft { selected: vec![0], confidence_index: Some(1), code: None, written: None }));

		// Workspace defaults: the sidebar as the space says until picked, Deadlines tab, no open right
		// file. Each space keeps its own.
		let (space_key, other_key) = ("spc_prob", "spc_lin");
		assert!(store.state().sidebar_open(other_key, || true));
		assert!(store.state().sidebar_open(space_key, || true));
		assert!(!store.state().sidebar_open(space_key, || false), "an empty space's sidebar is open before any pick");
		assert_eq!(store.state().right_tab(space_key), RightTab::Deadlines);
		assert_eq!(store.state().open_right_file(space_key), None);

		assert!(!store.toggle_sidebar_open(other_key, || true));
		store.set_right_tab(space_key, RightTab::Plan);
		assert_eq!(store.state().right_tab(space_key), RightTab::Plan);
		store.set_right_tab(space_key, RightTab::File);
		assert_eq!(store.state().right_tab(space_key), RightTab::File);
		let file = OpenRightFile { file_id: "f_l1".into(), page: 4, opened_from_chat: true };
		store.set_open_right_file(space_key, Some(file.clone()));
		assert_eq!(store.state().open_right_file(space_key), Some(&file));
		store.set_open_right_file(space_key, None);
		assert_eq!(store.state().open_right_file(space_key), None);

		// Reload from disk and verify the sidebar's open flags persisted.
		let reloaded = ViewStateStore::load(path);
		assert!(!reloaded.state().sidebar_open(other_key, || true));
		assert!(reloaded.state().sidebar_open(space_key, || true));
	}

	#[test]
	fn unsent_words_saved_under_an_older_name_are_found_under_todays() {
		let dir = TempDir::new("old-draft-names");
		let path = ViewStateStore::path_in(&dir.0);
		let saved = |names: &[&str]| {
			let drafts: Vec<String> = names.iter().map(|name| format!(r#""{name}": {{ "composer": "words of {name}" }}"#)).collect();
			format!(r#"{{ "version": 1, "drafts": {{ {} }} }}"#, drafts.join(", "))
		};
		let words = |store: &ViewStateStore| -> Vec<(String, String)> {
			store.state().drafts.iter().map(|(name, draft)| (name.clone(), draft.composer.clone())).collect()
		};
		let text = saved(&["ask:new", "ask:chat_1", "study:chat_2", "ask:chat_3", "chat_3", "ask:chat_4", "study:chat_4"]);
		fsx::write_text_atomic(&path, &text).unwrap();
		let mut store = ViewStateStore::load(path.clone());
		let wanted = [
			("chat_1", "words of ask:chat_1"),
			("chat_2", "words of study:chat_2"),
			("chat_3", "words of chat_3"),
			("chat_4", "words of study:chat_4"),
			(NEW_CHAT_DRAFT, "words of ask:new"),
		]
		.map(|(name, words)| (name.to_owned(), words.to_owned()));
		assert_eq!(words(&store), wanted);
		store.toggle_sidebar_open("spc_a", || true);
		assert_eq!(words(&ViewStateStore::load(path.clone())), wanted, "the names changed again on the way to the disk");

		fsx::write_text_atomic(&path, &saved(&["ask:new", "study:new"])).unwrap();
		let newer = [(NEW_CHAT_DRAFT.to_owned(), "words of study:new".to_owned())];
		assert_eq!(words(&ViewStateStore::load(path)), newer);
	}

	#[test]
	fn what_was_saved_for_a_part_the_app_no_longer_draws_is_dropped_on_read() {
		let dir = TempDir::new("gone-pane");
		let path = ViewStateStore::path_in(&dir.0);
		fsx::write_text_atomic(&path, r#"{ "version": 1, "panes": { "activity": 320, "file-tree": 280 }, "kept": { "tree-open:spc_a": ["Week 1"], "right-open:spc_a": false, "mock-language": "Python" } }"#).unwrap();
		let store = ViewStateStore::load(path);
		assert_eq!(store.state().panes, BTreeMap::from([("file-tree".to_owned(), 280.)]));
		assert!(store.state().kept("tree-open:spc_a").is_none(), "the folder browser's open folders were read back");
		assert!(store.state().kept("right-open:spc_a").is_none(), "the right column's old open flag was read back");
		assert!(store.state().kept(MOCK_LANGUAGE_KEY).is_some(), "a view still drawn was dropped");
	}

	#[test]
	fn corrupt_file_is_set_aside_and_returns_defaults() {
		let dir = TempDir::new("corrupt");
		let path = ViewStateStore::path_in(&dir.0);
		fsx::write_text_atomic(&path, "{ not valid json").unwrap();

		let store = ViewStateStore::load(path.clone());
		assert_eq!(*store.state(), ViewState::default());
		assert!(!path.exists(), "broken file was renamed away");
		let backups: Vec<String> = std::fs::read_dir(&dir.0).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
		assert_eq!(backups.len(), 1);
		assert!(backups[0].starts_with("view-state.json.corrupt-"), "unexpected backup name: {backups:?}");

		// A valid JSON value that is not an object is also set aside.
		fsx::write_text_atomic(&path, "[1, 2, 3]").unwrap();
		let second = ViewStateStore::load(path.clone());
		assert_eq!(*second.state(), ViewState::default());
		assert!(!path.exists(), "non-object JSON was set aside");
	}

	#[test]
	fn a_file_that_cannot_be_read_is_set_aside_before_anything_is_saved() {
		let dir = TempDir::new("unreadable");
		let path = ViewStateStore::path_in(&dir.0);
		// A folder in the place of the file, which no system reads as a file.
		std::fs::create_dir(&path).unwrap();
		gs_base::fsx::write_text_atomic(&path.join("drafts"), "Unsent words").unwrap();

		let mut store = ViewStateStore::load(path.clone());
		assert_eq!(*store.state(), ViewState::default());
		store.set_plan_card_size(PlanCardSize::new(true, 5));
		assert_eq!(ViewStateStore::load(path).state().plan_card_size(), PlanCardSize::new(true, 5), "this run's changes were not saved");
		let kept: Vec<PathBuf> = std::fs::read_dir(&dir.0).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains(".corrupt-")).collect();
		assert_eq!(kept.len(), 1);
		assert_eq!(std::fs::read_to_string(kept[0].join("drafts")).unwrap(), "Unsent words");
	}

	/// A folder that takes no changes keeps the file where it is.
	#[cfg(unix)]
	#[test]
	fn a_damaged_file_that_cannot_be_set_aside_is_not_saved_over() {
		use std::os::unix::fs::PermissionsExt;
		let dir = TempDir::new("stuck");
		let path = ViewStateStore::path_in(&dir.0);
		fsx::write_text_atomic(&path, "{ \"drafts\": unsent words").unwrap();
		let set_mode = |mode| std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(mode)).unwrap();
		set_mode(0o555);
		let mut store = ViewStateStore::load(path.clone());
		set_mode(0o755);
		store.set_plan_card_size(PlanCardSize::new(true, 5));
		store.flush();
		assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ \"drafts\": unsent words");
	}

	#[test]
	fn text_size_snaps_rejects_invalid_values_and_stops_at_the_ends() {
		for (input, want) in [(f32::NAN, 1.0), (f32::INFINITY, 1.0), (-0.5, 1.0), (0.0, 1.0), (1.24, 1.25), (0.2, 0.75), (9.0, 2.0)] {
			assert_eq!(snap_text_size(input), want);
		}
		for (from, dir, want) in [(1.0, 1, 1.1), (1.0, -1, 0.9), (2.0, 1, 2.0), (0.75, -1, 0.75), (1.3, 1, 1.5), (1.3, -1, 1.1), (1.25, 0, 1.25)] {
			assert_eq!(step_text_size(from, dir), want);
		}
	}

	#[test]
	fn plan_card_size_defaults_and_round_trips_through_disk() {
		let dir = TempDir::new("plan-card-size");
		let path = ViewStateStore::path_in(&dir.0);
		let mut store = ViewStateStore::load(path.clone());
		assert_eq!(store.state().plan_card_size(), PlanCardSize::default());

		let custom = PlanCardSize::new(true, 5);
		store.set_plan_card_size(custom);
		assert_eq!(store.state().plan_card_size(), custom);

		let reloaded = ViewStateStore::load(path.clone());
		assert_eq!(reloaded.state().plan_card_size(), custom);

		// Invalid saved zero or negative row count falls back safely to default.
		fsx::write_text_atomic(&path, r#"{ "version": 1, "kept": { "plan-compact": true, "plan-compact-rows": 0 } }"#).unwrap();
		let sanitized = ViewStateStore::load(path);
		assert_eq!(sanitized.state().plan_card_size(), PlanCardSize::new(true, DEFAULT_COMPACT_ROWS));
	}
}
