//! Navigation, jump-to-file, new-files dismissal, and search-inside-files actions for `FilesPage`.

use std::collections::HashSet;
use std::time::Duration;

use gpui_kit::{Context, SharedString, point, px};
use gs_base::clock;
use gs_json::Json;

use crate::bridge;
use crate::frame::keep_later;
use crate::later::update_later;
use crate::kit::files_tab::model::{FIRST_NEW_SHOWN, FIRST_RECENT_SHOWN, FilesViewMode, ShownGroup};
use crate::kit::files_tab::rows::{GROUP_CARD_GAP, GROUP_HEAD_HEIGHT, group_card_height, groups_top_y, item_height};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::files::FilesPage;
use crate::records::Read;
use crate::records::files::{SearchFilesResult, TreeNode};
use crate::records::files_ops::search_inside_files;
use crate::view_state::{files_collapsed_key, files_new_dismissed_key, names_kept};

impl FilesPage {
	pub(crate) fn show_all_new_files(&mut self, cx: &mut Context<Self>) {
		self.show_all_new = true;
		cx.notify();
	}

	/// Dismisses already-searchable/ready files from the pinned top "New files" sheet by storing
	/// the newest file timestamp seen there, collapsing the card smoothly (or fading under reduced motion).
	pub(crate) fn dismiss_new_files(&mut self, cx: &mut Context<Self>) {
		if self.new_leaving.is_some() {
			return;
		}
		let Some(started_space) = self.space_id.clone() else { return };
		let newest = self
			.record
			.ready()
			.and_then(|r| r.files.iter().map(|f| f.added_at.as_str()).filter(|s| !s.is_empty()).max())
			.map(str::to_owned);
		let Some(stamp) = newest else { return };
		let wait = cx.look().moves.pop.leave.length;
		self.new_leaving = Some(Moment::now(cx));
		self._dismiss_new = cx.spawn(async move |page, cx| {
			cx.background_executor().timer(wait).await;
			page.update(cx, |page, cx| page.finish_dismiss_new(started_space, stamp, cx)).unwrap_or_default();
		});
		cx.notify();
	}

	fn finish_dismiss_new(&mut self, started_space: SharedString, stamp: String, cx: &mut Context<Self>) {
		if self.space_id.as_ref() != Some(&started_space) {
			return;
		}
		self.new_leaving = None;
		self.new_dismissed_at = Some(stamp.clone());
		keep_later(&self.frame, files_new_dismissed_key(&started_space), Some(Json::from(stamp)), cx);
		cx.notify();
	}

	/// Navigates straight to `topic_id` on this space's Knowledge Graph.
	pub(crate) fn open_topic_on_graph(&mut self, topic_id: SharedString, cx: &mut Context<Self>) {
		let Some(space_id) = self.space_id.clone() else { return };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.open_space_topic(space_id, topic_id, cx)));
		}
	}

	/// Jumps to `file_id` once the space's files (and folder tree in Folders mode) are loaded.
	pub(crate) fn jump_to_file_when_ready(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		let ready = match self.view_mode {
			FilesViewMode::Folders => self.tree.ready().is_some(),
			FilesViewMode::Groups => self.record.ready().is_some(),
		};
		if ready {
			self.jump_to_file(file_id, cx);
		} else {
			self.pending_jump_file = Some(file_id);
		}
	}

	/// Jumps straight to `file_id` in Groups (uncollapsing its group, scrolling to it, and pulsing a
	/// highlight) or selects and previews it when in Folders mode.
	pub(crate) fn jump_to_file(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		if !self.find_query.is_empty() || self.finding {
			self.finding = false;
			self.find_query.clear();
			self.search_inside = None;
			update_later(self.window, self.find_input.clone(), cx, |input, window, cx| input.set_value("", window, cx));
		}
		if self.view_mode == FilesViewMode::Folders {
			let found = self.tree.ready().and_then(|tree| find_tree_file_by_id(&tree.tree, &file_id).or_else(|| find_tree_file_by_id(&tree.copied_files, &file_id)));
			if let Some(node) = found {
				self.select_tree_node(Some(node), cx);
			}
			return;
		}
		let groups = self.cached_groups();
		let mut target_group: Option<SharedString> = None;
		for g in groups.iter() {
			if g.items.iter().any(|item| item.rows.iter().any(|r| r.file.id == file_id)) {
				target_group = Some(g.key.clone());
				break;
			}
		}
		if let Some(gkey) = target_group {
			if self.collapsed.remove(&gkey)
				&& let Some(space) = &self.space_id
			{
				keep_later(&self.frame, files_collapsed_key(space), names_kept(&self.collapsed), cx);
			}
			let start_y = self.groups_start_y();
			let y = estimate_file_y(start_y, &groups, &gkey, &file_id, &self.collapsed);
			self.scroll.set_offset(point(px(0.), px(-(y - 100.).max(0.))));
		}
		self.highlighted_file = Some(file_id.clone());
		self._highlight = cx.spawn(async move |page, cx| {
			cx.background_executor().timer(Duration::from_millis(1600)).await;
			page.update(cx, |page, cx| {
				if page.highlighted_file.as_ref() == Some(&file_id) {
					page.highlighted_file = None;
					cx.notify();
				}
			})
			.unwrap_or_default();
		});
		cx.notify();
	}

	pub(crate) fn search_inside_now(&mut self, cx: &mut Context<Self>) {
		let query = self.find_query.trim().to_owned();
		if query.is_empty() {
			return;
		}
		let (Some(app), Some(space_id)) = (self.app.clone(), self.space_id.clone()) else {
			self.search_inside = Some(Read::Ready(SearchFilesResult {
				query: query.into(),
				summary: "Search inside files runs against indexed files in live sessions.".into(),
				hits: Vec::new(),
			}));
			cx.notify();
			return;
		};
		self.search_inside = Some(Read::Waiting { since: cx.background_executor().now() });
		cx.notify();
		let space = space_id.to_string();
		self._search_task = bridge::run(cx, "search-files", async move { search_inside_files(&app, &space, &query).await }, move |page, result, cx| {
			if page.space_id.as_ref() != Some(&space_id) {
				return;
			}
			page.search_inside = Some(match result.and_then(|r| r) {
				Ok(found) => Read::Ready(found),
				Err(why) => Read::Failed(why),
			});
			cx.notify();
		});
	}
	fn groups_start_y(&self) -> f32 {
		let Some(record) = self.record.ready() else { return 24.0 };
		let timed = self.cached_timed(clock::now_ms());
		let has_head = !record.files.is_empty() || record.linked_folder.is_some() || record.shortcuts_dir.is_some();
		let new_shown = (!timed.new_files.is_empty()).then(|| {
			let count = if self.show_all_new { timed.new_files.len() } else { timed.new_files.len().min(FIRST_NEW_SHOWN) };
			(count, self.collapsed.contains(&SharedString::from("new-files")))
		});
		let view_w = f32::from(self.scroll.bounds().size.width);
		let stacked = view_w > 1.0 && view_w < 1020.0;
		let stacked_recent = (stacked && !timed.recent.is_empty()).then(|| {
			let count = if self.show_all_recent { timed.recent.len() } else { timed.recent.len().min(FIRST_RECENT_SHOWN) };
			(count, self.collapsed.contains(&SharedString::from("recent-changes")))
		});
		groups_top_y(has_head, self.error.is_some(), new_shown, stacked_recent)
	}
}

fn estimate_file_y(start_y: f32, groups: &[ShownGroup], target_key: &str, file_id: &str, collapsed: &HashSet<SharedString>) -> f32 {
	let mut y = start_y;
	for g in groups {
		if g.key.as_ref() == target_key {
			y += GROUP_HEAD_HEIGHT;
			for item in &g.items {
				if item.rows.iter().any(|r| r.file.id == file_id) {
					break;
				}
				y += item_height(item);
			}
			break;
		}
		y += group_card_height(g, collapsed.contains(&g.key)) + GROUP_CARD_GAP;
	}
	y
}

fn find_tree_file_by_id(nodes: &[TreeNode], file_id: &str) -> Option<TreeNode> {
	for node in nodes {
		match node {
			TreeNode::File(f) if f.file_id.as_deref() == Some(file_id) => return Some(node.clone()),
			TreeNode::Dir(d) => {
				if let Some(found) = find_tree_file_by_id(&d.children, file_id) {
					return Some(found);
				}
			}
			_ => {}
		}
	}
	None
}
