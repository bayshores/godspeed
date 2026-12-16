//! The space's sidebar on a space's page and beside a chat, open and closed, from the smallest
//! window to a very wide one: every layout rule, every key in reach, nothing asking for frames at
//! rest, and a picture of each.

use std::time::Duration;

use gpui_kit::{px, size};
use gs_base::clock;

use super::lesson_fixture::CHAT_ID;
use super::lesson_views::{load_arrival, play_for};
use super::screens_one_window::{PROB, one_window_snapshot};
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, sidebar_shown, tab_order};
use crate::headless;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};

#[test]
fn the_sidebar_keeps_the_rules_open_and_closed_at_every_width() {
	let now = clock::now_ms();
	for width in [720., 950., 1100., 1340., 1440., 1728.] {
		for in_chat in [false, true] {
			let place = if in_chat { Place::SavedLesson(CHAT_ID.into()) } else { Place::Space { id: PROB.into(), page: SpacePage::Progress } };
			let (mut cx, window, frame) = open_in(size(px(width), px(900.)), move |_| one_window_snapshot(now, 0, false, false), place);
			if in_chat {
				load_arrival(&mut cx, &frame);
				play_for(&mut cx, window, 400);
				cx.background_executor.advance_clock(Duration::from_secs(2));
				cx.run_until_parked();
			}
			settle(&mut cx, window);
			// As the window opens it, then turned once by its key: both states are checked.
			let mut seen = Vec::new();
			for _ in 0..2 {
				let open = sidebar_shown(&mut cx, window);
				seen.push(open);
				let what = format!("sidebar-{}-{width}-{}", if in_chat { "chat" } else { "space" }, if open { "open" } else { "closed" });
				let mut breaches = check_frame_rules(&mut cx, window, Width::of(px(width)));
				headless::save_picture(&mut cx, window, &what);
				breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
				assert!(breaches.is_empty(), "{what}:\n{}", breaches.join("\n"));
				// The walk with the keys leaves a ring gliding: it rests before the frames are counted.
				cx.background_executor.advance_clock(Duration::from_secs(4));
				cx.run_until_parked();
				settle(&mut cx, window);
				assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{what} asked for frames at rest");
				click_and_settle(&mut cx, window, ctl("head", "file-tree"));
			}
			assert_ne!(seen[0], seen[1], "the bar's key did not turn the sidebar at {width}, in a chat: {in_chat}");
		}
	}
}
