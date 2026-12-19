//! The Graph's Find in the foot row, closing: its field and its close key fade out where they stand
//! before its room starts to shut, so no letter of a typed word or of the hint, and no part of the
//! close key, shows cut by the shutting room, and the keys coming back never reach past the foot.
//! Frames are the ones the window asks for, and every third is kept as a picture.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Pixels, point, px, size};
use gs_base::clock;

use super::chat_find::{ink, pointer_away};
use super::reach::click_in_sight;
use super::screens_graph::prepare_space_graph;
use super::screens_tab_row::bounds_named;
use super::{WIDE, open, settle, step_asked, views};
use crate::headless;
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};

const SPACE_ID: &str = "spc_prob";

#[test]
fn the_graphs_find_fades_before_its_room_shuts() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open(WIDE, |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let rest = |cx: &mut gpui_kit::HeadlessAppContext| {
		cx.background_executor.advance_clock(std::time::Duration::from_secs(1));
		settle(cx, window);
	};
	let room_named = "reg:clip:graph-foot:Find";
	let key_w = bounds_named(&mut cx, window, "ctl:graph:find").map_or(0., |key| f32::from(key.size.width));
	let mut faults = Vec::new();
	for word in [None, Some("Bayes")] {
		click_in_sight(&mut cx, window, ctl("graph", "find"));
		pointer_away(&mut cx, window);
		rest(&mut cx);
		if let Some(word) = word {
			cx.update_window(window, |_, window, cx| window.input(word, cx)).unwrap();
			cx.run_until_parked();
			rest(&mut cx);
		}
		let flow = word.map_or("the empty field".to_owned(), |word| format!("with {word:?} typed"));
		let text_in = |well: Bounds<Pixels>| Bounds { origin: point(well.left() + px(12.), well.top() + px(4.)), size: size(well.size.width - px(24.), well.size.height - px(8.)) };
		let picture = headless::capture(&mut cx, window);
		let well = bounds_named(&mut cx, window, "ctl:graph:find-field").expect("open Find has a field");
		let close = bounds_named(&mut cx, window, "ctl:graph:find-close").expect("open Find has a close key");
		let (text_open, close_open) = (ink(&picture, text_in(well)), ink(&picture, close));
		let room_open = bounds_named(&mut cx, window, room_named).map_or(0., |room| f32::from(room.size.width));
		assert!(text_open > 1. && close_open > 1. && key_w > 0. && room_open > key_w, "{flow}: open Find shows no text, no close key, or has no room");
		click_in_sight(&mut cx, window, ctl("graph", "find-close"));
		pointer_away(&mut cx, window);
		let mut judged = 0;
		for at in 0..120 {
			if !step_asked(&mut cx, window) {
				break;
			}
			if at % 3 == 0 {
				headless::save_picture(&mut cx, window, &format!("graph-find-closing-{at:03}"));
			}
			let foot = bounds_named(&mut cx, window, "reg:graph:foot").map_or(f32::MAX, |foot| f32::from(foot.right()));
			for key in ["all-facts", "all-spaces", "reset", "whole-space"] {
				if let Some(key_at) = bounds_named(&mut cx, window, &format!("ctl:graph:{key}")).filter(|key_at| f32::from(key_at.right()) > foot + 0.5) {
					faults.push(format!("{flow}, frame {at}: {key} reaches {:.1} past the foot's edge at {foot:.1}", f32::from(key_at.right())));
				}
			}
			let Some(room) = bounds_named(&mut cx, window, room_named) else { continue };
			let room_w = f32::from(room.size.width);
			if room_w > room_open - 0.5 {
				continue;
			}
			judged += 1;
			let picture = headless::capture(&mut cx, window);
			// Where the key's own word comes back in the field's place is not judged for the field.
			let field = bounds_named(&mut cx, window, "ctl:graph:find-field").filter(|well| f32::from(well.size.width) >= key_w + 28. && room_w >= key_w + (room_open - key_w) / 2.);
			if let Some(well) = field {
				let shows = ink(&picture, text_in(well).intersect(&room)) / text_open;
				if shows > 0.1 {
					faults.push(format!("{flow}, frame {at}: the field's text shows {shows:.2} of itself with its room cut to {room_w:.1} of {room_open:.1} points"));
				}
			}
			if let Some(close) = bounds_named(&mut cx, window, "ctl:graph:find-close") {
				let shows = ink(&picture, close.intersect(&room)) / close_open;
				if shows > 0.1 {
					faults.push(format!("{flow}, frame {at}: the close key shows {shows:.2} of itself with its room cut to {room_w:.1} of {room_open:.1} points"));
				}
			}
		}
		assert!(judged > 4, "{flow}: Find's room shut over only {judged} frames, so nothing was checked");
		rest(&mut cx);
	}
	assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}
