//! Knowledge Graph page state (`GraphPage` + `GraphModel`) for `SpacePage::Graph` and
//! `Place::NoSpace(SpacePage::Graph)`: loads `GraphData` via `gs_services`, owns the constellation
//! camera and smooth fly animations, Find state, Topic/Fact panel selection, All-facts chain table
//! state, Delete fact confirmation dialog, and No-space notes import.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, Context, Entity, Pixels, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;

use crate::bridge;
use crate::derive::graph::{Cam, CamFrame, FindMatches, InView, between_cam, cam_on_topic, ease_out_cubic, find_matches, home_cam, is_near, pan_by, pitch_of, project, top_zoom, view_rect, wheel_factor, zoom_at, zoomed};
use crate::derive::graph_chain::{ChainSort, ChainSortCol, next_sort};
use crate::derive::graph_figures::{CanvasHit, Figures, count_in_view, hit_test};
use crate::derive::graph_layout::Sky;
use crate::frame::Frame;
use crate::kit::dialog;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::feed::Feed;
use crate::records::graph::{GraphData, load_graph_data};

/// Duration of an automatic camera flight between views.
pub(crate) const FLIGHT_MS: u64 = 300;
/// Pointer drag threshold in points before a press becomes a pan instead of a click.
const DRAG_THRESHOLD: f32 = 4.;

/// Active camera flight interpolation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CameraFlight {
	pub(crate) from: Cam,
	pub(crate) to: Cam,
	pub(crate) started: Instant,
}

/// Deferred camera target resolved on the next render against the post-layout `CamFrame`.
#[derive(Clone, Debug)]
pub(crate) enum PendingFlight {
	Whole,
	Topic(SharedString),
}

/// Latest rendered constellation geometry, shared with pointer and wheel handlers.
#[derive(Clone)]
pub(crate) struct CachedScene {
	pub(crate) sky: Sky,
	pub(crate) frame: CamFrame,
	pub(crate) nn: f32,
	pub(crate) figures: Figures,
}

/// Active pointer drag state on the constellation canvas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DragState {
	pub(crate) start_x: f32,
	pub(crate) start_y: f32,
	pub(crate) last_x: f32,
	pub(crate) last_y: f32,
	pub(crate) moved: bool,
}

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
	pub(crate) find_open: bool,
	pub(crate) find_input: Entity<InputState>,
	pub(crate) find_query: String,
	pub(crate) selected_topic: Option<SharedString>,
	pub(crate) selected_fact: Option<SharedString>,
	pub(crate) hovered_topic: Option<SharedString>,
	pub(crate) hovered_fact: Option<SharedString>,
	pub(crate) links_expanded: bool,
	pub(crate) cam: Option<Cam>,
	pub(crate) saved_back: Option<Cam>,
	pub(crate) flight: Option<CameraFlight>,
	pub(crate) pending_flight: Option<PendingFlight>,
	pub(crate) last_canvas_bounds: Rc<Cell<Bounds<Pixels>>>,
	pub(crate) last_scene: Rc<RefCell<Option<CachedScene>>>,
	pub(crate) drag: Option<DragState>,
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
	_subs: [Subscription; 2],
}

/// Cheap render model handed to `look::quiet::graph`.
#[derive(Clone)]
pub(crate) struct GraphModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<GraphPage>,
	pub(crate) scope: Option<SharedString>,
	pub(crate) space_name: Option<SharedString>,
	pub(crate) teacher: SharedString,
	pub(crate) data: Read<GraphData>,
	pub(crate) find_open: bool,
	pub(crate) find_input: Entity<InputState>,
	pub(crate) matches: Option<FindMatches>,
	pub(crate) selected_topic: Option<SharedString>,
	pub(crate) selected_fact: Option<SharedString>,
	pub(crate) hovered_topic: Option<SharedString>,
	pub(crate) hovered_fact: Option<SharedString>,
	pub(crate) links_expanded: bool,
	pub(crate) chains_open: bool,
	pub(crate) chain_search: Entity<InputState>,
	pub(crate) chain_query: String,
	pub(crate) chain_sort: ChainSort,
	pub(crate) chain_selection: HashSet<String>,
	pub(crate) expanded_clusters: HashSet<String>,
	pub(crate) expanded_chains: HashSet<String>,
	pub(crate) importing: bool,
	pub(crate) import_errors: Vec<SharedString>,
	pub(crate) source_error: Option<SharedString>,
}

impl GraphModel {
	pub(crate) fn new(feed: &Feed, frame: Entity<Frame>, page: Entity<GraphPage>, cx: &App) -> GraphModel {
		let g = page.read(cx);
		let space_name = g.scope.as_ref().and_then(|id| feed.data().spaces.ready()?.iter().find(|s| &s.id == id).map(|s| s.name.clone()));
		let matches = g.data.ready().and_then(|d| find_matches(&g.find_query, &d.topics, &d.facts));
		GraphModel {
			frame,
			page: page.clone(),
			scope: g.scope.clone(),
			space_name,
			teacher: feed.data().teacher_name(),
			data: g.data.clone(),
			find_open: g.find_open,
			find_input: g.find_input.clone(),
			matches,
			selected_topic: g.selected_topic.clone(),
			selected_fact: g.selected_fact.clone(),
			hovered_topic: g.hovered_topic.clone(),
			hovered_fact: g.hovered_fact.clone(),
			links_expanded: g.links_expanded,
			chains_open: g.chains_open,
			chain_search: g.chain_search.clone(),
			chain_query: g.chain_query.clone(),
			chain_sort: g.chain_sort,
			chain_selection: g.chain_selection.clone(),
			expanded_clusters: g.expanded_clusters.clone(),
			expanded_chains: g.expanded_chains.clone(),
			importing: g.importing,
			import_errors: g.import_errors.clone(),
			source_error: g.source_error.clone(),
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
			find_open: false,
			find_input,
			find_query: String::new(),
			selected_topic: None,
			selected_fact: None,
			hovered_topic: None,
			hovered_fact: None,
			links_expanded: false,
			cam: None,
			saved_back: None,
			flight: None,
			pending_flight: None,
			last_canvas_bounds: Rc::new(Cell::new(Bounds::default())),
			last_scene: Rc::new(RefCell::new(None)),
			drag: None,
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
	}

	fn reset_view_state(&mut self) {
		self.find_open = false;
		self.find_query.clear();
		self.selected_topic = None;
		self.selected_fact = None;
		self.hovered_topic = None;
		self.hovered_fact = None;
		self.links_expanded = false;
		self.cam = None;
		self.saved_back = None;
		self.flight = None;
		self.pending_flight = None;
		self.drag = None;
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
	}

	/// Reloads `GraphData` for the current scope through `gs_services`.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let scope = self.scope.clone();
		let scope_owned = scope.as_ref().map(|s| s.to_string());
		self._load = bridge::read(
			cx,
			"load-graph",
			move || load_graph_data(&app, scope_owned.as_deref()),
			move |page, result, cx| {
				if page.scope != scope {
					return;
				}
				match result {
					Ok(Ok(data)) => page.apply_data(data, cx),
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
		cx.notify();
	}

	/// Current camera evaluated for `frame`, resolving any deferred flight against the current
	/// layout and requesting another animation frame only while the flight is in progress.
	pub(crate) fn current_cam(&mut self, scene: &CachedScene, window: &mut Window, cx: &mut Context<Self>) -> Cam {
		let frame = scene.frame;
		if let Some(pending) = self.pending_flight.take() {
			let target = match pending {
				PendingFlight::Whole => Some(home_cam(frame)),
				PendingFlight::Topic(topic_id) => topic_target(scene, &topic_id),
			};
			if let Some(target) = target {
				let from = self.cam.unwrap_or_else(|| home_cam(frame));
				if cx.reduce_motion() {
					self.cam = Some(target);
					self.flight = None;
				} else {
					self.flight = Some(CameraFlight { from, to: target, started: cx.background_executor().now() });
				}
			}
		}
		let base = self.cam.unwrap_or_else(|| home_cam(frame));
		let Some(flight) = self.flight else {
			return base;
		};
		let reduce = cx.reduce_motion();
		let elapsed = cx.background_executor().now().saturating_duration_since(flight.started).as_secs_f32();
		let dur = FLIGHT_MS as f32 / 1000.;
		if reduce || elapsed >= dur {
			self.cam = Some(flight.to);
			self.flight = None;
			return flight.to;
		}
		let t = ease_out_cubic(elapsed / dur);
		let next = between_cam(flight.from, flight.to, t);
		self.cam = Some(next);
		window.request_animation_frame();
		next
	}

	/// Computes what is currently in view for the foot line; `None` at whole space.
	pub(crate) fn in_view(&self, sky: &Sky, frame: CamFrame, cam: Cam, nn: f32, figures: &Figures) -> Option<InView> {
		if !zoomed(cam) {
			return None;
		}
		let data = self.data.ready()?;
		let fact_by_id: HashMap<&str, &_> = data.facts.iter().map(|f| (f.id.as_ref(), f)).collect();
		let near = is_near(pitch_of(cam, frame, nn), cam.z);
		let places = near.then_some(&figures.places);
		Some(count_in_view(sky, view_rect(cam, frame, 0.), &fact_by_id, places))
	}

	/// Starts a smooth flight (or instant jump under reduced motion) to `target`.
	pub(crate) fn start_flight(&mut self, target: Cam, cx: &mut Context<Self>) {
		let from = self.cam.or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame))).unwrap_or(target);
		if cx.reduce_motion() {
			self.cam = Some(target);
			self.flight = None;
		} else {
			self.flight = Some(CameraFlight { from, to: target, started: cx.background_executor().now() });
		}
		cx.notify();
	}

	/// Flies back out to the whole space.
	pub(crate) fn fly_whole(&mut self, cx: &mut Context<Self>) {
		self.pending_flight = Some(PendingFlight::Whole);
		cx.notify();
	}

	/// Picks or toggles a topic cluster, flying into it or flying back on deselect.
	pub(crate) fn pick_topic(&mut self, topic_id: Option<SharedString>, cx: &mut Context<Self>) {
		let closes = topic_id.is_none() || topic_id == self.selected_topic;
		self.selected_fact = None;
		self.links_expanded = false;
		self.source_error = None;
		if closes {
			let had = self.selected_topic.take().is_some();
			if had {
				let back = self.saved_back.take().or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame)));
				if let Some(target) = back {
					self.start_flight(target, cx);
				}
			}
		} else if let Some(id) = topic_id {
			if self.selected_topic.is_none() {
				self.saved_back = self.cam.or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame)));
			}
			self.selected_topic = Some(id.clone());
			self.fly_to_topic(&id, cx);
		}
		cx.notify();
	}

	fn fly_to_topic(&mut self, topic_id: &str, cx: &mut Context<Self>) {
		self.pending_flight = Some(PendingFlight::Topic(SharedString::from(topic_id.to_owned())));
		cx.notify();
	}

	/// Opens a fact panel (and picks its topic when grouped), flying into its topic if not already near.
	pub(crate) fn pick_fact(&mut self, fact_id: SharedString, cx: &mut Context<Self>) {
		self.links_expanded = false;
		self.source_error = None;
		let topic_info = self.data.ready().and_then(|d| {
			let waiting = crate::derive::graph::nothing_grouped(&d.topics);
			let f = d.facts.iter().find(|f| f.id == fact_id)?;
			(!waiting).then(|| f.topic_id.clone()).flatten()
		});
		if let Some(tid) = topic_info {
			if self.selected_topic.is_none() {
				self.saved_back = self.cam.or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame)));
			}
			let already_near = self.last_scene.borrow().as_ref().is_some_and(|s| {
				let c = self.cam.unwrap_or_else(|| home_cam(s.frame));
				is_near(pitch_of(c, s.frame, s.nn), c.z) && self.selected_topic.as_ref() == Some(&tid)
			});
			self.selected_topic = Some(tid.clone());
			if !already_near {
				self.fly_to_topic(&tid, cx);
			}
		}
		self.selected_fact = Some(fact_id);
		cx.notify();
	}

	/// Returns from a Fact panel to its parent Topic panel.
	pub(crate) fn back_to_topic(&mut self, cx: &mut Context<Self>) {
		self.selected_fact = None;
		self.links_expanded = false;
		self.source_error = None;
		cx.notify();
	}

	/// Closes both Fact and Topic panels and flies back to the pre-pick view.
	pub(crate) fn close_panel(&mut self, cx: &mut Context<Self>) {
		self.pick_topic(None, cx);
	}

	/// Handles scroll wheel zoom on the constellation canvas toward `(sx, sy)`.
	pub(crate) fn wheel_zoom(&mut self, delta_y: f32, pinch: bool, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let next = {
			let guard = self.last_scene.borrow();
			guard.as_ref().map(|s| {
				let cur = self.cam.unwrap_or_else(|| home_cam(s.frame));
				let z_max = top_zoom(s.nn, s.frame);
				zoom_at(cur, s.frame, wheel_factor(delta_y, pinch), sx, sy, z_max)
			})
		};
		if let Some(cam) = next {
			self.flight = None;
			self.pending_flight = None;
			self.cam = Some(cam);
			cx.notify();
		}
	}

	/// Handles trackpad pinch zoom on the constellation canvas toward `(sx, sy)`.
	pub(crate) fn pinch_zoom(&mut self, factor: f32, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let next = {
			let guard = self.last_scene.borrow();
			guard.as_ref().map(|s| {
				let cur = self.cam.unwrap_or_else(|| home_cam(s.frame));
				let z_max = top_zoom(s.nn, s.frame);
				zoom_at(cur, s.frame, factor.max(0.01), sx, sy, z_max)
			})
		};
		if let Some(cam) = next {
			self.flight = None;
			self.pending_flight = None;
			self.cam = Some(cam);
			cx.notify();
		}
	}

	/// Starts a pointer press on the canvas (may become a pan drag or click).
	pub(crate) fn pointer_down(&mut self, sx: f32, sy: f32) {
		self.drag = Some(DragState { start_x: sx, start_y: sy, last_x: sx, last_y: sy, moved: false });
	}

	/// Clears active topic/fact hover when the pointer leaves the canvas.
	pub(crate) fn clear_hover(&mut self, cx: &mut Context<Self>) {
		if self.hovered_topic.take().is_some() || self.hovered_fact.take().is_some() {
			cx.notify();
		}
	}

	/// Cancels an active drag if the pointer button was released outside the canvas.
	pub(crate) fn cancel_drag(&mut self) {
		self.drag = None;
	}

	/// Handles pointer movement over the canvas: pans if dragging while zoomed, otherwise updates hover.
	pub(crate) fn pointer_move(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		if self.continue_drag(sx, sy, cx) {
			return;
		}
		let hit = self.hit_at(sx, sy);
		let (next_topic, next_fact) = match hit {
			Some(CanvasHit::Topic(id)) => (Some(SharedString::from(id)), None),
			Some(CanvasHit::Fact(id)) => (None, Some(SharedString::from(id))),
			None => (None, None),
		};
		if next_topic != self.hovered_topic || next_fact != self.hovered_fact {
			self.hovered_topic = next_topic;
			self.hovered_fact = next_fact;
			cx.notify();
		}
	}

	fn continue_drag(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) -> bool {
		let Some(mut drag) = self.drag else { return false };
		let dist = (sx - drag.start_x).hypot(sy - drag.start_y);
		if !drag.moved && dist < DRAG_THRESHOLD {
			return false;
		}
		let panned = self.pan_camera(sx - drag.last_x, sy - drag.last_y);
		drag.moved = true;
		drag.last_x = sx;
		drag.last_y = sy;
		self.drag = Some(drag);
		if let Some(cam) = panned {
			self.flight = None;
			self.pending_flight = None;
			self.cam = Some(cam);
			cx.notify();
		}
		true
	}

	fn pan_camera(&self, dx: f32, dy: f32) -> Option<Cam> {
		let guard = self.last_scene.borrow();
		let scene = guard.as_ref()?;
		let cur = self.cam.unwrap_or_else(|| home_cam(scene.frame));
		if !zoomed(cur) {
			return None;
		}
		Some(pan_by(cur, scene.frame, dx, dy, top_zoom(scene.nn, scene.frame)))
	}

	/// Finishes a pointer press: if it did not drag, picks the hit topic/fact or closes the open panel.
	pub(crate) fn pointer_up(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let moved = self.drag.take().is_some_and(|d| d.moved);
		if moved {
			return;
		}
		match self.hit_at(sx, sy) {
			Some(CanvasHit::Topic(id)) => self.pick_topic(Some(SharedString::from(id)), cx),
			Some(CanvasHit::Fact(id)) => self.pick_fact(SharedString::from(id), cx),
			None => {
				if self.selected_fact.is_some() || self.selected_topic.is_some() {
					self.close_panel(cx);
				}
			}
		}
	}

	fn hit_at(&self, sx: f32, sy: f32) -> Option<CanvasHit> {
		let guard = self.last_scene.borrow();
		let scene = guard.as_ref()?;
		let cam = self.cam.unwrap_or_else(|| home_cam(scene.frame));
		let near = is_near(pitch_of(cam, scene.frame, scene.nn), cam.z);
		hit_test(&scene.sky, project(cam, scene.frame), near, &scene.figures.places, sx, sy)
	}

	/// Returns or creates a cached `TeacherText` entity for rendering a fact's statement with math.
	pub(crate) fn fact_statement_text(&mut self, fact_id: &str, statement: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let key = format!("{fact_id}:{statement}");
		if let Some(existing) = self.fact_texts.get(&key) {
			return existing.clone();
		}
		if self.fact_texts.len() >= 32 {
			self.fact_texts.clear();
		}
		let entity = cx.new(|cx| TeacherText::new(statement, None, cx));
		self.fact_texts.insert(key, entity.clone());
		entity
	}

	/// Toggles a sort column in the All-facts chain table.
	pub(crate) fn toggle_chain_sort(&mut self, col: ChainSortCol, cx: &mut Context<Self>) {
		self.chain_sort = next_sort(self.chain_sort, col);
		cx.notify();
	}

	/// Injects a fixed `GraphData` fixture in headless Mac tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(&mut self, scope: Option<SharedString>, data: Read<GraphData>, cx: &mut Context<Self>) {
		self.scope = scope;
		self.active = true;
		self.reset_view_state();
		self.data = data;
		cx.notify();
	}

	/// Closes the delete modal if its leave animation has finished.
	pub(crate) fn sweep_delete_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.delete_modal.as_ref().is_some_and(|m| m.open.as_ref().is_some_and(|o| o.gone(window, cx))) {
			self.delete_modal = None;
			cx.notify();
		}
	}
}

fn topic_target(s: &CachedScene, topic_id: &str) -> Option<Cam> {
	let k = s.sky.cluster(topic_id)?;
	let mut min_y = k.cy;
	let mut max_y = k.cy;
	let mut max_dx = k.r;
	for st in &k.stars {
		let (px, py) = s.figures.places.get(&st.id).copied().unwrap_or((st.cx, st.cy));
		min_y = min_y.min(py);
		max_y = max_y.max(py);
		max_dx = max_dx.max((px - k.cx).abs());
	}
	let fig_r = k.r.max(max_dx).max((max_y - min_y) / 2. + 12.);
	let fig_cy = (min_y + max_y) / 2.;
	let z_max = top_zoom(s.nn, s.frame);
	Some(cam_on_topic((k.cx, fig_cy), fig_r, min_y, k.text.len(), s.frame, (s.nn, z_max)))
}
