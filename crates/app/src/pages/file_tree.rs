//! State and service actions for the global Quick File Tree drawer (`⌘B` / `toggle-file-tree`).

use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;

use crate::bridge;
use crate::frame::Frame;
use crate::kit::files_tab::model::FileConfirm;
use crate::kit::files_tab::tree_model::{full_path_for, join_tree_path, moved_into, parent_of_path};
use crate::pages::files_state::{SelectedNode, TreeBrowseState};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::files::{SpaceTreeData, TreeNode};
use crate::records::files_ops::{create_folder_now, move_entry_now, read_space_tree, trash_entry_now};

const TREE_EVENTS: &[EventKind] = &[EventKind::FolderTreeChanged, EventKind::SpacesChanged, EventKind::FilesAdded, EventKind::FilesRemoved];

pub(crate) struct FileTreeDrawerPage {
	app: Option<Arc<gs_services::App>>,
	pub(crate) frame: WeakEntity<Frame>,
	pub(crate) open: bool,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) tree: Read<SpaceTreeData>,
	pub(crate) browse: TreeBrowseState,
	pub(crate) filter_input: Entity<InputState>,
	pub(crate) filter_query: String,
	pub(crate) edit_input: Entity<InputState>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	_events: Task<()>,
	_read: Task<()>,
	_mutate: Task<()>,
	_subs: Vec<Subscription>,
}

impl FileTreeDrawerPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter files..."));
		let edit_input = cx.new(|cx| InputState::new(window, cx).placeholder("Folder or file name"));
		let filter_sub = cx.subscribe_in(&filter_input, window, |drawer, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				drawer.filter_query = input.read(cx).value().to_string();
				cx.notify();
			}
		});
		let edit_sub = cx.subscribe_in(&edit_input, window, |drawer, _, event, _, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				drawer.commit_edit(cx);
			}
		});
		let events = app
			.as_ref()
			.map(|app| {
				bridge::on_event(&app.events, TREE_EVENTS, cx, |drawer, _, cx| {
					if drawer.open {
						drawer.reload(cx);
					}
				})
			})
			.unwrap_or_else(|| Task::ready(()));
		Self {
			app,
			frame,
			open: false,
			space_id: None,
			tree: Read::Waiting { since: cx.background_executor().now() },
			browse: TreeBrowseState::default(),
			filter_input,
			filter_query: String::new(),
			edit_input,
			busy: false,
			error: None,
			_events: events,
			_read: Task::ready(()),
			_mutate: Task::ready(()),
			_subs: vec![filter_sub, edit_sub],
		}
	}

	pub(crate) fn toggle(&mut self, default_space: Option<SharedString>, cx: &mut Context<Self>) {
		if self.open {
			self.close(cx);
		} else {
			self.open = true;
			if let Some(space) = default_space {
				self.pick_space(space, cx);
			} else if self.space_id.is_some() {
				self.reload(cx);
			}
			cx.notify();
		}
	}

	pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
		if !self.open {
			return;
		}
		self.open = false;
		self.browse.cancel_edit();
		cx.notify();
	}

	pub(crate) fn sync_active_space(&mut self, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		if let Some(id) = space_id
			&& self.space_id.as_ref() != Some(&id)
		{
			self.pick_space(id, cx);
		}
	}

	pub(crate) fn pick_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		if self.space_id.as_ref() == Some(&space_id) {
			if self.open && self.app.is_some() && self.tree.ready().is_none() {
				self.reload(cx);
			}
			return;
		}
		self.space_id = Some(space_id);
		self.browse.reset_for_space();
		self.error = None;
		if self.app.is_some() {
			self.tree = Read::Waiting { since: cx.background_executor().now() };
			if self.open {
				self.reload(cx);
			}
		}
		cx.notify();
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else { return };
		let space = space_id.to_string();
		self._read = bridge::read(cx, "drawer-tree", move || read_space_tree(&app, &space), move |drawer, result, cx| {
			if drawer.space_id.as_ref() != Some(&space_id) {
				return;
			}
			drawer.tree = match result.and_then(|r| r) {
				Ok(tree) => {
					drawer.browse.read_kept(&drawer.frame, &space_id, cx);
					Read::Ready(tree)
				}
				Err(why) => Read::Failed(why),
			};
			cx.notify();
		});
	}

	pub(crate) fn select_node(&mut self, node: Option<TreeNode>, cx: &mut Context<Self>) {
		self.browse.selected = match node {
			None => None,
			Some(TreeNode::Dir(dir)) => Some(SelectedNode::Dir(dir.rel_path)),
			Some(TreeNode::File(file)) => Some(SelectedNode::File { rel_path: file.rel_path, copied_id: file.copied.then_some(file.file_id).flatten() }),
		};
		cx.notify();
	}

	pub(crate) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.filter_query.clear();
		self.filter_input.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	pub(crate) fn start_new_folder(&mut self, parent_rel: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		if !parent_rel.is_empty() {
			self.browse.expanded.insert(parent_rel.clone());
		}
		self.browse.renaming = None;
		self.browse.creating_in = Some(parent_rel);
		self.edit_input.update(cx, |input, cx| {
			input.set_value("", window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn start_rename(&mut self, rel_path: SharedString, current_name: &str, window: &mut Window, cx: &mut Context<Self>) {
		self.browse.creating_in = None;
		self.browse.renaming = Some(rel_path);
		self.edit_input.update(cx, |input, cx| {
			input.set_value(current_name.to_owned(), window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn commit_edit(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let name = self.edit_input.read(cx).value().trim().to_owned();
		let creating = self.browse.creating_in.take();
		let renaming = self.browse.renaming.take();
		if name.is_empty() {
			cx.notify();
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else {
			cx.notify();
			return;
		};
		let space = space_id.to_string();
		self.run_edit(cx, "drawer-edit", move || {
			if let Some(parent) = creating {
				create_folder_now(&app, &space, &parent, &name)
			} else if let Some(from) = renaming {
				let dest = join_tree_path(&parent_of_path(&from), &name);
				move_entry_now(&app, &space, &from, &dest)
			} else {
				Ok(())
			}
		});
	}

	/// A row dragged onto folder `into` moves there, and the folder opens.
	pub(crate) fn move_into(&mut self, from_rel: SharedString, into: SharedString, cx: &mut Context<Self>) {
		let (Some(dest), Some(app), Some(space_id)) = (moved_into(&from_rel, &into), self.app.clone(), self.space_id.clone()) else { return };
		if self.busy {
			return;
		}
		let (space, from) = (space_id.to_string(), from_rel.to_string());
		if !into.is_empty() {
			self.browse.expanded.insert(into);
			self.browse.keep_open(&self.frame, self.space_id.as_ref(), cx);
		}
		self.run_edit(cx, "drawer-move", move || move_entry_now(&app, &space, &from, &dest));
	}

	fn run_edit(&mut self, cx: &mut Context<Self>, label: &'static str, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
		self.busy = true;
		self.error = None;
		cx.notify();
		self._mutate = bridge::read(cx, label, work, |drawer, result, cx| {
			drawer.busy = false;
			match result.and_then(|r| r) {
				Ok(()) => drawer.reload(cx),
				Err(why) => drawer.error = Some(why.into()),
			}
			cx.notify();
		});
	}

	pub(crate) fn ask_trash(&mut self, node: &TreeNode, window: &mut Window, cx: &mut Context<Self>) {
		let change = FileConfirm::TrashTree {
			name: node.name().to_owned().into(),
			rel_path: node.rel_path().to_owned().into(),
			is_dir: node.is_dir(),
			supported: matches!(node, TreeNode::File(f) if f.supported),
		};
		self.browse.ask_confirm(change, window, cx);
		cx.notify();
	}

	pub(crate) fn finish_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(FileConfirm::TrashTree { rel_path, .. }) = self.browse.confirm.as_ref().filter(|m| !m.busy).map(|m| m.change.clone()) else { return };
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
		self._mutate = bridge::read(cx, "drawer-trash", move || trash_entry_now(&app, &space, &rel_path), move |drawer, result, cx| {
			drawer.busy = false;
			if let Some(modal) = &mut drawer.browse.confirm {
				modal.busy = false;
			}
			match result.and_then(|r| r) {
				Ok(()) => {
					crate::pages::files_state::defer_close_confirm(window_handle, cx.entity(), |d| &mut d.browse, cx);
					drawer.browse.selected = None;
					drawer.reload(cx);
				}
				Err(why) => {
					if let Some(modal) = &mut drawer.browse.confirm {
						modal.error = Some(why.into());
					}
				}
			}
			cx.notify();
		});
	}

	pub(crate) fn open_full_files_tab(&mut self, cx: &mut Context<Self>) {
		let Some(space_id) = self.space_id.clone() else { return };
		self.open = false;
		let _ = self.frame.update(cx, |frame, cx| frame.go(Place::Space { id: space_id, page: SpacePage::Files }, cx));
		cx.notify();
	}

	pub(crate) fn selected_full_path(&self) -> Option<String> {
		let node = self.browse.selected_node(self.tree.ready())?;
		let linked_root = self.tree.ready().and_then(|t| t.linked_root.as_deref());
		Some(match &node {
			TreeNode::File(f) => f.full_path.as_ref().map(|s| s.to_string()).unwrap_or_else(|| full_path_for(linked_root, &f.rel_path)),
			TreeNode::Dir(d) => full_path_for(linked_root, &d.rel_path),
		})
	}

	/// Seeds deterministic tree state for Mac headless layout checks and screenshots.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(&mut self, space_id: SharedString, tree: SpaceTreeData, selected: Option<SelectedNode>, cx: &mut Context<Self>) {
		self.space_id = Some(space_id);
		self.tree = Read::Ready(tree);
		self.browse.selected = selected;
		cx.notify();
	}
}
