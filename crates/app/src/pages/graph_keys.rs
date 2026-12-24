//! The Graph's keys: the picture is one stop of the Tab order,
//! and while the keys are in it its stop is lit, the arrows move to the nearest topic that way,
//! and Enter or Space opens the lit one. Bare `+`/`=`, `-`, and `0` step or reset zoom from anywhere on
//! the Graph page while the canvas is shown.

use gpui_kit::{Context, KeyDownEvent, SharedString};

use super::graph::{CachedScene, GraphPage};
use crate::derive::graph::{Cam, PanelPlace, Rect, cam_showing, panel_place, project, zoomed};
use crate::derive::graph_layout::{Cluster, NAME_LINE, Sky};

/// The topic nearest `from` in direction `(dx, dy)`, favouring ones straight ahead.
fn next_topic<'a>(sky: &'a Sky, from: &Cluster, (dx, dy): (f32, f32)) -> Option<&'a Cluster> {
	sky.clusters
		.iter()
		.filter(|other| other.topic_id != from.topic_id)
		.filter_map(|other| {
			let (x, y) = (other.cx - from.cx, other.cy - from.cy);
			let along = x * dx + y * dy;
			(along > 0.).then(|| (along + 2. * (x * dy - y * dx).abs(), other))
		})
		.min_by(|a, b| a.0.total_cmp(&b.0))
		.map(|(_, other)| other)
}

fn direction(key: &str) -> Option<(f32, f32)> {
	match key {
		"left" => Some((-1., 0.)),
		"right" => Some((1., 0.)),
		"up" => Some((0., -1.)),
		"down" => Some((0., 1.)),
		_ => None,
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ZoomKey {
	In,
	Out,
	Whole,
}

fn zoom_key(key: &str) -> Option<ZoomKey> {
	match key {
		"+" | "=" => Some(ZoomKey::In),
		"-" => Some(ZoomKey::Out),
		"0" => Some(ZoomKey::Whole),
		_ => None,
	}
}

/// The topic the keys start from: the one they last reached, the picked one, or the first.
pub(crate) fn stop<'a>(sky: &'a Sky, keyed: Option<&str>, picked: Option<&str>) -> Option<&'a Cluster> {
	[keyed, picked].into_iter().flatten().find_map(|id| sky.cluster(id)).or(sky.clusters.first())
}

impl GraphPage {
	/// Bare `+`/`=`/`-`/`0` zoom shortcuts handled from the Graph page whenever the canvas is
	/// visible (not under All facts, not on an empty graph, not behind a panel that takes the room).
	pub(crate) fn zoom_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
		if self.all_facts.is_some() {
			return false;
		}
		if self.data.ready().is_none_or(|data| data.is_empty()) {
			return false;
		}
		let has_panel = self.selected_fact.is_some() || self.selected_topic.is_some();
		// The picture as last drawn knows the height over the foot, which decides where a panel goes.
		let alone = self.last_scene.borrow().as_ref().is_some_and(|scene| panel_place(scene.frame.w, scene.frame.base_room.y1) == PanelPlace::Alone);
		if has_panel && alone {
			return false;
		}
		let mods = &event.keystroke.modifiers;
		if mods.control || mods.alt || mods.platform {
			return false;
		}
		let Some(action) = zoom_key(event.keystroke.key.as_str()) else {
			return false;
		};
		match action {
			ZoomKey::In => self.zoom_in(cx),
			ZoomKey::Out => self.zoom_out(cx),
			ZoomKey::Whole => self.fly_whole(cx),
		}
		true
	}

	/// Where a zoomed-in camera goes so `topic`, which an arrow reached, shows with its name; none when it
	/// already shows, and on the way back from all spaces, whose flight goes on.
	fn view_showing(&self, scene: &CachedScene, topic: &Cluster) -> Option<Cam> {
		if self.on_way_back() {
			return None;
		}
		let cur = self.flight.as_ref().map(|flight| flight.to).or(self.cam).filter(|cam| zoomed(*cam))?;
		// Close in, a name keeps its size on screen.
		let k = project(cur, scene.frame).k;
		let half = topic.r.max(topic.text_w / 2. / k);
		let shape = Rect { x0: topic.cx - half, x1: topic.cx + half, y0: topic.cy - topic.r, y1: topic.name_top + topic.text.len() as f32 * NAME_LINE / k };
		let next = cam_showing(cur, scene.frame, shape, scene.top_zoom());
		(next != cur).then_some(next)
	}

	/// An arrow moves from the stop to the nearest topic that way, which a zoomed-in view moves to show, and
	/// Enter or Space opens the stop.
	pub(crate) fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
		let dir = direction(event.keystroke.key.as_str());
		if dir.is_none() && !matches!(event.keystroke.key.as_str(), "enter" | "space") {
			return false;
		}
		let (next, view) = {
			let scene = self.last_scene.borrow();
			let Some(scene) = scene.as_deref() else { return false };
			let Some(from) = stop(&scene.sky, self.keyed_topic.as_deref(), self.selected_topic.as_deref()) else { return false };
			let next = dir.and_then(|dir| next_topic(&scene.sky, from, dir)).unwrap_or(from);
			(SharedString::from(next.topic_id.clone()), dir.and_then(|_| self.view_showing(scene, next)))
		};
		self.keyed_topic = Some(next.clone());
		if let Some(view) = view {
			self.fly_by_hand(view, cx);
		}
		if dir.is_none() {
			self.pick_topic(Some(next), cx);
		}
		cx.notify();
		true
	}
}

#[cfg(test)]
mod tests {
	use gs_core::study::progress::TopicStatus;

	use super::*;

	fn topic(id: &str, cx: f32, cy: f32) -> Cluster {
		Cluster { topic_id: id.to_owned(), name: id.to_owned(), column: 0, status: TopicStatus::Untested, rate: None, cx, cy, r: 10., stars: Vec::new(), name_top: 0., text_w: 0., text: Vec::new(), muted: false }
	}

	#[test]
	fn an_arrow_goes_to_the_nearest_topic_that_way_and_favours_one_straight_ahead() {
		let clusters = vec![topic("a", 0., 0.), topic("ahead", 100., 0.), topic("aslant", 60., 40.), topic("behind", -50., 0.)];
		let sky = Sky { width: 0., height: 0., s: 1., clusters, by_topic: Default::default(), star_to_cluster: Default::default(), blocks: Vec::new() };
		let from = &sky.clusters[0];
		assert_eq!(next_topic(&sky, from, (1., 0.)).map(|k| k.topic_id.as_str()), Some("ahead"), "100 straight ahead beats 60 along and 40 aside");
		assert_eq!(next_topic(&sky, from, (-1., 0.)).map(|k| k.topic_id.as_str()), Some("behind"));
		assert!(next_topic(&sky, from, (0., -1.)).is_none(), "nothing lies up");
	}

	#[test]
	fn zoom_keys_map_plus_equals_minus_and_zero() {
		assert_eq!(zoom_key("+"), Some(ZoomKey::In));
		assert_eq!(zoom_key("="), Some(ZoomKey::In));
		assert_eq!(zoom_key("-"), Some(ZoomKey::Out));
		assert_eq!(zoom_key("0"), Some(ZoomKey::Whole));
		assert_eq!(zoom_key("a"), None);
	}
}
