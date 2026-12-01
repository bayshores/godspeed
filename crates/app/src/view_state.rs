//! One owner for the app's remembered window and view state in `<data>/view-state.json`.
//!
//! Stores the window's bounds and mode, dragged pane widths, folded sections, unsent lesson
//! drafts, Follow, text size and the views the learner picked under a version stamp. Missing or damaged files fall back to safe
//! defaults, setting a damaged file aside so the next save never overwrites it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gs_base::fsx;
use gpui_kit::SharedString;
use gs_json::{Json, Obj};

const FILE_NAME: &str = "view-state.json";
const VERSION: i64 = 1;

/// The app's text-size stops, matching `LADDER` in `text-size-model.ts` and `crates/shell/src/zoom.rs`.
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SavedWindow {
	pub(crate) mode: WindowMode,
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) width: f32,
	pub(crate) height: f32,
}

/// Unsent picks for one open question inside a lesson.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuestionDraft {
	pub(crate) selected: Vec<usize>,
	pub(crate) confidence_index: Option<usize>,
	pub(crate) code: Option<String>,
}

impl QuestionDraft {
	/// True when the question draft holds no choices, no confidence pick and no non-blank code.
	pub(crate) fn is_empty(&self) -> bool {
		self.selected.is_empty() && self.confidence_index.is_none() && self.code.as_deref().is_none_or(|code| code.trim().is_empty())
	}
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
}

/// The persisted state of the window and its views.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewState {
	pub(crate) window: Option<SavedWindow>,
	pub(crate) panes: BTreeMap<String, f32>,
	pub(crate) folds: BTreeMap<String, bool>,
	pub(crate) drafts: BTreeMap<String, LessonDraft>,
	pub(crate) follow: bool,
	pub(crate) text_size: f32,
	/// Views the learner picked, under the keys below: a space's Files view and open folders, a
	/// lesson's panel, the plan row open, the mock code language and the next Ask chat's model.
	pub(crate) kept: BTreeMap<String, Json>,
}

impl Default for ViewState {
	fn default() -> Self {
		ViewState { window: None, panes: BTreeMap::new(), folds: BTreeMap::new(), drafts: BTreeMap::new(), follow: true, text_size: DEFAULT_TEXT_SIZE, kept: BTreeMap::new() }
	}
}

impl ViewState {
	/// Reads a saved pane width clamped to `[min, max]`, or `None` when none is saved.
	pub(crate) fn pane_width(&self, key: &str, min: f32, max: f32) -> Option<f32> {
		self.panes.get(key).copied().filter(|width| width.is_finite()).map(|width| width.clamp(min, max))
	}

	/// Reads a saved fold state for `key`, or `None` to use the section's default.
	pub(crate) fn fold(&self, key: &str) -> Option<bool> {
		self.folds.get(key).copied()
	}

	/// A view the learner picked under `key`, if any.
	pub(crate) fn kept(&self, key: &str) -> Option<&Json> {
		self.kept.get(key)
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
		for (key, width) in obj.get("panes").and_then(Json::as_obj).into_iter().flatten() {
			if let Some(width) = as_finite_f32(width).filter(|w| *w > 0.) {
				state.panes.insert(key.clone(), width);
			}
		}
		for (key, open) in obj.get("folds").and_then(Json::as_obj).into_iter().flatten() {
			if let Some(open) = open.as_bool() {
				state.folds.insert(key.clone(), open);
			}
		}
		if let Some(kept) = obj.get("kept").and_then(Json::as_obj) {
			state.kept = kept.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
		}
		for (chat_id, raw) in obj.get("drafts").and_then(Json::as_obj).into_iter().flatten() {
			if let Some(draft) = parse_draft(raw).filter(|draft| !draft.is_empty()) {
				state.drafts.insert(chat_id.clone(), draft);
			}
		}
		Some(state)
	}

	fn to_json(&self) -> Json {
		let mut root = Obj::new();
		root.insert("version", VERSION);
		if let Some(window) = self.window {
			let mut rect = Obj::new();
			rect.insert("mode", window.mode.as_str());
			rect.insert("x", f64::from(window.x));
			rect.insert("y", f64::from(window.y));
			rect.insert("width", f64::from(window.width));
			rect.insert("height", f64::from(window.height));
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
		if !self.folds.is_empty() {
			let mut folds = Obj::new();
			for (key, open) in &self.folds {
				folds.insert(key.as_str(), *open);
			}
			root.insert("folds", Json::Obj(folds));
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

	/// Loads `<path>`, setting aside a damaged file and returning defaults when missing or broken.
	pub(crate) fn load(path: PathBuf) -> ViewStateStore {
		let state = match fsx::read_json_or_set_aside(&path) {
			None => ViewState::default(),
			Some(parsed) => match ViewState::from_json(&parsed) {
				Some(state) => state,
				None => {
					fsx::set_aside_corrupt(&path);
					ViewState::default()
				}
			},
		};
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
		if self.state.window == Some(window) {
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

	/// Updates one fold key and writes the file immediately.
	pub(crate) fn set_fold(&mut self, key: String, open: bool) {
		if self.state.folds.get(&key) == Some(&open) {
			return;
		}
		self.state.folds.insert(key, open);
		self.dirty = true;
		self.save();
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

	/// Updates one lesson's saved draft and writes the file immediately when changed.
	pub(crate) fn set_draft(&mut self, chat_id: String, draft: LessonDraft) {
		let prev = self.state.drafts.get(&chat_id).cloned();
		self.state.set_draft(chat_id.clone(), draft);
		if self.state.drafts.get(&chat_id) != prev.as_ref() {
			self.dirty = true;
			self.save();
		}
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
pub(crate) const PLAN_OPEN_KEY: &str = "plan-open";
pub(crate) const MOCK_LANGUAGE_KEY: &str = "mock-language";
pub(crate) const NEXT_MODEL_KEY: &str = "ask-next-model";

pub(crate) fn files_view_key(space_id: &str) -> String {
	format!("files-view:{space_id}")
}

pub(crate) fn files_collapsed_key(space_id: &str) -> String {
	format!("files-collapsed:{space_id}")
}

pub(crate) fn tree_open_key(space_id: &str) -> String {
	format!("tree-open:{space_id}")
}

pub(crate) fn dock_key(chat_id: &str) -> String {
	format!("dock:{chat_id}")
}

/// A kept list of names, such as a space's open folders; anything else reads as none.
pub(crate) fn kept_names(view: &ViewState, key: &str) -> Vec<SharedString> {
	view.kept(key).map(Json::items).unwrap_or_default().iter().filter_map(|name| name.as_str().map(|s| SharedString::from(s.to_owned()))).collect()
}

/// A list of names as a kept value; an empty list keeps nothing.
pub(crate) fn names_kept<'a>(names: impl IntoIterator<Item = &'a SharedString>) -> Option<Json> {
	let mut names: Vec<&str> = names.into_iter().map(SharedString::as_ref).collect();
	names.sort_unstable();
	(!names.is_empty()).then(|| names.into_iter().collect::<Json>())
}

/// The fold key for a day group on a space's Progress page.
pub(crate) fn progress_fold_key(space_id: &str, group_key: &str) -> String {
	format!("progress:{space_id}:{group_key}")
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
	Some(SavedWindow { mode, x: as_finite_f32(obj.get("x")?)?, y: as_finite_f32(obj.get("y")?)?, width: as_finite_f32(obj.get("width")?)?, height: as_finite_f32(obj.get("height")?)? })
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
	Some(QuestionDraft { selected, confidence_index, code })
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

	#[test]
	fn every_field_round_trips_and_empty_drafts_are_pruned_on_save() {
		let dir = TempDir::new("round-trip");
		let path = ViewStateStore::path_in(&dir.0);
		let mut store = ViewStateStore::load(path.clone());
		assert!(store.state().follow, "Follow defaults to on");
		assert_eq!(store.state().text_size, 1.0);

		store.state.window = Some(SavedWindow { mode: WindowMode::Maximized, x: 40., y: 60., width: 1440., height: 900. });
		store.state.set_pane_width("activity", 380.);
		store.state.folds.insert(progress_fold_key("spc_prob", "Today"), false);
		store.state.set_draft(
			"chat_active",
			LessonDraft {
				composer: "Checking Bayes' rule".to_owned(),
				questions: BTreeMap::from([
					("q_1".to_owned(), QuestionDraft { selected: vec![1, 3], confidence_index: Some(2), code: Some("return x * 2;".to_owned()) }),
					("q_empty".to_owned(), QuestionDraft { selected: Vec::new(), confidence_index: None, code: Some("   ".to_owned()) }),
				]),
			},
		);
		store.state.drafts.insert("chat_blank".to_owned(), LessonDraft { composer: "   \n ".to_owned(), questions: BTreeMap::new() });
		store.state.follow = false;
		store.state.text_size = 1.25;
		store.set_kept(tree_open_key("spc_prob"), names_kept(&[SharedString::from("week 2"), SharedString::from("notes")]));
		store.set_kept(PLAN_OPEN_KEY.to_owned(), Some(Json::from(true)));
		store.set_kept(PLAN_OPEN_KEY.to_owned(), None);
		store.save();

		let raw = fsx::read_json(&path).expect("saved JSON is readable");
		assert_eq!(raw["version"].as_i64(), Some(VERSION));
		assert!(raw["drafts"].as_obj().is_some_and(|drafts| !drafts.contains_key("chat_blank")));

		let reloaded = ViewStateStore::load(path);
		let got = reloaded.state();
		assert_eq!(got.window, Some(SavedWindow { mode: WindowMode::Maximized, x: 40., y: 60., width: 1440., height: 900. }));
		assert_eq!(got.pane_width("activity", 260., 560.), Some(380.));
		assert_eq!(got.pane_width("activity", 260., 340.), Some(340.), "pane width clamps to caller bounds");
		assert_eq!(got.fold(&progress_fold_key("spc_prob", "Today")), Some(false));
		assert!(!got.follow);
		assert_eq!(got.text_size, 1.25);
		assert_eq!(kept_names(got, &tree_open_key("spc_prob")), ["notes", "week 2"], "kept names come back sorted");
		assert_eq!(got.kept(PLAN_OPEN_KEY), None, "a forgotten view stays forgotten");
		assert_eq!(got.drafts.len(), 1, "blank draft was pruned on save");
		let draft = got.drafts.get("chat_active").expect("active draft survives");
		assert_eq!(draft.composer, "Checking Bayes' rule");
		assert_eq!(draft.questions.len(), 1, "empty question draft was pruned");
		assert_eq!(draft.questions.get("q_1"), Some(&QuestionDraft { selected: vec![1, 3], confidence_index: Some(2), code: Some("return x * 2;".to_owned()) }));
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
	fn text_size_snaps_rejects_invalid_values_and_stops_at_the_ends() {
		for (input, want) in [(f32::NAN, 1.0), (f32::INFINITY, 1.0), (-0.5, 1.0), (0.0, 1.0), (1.24, 1.25), (0.2, 0.75), (9.0, 2.0)] {
			assert_eq!(snap_text_size(input), want);
		}
		for (from, dir, want) in [(1.0, 1, 1.1), (1.0, -1, 0.9), (2.0, 1, 2.0), (0.75, -1, 0.75), (1.3, 1, 1.5), (1.3, -1, 1.1), (1.25, 0, 1.25)] {
			assert_eq!(step_text_size(from, dir), want);
		}
	}
}
