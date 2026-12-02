//! Headless checks of the lesson's sheets where the room is tight: the problem strip folded and
//! open in a narrow window at three heights, and a homework lesson like the owner's (an open
//! problem with three lettered parts, the teacher's words, two short learner plates, a drawn figure
//! and Continue) at 720 and 1100, where the conversation keeps most of the room.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::{load_arrival, play_for};
use super::reach::click_in_sight;
use super::screens_lesson_layout::long_homework_problem;
use super::{check_frame_rules, frames_asked_at_rest, open_in, settle, views};
use crate::headless;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::Waits;
use crate::pages::lesson_next::NextKey;
use crate::records::lesson::RecordItem;
use crate::records::lesson_sheets::{OpenProblem, VisualFigure};

const FIGURE_SVG: &str = r#"<svg width="360" height="200" viewBox="0 0 360 200" xmlns="http://www.w3.org/2000/svg"><title>Velocity curve</title><line x1="20" y1="100" x2="340" y2="100" stroke="var(--soft)" stroke-width="1.5"/><path d="M20,30 Q100,190 180,100 T340,40" fill="none" stroke="var(--ink)" stroke-width="2.5"/><text x="300" y="120" font-size="14" fill="var(--ink)">t</text></svg>"#;

#[test]
fn the_problem_strip_rests_folded_and_open_in_a_narrow_window_at_three_heights() {
	for height in [560., 720., 900.] {
		let (mut cx, window, frame) = open_in(size(px(720.), px(height)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
		settle(&mut cx, window);
		headless::picture(&mut cx, window, &format!("strip-folded-720x{height}"));
		let folded = check_frame_rules(&mut cx, window, Width::Narrow, false);
		assert!(folded.is_empty(), "folded strip at 720 by {height}:\n{}", folded.join("\n"));
		click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
		play_for(&mut cx, window, 400);
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the strip still moves after opening at 720 by {height}");
		headless::picture(&mut cx, window, &format!("strip-open-720x{height}"));
		let open = check_frame_rules(&mut cx, window, Width::Narrow, false);
		assert!(open.is_empty(), "open strip at 720 by {height}:\n{}", open.join("\n"));
	}
}

fn owners_problem() -> OpenProblem {
	OpenProblem {
		tool_call_id: SharedString::from("p_hw_owner"),
		number: Some(SharedString::from("4")),
		statement: SharedString::from(
			"A ball is thrown straight up from a 20 meter roof with velocity $v(t) = 15 - 9.8t$.\n\n(a) When does the ball reach its highest point?\n\n(b) How high above the ground does it get?\n\n(c) When does it hit the ground, and how fast is it going then?",
		),
		part: Some(SharedString::from("a")),
		piece: None,
		choices: None,
		sent_after_open: true,
	}
}

#[test]
fn a_homework_lesson_keeps_the_conversation_readable_at_720_and_1100() {
	for (width, class) in [(720., Width::Narrow), (1100., Width::Medium)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.items = vec![
			RecordItem::Teacher(SharedString::from("Let's start with part (a). The ball rises while its velocity is positive and stops rising when $v(t) = 0$.")),
			RecordItem::Learner(SharedString::from("hold on"), Vec::new()),
			RecordItem::Teacher(SharedString::from("Take your time. Here is the velocity drawn over time, so you can see where it crosses zero.")),
			RecordItem::Visual(VisualFigure { tool_call_id: SharedString::from("vis_owner"), svg: SharedString::from(FIGURE_SVG), failed: None }),
			RecordItem::Learner(SharedString::from("what?"), Vec::new()),
			RecordItem::Teacher(SharedString::from("Where the curve crosses the axis, the ball stops going up. Set $15 - 9.8t = 0$ and solve for $t$.")),
		];
		record.pending = None;
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.apply_record(record, false, cx);
				page.set_fixture_open_problem(Some(owners_problem()), cx);
				page.set_fixture_waits(Waits::Nothing(Some(NextKey::Continue { stop_of: None, words: SharedString::from("Continue"), line: None })), cx);
			});
		});
		settle(&mut cx, window);
		let breaches = check_frame_rules(&mut cx, window, class, false);
		assert!(breaches.is_empty(), "homework lesson at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "homework lesson asks frames at rest at {width}");
		headless::picture(&mut cx, window, &format!("homework-owner-{width}"));
		if class == Width::Narrow {
			let (room, talk) = cx
				.update_window(window, |_, window, _| {
					(window.find(reg_fills("lesson:narrow", "holds the lesson's sheets down to the page's foot")).bounds(), window.find(reg("scroll:lesson:column")).bounds())
				})
				.unwrap();
			let (room_h, talk_h) = (f32::from(room.size.height), f32::from(talk.size.height));
			assert!(talk_h >= 0.45 * room_h, "the conversation shows {talk_h} of the room's {room_h} with the strip folded at 720");
		}
	}
}
