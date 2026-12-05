//! Versioned per-frame render caches for `FilesPage` (grouped rows, minute-bucketed summary/recent
//! changes/new-file ids, id-to-file index, and flattened folder tree rows).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::SharedString;

use super::files::FilesPage;
use crate::kit::files_tab::model::{EntryRow, RecentChange, ShownGroup, files_summary, grouped_and_filtered, is_new_folder_file, new_files_list, new_since, recent_changes, removed_lately};
use crate::kit::files_tab::tree_model::{FlatTreeRow, all_dir_paths, flatten_visible_tree};
use crate::records::files::SpaceFile;

/// Minute-bucketed derived values for the Files tab (summary line, recent changes, new-file ids,
/// and the pinned "New files" list).
#[derive(Clone)]
pub(crate) struct FilesTimedView {
	pub(crate) summary: SharedString,
	pub(crate) recent: Rc<Vec<RecentChange>>,
	pub(crate) new_ids: Rc<HashSet<SharedString>>,
	pub(crate) new_files: Rc<Vec<EntryRow>>,
}

/// Cached flattened folder tree rows and directory flags for the Files tab Folders view.
pub(crate) struct CachedFlatTree {
	pub(crate) all_rows: Rc<Vec<FlatTreeRow>>,
	pub(crate) linked_len: usize,
	pub(crate) has_dirs: bool,
	pub(crate) any_expanded: bool,
}

#[derive(Default)]
pub(super) struct FilesRenderCache {
	record_version: Option<u64>,
	groups: Option<(String, Rc<Vec<ShownGroup>>)>,
	timed: Option<(i64, Option<String>, FilesTimedView)>,
	files_by_id: Option<Rc<HashMap<SharedString, SpaceFile>>>,
	tree_version: Option<u64>,
	flat_tree: Option<(HashSet<SharedString>, String, Rc<CachedFlatTree>)>,
}

impl FilesPage {
	fn sync_record_cache(&self, cache: &mut FilesRenderCache) {
		if cache.record_version == Some(self.record_version) {
			return;
		}
		cache.record_version = Some(self.record_version);
		cache.groups = None;
		cache.timed = None;
		cache.files_by_id = None;
	}

	fn sync_tree_cache(&self, cache: &mut FilesRenderCache) {
		if cache.tree_version == Some(self.tree_version) {
			return;
		}
		cache.tree_version = Some(self.tree_version);
		cache.flat_tree = None;
	}

	/// Cached grouped and filtered file rows for the current `record` and `find_query`.
	pub(crate) fn cached_groups(&self) -> Rc<Vec<ShownGroup>> {
		let mut cache = self.render_cache.borrow_mut();
		self.sync_record_cache(&mut cache);
		if let Some((query, groups)) = &cache.groups
			&& *query == self.find_query
		{
			return Rc::clone(groups);
		}
		let built = match self.record.ready() {
			Some(record) => Rc::new(grouped_and_filtered(&record.files, &self.find_query)),
			None => Rc::new(Vec::new()),
		};
		cache.groups = Some((self.find_query.clone(), Rc::clone(&built)));
		built
	}

	/// Cached minute-bucketed summary line, recent changes, and newly scanned file ids.
	pub(crate) fn cached_timed(&self, now_ms: i64) -> FilesTimedView {
		let mut cache = self.render_cache.borrow_mut();
		self.sync_record_cache(&mut cache);
		let bucket = now_ms / 60_000;
		if let Some((cached_bucket, cached_dismiss, view)) = &cache.timed
			&& *cached_bucket == bucket
			&& *cached_dismiss == self.new_dismissed_at
		{
			return view.clone();
		}
		let view = match self.record.ready() {
			Some(record) => {
				let mut summary_text = files_summary(&record.files);
				if let Some(arrived) = new_since(&record.files, now_ms) {
					if !summary_text.is_empty() {
						summary_text.push_str(", ");
					}
					summary_text.push_str(&arrived);
				}
				if let Some(removed) = removed_lately(&record.removed_files, now_ms) {
					if !summary_text.is_empty() {
						summary_text.push_str(", ");
					}
					summary_text.push_str(&removed);
				}
				let recent = Rc::new(recent_changes(&record.files, &record.removed_files, now_ms));
				let new_ids = Rc::new(record.files.iter().filter(|f| is_new_folder_file(f, now_ms)).map(|f| f.id.clone()).collect());
				let new_files = Rc::new(new_files_list(&record.files, self.new_dismissed_at.as_deref(), now_ms));
				FilesTimedView { summary: summary_text.into(), recent, new_ids, new_files }
			}
			None => FilesTimedView {
				summary: SharedString::default(),
				recent: Rc::new(Vec::new()),
				new_ids: Rc::new(HashSet::new()),
				new_files: Rc::new(Vec::new()),
			},
		};
		cache.timed = Some((bucket, self.new_dismissed_at.clone(), view.clone()));
		view
	}

	/// Cached id-to-file index for the Folders inspector, built once per loaded record.
	pub(crate) fn cached_files_by_id(&self) -> Rc<HashMap<SharedString, SpaceFile>> {
		let mut cache = self.render_cache.borrow_mut();
		self.sync_record_cache(&mut cache);
		if let Some(map) = &cache.files_by_id {
			return Rc::clone(map);
		}
		let map: HashMap<SharedString, SpaceFile> = self
			.record
			.ready()
			.map(|record| record.files.iter().map(|f| (f.id.clone(), f.clone())).collect())
			.unwrap_or_default();
		let rc = Rc::new(map);
		cache.files_by_id = Some(Rc::clone(&rc));
		rc
	}

	/// Looks up one file by id on demand (for menu actions without cloning `SpaceFile` on render).
	pub(crate) fn file_by_id(&self, id: &str) -> Option<SpaceFile> {
		self.record.ready()?.files.iter().find(|f| f.id.as_ref() == id).cloned()
	}

	/// Cached flattened tree rows and directory flags for the current tree, expanded set, and query.
	pub(crate) fn cached_flat_tree(&self) -> Option<Rc<CachedFlatTree>> {
		let mut cache = self.render_cache.borrow_mut();
		self.sync_tree_cache(&mut cache);
		let tree = self.tree.ready()?;
		if let Some((expanded, query, flat)) = &cache.flat_tree
			&& *expanded == self.browse.expanded
			&& *query == self.find_query
		{
			return Some(Rc::clone(flat));
		}
		let mut all_rows = flatten_visible_tree(&tree.tree, &self.browse.expanded, &self.find_query);
		let linked_len = all_rows.len();
		all_rows.extend(flatten_visible_tree(&tree.copied_files, &self.browse.expanded, &self.find_query));
		let all_dirs = all_dir_paths(&tree.tree);
		let has_dirs = !all_dirs.is_empty();
		let any_expanded = all_dirs.iter().any(|d| self.browse.expanded.contains(d));
		let flat = Rc::new(CachedFlatTree { all_rows: Rc::new(all_rows), linked_len, has_dirs, any_expanded });
		cache.flat_tree = Some((self.browse.expanded.clone(), self.find_query.clone(), Rc::clone(&flat)));
		Some(flat)
	}
}
