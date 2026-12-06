//! Headless checks of the lesson's sheets where the room is tight: the problem strip folded and
//! open in a narrow window at three heights, and a homework lesson like the owner's (an open
//! problem with three lettered parts, the teacher's words, two short learner plates, a drawn figure
//! and Continue) at 720 and 1100, where the conversation keeps most of the room.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{HeadlessAppContext, ScrollDelta, SharedString, point, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::{load_arrival, play_for};
use super::reach::click_in_sight;
use super::screens_lesson_layout::long_homework_problem;
use super::{WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, views};
use crate::headless;
use crate::kit::lesson::book::column_room;
use crate::kit::pixel::DitherEdge;
use crate::kit::scroll_edges::cut_edges;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::{Asking, Waits};
use crate::pages::lesson_next::NextKey;
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices, VisualFigure};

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
		// The folded strip always shows the problem itself, not only its key.
		let line_h = cx.update(|cx| f32::from(cx.look().tokens.type_.reading.line));
		let shown = cx.update_window(window, |_, window, _| window.try_find(reg("clip:lesson:problem-excerpt")).map(|found| f32::from(found.bounds().size.height))).unwrap();
		assert!(shown.is_some_and(|h| h >= 2. * line_h - 1.), "the folded strip at 720 by {height} shows {shown:?} of the problem, under two lines");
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
		figure: None,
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
		// A lesson opens at its conversation's end and rests there.
		let above_end = |cx: &mut HeadlessAppContext| {
			cx.update(|cx| {
				let column = &page.read(cx).column;
				f32::from(column.offset().y + column.max_offset().y).abs()
			})
		};
		assert!(above_end(&mut cx) <= 1., "the conversation opens {} pt above its end at {width}, so a bottom fade would paint", above_end(&mut cx));
		let breaches = check_frame_rules(&mut cx, window, class, false);
		assert!(breaches.is_empty(), "homework lesson at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "homework lesson asks frames at rest at {width}");
		headless::picture(&mut cx, window, &format!("homework-owner-{width}"));
		// It keeps the end when the window grows, stops following when scrolled up, and follows
		// again once scrolled back down to the end.
		let scale = cx.update_window(window, |_, window, _| {
			window.resize(size(px(width), px(1100.)));
			window.scale_factor()
		});
		cx.simulate_window_scale_factor_change(window, scale.unwrap());
		settle(&mut cx, window);
		assert!(above_end(&mut cx) <= 1., "the conversation left its end when the window grew at {width}");
		let column = reg("scroll:lesson:column");
		let scroll_by = |cx: &mut HeadlessAppContext, dy: f32| {
			cx.update_window(window, |_, window, cx| window.scroll(column.clone(), ScrollDelta::Pixels(point(px(0.), px(dy))), cx)).unwrap();
			settle(cx, window);
		};
		scroll_by(&mut cx, 120.);
		assert!(cx.update(|cx| !page.read(cx).following && page.read(cx).homework.scrolled_up), "scrolling up did not stop following at {width}");
		scroll_by(&mut cx, -400.);
		assert!(cx.update(|cx| page.read(cx).following && !page.read(cx).homework.scrolled_up), "scrolling back to the end did not follow again at {width}");
		// The scrollbar moves the column with no wheel; the column stays where it was dragged. At
		// 1100 the whole conversation fits, so only 720 has room to drag.
		if class == Width::Narrow {
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.column.set_offset(point(px(0.), px(0.)));
					cx.notify();
				})
			});
			settle(&mut cx, window);
			let end = cx.update(|cx| f32::from(page.read(cx).column.max_offset().y));
			assert!(end > 20., "the conversation at {width} is too short to drag ({end} pt)");
			assert!(cx.update(|cx| !page.read(cx).following) && above_end(&mut cx) >= end - 1., "a scrollbar drag snapped back to the end at {width}");
		}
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

#[test]
fn an_open_problem_keeps_its_card_while_a_question_waits_at_the_sheets_foot() {
	for (width, class) in [(720., Width::Narrow), (1100., Width::Medium)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.pending = Some(lesson_fixture::choice_question());
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				let mut problem = owners_problem();
				problem.choices = Some(ProblemChoices { labels: vec!["At $t = 15/9.8$".into(), "At $t = 0$".into()], multi_select: false });
				page.set_fixture_open_problem(Some(problem), cx);
				page.apply_record(record, false, cx);
			});
		});
		settle(&mut cx, window);
		assert!(cx.update(|cx| matches!(page.read(cx).waits, Waits::Asking(_))), "the question waits at {width}");
		let shows = |cx: &mut HeadlessAppContext, id: gpui_kit::ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
		let problem = if class == Width::Narrow { reg("lesson:problem-strip") } else { reg_fills("lesson:problem-card", "reaches the lesson sheet's foot beside it") };
		assert!(shows(&mut cx, problem), "the problem left the page when a question came at {width}");
		assert!(shows(&mut cx, ctl("lesson", "choice-0")), "the question's choices are not drawn at {width}");
		if class == Width::Medium {
			click_in_sight(&mut cx, window, ctl("lesson", "problem-choice-0"));
			settle(&mut cx, window);
			assert!(cx.update(|cx| page.read(cx).homework.problem_picked.is_empty()), "a problem choice was picked while a question waits");
		}
		headless::picture(&mut cx, window, &format!("problem-and-question-{width}"));
		let breaches = check_frame_rules(&mut cx, window, class, false);
		assert!(breaches.is_empty(), "a problem with a question waiting at {width}:\n{}", breaches.join("\n"));
	}
}

#[test]
fn an_unstarted_lesson_holds_its_plan_and_start_in_the_middle_and_the_row_glides_down_on_start() {
	for (width, class) in WIDTHS {
		for reduce_motion in [false, true] {
			let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = cx.update(|cx| frame.read(cx).lesson().clone());
			cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::unstarted_record(), false, cx)));
			settle(&mut cx, window);
			assert!(cx.update(|cx| matches!(page.read(cx).waits, Waits::Nothing(Some(NextKey::Start)))), "a true unstarted lesson waits on Start");
			if !reduce_motion {
				headless::picture(&mut cx, window, &format!("unstarted-{width}"));
			}
			let breaches = check_frame_rules(&mut cx, window, class, false);
			assert!(breaches.is_empty(), "unstarted lesson at {width}:\n{}", breaches.join("\n"));
			let (sheet, row, plan_key, map) = cx
				.update_window(window, |_, window, _| {
					(
						window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds(),
						window.find(reg("lesson:writing")).bounds(),
						window.try_find(ctl("lesson", "plan")).is_some(),
						window.try_find(ctl("lesson", "plan-map-open")).is_some(),
					)
				})
				.unwrap();
			assert!(!plan_key && !map, "an unstarted lesson's plan is plain, with no key or map, at {width}");
			let room_mid = f32::from(sheet.origin.y + sheet.size.height / 2.);
			assert!(f32::from(row.bottom()) < f32::from(sheet.bottom()) - 60. && f32::from(row.top()) > room_mid - 260., "Start's row stands in the sheet's middle at {width}");
			let before = f32::from(row.top());

			cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(None), cx)));
			play_for(&mut cx, window, 60);
			let moving = f32::from(cx.update_window(window, |_, window, _| window.find(reg("lesson:writing")).bounds().top()).unwrap());
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the row still moves after Start at {width}");
			let rest = f32::from(cx.update_window(window, |_, window, _| window.find(reg("lesson:writing")).bounds().top()).unwrap());
			assert!(rest > before + 20., "the row goes down to the sheet's foot on Start at {width}");
			if reduce_motion {
				assert!((moving - rest).abs() < 1., "under reduced motion the row is at the foot at once ({moving} against {rest}) at {width}");
			} else {
				assert!(moving < rest - 1., "the row glides to the foot on Start ({moving} against {rest}) at {width}");
			}
			let after = check_frame_rules(&mut cx, window, class, false);
			assert!(after.is_empty(), "started lesson at {width}:\n{}", after.join("\n"));
		}
	}
}

#[test]
fn a_column_with_only_its_foot_room_hidden_below_shows_no_bottom_band() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	settle(&mut cx, window);
	let room = cx.update(|cx| column_room(cx));
	let bottom_band = |cx: &mut gpui_kit::HeadlessAppContext| {
		let (offset, max) = cx.update(|cx| {
			let column = &page.read(cx).column;
			(column.offset(), column.max_offset())
		});
		let cut = cut_edges(offset, max, room).into_iter().find(|(edge, _)| *edge == DitherEdge::Bottom).is_some_and(|(_, cut)| cut);
		(max.y + offset.y, cut)
	};
	// Resting on step 2's top, the figure's source line is still below: a band is right.
	let (below, cut) = bottom_band(&mut cx);
	assert!(below > room.bottom + px(1.) && cut, "the arrival hides its figure's source line, {below:?} below, so its band shows");
	// Scrolled down until only the foot room is hidden, nothing is left to read.
	cx.update(|cx| {
		let column = &page.read(cx).column;
		column.set_offset(gpui_kit::point(px(0.), -(column.max_offset().y - room.bottom)));
	});
	settle(&mut cx, window);
	let (below, cut) = bottom_band(&mut cx);
	assert!(below > px(1.) && !cut, "with only the foot room hidden ({below:?}), no band says there is more to read");
}

#[test]
fn a_question_in_a_short_window_keeps_its_first_choice_in_view() {
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let mut record = lesson_fixture::arrival_record();
	let mut question = lesson_fixture::choice_question();
	// The QA's question: short enough for the big size, which hid its choices at 720 by 560.
	question.question = "To prove $2^n > n^2$, you show $P(5)$: $32 > 25$. You also show that for every integer $k \\ge 5$, $P(k) \\Rightarrow P(k+1)$. Which are proven?".into();
	record.pending = Some(question);
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "question-720x560");
	let choice = cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "choice-0")).map(|found| found.bounds())).unwrap().expect("the first choice is drawn");
	let room = cx.update(|cx| page.read(cx).turn_scroll.bounds());
	assert!(choice.bottom() <= room.bottom(), "the first choice ends at {:?}, under the question's room ending at {:?}", choice.bottom(), room.bottom());
}

/// The QA's case the test above missed: a homework problem pinned over the question, folded as it
/// rests or opened whole by the learner. The strip steps aside while the question waits, so the
/// first choice shows in full at 720 by 560.
#[test]
fn a_question_under_a_pinned_problem_in_a_short_window_keeps_its_first_choice_in_view() {
	for opened in [false, true] {
		let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
		settle(&mut cx, window);
		if opened {
			click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
			play_for(&mut cx, window, 400);
		}
		let question = Asking::new(lesson_fixture::choice_question());
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(question)), cx)));
		play_for(&mut cx, window, 400);
		settle(&mut cx, window);
		let name = if opened { "question-pinned-open-720x560" } else { "question-pinned-720x560" };
		headless::picture(&mut cx, window, name);
		let choice = cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "choice-0")).map(|found| found.bounds())).unwrap().expect("the first choice is drawn");
		let room = cx.update(|cx| page.read(cx).turn_scroll.bounds());
		assert!(choice.top() >= room.top() && choice.bottom() <= room.bottom(), "{name}: the first choice spans {:?} to {:?}, outside the question's room {:?} to {:?}", choice.top(), choice.bottom(), room.top(), room.bottom());
		let submit = cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "submit")).map(|found| found.bounds())).unwrap().expect("the writing row's Submit key is drawn");
		assert!(submit.top() >= room.bottom() && submit.bottom() <= px(560.), "{name}: submit key {:?}..{:?} must stay visible under the choices inside 560 pt", submit.top(), submit.bottom());
		let breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
		assert!(breaches.is_empty(), "{name}:\n{}", breaches.join("\n"));
	}
}

fn drive_glide_frames(cx: &mut HeadlessAppContext, window: gpui_kit::AnyWindowHandle) {
	for _ in 0..45 {
		cx.advance_clock(std::time::Duration::from_millis(16));
		let woke = cx.update_window(window, |_, window, cx| {
			window.draw(cx).clear(cx);
			window.simulate_next_frame(cx)
		}).unwrap();
		if woke == 0 {
			break;
		}
	}
}

fn strip_glide_height(cx: &mut HeadlessAppContext, window: gpui_kit::AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| window.try_find(gpui_kit::ElementId::Name("glide:lesson:strip".into())).map_or(0., |f| f32::from(f.bounds().size.height))).unwrap()
}

/// Full 720x560 round-trip with a pinned problem + choice quiz: the strip glides aside on its own
/// `redraw_next_frame` ticks so the choices and writing row are cleanly visible, folding the
/// question reveals the strip again, clearing the quiz glides the strip back, reduced motion snaps
/// immediately, and a wide 1500x900 window keeps the problem card beside the lesson sheet.
#[test]
fn pinned_problem_strip_glides_aside_for_choice_quiz_and_back_at_720x560() {
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
	settle(&mut cx, window);
	assert!(strip_glide_height(&mut cx, window) > 60., "pinned problem strip should start visible");

	// Longer QA math quiz arrives: strip glides aside without extra input, choices + writing row visible.
	let mut qa_q = lesson_fixture::choice_question();
	qa_q.question = "To prove $2^n > n^2$, you show $P(5)$: $32 > 25$. You also show that for every integer $k \\ge 5$, $P(k) \\Rightarrow P(k+1)$. Which are proven?".into();
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(qa_q.clone()))), cx)));
	cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
	assert!(cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap() > 0, "strip stepping aside must schedule redraw_next_frame");
	drive_glide_frames(&mut cx, window);
	settle(&mut cx, window);
	assert!(strip_glide_height(&mut cx, window) < 1., "problem strip must step aside to 0 pt while choice quiz waits");
	headless::picture(&mut cx, window, "question-pinned-long-720x560");
	let choice0 = cx.update_window(window, |_, window, _| window.find(ctl("lesson", "choice-0")).bounds()).unwrap();
	let submit = cx.update_window(window, |_, window, _| window.find(ctl("lesson", "submit")).bounds()).unwrap();
	let room = cx.update(|cx| page.read(cx).turn_scroll.bounds());
	assert!(choice0.top() >= room.top() && choice0.bottom() <= room.bottom(), "long QA quiz first choice must sit cleanly in view");
	assert!(submit.top() >= room.bottom() && submit.bottom() <= px(560.), "writing row must stay visible under choices");
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
	assert!(breaches.is_empty(), "question-pinned-long-720x560:\n{}", breaches.join("\n"));

	// Folding the waiting question reveals the pinned problem strip again.
	click_in_sight(&mut cx, window, ctl("lesson", "fold"));
	drive_glide_frames(&mut cx, window);
	settle(&mut cx, window);
	assert!(strip_glide_height(&mut cx, window) > 60., "folding the choice quiz must bring the pinned problem strip back");
	click_in_sight(&mut cx, window, ctl("lesson", "fold"));
	drive_glide_frames(&mut cx, window);
	settle(&mut cx, window);
	assert!(strip_glide_height(&mut cx, window) < 1., "unfolding the choice quiz must step the strip aside again");

	// Clearing the quiz glides the problem strip smoothly back into view on its own frames.
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(None), cx)));
	cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
	assert!(cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap() > 0, "strip gliding back must schedule redraw_next_frame");
	drive_glide_frames(&mut cx, window);
	settle(&mut cx, window);
	assert!(strip_glide_height(&mut cx, window) > 60., "problem strip must glide back once choice quiz is gone");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "no residual frames once strip settles back");

	// Reduced motion snaps the strip aside and back immediately.
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(qa_q))), cx)));
	settle(&mut cx, window);
	assert!(strip_glide_height(&mut cx, window) < 1., "reduced motion must hide strip immediately");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(None), cx)));
	settle(&mut cx, window);
	assert!(strip_glide_height(&mut cx, window) > 60., "reduced motion must restore strip immediately");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	cx.update(|cx| cx.set_reduce_motion(false));

	// Wide window (1500x900) keeps the problem card beside the lesson sheet while a choice quiz waits.
	let (mut cx_w, win_w, frame_w) = open_in(size(px(1500.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page_w = load_arrival(&mut cx_w, &frame_w);
	cx_w.update(|cx| page_w.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
	cx_w.update(|cx| page_w.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(lesson_fixture::choice_question()))), cx)));
	play_for(&mut cx_w, win_w, 400);
	settle(&mut cx_w, win_w);
	headless::picture(&mut cx_w, win_w, "question-pinned-wide-1500x900");
	let wide_breaches = check_frame_rules(&mut cx_w, win_w, Width::Wide, false);
	assert!(wide_breaches.is_empty(), "question-pinned-wide-1500x900:\n{}", wide_breaches.join("\n"));
}

/// A written question in the same short window keeps the problem strip, since its answer is often
/// about the problem.
#[test]
fn a_written_question_under_a_pinned_problem_in_a_short_window_keeps_the_problem() {
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
	settle(&mut cx, window);
	let question = Asking::new(lesson_fixture::typed_question());
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(question)), cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "written-question-pinned-720x560");
	let strip = cx.update_window(window, |_, window, _| window.try_find(reg("lesson:problem-strip")).is_some()).unwrap();
	assert!(strip, "a written question hid the problem strip");
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
	assert!(breaches.is_empty(), "written-question-pinned-720x560:\n{}", breaches.join("\n"));
}
