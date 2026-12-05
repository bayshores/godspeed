//! State and service actions for the Space Files tab (`Place::Space { page: SpacePage::Files }`).
//!
//! Owns the active space's `SpaceFilesData`, live `SpaceTreeData`, Find query, multi-file Study
//! picks, Search-inside-files results, linked-folder form, and file mutations. Tree selection,
//! inline preview, and edit actions live in `pages/files_tree.rs`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, point, px};
use gs_base::events::EventKind;
use gs_core::spaces::file_state::FileKind;
use gs_json::Json;

use crate::later::update_later;
use crate::bridge;
use crate::frame::{Frame, keep_later};
use crate::view_state::{files_collapsed_key, files_new_dismissed_key, files_view_key, kept_names, names_kept};
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::files_tab::model::{FULL_LINE, FileConfirm, FilesViewMode, RowPick, grouped_and_filtered, keep_listed, pick_of, toggle_pick};
use crate::motion::moment::Moment;
use crate::pages::files_cache::FilesRenderCache;
use crate::pages::files_state::TreeBrowseState;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::{FilePreviewData, PreviewTarget, SearchFilesResult, SpaceFile, SpaceFilesData, SpaceTreeData};
use crate::records::files_ops::{
	build_facts_now, copy_paths_into_space, decide_waiting_files_now, link_folder_now, read_space_files, read_space_tree, remove_file_now, retry_file_now, set_kind_now, trash_entry_now, unlink_folder_now,
};

const FILE_EVENTS: &[EventKind] = &[
	EventKind::SpacesChanged,
	EventKind::FilesAdded,
	EventKind::FilesRemoved,
	EventKind::FolderTreeChanged,
	EventKind::ProposalsChanged,
	EventKind::RecordChanged,
];

pub(crate) struct FilesPage {
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(crate) frame: WeakEntity<Frame>,
	pub(super) window: AnyWindowHandle,
	pub(crate) space_id: Option<SharedString>,
	active: bool,
	pub(crate) record: Read<Rc<SpaceFilesData>>,
	pub(crate) tree: Read<Rc<SpaceTreeData>>,
	pub(super) record_version: u64,
	pub(super) tree_version: u64,
	pub(super) render_cache: RefCell<FilesRenderCache>,
	pub(crate) view_mode: FilesViewMode,
	pub(crate) find_input: Entity<InputState>,
	pub(crate) find_query: String,
	/// Find is open in the top bar.
	pub(crate) finding: bool,
	pub(crate) collapsed: HashSet<SharedString>,
	/// Set for a new space until its kept view and folded groups are read.
	kept_unread: bool,
	pub(crate) new_dismissed_at: Option<String>,
	pub(crate) new_leaving: Option<Moment>,
	pub(crate) show_all_new: bool,
	pub(crate) show_all_recent: bool,
	pub(crate) highlighted_file: Option<SharedString>,
	pub(super) pending_jump_file: Option<SharedString>,
	pub(crate) picking: bool,
	pub(crate) picked: Vec<SharedString>,
	pub(crate) study_error: Option<SharedString>,
	pub(crate) browse: TreeBrowseState,
	pub(crate) preview: Option<Read<FilePreviewData>>,
	pub(crate) preview_target: Option<PreviewTarget>,
	pub(crate) preview_md_raw: bool,
	pub(crate) preview_pdf_page: usize,
	pub(crate) preview_pdf_pages: HashMap<(PreviewTarget, usize), Arc<[u8]>>,
	pub(super) preview_pdf_order: Vec<(PreviewTarget, usize)>,
	pub(crate) preview_pdf_error: Option<SharedString>,
	pub(crate) preview_md_view: Option<Entity<TeacherText>>,
	pub(crate) tree_edit_input: Entity<InputState>,
	pub(crate) search_inside: Option<Read<SearchFilesResult>>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) scroll: ScrollHandle,
	_events: Task<()>,
	_read_files: Task<()>,
	_read_tree: Task<()>,
	pub(super) _read_preview: Task<()>,
	pub(super) _read_pdf_page: Task<()>,
	pub(super) _search_task: Task<()>,
	_mutate: Task<()>,
	_picker: Task<()>,
	_minute: Task<()>,
	pub(super) _highlight: Task<()>,
	pub(super) _dismiss_new: Task<()>,
	_subs: Vec<Subscription>,
}

impl FilesPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find a file"));
		let tree_edit_input = cx.new(|cx| InputState::new(window, cx).placeholder("Folder or file name"));
		let find_sub = cx.subscribe_in(&find_input, window, |page, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				page.find_query = input.read(cx).value().to_string();
				page.search_inside = None;
				cx.notify();
			}
		});
		let edit_sub = cx.subscribe_in(&tree_edit_input, window, |page, _, event, _, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				page.commit_tree_edit(cx);
			}
		});
		let events = app
			.as_ref()
			.map(|app| bridge::on_event(&app.events, FILE_EVENTS, cx, |page, event, cx| page.on_service_event(event.kind, cx)))
			.unwrap_or_else(|| Task::ready(()));
		let since = cx.background_executor().now();
		Self {
			app,
			frame,
			window: window.window_handle(),
			space_id: None,
			active: false,
			record: Read::Waiting { since },
			tree: Read::Waiting { since },
			record_version: 0,
			tree_version: 0,
			render_cache: RefCell::new(FilesRenderCache::default()),
			view_mode: FilesViewMode::Groups,
			find_input,
			find_query: String::new(),
			finding: false,
			collapsed: HashSet::new(),
			kept_unread: false,
			new_dismissed_at: None,
			new_leaving: None,
			show_all_new: false,
			show_all_recent: false,
			highlighted_file: None,
			pending_jump_file: None,
			picking: false,
			picked: Vec::new(),
			study_error: None,
			browse: TreeBrowseState::default(),
			preview: None,
			preview_target: None,
			preview_md_raw: false,
			preview_pdf_page: 1,
			preview_pdf_pages: HashMap::new(),
			preview_pdf_order: Vec::new(),
			preview_pdf_error: None,
			preview_md_view: None,
			tree_edit_input,
			search_inside: None,
			busy: false,
			error: None,
			scroll: ScrollHandle::new(),
			_events: events,
			_read_files: Task::ready(()),
			_read_tree: Task::ready(()),
			_read_preview: Task::ready(()),
			_read_pdf_page: Task::ready(()),
			_search_task: Task::ready(()),
			_mutate: Task::ready(()),
			_picker: Task::ready(()),
			_minute: Task::ready(()),
			_highlight: Task::ready(()),
			_dismiss_new: Task::ready(()),
			_subs: vec![find_sub, edit_sub],
		}
	}

	pub(crate) fn open_space(&mut self, space_id: &SharedString, window: AnyWindowHandle, cx: &mut Context<Self>) {
		let same = self.space_id.as_ref() == Some(space_id);
		let was_active = self.active;
		self.active = true;
		if same {
			if !was_active && self.app.is_some() {
				self.reload(cx);
				self.reload_tree(cx);
				self.resume_preview(cx);
				self.schedule_minute_tick(cx);
			}
			return;
		}
		let since = cx.background_executor().now();
		self.space_id = Some(space_id.clone());
		self.find_query.clear();
		update_later(window, self.find_input.clone(), cx, |input, window, cx| input.set_value("", window, cx));
		self.collapsed.clear();
		self.kept_unread = true;
		self.new_dismissed_at = None;
		self.new_leaving = None;
		self._dismiss_new = Task::ready(());
		self.show_all_new = false;
		self.highlighted_file = None;
		self._highlight = Task::ready(());
		self.pending_jump_file = None;
		self.picking = false;
		self.picked.clear();
		self.study_error = None;
		self.browse.reset_for_space();
		self.preview = None;
		self.preview_target = None;
		self.preview_pdf_pages.clear();
		self.preview_pdf_order.clear();
		self.preview_pdf_error = None;
		self.preview_md_view = None;
		self.search_inside = None;
		self.busy = false;
		self._mutate = Task::ready(());
		self.error = None;
		self.show_all_recent = false;
		self.scroll.set_offset(point(px(0.), px(0.)));
		if self.app.is_some() {
			self.record = Read::Waiting { since };
			self.tree = Read::Waiting { since };
			self.record_version = self.record_version.wrapping_add(1);
			self.tree_version = self.tree_version.wrapping_add(1);
			self.reload(cx);
			self.reload_tree(cx);
			self.schedule_minute_tick(cx);
		}
		cx.notify();
	}

	/// Stops background minute ticks, in-flight loads, and event reloads while away from the Files tab.
	pub(crate) fn leave(&mut self) {
		self.active = false;
		self._minute = Task::ready(());
		self._read_files = Task::ready(());
		self._read_tree = Task::ready(());
		self._read_preview = Task::ready(());
		self._read_pdf_page = Task::ready(());
		self.new_leaving = None;
		self._dismiss_new = Task::ready(());
		self.browse.confirm = None;
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		self._read_files = bridge::read(cx, "space-files", move || read_space_files(&app, &space), move |page, result, cx| {
			if page.space_id.as_ref() != Some(&space_id) {
				return;
			}
			let ready = match result.and_then(|r| r) {
				Ok(data) => {
					page.read_kept(&space_id, cx);
					page.prune_picks(&data.files);
					page.record = Read::Ready(Rc::new(data));
					true
				}
				Err(why) => {
					eprintln!("[files] couldn't load space files for {space_id}: {why}");
					page.record = Read::Failed(why);
					false
				}
			};
			page.record_version = page.record_version.wrapping_add(1);
			if ready && (page.view_mode != FilesViewMode::Folders || page.tree.ready().is_some())
				&& let Some(target_id) = page.pending_jump_file.take()
			{
				page.jump_to_file(target_id, cx);
			}
			cx.notify();
		});
	}

	pub(crate) fn reload_tree(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		self._read_tree = bridge::read(cx, "space-tree", move || read_space_tree(&app, &space), move |page, result, cx| {
			if page.space_id.as_ref() != Some(&space_id) {
				return;
			}
			let ready = match result.and_then(|r| r) {
				Ok(tree) => {
					page.browse.read_kept(&page.frame, &space_id, cx);
					page.tree = Read::Ready(Rc::new(tree));
					true
				}
				Err(why) => {
					eprintln!("[files] couldn't load folder tree for {space_id}: {why}");
					page.tree = Read::Failed(why);
					false
				}
			};
			page.tree_version = page.tree_version.wrapping_add(1);
			if ready && page.view_mode == FilesViewMode::Folders
				&& let Some(target_id) = page.pending_jump_file.take()
			{
				page.jump_to_file(target_id, cx);
			}
			cx.notify();
		});
	}

	fn on_service_event(&mut self, kind: EventKind, cx: &mut Context<Self>) {
		if !self.active || self.space_id.is_none() {
			return;
		}
		self.reload(cx);
		if matches!(kind, EventKind::FolderTreeChanged | EventKind::SpacesChanged | EventKind::FilesAdded | EventKind::FilesRemoved) {
			self.reload_tree(cx);
			if let Some(target) = self.preview_target.clone() {
				self.preview_pdf_pages.retain(|(cached, _), _| cached != &target);
				self.preview_pdf_order.retain(|(cached, _)| cached != &target);
				self.load_preview(target, cx);
			}
		}
	}

	fn schedule_minute_tick(&mut self, cx: &mut Context<Self>) {
		self._minute = cx.spawn(async move |page, cx| {
			cx.background_executor().timer(Duration::from_secs(60)).await;
			page.update(cx, |page, cx| {
				if !page.active {
					return;
				}
				if page.record.ready().is_some_and(|r| r.linked_folder.is_some()) {
					page.reload(cx);
				}
				page.schedule_minute_tick(cx);
			})
			.unwrap_or_default();
		});
	}

	fn prune_picks(&mut self, files: &[SpaceFile]) {
		let groups = grouped_and_filtered(files, "");
		let listed: HashSet<SharedString> = groups.into_iter().flat_map(|g| g.items.into_iter().flat_map(|i| i.rows.into_iter().map(|r| r.file.id))).collect();
		self.picked = keep_listed(&self.picked, &listed);
	}

	pub(crate) fn set_view_mode(&mut self, mode: FilesViewMode, cx: &mut Context<Self>) {
		if self.view_mode == mode {
			return;
		}
		self.view_mode = mode;
		if let Some(space) = &self.space_id {
			keep_later(&self.frame, files_view_key(space), (mode == FilesViewMode::Folders).then(|| Json::from("folders")), cx);
		}
		if mode == FilesViewMode::Folders && self.app.is_some() && self.tree.ready().is_none() {
			self.reload_tree(cx);
		}
		cx.notify();
	}

	pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.finding = true;
		self.find_input.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	/// Closes Find in the top bar and shows every file again.
	pub(crate) fn clear_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.finding = false;
		self.find_query.clear();
		self.search_inside = None;
		self.find_input.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	/// A new space's kept view and folded groups, read once its files load, outside the frame.
	fn read_kept(&mut self, space: &str, cx: &mut Context<Self>) {
		if !std::mem::take(&mut self.kept_unread) {
			return;
		}
		let Some(frame) = self.frame.upgrade() else { return };
		let view = frame.read(cx).view_state();
		self.view_mode = if view.kept(&files_view_key(space)).and_then(Json::as_str) == Some("folders") { FilesViewMode::Folders } else { FilesViewMode::Groups };
		self.collapsed = kept_names(view, &files_collapsed_key(space)).into_iter().collect();
		self.new_dismissed_at = view.kept(&files_new_dismissed_key(space)).and_then(Json::as_str).map(str::to_owned);
	}

	pub(crate) fn toggle_group(&mut self, key: SharedString, cx: &mut Context<Self>) {
		if !self.collapsed.remove(&key) {
			self.collapsed.insert(key);
		}
		if let Some(space) = &self.space_id {
			keep_later(&self.frame, files_collapsed_key(space), names_kept(&self.collapsed), cx);
		}
		cx.notify();
	}

	pub(crate) fn show_all_recent_changes(&mut self, cx: &mut Context<Self>) {
		self.show_all_recent = true;
		cx.notify();
	}

	pub(crate) fn start_picking(&mut self, cx: &mut Context<Self>) {
		self.picking = true;
		cx.notify();
	}

	pub(crate) fn boxes_shown(&self) -> bool {
		self.picking || !self.picked.is_empty()
	}

	pub(crate) fn pick_state(&self, file_id: &SharedString) -> RowPick {
		pick_of(&self.picked, file_id)
	}

	pub(crate) fn toggle_file_pick(&mut self, file_id: SharedString, held: bool, cx: &mut Context<Self>) {
		if held {
			self.study_error = Some(FULL_LINE.into());
		} else {
			self.study_error = None;
			self.picked = toggle_pick(&self.picked, &file_id);
		}
		cx.notify();
	}

	pub(crate) fn clear_picks(&mut self, cx: &mut Context<Self>) {
		self.picked.clear();
		self.picking = false;
		self.study_error = None;
		cx.notify();
	}

	pub(crate) fn study_picked(&mut self, cx: &mut Context<Self>) {
		if self.picked.is_empty() {
			return;
		}
		let ids: Vec<String> = self.picked.iter().map(|id| id.to_string()).collect();
		let space = self.space_id.clone();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_files_lesson(space, ids, None, cx)));
		}
	}

	pub(crate) fn pick_files_to_add(&mut self, cx: &mut Context<Self>) {
		let entity = cx.entity();
		self._picker = pick_paths(
			PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add files".into()) },
			Rc::new(move |paths, cx| entity.update(cx, |page, cx| page.add_paths(paths, cx))),
			cx,
		);
	}

	pub(crate) fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		self.run_mutation(cx, "add-files", move || copy_paths_into_space(&app, &space, &paths).map(|_| ()));
	}

	pub(crate) fn pick_folder_to_link(&mut self, cx: &mut Context<Self>) {
		let entity = cx.entity();
		self._picker = pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Link a folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(path) = paths.into_iter().next() {
					entity.update(cx, |page, cx| page.link_folder_path(path.to_string_lossy().into_owned(), cx));
				}
			}),
			cx,
		);
	}

	fn link_folder_path(&mut self, folder: String, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		self.run_mutation(cx, "link-folder", move || link_folder_now(&app, &space, &folder));
	}

	pub(crate) fn set_kind(&mut self, file: SpaceFile, kind: FileKind, window: &mut Window, cx: &mut Context<Self>) {
		if kind == FileKind::Info {
			self.ask_confirm(FileConfirm::MoveToInfo(file), window, cx);
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let (space, id) = (space_id.to_string(), file.id.to_string());
		self.run_mutation(cx, "set-file-kind", move || set_kind_now(&app, &space, &id, kind));
	}

	pub(crate) fn retry_file(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let (space, id) = (space_id.to_string(), file_id.to_string());
		self.run_mutation(cx, "retry-file", move || retry_file_now(&app, &space, &id));
	}

	pub(crate) fn build_facts(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let (space, id) = (space_id.to_string(), file_id.to_string());
		self.run_mutation(cx, "build-facts", move || build_facts_now(&app, &space, &id));
	}

	pub(crate) fn decide_waiting(&mut self, extract: bool, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let ids = self.record.ready().map(|r| r.waiting_file_ids()).unwrap_or_default();
		if ids.is_empty() {
			return;
		}
		let space = space_id.to_string();
		self.run_mutation(cx, "decide-waiting-files", move || {
			if extract { decide_waiting_files_now(&app, &space, &ids, &[]) } else { decide_waiting_files_now(&app, &space, &[], &ids) }
		});
	}

	pub(crate) fn ask_confirm(&mut self, change: FileConfirm, window: &mut Window, cx: &mut Context<Self>) {
		self.browse.ask_confirm(change, window, cx);
		cx.notify();
	}

	pub(crate) fn finish_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(change) = self.browse.confirm.as_ref().filter(|m| !m.busy).map(|m| m.change.clone()) else { return };
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else {
			self.browse.close_confirm(window, cx);
			cx.notify();
			return;
		};
		if let Some(modal) = &mut self.browse.confirm {
			modal.busy = true;
			modal.error = None;
		}
		self.busy = true;
		cx.notify();
		let space = space_id.to_string();
		let window_handle = window.window_handle();
		self._mutate = bridge::read(
			cx,
			"confirm-file-change",
			move || match &change {
				FileConfirm::Unlink => unlink_folder_now(&app, &space),
				FileConfirm::Remove(file) => remove_file_now(&app, &space, &file.id),
				FileConfirm::MoveToInfo(file) => set_kind_now(&app, &space, &file.id, FileKind::Info),
				FileConfirm::TrashTree { rel_path, .. } => trash_entry_now(&app, &space, rel_path),
			},
			move |page, result, cx| {
				if page.space_id.as_ref() != Some(&space_id) {
					return;
				}
				page.busy = false;
				if let Some(modal) = &mut page.browse.confirm {
					modal.busy = false;
				}
				match result.and_then(|r| r) {
					Ok(()) => {
						crate::pages::files_state::defer_close_confirm(window_handle, cx.entity(), |p| &mut p.browse, cx);
						page.reload(cx);
						page.reload_tree(cx);
					}
					Err(why) => {
						if let Some(modal) = &mut page.browse.confirm {
							modal.error = Some(why.into());
						}
					}
				}
				cx.notify();
			},
		);
	}

	pub(super) fn run_mutation(&mut self, cx: &mut Context<Self>, label: &'static str, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
		if self.busy {
			return;
		}
		let expected_space = self.space_id.clone();
		self.busy = true;
		self.error = None;
		cx.notify();
		self._mutate = bridge::read(cx, label, work, move |page, result, cx| {
			if page.space_id != expected_space {
				return;
			}
			page.busy = false;
			match result.and_then(|r| r) {
				Ok(()) => {
					page.reload(cx);
					page.reload_tree(cx);
				}
				Err(why) => page.error = Some(why.into()),
			}
			cx.notify();
		});
	}
}
