//! Headless check of how a problem ends in the reading column: the problem as it was posed, the
//! verdict card, with a formula wider than the column, its solution folded and then open, and a
//! discarded problem's line, at all four widths.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, ElementId, SharedString, point, px, size};
use gs_base::clock;
use gs_core::session::practice_outcomes::Outcome;

use super::lesson_fixture::{self, CHAT_ID, SPACE};
use super::lesson_views::play_for;
use super::pixels::drawn_middle;
use super::reach::click_in_sight;
use super::screens_lesson_layout::{SAMPLE_SVG, printed_homework_problem};
use super::{WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, views};
use crate::headless;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::records::lesson::LessonRecord;
use crate::records::lesson_items::{ConcludedRecord, RecordItem};
use crate::records::lesson_sheets::{PosedProblem, ProblemChoices, VisualFigure};

/// A verdict whose inline formula is wider than the narrowest column, so it must be fitted.
const WIDE_VERDICT: &str = "Right, with one gap: the sum $\\sum_{k=1}^{n} \\left(\\frac{k^2 + 3k + 2}{k + 1} + \\frac{(k+1)^3 - k^3}{3k^2 + 3k + 1}\\right) = \\frac{n(n+3)}{2} + n + \\frac{n(n+1)(2n+1)}{6}$ needs its middle step.";
const SOLUTION: &str = "Split each term: $\\frac{k^2 + 3k + 2}{k + 1} = k + 2$, and the second fraction is $1$.\n\n$$\\sum_{k=1}^{n} (k + 3) = \\frac{n(n+1)}{2} + 3n = \\frac{n(n+7)}{2}$$";

#[test]
fn a_problem_closes_with_its_verdict_card_and_a_discard_with_its_line_at_all_four_widths() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::after_choice_record();
		record.pending = None;
		let at = record.items.len();
		record.items.push(RecordItem::Concluded(ConcludedRecord {
			tool_call_id: SharedString::from("c_close"),
			outcome: Some(Outcome::SolvedWithHints),
			verdict: Some(SharedString::from(WIDE_VERDICT)),
			solution: Some(SharedString::from(SOLUTION)),
		}));
		record.items.push(RecordItem::Aside(SharedString::from("Problem 5 discarded")));
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		settle(&mut cx, window);
		let picture = headless::picture(&mut cx, window, &format!("concluded-folded-{width}"));
		let folded = check_frame_rules(&mut cx, window, class);
		let line = cx.update(|cx| cx.look().tokens.type_.talk.line);
		cx.update_window(window, |_, window, _| {
			let named = |name: &str| window.find(ElementId::Name(name.to_owned().into())).bounds();
			let (card, chip, solution) = (named(&format!("reg:lesson:concluded-{at}")), named(&format!("txt:lesson:concluded-{at}-outcome")), named(&format!("ctl:lesson:solution-{at}")));
			let first = chip.center().y - card.top();
			assert!((first - px(10.) - line / 2.).abs() < px(1.), "the outcome's middle is {first:?} down the card at {width}, not on the verdict's first line of {line:?}");
			let last = card.bottom() - solution.center().y;
			assert!((last - first).abs() < px(6.), "Show solution's middle is {last:?} from the card's foot at {width}, and the first line's {first:?} from its top");

			// The answered card above it, with the learner's thinking folded under its one line.
			let (card, chip, thinking, key) = (named("reg:lesson:answered-3"), named("txt:lesson:answered-3-verdict"), named("ctl:lesson:answered-thinking-3"), named("ctl:lesson:answered-toggle-3"));
			let (first, last) = (chip.center().y - card.top(), card.bottom() - thinking.center().y);
			assert!((last - first).abs() < px(6.), "Your thinking's middle is {last:?} from the card's foot at {width}, and the first line's {first:?} from its top");
			let around_arrow = Bounds { origin: point(key.left(), chip.center().y - px(10.)), size: size(key.size.width, px(20.)) };
			let arrow = drawn_middle(&picture, around_arrow).expect("the answered card's arrow");
			assert!((arrow - f32::from(chip.center().y)).abs() < 1., "the arrow's middle is at {arrow} at {width}, and its line's at {:?}", chip.center().y);
		})
		.unwrap();
		// The lesson's 668 pt reading column stands centered inside the chat's sheet.
		let (body, sheet) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(reg("lesson:writing")).bounds(),
					window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds(),
				)
			})
			.unwrap();
		let (left, right) = (f32::from(body.left() - sheet.left()), f32::from(sheet.right() - body.right()));
		if width >= 2200. {
			assert!((left - right).abs() <= 2., "the lesson column is {left} pt from sheet left and {right} pt from sheet right at {width}");
		}
		assert!(folded.is_empty(), "verdict card folded at {width}:\n{}", folded.join("\n"));
		click_in_sight(&mut cx, window, ctl("lesson", &format!("solution-{at}")));
		play_for(&mut cx, window, 400);
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the solution still moves after opening at {width}");
		headless::save_picture(&mut cx, window, &format!("concluded-open-{width}"));
		let open = check_frame_rules(&mut cx, window, class);
		assert!(open.is_empty(), "verdict card open at {width}:\n{}", open.join("\n"));
	}
}

/// Each closed problem of the test below, and the names of its parts from top to bottom.
fn closed_problems() -> [(&'static str, PosedProblem, &'static [&'static str]); 3] {
	let typed = PosedProblem {
		tool_call_id: "p_typed".into(),
		statement: "A right triangle has legs 3 and 4. How long is its hypotenuse, and which side is it?".into(),
		piece: None,
		choices: Some(ProblemChoices { labels: vec!["5, the side across from the right angle".into(), "$\\sqrt{3^2 + 4^2 + 5^2}$, the longest leg".into()], multi_select: false }),
		figure: Some(VisualFigure { tool_call_id: "p_typed".into(), svg: SAMPLE_SVG.into(), failed: None }),
		closed: true,
	};
	let printed = PosedProblem { tool_call_id: "p_printed".into(), statement: "Find the posterior.".into(), piece: printed_homework_problem().piece, choices: None, figure: None, closed: true };
	let no_picture = PosedProblem { tool_call_id: "p_no_picture".into(), ..printed.clone() };
	[
		("typed", typed, &["txt:lesson:problem-1-words", "reg:lesson:problem-1-figure", "txt:lesson:problem-1-choice-0", "reg:lesson:problem-1-choice-1-drawn"]),
		("printed", printed, &["reg:lesson:problem-1-piece-image", "txt:lesson:problem-1-piece-caption"]),
		("no-picture", no_picture, &["txt:lesson:problem-1-words"]),
	]
}

/// A closed problem stays where it was posed, as its words, figure and lettered choices, or as its
/// printed page while that picture is here. An open one is drawn beside the chat, never here.
#[test]
fn a_closed_problem_shows_what_was_posed_and_an_open_one_shows_nothing_at_all_four_widths() {
	let picture = printed_homework_problem().piece.and_then(|piece| piece.bytes);
	for (width, class) in WIDTHS {
		for (name, posed, parts) in closed_problems() {
			let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			let page = cx.update(|cx| frame.read(cx).lesson().clone());
			let open = PosedProblem { tool_call_id: "p_open".into(), closed: false, ..posed.clone() };
			let items = vec![RecordItem::Learner("Give me the next one.".into(), Vec::new()), RecordItem::Problem(Box::new(posed)), RecordItem::Problem(Box::new(open)), RecordItem::Aside("Stopped".into())];
			let record = LessonRecord { items, ..lesson_fixture::plain_chat_record(CHAT_ID, "Right triangles", Some(SPACE), false) };
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.homework.closed_pieces.insert("p_printed".into(), picture.clone());
					page.apply_record(record, false, cx);
				});
			});
			settle(&mut cx, window);
			settle(&mut cx, window);
			headless::save_picture(&mut cx, window, &format!("closed-problem-{name}-{width}"));
			cx.update_window(window, |_, window, _| {
				let drawn = |name: &str| window.try_find(ElementId::Name(name.to_owned().into())).map(|part| part.bounds());
				let card = drawn("reg:lesson:problem-1").unwrap_or_else(|| panic!("the closed {name} problem is not in the chat at {width}"));
				let mut above = card.top();
				for part in parts {
					let at = drawn(part).unwrap_or_else(|| panic!("the closed {name} problem lacks {part} at {width}"));
					assert!(at.top() >= above && at.bottom() <= card.bottom(), "{part} at {at:?} is out of its order in {card:?} at {width}");
					above = at.bottom();
				}
				assert!(drawn("reg:lesson:problem-2").is_none(), "the open problem is in the chat too at {width}");
			})
			.unwrap();
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "closed {name} problem at {width}:\n{}", breaches.join("\n"));
		}
	}
}
