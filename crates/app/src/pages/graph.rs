//! Knowledge Graph page state (`GraphPage` + `GraphModel`) for `SpacePage::Graph` and
//! `Place::Graph`: loads `GraphData` via `gs_services`, owns the constellation
//! camera and smooth fly animations, Find state, Topic/Fact panel selection, All-facts chain table
//! state, Delete fact confirmation dialog, and No-space notes import.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, Context, Entity, FocusHandle, Pixels, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;

use super::graph_camera::{CameraFlight, PendingFlight};
use super::graph_drag::{ClusterGlide, DragState};
use crate::bridge;
use crate::derive::graph::{Cam, CamFrame, FindMatches, find_matches};
use crate::derive::graph_chain::ChainSort;
use crate::derive::graph_figures::{EdgeSeg, Figures};
use crate::derive::graph_layout::Sky;
use crate::frame::Frame;
use crate::kit::dialog;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::feed::Feed;
use crate::records::graph::{GraphData, GraphFactRecord, load_graph_data, read_graph_layout};

/// Latest rendered constellation geometry, shared by `Rc` across paint and pointer handlers.
pub(crate) struct CachedScene {
	pub(crate) sky: Sky,
	pub(crate) frame: CamFrame,
	pub(crate) nn: f32,
	pub(crate) figures: Figures,
	pub(crate) rest_edges: Vec<EdgeSeg>,
	pub(crate) facts: HashMap<String, GraphFactRecord>,
}

/// Cached constellation scene keyed by `(data_version, canvas_width_px, canvas_height_px)`.
pub(crate) type SceneCache = Rc<RefCell<Option<((u64, u32, u32), Rc<CachedScene>)>>>;

/// State for the `"Delete fact?"` / `"Delete N facts?"` confirmation dialog.
pub(crate) struct DeleteNodesModal {
	pub(crate) open: Option<dialog::Open>,
	pub(crate) nodes: Vec<(String, String)>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Live entity holding all interactive state for the Graph page.
pub(crate) struct GraphPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(crate) scope: Option<SharedString>,
	pub(crate) active: bool,
	pub(crate) data: Read<GraphData>,
	pub(crate) data_version: u64,
	pub(crate) find_open: bool,
	pub(crate) find_input: Entity<InputState>,
	pub(crate) find_query: String,
	pub(crate) selected_topic: Option<SharedString>,
	pub(crate) selected_fact: Option<SharedString>,
	pub(super) pending_topic: Option<SharedString>,
	pub(crate) hovered_topic: Option<SharedString>,
	pub(crate) hovered_fact: Option<SharedString>,
	/// The picture's place in the Tab order, and the topic its keys are on.
	pub(crate) keys: FocusHandle,
	pub(crate) keyed_topic: Option<SharedString>,
	pub(crate) links_expanded: bool,
	pub(crate) cam: Option<Cam>,
	pub(crate) cam_frame: Option<CamFrame>,
	pub(crate) cam_topic: Option<SharedString>,
	pub(crate) saved_back: Option<Cam>,
	pub(crate) flight: Option<CameraFlight>,
	pub(crate) pending_flight: Option<PendingFlight>,
	pub(crate) last_canvas_bounds: Rc<Cell<Bounds<Pixels>>>,
	pub(crate) last_scene: Rc<RefCell<Option<Rc<CachedScene>>>>,
	pub(crate) scene_cache: SceneCache,
	pub(crate) drag: Option<DragState>,
	pub(crate) custom_positions: HashMap<String, [f32; 2]>,
	pub(crate) drag_overrides: Option<HashMap<String, (f32, f32)>>,
	pub(crate) cluster_glide: Option<ClusterGlide>,
	pub(crate) chains_open: bool,
	pub(crate) chain_search: Entity<InputState>,
	pub(crate) chain_query: String,
	pub(crate) chain_sort: ChainSort,
	pub(crate) chain_selection: HashSet<String>,
	pub(crate) expanded_clusters: HashSet<String>,
	pub(crate) expanded_chains: HashSet<String>,
	pub(crate) delete_modal: Option<DeleteNodesModal>,
	pub(crate) importing: bool,
	pub(crate) import_errors: Vec<SharedString>,
	pub(crate) source_error: Option<SharedString>,
	pub(super) fact_texts: HashMap<String, Entity<TeacherText>>,
	pub(super) _load: Task<()>,
	pub(super) _events: Task<()>,
	pub(super) _source: Task<()>,
	pub(super) _delete: Task<()>,
	pub(super) _import: Task<()>,
	pub(super) _layout_save: Task<()>,
	_subs: [Subscription; 2],
}

/// Cheap render model handed to `look::quiet::graph`.
#[derive(Clone)]
pub(crate) struct GraphModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<GraphPage>,
	pub(crate) scope: Option<SharedString>,
	pub(crate) space_name: Option<SharedString>,
	pub(crate) space_color: Option<usize>,
	pub(crate) teacher: SharedString,
	pub(crate) data: Read<GraphData>,
	pub(crate) matches: Option<FindMatches>,
	pub(crate) selected_topic: Option<SharedString>,
	pub(crate) selected_fact: Option<SharedString>,
	pub(crate) hovered_topic: Option<SharedString>,
	pub(crate) keyed_topic: Option<SharedString>,
	pub(crate) hovered_fact: Option<SharedString>,
	pub(crate) links_expanded: bool,
	pub(crate) chains_open: bool,
	pub(crate) chain_search: Entity<InputState>,
	pub(crate) chain_query: String,
	pub(crate) chain_sort: ChainSort,
	pub(crate) chain_selection: HashSet<String>,
	pub(crate) expanded_clusters: HashSet<String>,
	pub(crate) expanded_chains: HashSet<String>,
	pub(crate) import_errors: Vec<SharedString>,
	pub(crate) source_error: Option<SharedString>,
	pub(crate) has_custom_layout: bool,
}

impl GraphModel {
	pub(crate) fn new(feed: &Feed, frame: Entity<Frame>, page: Entity<GraphPage>, cx: &App) -> GraphModel {
		let g = page.read(cx);
		let space_rec = g.scope.as_ref().and_then(|id| feed.data().spaces.ready()?.iter().find(|s| &s.id == id));
		let space_name = space_rec.map(|s| s.name.clone());
		let space_color = space_rec.map(|s| s.color_index);
		let matches = g.data.ready().and_then(|d| find_matches(&g.find_query, &d.topics, &d.facts));
		GraphModel {
			frame,
			page: page.clone(),
			scope: g.scope.clone(),
			space_name,
			space_color,
			teacher: feed.data().teacher_name(),
			data: g.data.clone(),
			matches,
			selected_topic: g.selected_topic.clone(),
			selected_fact: g.selected_fact.clone(),
			hovered_topic: g.hovered_topic.clone(),
			keyed_topic: g.keyed_topic.clone(),
			hovered_fact: g.hovered_fact.clone(),
			links_expanded: g.links_expanded,
			chains_open: g.chains_open,
			chain_search: g.chain_search.clone(),
			chain_query: g.chain_query.clone(),
			chain_sort: g.chain_sort,
			chain_selection: g.chain_selection.clone(),
			expanded_clusters: g.expanded_clusters.clone(),
			expanded_chains: g.expanded_chains.clone(),
			import_errors: g.import_errors.clone(),
			source_error: g.source_error.clone(),
			has_custom_layout: !g.custom_positions.is_empty(),
		}
	}
}

impl GraphPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find a topic or fact"));
		let chain_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search facts…"));
		let sub_find = cx.subscribe(&find_input, |page, input, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				let next = input.read(cx).value().to_string();
				if next != page.find_query {
					page.find_query = next;
					if !page.find_query.trim().is_empty() {
						page.fly_whole(cx);
					}
					cx.notify();
				}
			}
		});
		let sub_chain = cx.subscribe(&chain_search, |page, input, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				let next = input.read(cx).value().to_string();
				if next != page.chain_query {
					page.chain_query = next;
					cx.notify();
				}
			}
		});
		let events = app.as_ref().map_or_else(
			|| Task::ready(()),
			|app| {
				bridge::on_event(
					&app.events,
					&[
						EventKind::RecordChanged,
						EventKind::SpacesChanged,
						EventKind::ActivityChanged,
						EventKind::ChatsChanged,
						EventKind::FilesAdded,
						EventKind::FilesRemoved,
						EventKind::VaultNotesChanged,
					],
					cx,
					|page: &mut GraphPage, _, cx| {
						if page.active {
							page.reload(cx);
						}
					},
				)
			},
		);
		GraphPage {
			frame,
			app,
			scope: None,
			active: false,
			data: Read::Waiting { since: cx.background_executor().now() },
			data_version: 0,
			find_open: false,
			find_input,
			find_query: String::new(),
			selected_topic: None,
			selected_fact: None,
			pending_topic: None,
			hovered_topic: None,
			hovered_fact: None,
			keys: cx.focus_handle().tab_stop(true),
			keyed_topic: None,
			links_expanded: false,
			cam: None,
			cam_frame: None,
			cam_topic: None,
			saved_back: None,
			flight: None,
			pending_flight: None,
			last_canvas_bounds: Rc::new(Cell::new(Bounds::default())),
			last_scene: Rc::new(RefCell::new(None)),
			scene_cache: Rc::new(RefCell::new(None)),
			drag: None,
			custom_positions: HashMap::new(),
			drag_overrides: None,
			cluster_glide: None,
			chains_open: false,
			chain_search,
			chain_query: String::new(),
			chain_sort: ChainSort::default(),
			chain_selection: HashSet::new(),
			expanded_clusters: HashSet::new(),
			expanded_chains: HashSet::new(),
			delete_modal: None,
			importing: false,
			import_errors: Vec::new(),
			source_error: None,
			fact_texts: HashMap::new(),
			_load: Task::ready(()),
			_events: events,
			_source: Task::ready(()),
			_delete: Task::ready(()),
			_import: Task::ready(()),
			_layout_save: Task::ready(()),
			_subs: [sub_find, sub_chain],
		}
	}

	/// Enters the Graph page for `scope` (`Some(space_id)` or `None` for No space).
	pub(crate) fn open_scope(&mut self, scope: Option<SharedString>, cx: &mut Context<Self>) {
		let switched = self.scope != scope;
		self.active = true;
		if switched {
			self.scope = scope;
			self.reset_view_state();
			self.data = Read::Waiting { since: cx.background_executor().now() };
		}
		self.reload(cx);
		cx.notify();
	}

	/// Leaves the Graph page so background graph events pause reloading until return.
	pub(crate) fn leave_graph(&mut self) {
		self.active = false;
		self.hovered_topic = None;
		self.hovered_fact = None;
		self.drag = None;
		self.drag_overrides = None;
	}

	pub(super) fn reset_view_state(&mut self) {
		self.find_open = false;
		self.find_query.clear();
		self.selected_topic = None;
		self.selected_fact = None;
		self.pending_topic = None;
		self.hovered_topic = None;
		self.hovered_fact = None;
		self.links_expanded = false;
		self.cam = None;
		self.cam_frame = None;
		self.cam_topic = None;
		self.saved_back = None;
		self.flight = None;
		self.pending_flight = None;
		self.drag = None;
		self.custom_positions.clear();
		self.drag_overrides = None;
		self.cluster_glide = None;
		self.chains_open = false;
		self.chain_query.clear();
		self.chain_selection.clear();
		self.expanded_clusters.clear();
		self.expanded_chains.clear();
		self.delete_modal = None;
		self.importing = false;
		self.import_errors.clear();
		self.source_error = None;
		self.fact_texts.clear();
		self._source = Task::ready(());
		self._delete = Task::ready(());
		self._import = Task::ready(());
		self._layout_save = Task::ready(());
	}

	/// Reloads `GraphData` for the current scope through `gs_services`.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let scope = self.scope.clone();
		let scope_owned = scope.as_ref().map(|s| s.to_string());
		self._load = bridge::read(
			cx,
			"load-graph",
			move || {
				let data = load_graph_data(&app, scope_owned.as_deref())?;
				let layout = read_graph_layout(&app, scope_owned.as_deref());
				Ok::<_, String>((data, layout))
			},
			move |page, result, cx| {
				if page.scope != scope {
					return;
				}
				match result {
					Ok(Ok((data, layout))) => {
						if page.drag.is_none() {
							let topic_ids: HashSet<&str> = data.topics.iter().map(|t| t.id.as_ref()).collect();
							page.custom_positions = layout
								.into_iter()
								.filter(|(id, _)| topic_ids.contains(id.as_str()))
								.collect();
						}
						page.apply_data(data, cx);
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[graph] reload failed: {why}");
						if page.data.ready().is_none() {
							page.data = Read::Failed(why);
						}
						cx.notify();
					}
				}
			},
		);
	}

	pub(super) fn apply_data(&mut self, data: GraphData, cx: &mut Context<Self>) {
		if let Some(tid) = &self.selected_topic
			&& !data.topics.iter().any(|t| &t.id == tid)
		{
			self.selected_topic = None;
			self.saved_back = None;
		}
		if let Some(fid) = &self.selected_fact
			&& !data.facts.iter().any(|f| &f.id == fid)
		{
			self.selected_fact = None;
		}
		if data.facts.is_empty() || data.snapshot.is_none() {
			self.chains_open = false;
		}
		let valid_ids: HashSet<&str> = data.facts.iter().map(|f| f.id.as_ref()).collect();
		self.chain_selection.retain(|id| valid_ids.contains(id.as_str()));
		self.data = Read::Ready(data);
		self.data_version = self.data_version.wrapping_add(1);
		*self.scene_cache.borrow_mut() = None;
		if let Some(pending) = self.pending_topic.take() {
			self.pick_topic(Some(pending), cx);
		}
		cx.notify();
	}

	/// Selects `topic_id` immediately if graph data is loaded, otherwise once the reload finishes.
	pub(crate) fn pick_topic_when_ready(&mut self, topic_id: SharedString, cx: &mut Context<Self>) {
		if self.data.ready().is_some() {
			self.pending_topic = None;
			self.pick_topic(Some(topic_id), cx);
		} else {
			self.pending_topic = Some(topic_id);
		}
	}
}
