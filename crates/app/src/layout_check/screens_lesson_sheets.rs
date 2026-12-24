//! Headless checks of the lesson's sheets where the room is tight: the plan bar over an open problem
//! and the problem opened over the chat in a narrow window at three heights, and a homework lesson like the owner's (an open
//! problem with three lettered parts, the teacher's words, two short learner plates, a drawn figure
//! and Continue) at 720 and 1100, where the conversation keeps most of the room.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, HeadlessAppContext, ScrollDelta, SharedString, point, px, size};
use gs_base::clock;
use gs_core::session::problem_testing::{ProblemTest, TestEnd, TestRun};
use gs_services::turns::test_watch::TestShown;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::{load_arrival, play_for, type_into};
use super::reach::show_open_problem;
use super::screens_lesson_layout::long_homework_problem;
use super::screens_tab_row::bounds_named;
use super::{WIDTHS, check_frame_rules, check_problem_shown, frames_asked_at_rest, heard, hide_sidebar, open_in, resize, settle, views};
use crate::derive::test_runs::TestWords;
use crate::headless;
use crate::kit::lesson::book::column_room;
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::pixel::DitherEdge;
use crate::kit::scroll_edges::cut_edges;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::{Asking, Waits};
use crate::pages::lesson_next::NextKey;
use crate::records::Read;
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices, VisualFigure};

const FIGURE_SVG: &str = r#"<svg width="360" height="200" viewBox="0 0 360 200" xmlns="http://www.w3.org/2000/svg"><title>Velocity curve</title><line x1="20" y1="100" x2="340" y2="100" stroke="var(--soft)" stroke-width="1.5"/><path d="M20,30 Q100,190 180,100 T340,40" fill="none" stroke="var(--ink)" stroke-width="2.5"/><text x="300" y="120" font-size="14" fill="var(--ink)">t</text></svg>"#;

#[test]
fn the_problem_opens_whole_from_its_first_line_over_a_narrow_window_at_three_heights() {
	for height in [560., 720., 900.] {
		let (mut cx, window, frame) = open_in(size(px(720.), px(height)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
		settle(&mut cx, window);
		headless::save_picture(&mut cx, window, &format!("problem-bar-720x{height}"));
		let barred = check_frame_rules(&mut cx, window, Width::Narrow);
		assert!(barred.is_empty(), "the plan bar over an open problem at 720 by {height}:\n{}", barred.join("\n"));
		show_open_problem(&mut cx, window);
		play_for(&mut cx, window, 400);
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the problem still moves after opening at 720 by {height}");
		let (text, room) = cx.update_window(window, |_, window, _| (window.find(reg("lesson:problem-statement")).bounds(), window.find(reg("scroll:lesson:problem")).bounds())).unwrap();
		assert!(text.top() >= room.top() - px(1.), "the problem opened partway through its text at 720 by {height}: {text:?} in {room:?}");
		headless::save_picture(&mut cx, window, &format!("problem-open-720x{height}"));
		let open = check_problem_shown(&mut cx, window, Width::Narrow);
		assert!(open.is_empty(), "the problem open over the chat at 720 by {height}:\n{}", open.join("\n"));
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
		test: None,
	}
}

/// A folder chat's coding problem whose test failed, printing a long line and many lines.
fn coding_problem() -> OpenProblem {
	let printed: String = (1..=40).map(|n| format!("test_two_sum.py:{n}: AssertionError: two_sum([2, 7, 11, 15], 9) returned None, expected [0, 1] after {n} tries\n")).collect();
	let test = ProblemTest { file: "src/two_sum.py".to_owned(), command: "python3 -m unittest tests/test_two_sum.py --verbose --failfast".to_owned() };
	OpenProblem {
		tool_call_id: SharedString::from("p_two_sum"),
		number: None,
		statement: SharedString::from("Write two_sum(nums, target) in src/two_sum.py. It returns the indices of the two numbers that add up to target."),
		part: None,
		piece: None,
		choices: None,
		figure: None,
		test: Some(TestWords::of(&TestShown { test, running: false, latest: Some(TestRun { end: TestEnd::Failed, ms: 1480, output: printed }) })),
	}
}

#[test]
fn a_coding_problems_test_and_its_failed_run_show_under_its_statement() {
	for (width, class) in [(720., Width::Narrow), (1100., Width::Medium)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(coding_problem()), cx)));
		settle(&mut cx, window);
		show_open_problem(&mut cx, window);
		let shown = cx.update_window(window, |_, window, _| window.try_find(reg("lesson:problem-test")).is_some()).unwrap();
		assert!(shown, "the test shows under the statement at {width}");
		headless::save_picture(&mut cx, window, &format!("problem-test-failed-{width}"));
		let breaches = check_problem_shown(&mut cx, window, class);
		assert!(breaches.is_empty(), "a coding problem's failed test at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a coding problem's test asks frames at rest at {width}");
	}
}

#[test]
fn a_chat_begun_in_a_terminal_names_its_folder_under_its_title_and_draws_no_math_band() {
	for (width, class) in [(720., Width::Narrow), (1100., Width::Medium)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		let question = Asking::new(lesson_fixture::typed_question());
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(question)), cx)));
		let answer_box = cx.update(|cx| page.read(cx).written_input.clone());
		type_into(&mut cx, window, &answer_box, "\\frac{1}{3}");
		play_for(&mut cx, window, 700);
		let shown = |cx: &mut HeadlessAppContext, id: &'static str| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
		assert!(shown(&mut cx, "math-band"), "a window chat draws the typed answer as math at {width}");
		assert!(!shown(&mut cx, "cut:lesson:folder"), "a window chat names no folder at {width}");
		// The chat list says the chat was begun in a terminal in the cse29 folder.
		let feed = cx.update(|cx| frame.read(cx).feed().clone());
		cx.update(|cx| {
			feed.update(cx, |feed, cx| {
				feed.change(
					|data| {
						if let Read::Ready(lessons) = &mut data.lessons {
							lessons.iter_mut().filter(|chat| chat.id.as_ref() == CHAT_ID).for_each(|chat| chat.folder = Some("/Users/ada/code/cse29".into()));
						}
					},
					cx,
				);
			});
		});
		play_for(&mut cx, window, 700);
		settle(&mut cx, window);
		assert!(!shown(&mut cx, "math-band"), "a folder chat's typed answer stays plain at {width}");
		let line = cx.update_window(window, |_, window, _| window.find(ElementId::Name("cut:lesson:folder".into())).bounds()).unwrap();
		let sheet = cx.update_window(window, |_, window, _| window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds()).unwrap();
		assert!(sheet.contains(&line.origin) && sheet.contains(&line.bottom_right()), "the folder line sits in the sheet at {width}: {line:?} in {sheet:?}");
		if width >= TWO_COL_AT {
			let title = cx.update_window(window, |_, window, _| window.find(ctl("head", "title")).bounds()).unwrap();
			assert!(line.top() >= title.bottom(), "the folder line sits under the title at {width}: {line:?}, title {title:?}");
			// The title, the folder and the writing row under the text start on one left edge.
			let (name, turn) = cx.update_window(window, |_, window, _| (window.find(ElementId::Name("cut:head:where".into())).bounds(), window.find(reg("lesson:turn")).bounds())).unwrap();
			assert!((name.left() - turn.left()).abs() < px(0.5) && (line.left() - turn.left()).abs() < px(0.5), "the title {name:?}, the folder {line:?} and the column {turn:?} start apart at {width}");
		}
		headless::save_picture(&mut cx, window, &format!("folder-chat-{width}"));
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "a folder chat at {width}:\n{}", breaches.join("\n"));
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
			RecordItem::Learner(SharedString::from("so t is about 1.5?"), Vec::new()),
			RecordItem::Teacher(SharedString::from("Yes: $t = 15/9.8 \\approx 1.53$ seconds. Now part (b) asks how high it gets, so put that time back into the height, $h(t) = 20 + 15t - 4.9t^2$.")),
		];
		record.pending = None;
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.apply_record(record, false, cx);
				page.set_fixture_open_problem(Some(owners_problem()), cx);
				page.set_fixture_waits(Waits::Nothing(Some(NextKey::Go(SharedString::from("Continue")))), cx);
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
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "homework lesson at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "homework lesson asks frames at rest at {width}");
		headless::save_picture(&mut cx, window, &format!("homework-owner-{width}"));
		// It keeps the end when the window grows, stops following when scrolled up, and follows
		// again once scrolled back down to the end.
		resize(&mut cx, window, size(px(width), px(1100.)));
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
			// Under Reduce Motion the follow puts the view at the end at once on each draw, and a drag
			// stops it all the same.
			scroll_by(&mut cx, -(end + 50.));
			cx.update(|cx| cx.set_reduce_motion(true));
			settle(&mut cx, window);
			assert!(cx.update(|cx| page.read(cx).following) && above_end(&mut cx) <= 1., "under Reduce Motion the conversation did not follow at its end at {width}");
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.column.set_offset(point(px(0.), px(0.)));
					cx.notify();
				})
			});
			settle(&mut cx, window);
			assert!(cx.update(|cx| !page.read(cx).following) && above_end(&mut cx) >= end - 1., "under Reduce Motion a scrollbar drag snapped back to the end at {width}");
			cx.update(|cx| cx.set_reduce_motion(false));
		}
		if class == Width::Narrow {
			let (room, talk) = cx
				.update_window(window, |_, window, _| {
					(window.find(reg_fills("lesson:narrow", "holds the lesson's full-window sheet down to the page's foot")).bounds(), window.find(reg("scroll:lesson:column")).bounds())
				})
				.unwrap();
			let (room_h, talk_h) = (f32::from(room.size.height), f32::from(talk.size.height));
			assert!(talk_h >= 0.45 * room_h, "the conversation shows {talk_h} of the room's {room_h} with the strip folded at 720");
		}
	}
}

#[test]
fn an_open_problem_stays_in_reach_while_a_question_waits_at_the_sheets_foot() {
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
		assert!(shows(&mut cx, reg("ow-right:problem")) || shows(&mut cx, ctl("lesson", "problem-open")), "the problem is out of reach while a question waits at {width}");
		assert!(shows(&mut cx, ctl("lesson", "choice-0")), "the question's choices are not drawn at {width}");
		headless::save_picture(&mut cx, window, &format!("problem-and-question-{width}"));
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "a problem with a question waiting at {width}:\n{}", breaches.join("\n"));
	}
}

#[test]
fn an_empty_lesson_keeps_its_writing_row_at_the_sheets_foot_and_rests_cleanly() {
	for (width, class) in WIDTHS {
		for reduce_motion in [false, true] {
			let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = cx.update(|cx| frame.read(cx).lesson().clone());
			cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::unstarted_record(), false, cx)));
			settle(&mut cx, window);
			hide_sidebar(&mut cx, window);
			assert!(cx.update(|cx| matches!(page.read(cx).waits, Waits::Nothing(None))), "an empty lesson waits for composer input");
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "empty lesson asks frames at rest at {width}");
			if !reduce_motion {
				headless::save_picture(&mut cx, window, &format!("empty-lesson-{width}"));
			}
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "empty lesson at {width}:\n{}", breaches.join("\n"));
			let (sheet, row, has_plan, start_key) = cx
				.update_window(window, |_, window, _| {
					let plan_id = if width >= TWO_COL_AT { reg("ow-right:plan") } else { reg("lesson:narrow-plan-bar") };
					(
						window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds(),
						window.find(reg("lesson:writing")).bounds(),
						window.try_find(plan_id).is_some(),
						window.try_find(ctl("lesson", "next")).is_some(),
					)
				})
				.unwrap();
			assert!(has_plan, "an empty planned lesson keeps its plan surface at {width}");
			assert!(!start_key, "an empty lesson must not render a Start key at {width}");
			assert!(f32::from(row.bottom()) >= f32::from(sheet.bottom()) - 60., "the writing row sits at the sheet's foot at {width}");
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
fn a_waiting_question_keeps_the_signs_that_are_part_of_its_words() {
	for (asked, written) in [("What is a*b + c*d?", true), ("Which is *not* prime?", false), (r"Read it.\n\nWhat does it print?", false)] {
		let (mut cx, window, frame) = open_in(size(px(1100.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		let mut question = lesson_fixture::choice_question();
		question.question = asked.into();
		record.pending = Some(question);
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		assert!(bounds_named(&mut cx, window, "reg:lesson:question").is_some(), "{asked}: no question card shows");
		let words = heard(&mut cx, window, &ElementId::Name("lesson-question:plain".into()));
		assert_eq!(words.as_deref(), written.then_some(asked), "{asked}");
	}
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
	headless::save_picture(&mut cx, window, "question-720x560");
	let (prompt, choice, room, row) = cx
		.update_window(window, |_, window, _| {
			(
				window.find(reg("lesson:question")).bounds(),
				window.find(ctl("lesson", "choice-0")).bounds(),
				window.find(reg("scroll:lesson:column")).bounds(),
				window.find(reg("lesson:writing")).bounds(),
			)
		})
		.unwrap();
	assert!(prompt.top() >= room.top() - px(1.) && prompt.bottom() <= room.bottom(), "the prompt {prompt:?} fell outside the reading room {room:?}");
	assert!(choice.top() >= room.top() && choice.bottom() <= room.bottom(), "the first choice {choice:?} fell outside the reading room {room:?}");
	assert!(row.top() >= room.bottom() && row.bottom() <= px(560.), "the writing row {row:?} fell outside 560 pt");
}

#[test]
fn a_question_follows_the_text_size() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let mut record = lesson_fixture::arrival_record();
	let mut question = lesson_fixture::choice_question();
	question.question = "Which one is prime?".into();
	record.pending = Some(question);
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
	let mut height_at = |size: f32| {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(size, cx)));
		settle(&mut cx, window);
		cx.update_window(window, |_, window, _| f32::from(window.find(reg("lesson:question")).bounds().size.height)).unwrap()
	};
	let (small, usual, large) = (height_at(0.75), height_at(1.), height_at(1.5));
	assert!(small < usual * 0.85 && large > usual * 1.3, "one line of a question is {small} tall at 75%, {usual} at 100% and {large} at 150%");
}

/// The QA's case the test above missed: a homework problem open while a choice question waits.
/// The problem stays off the chat, so the prompt and first choice show in full at 720 by 560.
#[test]
fn a_question_beside_an_open_problem_in_a_short_window_keeps_its_first_choice_in_view() {
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
	settle(&mut cx, window);
	let question = Asking::new(lesson_fixture::choice_question());
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(question)), cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "question-beside-problem-720x560");
	let (prompt, choice, room, row) = cx
		.update_window(window, |_, window, _| {
			(
				window.find(reg("lesson:question")).bounds(),
				window.find(ctl("lesson", "choice-0")).bounds(),
				window.find(reg("scroll:lesson:column")).bounds(),
				window.find(reg("lesson:writing")).bounds(),
			)
		})
		.unwrap();
	assert!(prompt.top() >= room.top() - px(1.) && prompt.bottom() <= room.bottom(), "the prompt spans {:?} to {:?}, outside the reading room {:?} to {:?}", prompt.top(), prompt.bottom(), room.top(), room.bottom());
	assert!(choice.top() >= room.top() && choice.bottom() <= room.bottom(), "the first choice spans {:?} to {:?}, outside the reading room {:?} to {:?}", choice.top(), choice.bottom(), room.top(), room.bottom());
	assert!(row.top() >= room.bottom() && row.bottom() <= px(560.), "the writing row {:?}..{:?} must stay visible under the reading room inside 560 pt", row.top(), row.bottom());
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	assert!(breaches.is_empty(), "question-beside-problem-720x560:\n{}", breaches.join("\n"));
}

/// A long choice quiz while a problem is open: at 720 by 560 the prompt, first choice and writing
/// row show in full, and a wide 1500 by 900 window keeps the problem's card beside the chat.
#[test]
fn a_long_choice_quiz_beside_an_open_problem_shows_in_full_and_wide_keeps_the_problem_beside() {
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
	let mut qa_q = lesson_fixture::choice_question();
	qa_q.question = "To prove $2^n > n^2$, you show $P(5)$: $32 > 25$. You also show that for every integer $k \\ge 5$, $P(k) \\Rightarrow P(k+1)$. Which are proven?".into();
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(qa_q))), cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "question-long-beside-problem-720x560");
	let (prompt, choice0, row, room) = cx
		.update_window(window, |_, window, _| {
			(
				window.find(reg("lesson:question")).bounds(),
				window.find(ctl("lesson", "choice-0")).bounds(),
				window.find(reg("lesson:writing")).bounds(),
				window.find(reg("scroll:lesson:column")).bounds(),
			)
		})
		.unwrap();
	assert!(prompt.top() >= room.top() - px(1.) && prompt.bottom() <= room.bottom(), "long QA quiz prompt must sit cleanly in view");
	assert!(choice0.top() >= room.top() && choice0.bottom() <= room.bottom(), "long QA quiz first choice must sit cleanly in view");
	assert!(row.top() >= room.bottom() && row.bottom() <= px(560.), "writing row must stay visible under the reading room");
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	assert!(breaches.is_empty(), "question-long-beside-problem-720x560:\n{}", breaches.join("\n"));

	let (mut cx_w, win_w, frame_w) = open_in(size(px(1500.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page_w = load_arrival(&mut cx_w, &frame_w);
	cx_w.update(|cx| page_w.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
	cx_w.update(|cx| page_w.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(lesson_fixture::choice_question()))), cx)));
	play_for(&mut cx_w, win_w, 400);
	settle(&mut cx_w, win_w);
	headless::save_picture(&mut cx_w, win_w, "question-beside-problem-wide-1500x900");
	assert!(cx_w.update_window(win_w, |_, window, _| window.try_find(reg("ow-right:problem")).is_some()).unwrap(), "the wide window lost the problem's card");
	let wide_breaches = check_frame_rules(&mut cx_w, win_w, Width::Wide);
	assert!(wide_breaches.is_empty(), "question-beside-problem-wide-1500x900:\n{}", wide_breaches.join("\n"));
}

/// A written question in the same short window keeps the problem in reach, since its answer is
/// often about the problem.
#[test]
fn a_written_question_beside_an_open_problem_in_a_short_window_keeps_the_problem_in_reach() {
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
	settle(&mut cx, window);
	let question = Asking::new(lesson_fixture::typed_question());
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(question)), cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "written-question-beside-problem-720x560");
	let open = cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "problem-open")).is_some()).unwrap();
	assert!(open, "a written question took the problem's Open away");
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	assert!(breaches.is_empty(), "written-question-beside-problem-720x560:\n{}", breaches.join("\n"));
}
