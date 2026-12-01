//! The Graph's keys, as `onKey` in constellation.tsx: the picture is one stop of the Tab order,
//! and while the keys are in it its stop is lit, the arrows move to the nearest topic that way,
//! and Enter opens the lit one.

use gpui_kit::{Context, KeyDownEvent, SharedString};

use super::graph::GraphPage;
use crate::derive::graph_layout::{Cluster, Sky};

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

/// The topic the keys start from: the one they last reached, the picked one, or the first.
pub(crate) fn stop<'a>(sky: &'a Sky, keyed: Option<&str>, picked: Option<&str>) -> Option<&'a Cluster> {
	[keyed, picked].into_iter().flatten().find_map(|id| sky.cluster(id)).or(sky.clusters.first())
}

impl GraphPage {
	/// An arrow moves from the stop to the nearest topic that way, and Enter opens the stop.
	pub(crate) fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
		let dir = direction(event.keystroke.key.as_str());
		if dir.is_none() && event.keystroke.key != "enter" {
			return false;
		}
		let next = {
			let scene = self.last_scene.borrow();
			let Some(sky) = scene.as_ref().map(|scene| &scene.sky) else { return false };
			let Some(from) = stop(sky, self.keyed_topic.as_deref(), self.selected_topic.as_deref()) else { return false };
			let next = dir.and_then(|dir| next_topic(sky, from, dir)).unwrap_or(from);
			SharedString::from(next.topic_id.clone())
		};
		self.keyed_topic = Some(next.clone());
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
		let sky = Sky { width: 0., height: 0., s: 1., clusters, by_topic: Default::default(), star_to_cluster: Default::default() };
		let from = &sky.clusters[0];
		assert_eq!(next_topic(&sky, from, (1., 0.)).map(|k| k.topic_id.as_str()), Some("ahead"), "100 straight ahead beats 60 along and 40 aside");
		assert_eq!(next_topic(&sky, from, (-1., 0.)).map(|k| k.topic_id.as_str()), Some("behind"));
		assert!(next_topic(&sky, from, (0., -1.)).is_none(), "nothing lies up");
	}
}
