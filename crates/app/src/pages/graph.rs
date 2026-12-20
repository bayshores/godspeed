//! Knowledge Graph page state (`GraphPage` + `GraphModel`) for `SpacePage::Graph` and
//! `Place::Graph`: loads `GraphData` via `gs_services`, owns the constellation
//! camera and smooth fly animations, Find state, Topic/Fact panel selection, the All facts sheet,
//! the question before facts are deleted, and No-space notes import.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, Context, Entity, FocusHandle, Pixels, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;

use super::graph_camera::{CameraFlight, PendingFlight};
use super::graph_drag::{ClusterSprings, DragState};
use super::graph_glide::CamMotion;
use crate::bridge;
use crate::derive::graph::{Cam, CamFrame, FindMatches, find_matches, top_zoom};
use crate::derive::all_facts::{AskedFact, FactSort};
use crate::derive::graph_figures::{EdgeSeg, Figures};
use crate::derive::graph_layout::Sky;
use crate::frame::Frame;
use crate::kit::dialog;
use crate::kit::graph::LabelCache;
use crate::kit::graph::reveal::RevealClock;
use crate::kit::graph::space_names::{SpaceName, space_names};
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::feed::Feed;
use crate::records::graph::{GraphData, GraphFactRecord, load_graph_data, read_graph_layout};
use crate::records::graph_spaces::load_all_spaces;
use super::graph_spaces::{Carry, Spaces};

/// Latest rendered constellation geometry, shared by `Rc` across paint and pointer handlers. Its
/// layout parts are shared too, so a scene for a new room or a dragged topic copies pointers.
#[derive(Clone)]
pub(crate) struct CachedScene {
	pub(crate) sky: Rc<Sky>,
	pub(crate) frame: CamFrame,
	pub(crate) nn: f32,
	/// All spaces: the closest view, as scale times zoom, the open space's own page allows.
	pub(crate) open_top: f32,
	pub(crate) figures: Rc<Figures>,
	pub(crate) rest_edges: Vec<EdgeSeg>,
	pub(crate) facts: Rc<HashMap<String, GraphFactRecord>>,
	/// Topic ids whose stars are sketched path placeholders rather than real Graph facts.
	pub(crate) sketched_topics: Rc<HashSet<String>>,
}

impl CachedScene {
	/// The closest the camera may come: the top star pitch, and in All spaces never short of the
	/// open space's own page, so the view carried from it is kept.
	pub(crate) fn top_zoom(&self) -> f32 {
		top_zoom(self.nn, self.frame).max(self.open_top / self.frame.scale.max(1e-4))
	}
}

/// Cached constellation scene keyed by `(data_version, canvas_width_px, canvas_height_px)`.
pub(crate) type SceneCache = Rc<RefCell<Option<((u64, u32, u32), Rc<CachedScene>)>>>;

/// Preserved curve directions per `(from, to)` lit topic link, tied to the sky size they came from.
pub(crate) type BowSignCache = ((u32, u32), HashMap<(String, String), f32>);

/// The question asked before facts are deleted, in the foot of All facts or of the fact's panel.
#[derive(Clone)]
pub(crate) struct DeleteAsk {
	/// The facts still to go: one leaves once deleted or gone from the graph.
	pub(crate) nodes: Vec<AskedFact>,
	pub(crate) from: AskedFrom,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Where a delete was asked for: each draws and drops only its own question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AskedFrom {
	AllFacts,
	Panel,
}

/// Live entity holding all interactive state for the Graph page.
pub(crate) struct GraphPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(crate) scope: Option<SharedString>,
	pub(crate) active: bool,
	/// True while the shared sky runs in ambient mode behind a space's Overview or Lesson.
	pub(crate) ambient: bool,
	/// Active pointer press on an ambient star (`(sx, sy, topic_id)`), resolved on mouse up.
	pub(super) ambient_press: Option<(f32, f32, SharedString)>,
	/// Last `(space_id, feed_progress_version)` applied as a Frame-0 ambient seed.
	pub(super) last_seed: Option<(SharedString, u64)>,
	pub(crate) data: Read<Rc<GraphData>>,
	pub(crate) data_version: u64,
	pub(crate) find_open: bool,
	pub(crate) find_input: Entity<InputState>,
	pub(crate) find_key_focus: FocusHandle,
	pub(crate) find_query: String,
	pub(crate) selected_topic: Option<SharedString>,
	pub(crate) selected_fact: Option<SharedString>,
	pub(crate) hovered_topic: Option<SharedString>,
	pub(crate) hovered_fact: Option<SharedString>,
	/// Where the pointer is in the picture, none off it, which the hover is read from.
	pub(crate) pointer: Option<(f32, f32)>,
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
	/// Pending topic focus queued while Graph reloads (also resolves stale cached snapshots).
	pub(crate) pending_focus_topic: Option<SharedString>,
	/// Alternate topic id when focusing a sky path topic whose Graph id differs from its path id.
	pub(crate) pending_focus_fallback: Option<SharedString>,
	/// A pan's coast and a zoom's glide, which carry the camera on between the pointer's moves.
	pub(crate) cam_motion: CamMotion,
	pub(crate) last_canvas_bounds: Rc<Cell<Bounds<Pixels>>>,
	/// The picture's reveal for this opening, which the page leaving reads too.
	pub(crate) reveal: RefCell<RevealClock>,
	pub(crate) last_scene: Rc<RefCell<Option<Rc<CachedScene>>>>,
	pub(crate) scene_cache: SceneCache,
	pub(crate) drag: Option<DragState>,
	pub(crate) custom_positions: HashMap<String, [f32; 2]>,
	pub(crate) cluster_springs: Option<ClusterSprings>,
	/// Cached `(base_scene, effective_scene)` at rest so hovering skips re-cloning and re-routing.
	pub(crate) settled_scene: Option<(Rc<CachedScene>, Rc<CachedScene>)>,
	/// Preserved curve direction per `(from, to)` lit topic link, tied to the sky size it came from.
	pub(crate) lit_bow_signs: RefCell<BowSignCache>,
	/// Per-topic label visibility fades and cached line widths for blink-free dragging.
	pub(crate) labels: Rc<RefCell<LabelCache>>,
	/// The All facts sheet, from its opening to the end of its leave.
	pub(crate) all_facts: Option<dialog::Open>,
	pub(crate) facts_search: Entity<InputState>,
	pub(crate) facts_query: String,
	pub(crate) fact_sort: FactSort,
	/// The picks and the unfolded groups, which the sheet's draw holds each frame by pointer. A
	/// change makes a new set while the draw still holds the old one, so the sheet can tell.
	pub(crate) picked_facts: Rc<HashSet<String>>,
	pub(crate) open_groups: Rc<HashSet<String>>,
	pub(crate) delete_ask: Option<DeleteAsk>,
	/// All spaces: whether every space shows, the other spaces' fade as `(began, showing)`, and the
	/// view the next picture takes across a change.
	pub(crate) spaces: Spaces,
	pub(crate) fade: Option<(Instant, bool)>,
	pub(super) carry: Option<Carry>,
	pub(crate) importing: bool,
	pub(crate) import_errors: Vec<SharedString>,
	/// The spaces All spaces could not read, `None` being Unsorted.
	pub(crate) unread: Vec<Option<SharedString>>,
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
	pub(crate) teacher: SharedString,
	pub(crate) data: Read<Rc<GraphData>>,
	pub(crate) find_open: bool,
	pub(crate) find_input: Entity<InputState>,
	pub(crate) find_key_focus: FocusHandle,
	pub(crate) matches: Option<FindMatches>,
	pub(crate) selected_topic: Option<SharedString>,
	pub(crate) selected_fact: Option<SharedString>,
	pub(crate) hovered_topic: Option<SharedString>,
	pub(crate) keyed_topic: Option<SharedString>,
	pub(crate) hovered_fact: Option<SharedString>,
	pub(crate) links_expanded: bool,
	pub(crate) delete_ask: Option<DeleteAsk>,
	/// What failed, as lines over the picture: added files, and spaces All spaces could not read.
	pub(crate) errors: Vec<SharedString>,
	pub(crate) source_error: Option<SharedString>,
	pub(crate) has_custom_layout: bool,
	/// The All spaces key is on, and the names of the spaces drawn.
	pub(crate) all_spaces: bool,
	pub(crate) space_names: Vec<SpaceName>,
}

impl GraphModel {
	pub(crate) fn new(feed: &Feed, frame: Entity<Frame>, page: Entity<GraphPage>, cx: &App) -> GraphModel {
		let g = page.read(cx);
		let matches = g.data.ready().and_then(|d| find_matches(&g.find_query, &d.topics, &d.facts));
		GraphModel {
			frame,
			page: page.clone(),
			scope: g.scope.clone(),
			teacher: feed.data().teacher_name(),
			data: g.data.clone(),
			find_open: g.find_open,
			find_input: g.find_input.clone(),
			find_key_focus: g.find_key_focus.clone(),
			matches,
			selected_topic: g.selected_topic.clone(),
			selected_fact: g.selected_fact.clone(),
			hovered_topic: g.hovered_topic.clone(),
			keyed_topic: g.keyed_topic.clone(),
			hovered_fact: g.hovered_fact.clone(),
			links_expanded: g.links_expanded,
			delete_ask: g.delete_ask.clone(),
			errors: g.import_errors.iter().cloned().chain(space_names(&g.unread, feed).into_iter().map(|space| format!("{} could not be read, so it is not shown.", space.name).into())).collect(),
			source_error: g.source_error.clone(),
			has_custom_layout: !g.custom_positions.is_empty() && !g.shows_all(),
			all_spaces: g.spaces == Spaces::All,
			space_names: g.data.ready().map(|data| space_names(&data.blocks, feed)).unwrap_or_default(),
		}
	}
}

fn subscribe_graph_events(app: Option<&Arc<gs_services::App>>, cx: &mut Context<GraphPage>) -> Task<()> {
	app.map_or_else(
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
					EventKind::MocksChanged,
				],
				cx,
				|page: &mut GraphPage, event, cx| {
					if page.active || (page.ambient && !matches!(event.kind, EventKind::ActivityChanged | EventKind::ChatsChanged)) {
						page.reload(cx);
					}
				},
			)
		},
	)
}

impl GraphPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find a topic or fact"));
		let facts_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search facts…"));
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
		let sub_facts = cx.subscribe(&facts_search, |page, input, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				let next = input.read(cx).value().to_string();
				if next != page.facts_query {
					page.facts_query = next;
					cx.notify();
				}
			}
		});
		let events = subscribe_graph_events(app.as_ref(), cx);
		GraphPage {
			frame,
			app,
			scope: None,
			active: false,
			ambient: false,
			ambient_press: None,
			last_seed: None,
			data: Read::Waiting { since: cx.background_executor().now() },
			data_version: 0,
			find_open: false,
			find_input,
			find_key_focus: cx.focus_handle().tab_stop(true),
			find_query: String::new(),
			selected_topic: None,
			selected_fact: None,
			hovered_topic: None,
			hovered_fact: None,
			pointer: None,
			keys: cx.focus_handle().tab_stop(true),
			keyed_topic: None,
			links_expanded: false,
			cam: None,
			cam_frame: None,
			cam_topic: None,
			saved_back: None,
			flight: None,
			pending_flight: None,
			pending_focus_topic: None,
			pending_focus_fallback: None,
			cam_motion: CamMotion::default(),
			last_canvas_bounds: Rc::new(Cell::new(Bounds::default())),
			reveal: RefCell::default(),
			last_scene: Rc::new(RefCell::new(None)),
			scene_cache: Rc::new(RefCell::new(None)),
			drag: None,
			custom_positions: HashMap::new(),
			cluster_springs: None,
			settled_scene: None,
			lit_bow_signs: RefCell::new(((0, 0), HashMap::new())),
			labels: Rc::new(RefCell::new(LabelCache::default())),
			all_facts: None,
			facts_search,
			facts_query: String::new(),
			fact_sort: FactSort::default(),
			picked_facts: Rc::default(),
			open_groups: Rc::default(),
			delete_ask: None,
			spaces: Spaces::One,
			fade: None,
			carry: None,
			importing: false,
			import_errors: Vec::new(),
			unread: Vec::new(),
			source_error: None,
			fact_texts: HashMap::new(),
			_load: Task::ready(()),
			_events: events,
			_source: Task::ready(()),
			_delete: Task::ready(()),
			_import: Task::ready(()),
			_layout_save: Task::ready(()),
			_subs: [sub_find, sub_facts],
		}
	}

	/// Keeps `GraphPage` warm in ambient mode for the open space (`Some(space_id)`) or pauses
	/// ambient reloads on non-space pages (`None`). Seeds immediately from `Feed`'s merged
	/// `SpaceProgress::graph_topics` so Frame 0 is never blank, then hydrates `layout.json`,
	/// `snapshot`, notes, and files in the background when services are present.
	pub(crate) fn sync_ambient_space(&mut self, scope: Option<SharedString>, seed: Option<(u64, GraphData)>, cx: &mut Context<Self>) {
		if self.active {
			return;
		}
		let Some(space_id) = scope else {
			self.ambient = false;
			self.ambient_press = None;
			self.hovered_topic = None;
			return;
		};
		self.ambient = true;
		let switched = self.scope.as_ref() != Some(&space_id) || self.shows_all() || self.data.ready().is_none();
		if switched {
			self.scope = Some(space_id.clone());
			self.reset_view_state();
			self.reveal.borrow_mut().settle();
			if let Some((ver, seed_data)) = seed {
				self.last_seed = Some((space_id, ver));
				self.apply_data(seed_data, cx);
			} else {
				self.last_seed = None;
				self.data = Read::Waiting { since: cx.background_executor().now() };
			}
			self.reload(cx);
			return;
		}
		if let Some((ver, seed_data)) = seed
			&& self.last_seed.as_ref() != Some(&(space_id.clone(), ver))
		{
			if self.app.is_some() {
				self.last_seed = Some((space_id, ver));
				self.reload(cx);
			} else if self.last_seed.as_ref().is_some_and(|(s, _)| s == &space_id) {
				self.last_seed = Some((space_id, ver));
				self.apply_data(seed_data, cx);
			}
		}
	}

	/// Enters the Graph page for `scope` (`Some(space_id)` or `None` for Unsorted). When the same
	/// space is already warm from the ambient sky, preserves `data`, `cam`, `scene_cache`, and
	/// `reveal` so Frame 0 has zero pop and zero `RevealClock` replay.
	pub(crate) fn open_scope(&mut self, scope: Option<SharedString>, cx: &mut Context<Self>) {
		let warm = self.scope == scope && self.data.ready().is_some() && !self.shows_all();
		self.active = true;
		self.ambient = false;
		self.ambient_press = None;
		if warm {
			self.reveal.borrow_mut().settle();
			self.hovered_topic = None;
			self.hovered_fact = None;
			self.pointer = None;
		} else {
			if self.scope != scope {
				self.reveal = RefCell::default();
			}
			self.scope = scope;
			self.reset_view_state();
			self.data = Read::Waiting { since: cx.background_executor().now() };
		}
		self.reload(cx);
		cx.notify();
	}

	/// Leaves the Graph page for ambient mode (or a non-space page): clears overlays/selection/drag,
	/// flies smoothly back to `home_cam`, and resets `All spaces` back to single-space data cleanly.
	pub(crate) fn leave_graph_to_ambient(&mut self, to_ambient: bool, seed: Option<GraphData>, cx: &mut Context<Self>) {
		let was_all = self.spaces != Spaces::One || self.shows_all();
		self.active = false;
		self.ambient = to_ambient;
		self.ambient_press = None;
		self.find_open = false;
		self.find_query.clear();
		self.selected_topic = None;
		self.selected_fact = None;
		self.hovered_topic = None;
		self.hovered_fact = None;
		self.pointer = None;
		self.drag = None;
		self.all_facts = None;
		self.delete_ask = None;
		self.links_expanded = false;
		self.source_error = None;
		self.pending_focus_topic = None;
		self.pending_focus_fallback = None;
		self.cam_motion.stop();
		self.cluster_springs = None;
		self.reveal.borrow_mut().settle();
		if was_all {
			self.spaces = Spaces::One;
			self.fade = None;
			self.carry = None;
			self.unread.clear();
			self.cam = None;
			self.cam_topic = None;
			self.flight = None;
			self.pending_flight = None;
			if let Some(seed_data) = seed {
				self.apply_data(seed_data, cx);
			} else {
				self.data = Read::Waiting { since: cx.background_executor().now() };
				*self.scene_cache.borrow_mut() = None;
				self.settled_scene = None;
			}
			self.reload(cx);
		} else if to_ambient {
			self.fly_whole(cx);
		}
		cx.notify();
	}

	pub(super) fn reset_view_state(&mut self) {
		self.find_open = false;
		self.find_query.clear();
		self.selected_topic = None;
		self.selected_fact = None;
		self.hovered_topic = None;
		self.hovered_fact = None;
		self.links_expanded = false;
		self.cam = None;
		self.cam_frame = None;
		self.cam_topic = None;
		self.saved_back = None;
		self.flight = None;
		self.pending_flight = None;
		self.pending_focus_topic = None;
		self.pending_focus_fallback = None;
		self.cam_motion.stop();
		self.drag = None;
		self.custom_positions.clear();
		self.cluster_springs = None;
		self.settled_scene = None;
		self.lit_bow_signs.borrow_mut().1.clear();
		self.labels.borrow_mut().clear();
		self.all_facts = None;
		self.facts_query.clear();
		self.picked_facts = Rc::default();
		self.open_groups = Rc::default();
		self.delete_ask = None;
		self.spaces = Spaces::One;
		self.fade = None;
		self.carry = None;
		self.importing = false;
		self.import_errors.clear();
		self.unread.clear();
		self.source_error = None;
		self.fact_texts.clear();
		self._source = Task::ready(());
		self._delete = Task::ready(());
		self._import = Task::ready(());
		self._layout_save = Task::ready(());
	}

	/// Reloads `GraphData` for the current scope through `gs_services`, every space's while All
	/// spaces is on, and the open space's saved layout, which All spaces shows and never changes.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let scope = self.scope.clone();
		let read_scope = scope.clone();
		let wide = self.wide_read(cx);
		let all = wide.is_some();
		self._load = bridge::read(
			cx,
			"load-graph",
			move || {
				let named = read_scope.as_deref();
				let (data, unread) = match wide {
					Some(others) => load_all_spaces(&app, read_scope.as_ref(), &others),
					None => (load_graph_data(&app, named)?, Vec::new()),
				};
				Ok::<_, String>((data, unread, read_graph_layout(&app, named)))
			},
			move |page, result, cx| {
				if page.scope != scope || (page.spaces != Spaces::One) != all {
					return;
				}
				match result {
					Ok(Ok((data, unread, layout))) => {
						if page.drag.is_none() {
							let topic_ids: HashSet<&str> = data.topics.iter().map(|t| t.id.as_ref()).collect();
							let next_layout: HashMap<String, [f32; 2]> = layout
								.into_iter()
								.filter(|(id, _)| topic_ids.contains(id.as_str()))
								.collect();
							if next_layout != page.custom_positions {
								page.custom_positions = next_layout;
								page.settled_scene = None;
							}
						}
						page.landed(data, unread, cx);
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

	/// A read landing: All spaces with nothing it could draw turns off again, and the lines over
	/// the picture name the spaces it could not read until the key is pressed again.
	pub(super) fn landed(&mut self, data: GraphData, unread: Vec<Option<SharedString>>, cx: &mut Context<Self>) {
		// A read of the open space alone names no space, so it keeps the line that says why the
		// key turned off.
		if self.spaces != Spaces::One {
			self.unread = unread;
		}
		if self.spaces != Spaces::One && data.facts.is_empty() {
			self.fade = None;
			// What is drawn still holds the facts this read no longer has, so the open space is read again.
			self.narrowed(cx);
			cx.notify();
			return;
		}
		self.apply_data(data, cx);
	}

	pub(super) fn apply_data(&mut self, data: GraphData, cx: &mut Context<Self>) {
		self.carry_view(&data, self.data_version.wrapping_add(1), cx.background_executor().now());
		let pending_topic = self.pending_focus_topic.take();
		let fallback = self.pending_focus_fallback.take();
		if let Some(primary) = pending_topic {
			let resolved = if data.topics.iter().any(|t| t.id == primary) {
				Some(primary)
			} else {
				fallback.filter(|alt| data.topics.iter().any(|t| &t.id == alt))
			};
			if let Some(target) = resolved {
				self.selected_topic = Some(target.clone());
				if self.cam_topic.as_ref() != Some(&target) {
					self.pending_flight = Some(PendingFlight::Topic(target));
				} else if matches!(&self.pending_flight, Some(PendingFlight::Topic(id)) if id != &target) {
					self.pending_flight = None;
				}
			} else {
				if matches!(&self.pending_flight, Some(PendingFlight::Topic(id)) if self.selected_topic.as_ref() == Some(id)) {
					self.pending_flight = None;
				}
				self.selected_topic = None;
				self.saved_back = None;
			}
		} else if let Some(tid) = &self.selected_topic
			&& !data.topics.iter().any(|t| &t.id == tid)
		{
			if matches!(&self.pending_flight, Some(PendingFlight::Topic(id)) if id == tid) {
				self.pending_flight = None;
			}
			self.selected_topic = None;
			self.saved_back = None;
		}
		if let Some(fid) = &self.selected_fact
			&& !data.facts.iter().any(|f| &f.id == fid)
		{
			self.selected_fact = None;
		}
		let valid_ids: HashSet<&str> = data.facts.iter().map(|f| f.id.as_ref()).collect();
		if self.picked_facts.iter().any(|id| !valid_ids.contains(id.as_str())) {
			Rc::make_mut(&mut self.picked_facts).retain(|id| valid_ids.contains(id.as_str()));
		}
		// A fact gone in the background leaves the question; a running delete prunes its own.
		if let Some(ask) = self.delete_ask.as_mut().filter(|ask| !ask.busy) {
			ask.nodes.retain(|fact| valid_ids.contains(fact.id.as_str()));
		}
		if self.delete_ask.as_ref().is_some_and(|ask| ask.nodes.is_empty()) {
			self.delete_ask = None;
		}
		let same_geometry = self.data.ready().is_some_and(|prev| {
			prev.topics == data.topics
				&& prev.topic_links == data.topic_links
				&& prev.facts == data.facts
				&& prev.blocks == data.blocks
				&& prev.path_topics == data.path_topics
		});
		self.data = Read::Ready(Rc::new(data));
		if !same_geometry {
			self.data_version = self.data_version.wrapping_add(1);
			*self.scene_cache.borrow_mut() = None;
			self.settled_scene = None;
			if self.drag.is_none() {
				self.cluster_springs = None;
			}
			self.lit_bow_signs.borrow_mut().1.clear();
			self.labels.borrow_mut().clear();
		}
		cx.notify();
	}
}
