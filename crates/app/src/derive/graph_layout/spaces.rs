//! The All spaces picture: each space's topics laid out as on its own Graph, the open space's
//! exactly so, set in rows with room for each space's name over it.

use std::collections::HashMap;

use super::{NAME_LINE, PAD_BOTTOM, PAD_SIDE, PAD_TOP, Sky, SkyBlock, clusters_pitch, layout_sky, layout_sky_at};
use crate::derive::graph::top_k;
use crate::records::graph::{GraphData, GraphTopicRecord};

/// Room over each space for its name, and between spaces, in the picture's units.
const NAME_ROOM: f32 = 64.;
const GAP: f32 = 72.;
/// Names keep their size however small the picture is drawn: screen room kept over the first
/// row for the spaces' names and under the lowest topics' names.
const NAMES_OVER_PX: f32 = 40.;
const NAMES_UNDER_PX: f32 = 32.;
/// The room a space with no facts yet takes, for its name and the line under it.
const EMPTY_W: f32 = 320.;
const EMPTY_H: f32 = 96.;

/// One space's picture, and where its own Graph's picture lies in it when that is larger.
struct Part {
	space: Option<String>,
	sky: Sky,
	page: Option<(f32, f32, f32, f32)>,
}

/// The picture of All spaces' `data`, each of its blocks a space, for a canvas of `box_w` by
/// `box_h`, and the largest scale up to 1 at which it fits. The first space with facts, the open
/// one unless it has none, is laid out for the canvas as on its own page, so widening to all
/// spaces moves nothing in it; the others share its stars' size. Each keeps only the room its
/// topics take.
pub(crate) fn fit_spaces(data: &GraphData, box_w: f32, box_h: f32) -> (Sky, f32) {
	let box_w = box_w.max(240.);
	let box_h = box_h.max(160.);
	let (links, facts) = (&data.topic_links, &data.facts);
	let mut parts: Vec<Part> = Vec::with_capacity(data.blocks.len());
	for space in &data.blocks {
		let topics: Vec<GraphTopicRecord> = data.topics.iter().filter(|topic| data.home(&topic.id) == *space).cloned().collect();
		let space = space.as_ref().map(ToString::to_string);
		// A space with no facts yet never sets the stars' size, so it changes no other space.
		let sets_size = parts.iter().find(|part| !part.sky.clusters.is_empty());
		let part = match sets_size {
			_ if topics.iter().all(|topic| topic.members.is_empty()) => {
				let s = sets_size.map_or(1., |first| first.sky.s);
				let sky = Sky { width: EMPTY_W, height: EMPTY_H, s, clusters: Vec::new(), by_topic: HashMap::new(), star_to_cluster: HashMap::new(), blocks: Vec::new() };
				Part { space, sky, page: None }
			}
			None => {
				let own = layout_sky(&topics, links, facts, box_w, box_h);
				let (w, h) = (own.width, own.height);
				let (sky, (dx, dy)) = trimmed(own);
				// Only the open space, first, has its own page's picture to keep in place.
				Part { page: parts.is_empty().then_some((dx, dy, w, h)), space, sky }
			}
			Some(first) => Part { space, sky: trimmed(layout_sky_at(&topics, links, facts, (box_w, box_h), first.sky.s)).0, page: None },
		};
		parts.push(part);
	}
	let mut sky = join(parts, box_w / box_h);
	let width = sky.width.max(1.);
	let fit = |height: f32| (box_w / width).min(box_h / height.max(1.)).min(1.);
	let room = |scale: f32| ((NAMES_OVER_PX / scale - NAME_ROOM).max(0.), NAMES_UNDER_PX / scale);
	// The names' room depends on the scale it leaves, so a few rounds settle both.
	let mut scale = fit(sky.height);
	for _ in 0..4 {
		let (over, under) = room(scale);
		scale = fit(sky.height + over + under);
	}
	let (over, under) = room(scale);
	move_down(&mut sky, over);
	sky.height += over + under;
	let scale = fit(sky.height);
	(sky, scale)
}

/// The scale the open space's own page draws `block`'s picture at on a `box_w` by `box_h` canvas.
pub(crate) fn open_space_fit(block: &SkyBlock, (box_w, box_h): (f32, f32)) -> f32 {
	let (_, _, w, h) = block.page;
	(box_w.max(240.) / w.max(1.)).min(box_h.max(160.) / h.max(1.)).min(1.)
}

/// The closest view, as scale times zoom, the open space `scope`'s own page allows on a `box_w` by
/// `box_h` canvas, so All spaces never holds the camera further off; nothing outside All spaces.
pub(crate) fn open_space_top(sky: &Sky, scope: Option<&str>, canvas: (f32, f32)) -> f32 {
	// An open space with no facts yet has no stars to keep the camera's view of.
	let Some(block) = sky.anchor(scope).filter(|block| !block.clusters.is_empty()) else { return 0. };
	top_k(clusters_pitch(sky.clusters.get(block.clusters.clone()).unwrap_or(&[]), sky.s), open_space_fit(block, canvas))
}

/// The top left and bottom right of `sky`'s discs and names.
fn content(sky: &Sky) -> (f32, f32, f32, f32) {
	sky.clusters.iter().fold((f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY), |(x0, y0, x1, y1), k| {
		let half = k.r.max(k.text_w / 2.);
		let bottom = (k.cy + k.r).max(k.name_top + k.text.len() as f32 * NAME_LINE);
		(x0.min(k.cx - half), y0.min(k.cy - k.r), x1.max(k.cx + half), y1.max(bottom))
	})
}

/// `sky` cut to the room its topics take, with the same padding a page keeps, and how far it moved.
fn trimmed(mut sky: Sky) -> (Sky, (f32, f32)) {
	if sky.clusters.is_empty() {
		return (sky, (0., 0.));
	}
	let (x0, y0, x1, y1) = content(&sky);
	let moved = (PAD_SIDE - x0, PAD_TOP - y0);
	shift(&mut sky, moved.0, moved.1);
	sky.width = (x1 - x0) + PAD_SIDE * 2.;
	sky.height = (y1 - y0) + PAD_TOP + PAD_BOTTOM;
	(sky, moved)
}

/// Moves the whole picture `dy` down: its topics and its spaces' boxes and names.
fn move_down(sky: &mut Sky, dy: f32) {
	shift(sky, 0., dy);
	for block in &mut sky.blocks {
		block.y += dy;
		block.name_at.1 += dy;
		block.page.1 += dy;
	}
}

fn shift(sky: &mut Sky, dx: f32, dy: f32) {
	for k in &mut sky.clusters {
		k.cx += dx;
		k.cy += dy;
		k.name_top += dy;
		for star in &mut k.stars {
			star.cx += dx;
			star.cy += dy;
		}
	}
}

/// One sky of `parts` set left to right in rows about as wide as the canvas's shape `aspect`
/// asks, each part with its name's room over it.
fn join(parts: Vec<Part>, aspect: f32) -> Sky {
	let s = parts.iter().find(|part| !part.sky.clusters.is_empty()).map_or(1., |part| part.sky.s);
	let area: f32 = parts.iter().map(|part| part.sky.width * (part.sky.height + NAME_ROOM)).sum();
	let first_w = parts.first().map_or(0., |part| part.sky.width);
	let row_w = (area * aspect).sqrt().max(first_w);
	let mut joined = Sky { width: 0., height: 0., s, clusters: Vec::new(), by_topic: HashMap::new(), star_to_cluster: HashMap::new(), blocks: Vec::new() };
	let (mut x, mut y, mut row_h) = (0., 0., 0f32);
	for Part { space, mut sky, page } in parts {
		if x > 0. && x + sky.width > row_w {
			y += row_h + GAP;
			(x, row_h) = (0., 0.);
		}
		let top = y + NAME_ROOM;
		shift(&mut sky, x, top);
		// A space with no facts yet is named where its topics would start.
		let (cx0, cy0, _, _) = if sky.clusters.is_empty() { (x + PAD_SIDE, top + PAD_TOP, 0., 0.) } else { content(&sky) };
		let start = joined.clusters.len();
		for k in sky.clusters {
			let at = joined.clusters.len();
			for (si, star) in k.stars.iter().enumerate() {
				joined.star_to_cluster.insert(star.id.clone(), (at, si));
			}
			joined.by_topic.insert(k.topic_id.clone(), at);
			joined.clusters.push(k);
		}
		let page = page.map_or((x, top, sky.width, sky.height), |(dx, dy, w, h)| (x + dx, top + dy, w, h));
		joined.blocks.push(SkyBlock { space, x, y: top, w: sky.width, h: sky.height, page, name_at: (cx0, cy0), clusters: start..joined.clusters.len() });
		joined.width = joined.width.max(x + sky.width);
		row_h = row_h.max(sky.height + NAME_ROOM);
		x += sky.width + GAP;
	}
	joined.height = y + row_h;
	joined
}

#[cfg(test)]
mod tests {
	use gpui_kit::SharedString;
	use gs_core::study::progress::TopicStatus;

	use std::collections::HashMap;

	use super::{NAMES_OVER_PX, NAMES_UNDER_PX, fit_spaces, open_space_top};
	use crate::derive::graph_layout::NAME_LINE;
	use crate::derive::graph::{CamFrame, top_zoom};
	use crate::derive::graph_drag::resolve_custom_positions;
	use crate::derive::graph_layout::{layout_sky, star_pitch};
	use crate::records::graph::{GraphData, GraphFactRecord, GraphTopicRecord};
	use crate::records::graph_spaces::join_spaces;

	fn space(prefix: &str, topics: usize, facts: &mut Vec<GraphFactRecord>) -> Vec<GraphTopicRecord> {
		(0..topics)
			.map(|t| {
				let tid = format!("{prefix}_t{t}");
				let members: Vec<SharedString> = (0..6)
					.map(|f| {
						let id = format!("{prefix}_t{t}_f{f}");
						facts.push(GraphFactRecord {
							id: id.clone().into(),
							name: id.clone().into(),
							statement: SharedString::default(),
							topic_id: Some(tid.clone().into()),
							born: None,
							in_lessons: false,
							answers: Vec::new(),
							right: 0,
							hinted: 0,
							partial: 0,
							answered: 0,
							rate: None,
							latest: None,
							moon_phase: 0,
						});
						id.into()
					})
					.collect();
				GraphTopicRecord { id: tid.clone().into(), name: tid.into(), members, ungrouped: false, column: 0, status: TopicStatus::Untested, rate: None, right: 0, hinted: 0, partial: 0, answered: 0, sure_misses: 0 }
			})
			.collect()
	}

	/// The space `scope` as read, with `topics` topics of six facts each named from `prefix`.
	fn part(scope: Option<&str>, prefix: &str, topics: usize) -> GraphData {
		let mut facts = Vec::new();
		let topics = space(prefix, topics, &mut facts);
		GraphData { scope: scope.map(Into::into), topics, facts, ..GraphData::default() }
	}

	#[test]
	fn an_empty_open_space_leaves_the_others_their_own_scale_and_the_normal_zoom_ceiling() {
		let with_empty = join_spaces(Some("spc_open".into()), vec![part(Some("spc_open"), "e", 0), part(Some("spc_b"), "b", 3), part(Some("spc_c"), "c", 2)]);
		let without = join_spaces(Some("spc_b".into()), vec![part(Some("spc_b"), "b", 3), part(Some("spc_c"), "c", 2)]);
		let (sky, _) = fit_spaces(&with_empty, 1200., 700.);
		let (alone, _) = fit_spaces(&without, 1200., 700.);
		assert!((sky.s - alone.s).abs() < 1e-6, "the stars' size is {} with the empty open space and {} without it", sky.s, alone.s);
		for id in ["b_t0", "b_t2", "c_t1"] {
			let (r, alone_r) = (sky.clusters[sky.by_topic[id]].r, alone.clusters[alone.by_topic[id]].r);
			assert!((r - alone_r).abs() < 1e-3, "{id} is drawn {r} across with the empty open space and {alone_r} without it");
		}
		assert!(open_space_top(&sky, Some("spc_open"), (1200., 700.)) == 0., "an open space with no facts sets no zoom ceiling of its own");
	}

	#[test]
	fn every_space_empty_still_names_each_one_and_divides_by_nothing() {
		let data = join_spaces(Some("spc_open".into()), vec![part(Some("spc_open"), "a", 0), part(Some("spc_b"), "b", 0)]);
		let (sky, scale) = fit_spaces(&data, 1200., 700.);
		assert!(scale.is_finite() && scale > 0. && sky.width.is_finite() && sky.height.is_finite(), "the empty picture is {} by {} at {scale}", sky.width, sky.height);
		let named: Vec<Option<&str>> = sky.blocks.iter().map(|block| block.space.as_deref()).collect();
		assert_eq!(named, [Some("spc_open"), Some("spc_b")], "each space has its place for its name");
		assert!(sky.blocks.iter().all(|block| block.name_at.0.is_finite() && block.name_at.1.is_finite()));
		assert!(open_space_top(&sky, Some("spc_open"), (1200., 700.)) == 0., "a picture with no facts sets no zoom ceiling");
	}

	#[test]
	fn the_open_space_keeps_its_own_layout_and_no_two_spaces_overlap() {
		let open = part(Some("spc_open"), "a", 5);
		let alone = layout_sky(&open.topics, &[], &open.facts, 1200., 700.);
		let data = join_spaces(Some("spc_open".into()), vec![open, part(Some("spc_b"), "b", 3), part(Some("spc_empty"), "e", 0), part(None, "c", 2)]);
		let (sky, scale) = fit_spaces(&data, 1200., 700.);

		let open = sky.anchor(Some("spc_open")).expect("the open space comes first");
		let (page_x, page_y, page_w, page_h) = open.page;
		for k in &alone.clusters {
			let moved = &sky.clusters[sky.by_topic[&k.topic_id]];
			assert!((moved.cx - (k.cx + page_x)).abs() < 1e-3 && (moved.cy - (k.cy + page_y)).abs() < 1e-3, "{} moved inside the open space", k.topic_id);
			assert!(sky.in_anchor(Some("spc_open"), &k.topic_id));
		}
		assert!(!sky.in_anchor(Some("spc_open"), "b_t0"));
		assert_eq!((page_w, page_h), (alone.width, alone.height));
		assert!(open.w < page_w && open.h < page_h, "the open space keeps only the room its topics take");

		// A topic the learner placed in the open space keeps that place in All spaces.
		let saved = HashMap::from([("a_t2".to_owned(), [0.2, 0.3])]);
		let (lone_x, lone_y) = resolve_custom_positions(&alone, &saved)["a_t2"];
		let (wide_x, wide_y) = resolve_custom_positions(&sky, &saved)["a_t2"];
		assert!((wide_x - page_x - lone_x).abs() < 1e-3 && (wide_y - page_y - lone_y).abs() < 1e-3, "a saved place moved in All spaces");

		// A space with no facts yet keeps a place of its own for its name.
		let empty = sky.blocks.iter().find(|block| block.space.as_deref() == Some("spc_empty")).expect("a space with no facts yet is in the picture");
		assert!(empty.clusters.is_empty() && empty.w > 0. && empty.h > 0. && empty.name_at.0.is_finite() && empty.name_at.1.is_finite());
		assert_eq!(sky.clusters.len(), 10);
		assert_eq!(sky.star_to_cluster.len(), 60, "every fact is one star");
		for (at, a) in sky.blocks.iter().enumerate() {
			for b in &sky.blocks[at + 1..] {
				let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
				assert!(apart, "{:?} and {:?} overlap", a.space, b.space);
			}
			assert!(a.x + a.w <= sky.width + 1e-3 && a.y + a.h <= sky.height + 1e-3);
		}
		assert!(scale > 0. && scale < 1., "three spaces fit the canvas smaller than one");

		// Names keep their size on screen, so the picture keeps room for them at its scale.
		let lowest = sky.clusters.iter().map(|k| k.name_top + k.text.len() as f32 * NAME_LINE).fold(0., f32::max);
		assert!((sky.height - lowest) * scale >= NAMES_UNDER_PX - 1., "no room under the lowest names");
		assert!(sky.blocks.iter().all(|block| block.name_at.1 * scale >= NAMES_OVER_PX - 1.), "no room over a space's name");

		// The camera may come as close to the open space as its own page lets it.
		let alone_scale = (1200. / alone.width).min(700. / alone.height).min(1.);
		let alone_frame = CamFrame::new((1200., 700.), alone_scale, (alone.width, alone.height));
		let own_top = alone_scale * top_zoom(star_pitch(&alone), alone_frame);
		assert!((open_space_top(&sky, Some("spc_open"), (1200., 700.)) - own_top).abs() < 1e-3, "All spaces holds the camera further off than the open space's page");
		assert!(open_space_top(&alone, Some("spc_open"), (1200., 700.)) == 0., "one space alone has no All spaces floor");
	}
}
