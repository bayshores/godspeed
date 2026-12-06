//! The lesson's keys, pressed as a learner would: each one changes the lesson as it says, sends
//! answers/steers/approvals, leads to the page it names, or leaves the lesson where it is.

use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, ScrollDelta, SharedString, point, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::session::turn_cause::TurnCause;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};
use gs_runtime::fake::FakeAgent;
use gs_services::app::agent_folder::{agent_folder_view, set_folder_agent};
use gs_services::app::agents::use_runtime;

use super::lesson_fixture::{self, CHAT_ID, SPACE, choice_right};
use super::lesson_views::{load_arrival, play_for, type_in};
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::{HEIGHT, check_frame_rules, frames_asked_at_rest, open, open_in, settle, tab_order, views};
use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::Verdict;
use crate::derive::lesson_dock::DockPanelKind;
use crate::frame::Frame;
use crate::headless;
use crate::kit::pan_zoom::view_id;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Answer, Asking, Block, Enlarged, LessonPage, Waits, Work};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_panels::LessonDialogKind;
use crate::pages::lesson_state::TRY_ASKING;
use crate::pages::{Place, SpacePage};
use crate::records::feed::tests::RUNTIME;
use crate::records::lesson::StepJump;
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices, ProblemListItem, VisualFigure};
use crate::view_state::{PLAN_OPEN_KEY, dock_key};

const WIDE: f32 = 1500.;

struct Opened {
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
	page: Entity<LessonPage>,
}

impl Opened {
	fn at(width: f32) -> Opened {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		play_for(&mut cx, window, 400);
		Opened { cx, window, frame, page }
	}

	fn press_on(&mut self, page: &str, thing: &str) {
		click_in_sight(&mut self.cx, self.window, ctl(page, thing));
		settle(&mut self.cx, self.window);
		self.cx.run_until_parked();
	}

	fn press(&mut self, thing: &str) {
		self.press_on("lesson", thing);
	}

	fn place(&mut self) -> Place {
		self.cx.update(|cx| self.frame.read(cx).place())
	}

	fn read<T>(&mut self, see: impl FnOnce(&LessonPage) -> T) -> T {
		self.cx.update(|cx| see(self.page.read(cx)))
	}

	fn play(&mut self, ms: u64) {
		play_for(&mut self.cx, self.window, ms);
	}

	fn busy(&mut self) -> bool {
		self.read(LessonPage::busy)
	}

	fn plates(&mut self) -> Vec<String> {
		self.read(|page| page.blocks.iter().filter_map(|block| if let Block::Plate(words, _) = block { Some(words.to_string()) } else { None }).collect())
	}

	fn sent(&mut self) -> Option<Answer> {
		self.read(|page| match &page.waits {
			Waits::Asking(asking) => asking.sent.as_ref().map(|(answer, _)| answer.clone()),
			Waits::Nothing(_) => None,
		})
	}

	fn shows(&mut self, id: ElementId) -> bool {
		self.cx.update_window(self.window, |_, window, _| window.try_find(id).is_some_and(|found| found.visible())).unwrap()
	}

	fn bounds(&mut self, id: ElementId) -> Bounds<Pixels> {
		self.cx.update_window(self.window, |_, window, _| window.find(id).bounds()).unwrap()
	}

	/// The share of the printed page's pixels that are near white, in a picture named `name`.
	fn paper(&mut self, name: &str) -> f32 {
		let figure = self.bounds(reg("lesson:figure-image"));
		let window = self.cx.update_window(self.window, |_, window, _| Bounds::new(point(px(0.), px(0.)), window.viewport_size())).unwrap();
		// Only the part inside the window is drawn.
		let shown = figure.intersect(&window);
		let picture = headless::picture(&mut self.cx, self.window, name);
		let all = f32::from(shown.size.width) * f32::from(shown.size.height) * picture.scale * picture.scale;
		1. - headless::differing(&picture, shown, image::Rgba([255, 255, 255, 255]), 40) as f32 / all
	}
}

#[test]
fn the_heads_keys_go_where_they_say_and_find_steps_through_the_text() {
	let mut lesson = Opened::at(WIDE);
	lesson.press_on("nav", &format!("space-{SPACE}"));
	assert_eq!(lesson.place(), Place::Space { id: SPACE.into(), page: SpacePage::Progress }, "the space's name did not open its Progress");
	let mut lesson = Opened::at(WIDE);
	lesson.press_on("head", "more");
	assert!(matches!(lesson.place(), Place::SavedLesson(_)), "More left the lesson");
	assert!(lesson.shows(reg("menu:lesson-more")), "More did not open the lesson's menu");
	let mut lesson = Opened::at(WIDE);
	lesson.press_on("head", "find");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.input("positive", cx)).unwrap();
	lesson.cx.run_until_parked();
	let found = lesson.read(|page| page.find.as_ref().map(|find| (find.places.len(), find.at)));
	assert!(matches!(found, Some((count, Some(0))) if count > 2), "find marked {found:?}");
	headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-find");
	lesson.press_on("head", "find-after");
	assert_eq!(lesson.read(|page| page.find.as_ref().and_then(|find| find.at)), Some(1));
	lesson.press_on("head", "find-before");
	assert_eq!(lesson.read(|page| page.find.as_ref().and_then(|find| find.at)), Some(0));
	lesson.press_on("head", "find-close");
	assert!(lesson.read(|page| page.find.is_none()), "the close key left find open");
}

#[test]
fn the_plan_unfolds_and_the_page_shows_as_printed_and_back() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("plan");
	assert!(lesson.shows(ElementId::Name("txt:lesson:plan-3".into())), "the plan did not unfold to name every step");
	let ink = lesson.paper("c-lesson-keys-ink");
	lesson.press("as-printed");
	let printed = lesson.paper("c-lesson-keys-plan-printed");
	assert!(ink < 0.1 && printed > 0.6, "near white: {ink} in the look's ink, {printed} as printed");
	lesson.press("as-printed");
	lesson.press("plan");
	assert!(lesson.paper("c-lesson-keys-ink-again") < 0.1, "the page went back to the look's ink");
	assert!(!lesson.shows(ElementId::Name("txt:lesson:plan-3".into())) && lesson.shows(ElementId::Name("cut:lesson:plan-current".into())), "the plan folded back to its row");
}

#[test]
fn plan_toggle_wakes_next_frame_and_glides_without_extra_input() {
	let mut lesson = Opened::at(WIDE);
	let glide_id = ElementId::Name("glide:lesson:step-line".into());
	let folded_h = f32::from(lesson.bounds(glide_id.clone()).size.height);

	// Step ONLY frames actually requested by the app (no manual `window.refresh()`).
	let drive_requested = |lesson: &mut Opened| -> usize {
		let mut frames = 0;
		for _ in 0..45 {
			let requested = lesson.cx.update_window(lesson.window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
			if requested == 0 {
				break;
			}
			frames += 1;
			lesson.cx.advance_clock(Duration::from_millis(16));
			lesson.cx.update_window(lesson.window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
		}
		frames
	};

	// Click once to open the plan; do NOT call `settle` or move the mouse.
	click_in_sight(&mut lesson.cx, lesson.window, ctl("lesson", "plan"));
	lesson.cx.update_window(lesson.window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
	let open_frames = drive_requested(&mut lesson);
	assert!(open_frames > 0, "clicking the folded plan bar must wake next frames on its own");
	let open_glide = lesson.bounds(glide_id.clone());
	let open_strip = lesson.bounds(reg("lesson:plan-strip"));
	assert!(
		open_glide.bottom() >= open_strip.bottom() - px(1.),
		"unfolded plan strip was clipped by its glide box: glide bottom {:?} < strip bottom {:?}",
		open_glide.bottom(),
		open_strip.bottom()
	);
	headless::picture(&mut lesson.cx, lesson.window, "c-plan-unfolded-wakeup");
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "unfolded plan must rest at 0 frames");

	// Click Hide plan once; glide must collapse back to the folded height with zero leftover void.
	click_in_sight(&mut lesson.cx, lesson.window, ctl("lesson", "plan"));
	lesson.cx.update_window(lesson.window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
	let close_frames = drive_requested(&mut lesson);
	assert!(close_frames > 0, "clicking Hide plan must wake next frames on its own");
	let closed_h = f32::from(lesson.bounds(glide_id).size.height);
	assert!(
		(closed_h - folded_h).abs() <= 2.,
		"closing the plan left a height void: folded was {folded_h}, after close is {closed_h}"
	);
	headless::picture(&mut lesson.cx, lesson.window, "c-plan-folded-wakeup");
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "folded plan must rest at 0 frames");
}

#[test]
fn a_choice_is_picked_rated_and_sent_and_its_verdict_marks_the_record_and_lights_the_plan() {
	let mut lesson = Opened::at(WIDE);
	let wrong = (choice_right() + 2) % 4;
	lesson.press(&format!("choice-{wrong}"));
	lesson.press("sure-3");
	let picked = lesson.read(|page| match &page.waits {
		Waits::Asking(asking) => (asking.picked, asking.sure),
		Waits::Nothing(_) => (None, None),
	});
	assert_eq!(picked, (Some(wrong), Some(3)));
	lesson.press("plan");
	let name = lesson.bounds(ElementId::Name("txt:lesson:plan-1".into()));
	let strip = Bounds::new(point(name.left() - px(6.), name.top()), size(px(4.), name.size.height));
	let lit_tone = lesson.cx.update(|cx| headless::pixel_of(cx.look().tokens.surface.selected));
	let unlit = lesson.cx.update(|cx| headless::pixel_of(cx.look().tokens.surface.page));
	let at_rest = headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-plan-unlit");
	assert_eq!(headless::differing(&at_rest, strip, unlit, 12), 0, "the cell has no fill before its step is done");
	lesson.press("submit");
	assert_eq!(lesson.sent(), Some(Answer::Picked(wrong)));
	assert!(lesson.busy(), "the teacher did not start on the answer");
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, Some(1), cx)));
	lesson.play(300);
	let lit = headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-plan-lit");
	assert_eq!(headless::differing(&lit, strip, lit_tone, 12), 0, "the done step's cell has its fill");
	let (record, lit, done) = lesson.read(|page| (page.blocks.iter().find_map(|block| if let Block::Answered(a) = block { a.verdict } else { None }), page.lit.map(|(step, _)| step), page.done));
	assert_eq!((record, lit, done), (Some(Verdict::Wrong), Some(1), 2), "the verdict, the lit step and the steps done");
	// The done step now goes back to its answer.
	let answer = lesson.read(|page| page.blocks.iter().find_map(|block| if let Block::Answered(a) = block { Some(a.tool_call_id.clone()) } else { None })).unwrap();
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.plan_jumps = vec![None, Some(StepJump { to: answer, right: Some((0, 1)) })];
			page.following = true;
		})
	});
	lesson.play(200);
	lesson.press("plan-1-jump");
	assert_eq!(lesson.read(|page| (page.following, page.homework.scrolled_up)), (false, true), "the done step did not go back to its answer");
}

#[test]
fn a_drag_selects_the_learners_own_line_and_cmd_c_copies_it() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("hint");
	lesson.press("stop");
	lesson.play(300);
	let at = lesson.read(|page| page.blocks.iter().rposition(|block| matches!(block, Block::Plate(..)))).expect("the hint was sent");
	let line = lesson.bounds(ElementId::Name(format!("txt:lesson:plate-{at}").into()));
	let (from, to) = (point(line.left() + px(1.), line.center().y), point(line.right() - px(1.), line.center().y));
	lesson
		.cx
		.update_window(lesson.window, |_, window, cx| {
			for event in [
				PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, click_count: 1, ..Default::default() }),
				PlatformInput::MouseMove(MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), ..Default::default() }),
				PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, click_count: 1, ..Default::default() }),
			] {
				window.dispatch_event(event, cx);
				window.render_frame(cx);
			}
			window.press("cmd-c", cx);
		})
		.unwrap();
	let copied = lesson.cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
	assert_eq!(copied.as_deref(), Some("Give me a hint"), "the learner's line was not selected and copied");
}

#[test]
fn the_stuck_keys_send_their_lines_and_stop_ends_the_turn() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("hint");
	assert_eq!(lesson.plates(), ["Give me a hint"]);
	assert!(lesson.busy(), "the hint was not sent");
	lesson.press("stop");
	assert!(!lesson.busy(), "Stop did not end the turn");
	lesson.press("simpler");
	assert_eq!(lesson.plates(), ["Give me a hint", "Explain it simpler"]);
	lesson.press("stop");
	lesson.press("dont-know");
	assert_eq!(lesson.sent(), Some(Answer::DontKnow));
}

#[test]
fn esc_on_the_page_stops_the_reply_then_asks_before_skipping_the_question() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("hint");
	assert!(lesson.busy(), "the hint was not sent");
	let escape = |lesson: &mut Opened| {
		lesson.cx.update_window(lesson.window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut lesson.cx, lesson.window);
	};
	escape(&mut lesson);
	assert!(!lesson.busy(), "Esc did not stop the reply");
	assert!(lesson.read(|page| page.panels.dialog.is_none()), "Esc stopped the reply and asked too");
	escape(&mut lesson);
	assert!(lesson.read(|page| matches!(page.panels.dialog.as_ref().map(|d| &d.kind), Some(LessonDialogKind::SkipQuestion))), "Esc did not ask to skip the question");
}

#[test]
fn a_sent_picture_shows_under_the_words_opens_full_size_and_esc_closes_only_it() {
	let mut lesson = Opened::at(WIDE);
	let mut png = Vec::new();
	image::RgbaImage::from_pixel(120, 64, image::Rgba([200, 60, 60, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
	let files = vec![LearnerFile::Picture(png.into()), LearnerFile::Pdf { name: "Week 3 notes.pdf".into(), path: "/g/files/week-3.pdf".into() }];
	let at = lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).push(Block::Plate("Is this right?".into(), files));
			cx.notify();
			page.blocks.len() - 1
		})
	});
	lesson.play(300);
	let drawn = |lesson: &mut Opened, id: ElementId| lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(drawn(&mut lesson, ctl("lesson", &format!("msg-picture-{at}-0"))), "the picture is not drawn under the words");
	assert!(drawn(&mut lesson, ctl("lesson", &format!("msg-pdf-{at}-1"))), "the PDF chip is not drawn");
	lesson.press(&format!("msg-picture-{at}-0"));
	lesson.play(400);
	assert!(drawn(&mut lesson, "picture-overlay".into()), "a click did not show the picture full size");
	headless::picture(&mut lesson.cx, lesson.window, "lesson-picture-full-size");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("escape", cx)).unwrap();
	lesson.play(400);
	assert!(!drawn(&mut lesson, "picture-overlay".into()), "Esc did not close the picture");
	assert!(lesson.read(|page| page.panels.dialog.is_none()), "Esc reached the lesson too");
}

#[test]
fn a_figure_enlarges_and_esc_closes_it() {
	let mut lesson = Opened::at(WIDE);
	let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="160"><rect width="320" height="160" fill="var(--ink, #222)"/></svg>"#;
	let at = lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).push(Block::Visual(VisualFigure { tool_call_id: "vis_1".into(), svg: svg.into(), failed: None }));
			cx.notify();
			page.blocks.len() - 1
		})
	});
	lesson.play(300);
	lesson.press(&format!("visual-{at}-open"));
	lesson.play(400);
	assert!(lesson.read(|page| matches!(page.enlarged, Some((Enlarged::Figure(..), _, _)))), "Enlarge did not enlarge the figure");
	assert!(lesson.shows(view_id("figure-focus")), "the enlarged figure is not drawn");
	headless::picture(&mut lesson.cx, lesson.window, "lesson-figure-fullscreen");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("escape", cx)).unwrap();
	lesson.play(400);
	assert!(lesson.read(|page| page.enlarged.is_none()), "Esc did not close the enlarged figure");
}

#[test]
fn words_sent_while_the_teacher_works_steer_it_and_stop_takes_the_answer_back() {
	let mut lesson = Opened::at(WIDE);
	lesson.press(&format!("choice-{}", choice_right()));
	lesson.press("submit");
	type_in(&mut lesson.cx, lesson.window, &lesson.page, "Use the table");
	lesson.press("send");
	assert!(lesson.read(|page| page.steps.iter().any(|step| step.as_ref() == "Read your note")), "the note did not steer the teacher");
	lesson.press("stop");
	assert_eq!(lesson.sent(), None, "after Stop the question did not wait again");
	assert!(!lesson.busy());
}

#[test]
fn the_allow_card_lets_the_request_go_ahead_or_not() {
	for (key, expected) in [("allow", "Allowed the request"), ("deny", "Didn't run the request")] {
		let mut lesson = Opened::at(WIDE);
		lesson.cx.update(|cx| {
			lesson.page.update(cx, |page, cx| {
				let work = Work { turn_live: true, cause: TurnCause::Answer, number: None, opened: Moment::now(cx), writing: None, approvals: vec![lesson_fixture::approval_item()], reading: None, jobs: Vec::new() };
				page.set_fixture_work(Some(work), Vec::new(), cx);
			});
		});
		settle(&mut lesson.cx, lesson.window);
		assert!(lesson.read(LessonPage::has_approval), "no Allow card waits");
		lesson.press(key);
		assert!(!lesson.read(LessonPage::has_approval), "{key} did not clear the Allow card");
		assert!(lesson.read(|page| page.steps.iter().any(|said| said.as_ref() == expected)), "{key} did not record its step");
	}
}

#[test]
fn enter_on_the_page_presses_continue_and_enter_in_the_box_does_not() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::Continue { stop_of: Some("c1".into()), words: "Continue".into(), line: Some("Base rates is next.".into()) })), cx);
		});
	});
	lesson.play(300);
	type_in(&mut lesson.cx, lesson.window, &lesson.page, "");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("enter", cx)).unwrap();
	settle(&mut lesson.cx, lesson.window);
	assert!(!lesson.busy(), "Enter in the empty box pressed Continue");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("escape", cx)).unwrap();
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("enter", cx)).unwrap();
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.busy(), "Enter on the page did not press Continue");
}

fn homework(numbers: &[(&str, bool)]) -> Vec<ProblemListItem> {
	numbers.iter().map(|(number, done)| ProblemListItem { number: (*number).into(), title: format!("Title of {number}").into(), done: *done, page: None }).collect()
}

#[test]
fn a_homework_lesson_offers_its_next_problem_and_its_row_opens_any_problem() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_problems(homework(&[("1", true), ("2", false), ("3", false)]), cx)));
	lesson.play(300);
	let words = lesson.read(|page| match &page.waits {
		Waits::Nothing(Some(next)) => Some(next.words().to_string()),
		_ => None,
	});
	assert_eq!(words.as_deref(), Some("Start problem 2"), "the go-ahead does not start the first problem not done");
	assert!(lesson.shows(ElementId::Name("cut:lesson:plan-current".into())), "the folded plan row does not name the next problem");
	lesson.press("plan");
	lesson.play(300);
	assert!(lesson.shows(ctl("lesson", "problem-3")), "the open row does not show each problem");
	lesson.press("problem-3");
	assert!(lesson.busy(), "picking a problem did not open it");
	lesson.press("stop");
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_problems(homework(&[("1", true), ("2", true)]), cx)));
	assert!(lesson.read(|page| matches!(page.waits, Waits::Nothing(None))), "a go-ahead shows with every problem done");
}

#[test]
fn number_keys_pick_a_problems_choice_and_enter_sends_it() {
	let mut lesson = Opened::at(WIDE);
	let problem = OpenProblem {
		tool_call_id: "p1".into(),
		number: Some("2".into()),
		statement: "Which is larger?".into(),
		part: None,
		piece: None,
		choices: Some(ProblemChoices { labels: vec!["1/2".into(), "2/3".into()], multi_select: false }),
		figure: None,
		sent_after_open: false,
	};
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(Some(problem), cx);
		})
	});
	lesson.play(300);
	let key = |lesson: &mut Opened, key: &str| {
		lesson.cx.update_window(lesson.window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut lesson.cx, lesson.window);
	};
	key(&mut lesson, "2");
	assert_eq!(lesson.read(|page| page.homework.problem_picked.clone()), [1], "2 did not pick the second choice");
	key(&mut lesson, "enter");
	assert!(lesson.busy(), "Enter did not send the picked choice");
	assert_eq!(lesson.plates().last().map(|said| said.contains('B')), Some(true), "the sent words do not name the choice B");
}

#[test]
fn the_plan_row_and_a_lessons_panel_are_there_when_a_lesson_opens_again() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("plan");
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.toggle_dock(DockPanelKind::Sheet, cx)));
	lesson.cx.run_until_parked();
	let mut view = lesson.cx.update(|cx| lesson.frame.read(cx).view_state().clone());
	assert_eq!(view.kept(PLAN_OPEN_KEY), Some(&Json::from(true)), "the open plan row was not kept");
	let dock = view.kept(&dock_key(CHAT_ID)).cloned().expect("the lesson's panel was not kept");
	assert_eq!(dock["panel"].as_str(), Some("sheet"));
	view.kept.insert(dock_key("chat_other"), dock);
	let shown = lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.open_chat("chat_other".into(), None, None, None, &view, cx);
			(page.plan_open, page.panels.asked_dock)
		})
	});
	assert_eq!(shown, (true, Some(DockPanelKind::Sheet)), "the kept plan row and panel did not come back");
}

#[test]
fn continue_ideas_and_done_for_today_work_as_labeled() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::Continue { stop_of: Some("c1".into()), words: "Continue".into(), line: Some("Base rates is next.".into()) })), cx);
		});
	});
	lesson.play(300);
	for (at, line) in TRY_ASKING.iter().enumerate() {
		lesson.press("ideas");
		if at == 0 {
			let card = lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(reg("card:lesson-ideas")).map(|card| card.bounds())).unwrap();
			let row = lesson.cx.update_window(lesson.window, |_, window, _| window.find(reg("lesson:writing")).bounds()).unwrap();
			assert!(card.is_some_and(|card| card.bottom() <= row.bottom()), "the Ideas card did not open upward from the writing row");
			headless::picture(&mut lesson.cx, lesson.window, "c-lesson-ideas-1500");
		}
		lesson.press(&format!("pop-idea-0-{at}"));
		assert_eq!(lesson.plates().last().map(String::as_str), Some(*line));
		lesson.press("stop");
	}
	type_in(&mut lesson.cx, lesson.window, &lesson.page, "Why does the base rate matter?");
	lesson.press("ask");
	assert_eq!(lesson.plates().last().map(String::as_str), Some("Why does the base rate matter?"));
	lesson.press("stop");
	// With a problem open, an Idea names it, so "Draw it" draws that problem.
	let problem = OpenProblem { tool_call_id: "p1".into(), number: Some("2".into()), statement: "Which is larger?".into(), part: None, piece: None, choices: None, figure: None, sent_after_open: true };
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
	lesson.play(300);
	lesson.press("ideas");
	lesson.press("pop-idea-0-0");
	assert_eq!(lesson.plates().last().map(String::as_str), Some("Draw it for problem 2"));
	lesson.press("stop");
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_open_problem(None, cx);
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::Continue { stop_of: Some("c1".into()), words: "Continue".into(), line: Some("Base rates is next.".into()) })), cx);
		});
	});
	lesson.play(300);
	lesson.press("next");
	assert!(lesson.busy(), "Continue did not start the next turn");
	lesson.press("stop");
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.done = 4;
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::DoneForToday)), cx);
		});
	});
	lesson.play(300);
	lesson.press("next");
	assert_eq!(lesson.place(), Place::Home, "Done for today did not go Home");
}

#[test]
fn stop_before_the_first_step_is_written_offers_start_again() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.apply_record(lesson_fixture::empty_record(), true, cx);
			let work = Work { turn_live: true, cause: TurnCause::First, number: Some(1), opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
			page.set_fixture_work(Some(work), Vec::new(), cx);
		});
	});
	lesson.play(300);
	lesson.press("stop");
	assert!(lesson.read(|page| matches!(page.waits, Waits::Nothing(Some(NextKey::StartAgain)))), "Stop did not offer Start again");
	lesson.press("next");
	assert!(lesson.busy(), "Start again did not begin the first step again");
}

#[test]
fn retry_clears_failure_and_restarts_turn() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| page.set_fixture_failure(Some(SharedString::from("Network error")), cx));
	});
	lesson.play(300);
	assert!(lesson.shows(ctl("lesson", "retry")), "Try again key did not appear");
	lesson.press("retry");
	assert!(lesson.read(|page| page.failure.is_none()), "Try again did not clear failure");
	assert!(lesson.busy(), "Try again did not start a retry turn");
}

#[test]
fn the_docked_turn_folds_to_its_well_and_opens_again() {
	let mut lesson = Opened::at(720.);
	assert!(lesson.shows(ctl("lesson", "choice-0")), "the open card shows the question's choices");
	lesson.press("fold");
	assert!(!lesson.shows(ctl("lesson", "choice-0")), "the folded card still draws the question");
	assert!(lesson.shows(ctl("lesson", "fold")), "the folded card has its well and key");
	headless::picture(&mut lesson.cx, lesson.window, "c-lesson-keys-folded-720");
	lesson.press("fold");
	assert!(lesson.shows(ctl("lesson", "choice-0")), "the card opened again");
}

impl Opened {
	fn open_source(&mut self) -> Place {
		self.cx
			.update_window(self.window, |_, window, cx| {
				window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(20_000.))), cx);
				window.render_frame(cx);
				window.render_frame(cx);
			})
			.unwrap();
		let at = self.cx.update_window(self.window, |_, window, _| window.find_all(("source-mark", 1_usize)).first().map(|mark| mark.bounds().center())).unwrap();
		let at = at.expect("step one draws a source mark");
		self.cx.update_window(self.window, |_, window, cx| window.drag(at, at, cx)).unwrap();
		self.cx.run_until_parked();
		self.place()
	}
}

#[test]
fn a_source_mark_leads_to_the_files_page_of_the_lessons_space() {
	let source = Place::Space { id: SPACE.into(), page: SpacePage::Files };
	let mut lesson = Opened::at(WIDE);
	assert_eq!(lesson.open_source(), source, "the mark did not open its file's page");
}

#[test]
fn a_branching_plans_map_opens_the_plan_which_pans_zooms_and_fits() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.apply_record(lesson_fixture::eight_step_record(), false, cx)));
	settle(&mut lesson.cx, lesson.window);
	// A branching plan offers direct 1-click Plan map access while folded too.
	assert!(lesson.shows(ctl("lesson", "plan-map-open")), "the folded row of a branching plan has no direct Plan map key");
	lesson.press("plan");
	assert!(lesson.shows(ctl("lesson", "plan-map-open")), "the unfolded row of a branching plan has no map");
	lesson.press("plan-map-open");
	lesson.play(400);
	assert!(lesson.read(|page| matches!(page.enlarged, Some((Enlarged::Plan, _, _)))), "the map did not open the plan");
	let view = lesson.read(|page| page.enlarged.as_ref().map(|(_, _, view)| view.clone())).unwrap();
	let fit = lesson.cx.update(|cx| view.read(cx).aim());
	let bounds = lesson.bounds(view_id("plan-popup"));
	let picture = headless::picture(&mut lesson.cx, lesson.window, "lesson-plan-popup");
	assert!(headless::ink_in(&picture, bounds) > 2000, "the plan drew too little in its view");
	assert!(!lesson.shows(ElementId::Name("txt:plan-popup:live".into())), "the blocking modal must not show the stale live-updates subtitle");
	assert!(lesson.shows(ElementId::Name("txt:plan-popup:legend-current".into())), "the plan modal must show a compact status legend");

	// Wheel zoom and Fit button work.
	let at = bounds.center();
	super::screens_magnified::send(&mut lesson.cx, lesson.window, [super::screens_magnified::scroll(at, 240.)]);
	lesson.play(400);
	assert!(lesson.cx.update(|cx| view.read(cx).aim()).zoom > fit.zoom, "a wheel up did not zoom the plan in");
	lesson.press_on("plan-popup", "fit");
	assert_eq!(lesson.cx.update(|cx| view.read(cx).aim()), fit, "Fit did not fit the plan again");

	// Keyboard +, -, 0 and arrow pan work inside the open plan modal.
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("=", cx)).unwrap();
	lesson.play(400);
	let zoomed_kb = lesson.cx.update(|cx| view.read(cx).aim());
	assert!(zoomed_kb.zoom > fit.zoom, "keyboard +/= did not zoom in");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("right", cx)).unwrap();
	lesson.play(400);
	let panned_kb = lesson.cx.update(|cx| view.read(cx).aim());
	assert!(panned_kb.x < zoomed_kb.x - 10., "keyboard right arrow did not pan the zoomed map");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("0", cx)).unwrap();
	lesson.play(400);
	assert_eq!(lesson.cx.update(|cx| view.read(cx).aim()), fit, "keyboard 0 did not fit the plan again");

	// Clicking a visited step node closes the modal and jumps to its answer.
	assert!(lesson.shows(ctl("plan-popup", "step-0")), "visited step 0 with a jump must be an interactive node");
	lesson.press_on("plan-popup", "step-0");
	lesson.play(400);
	assert!(lesson.read(|page| page.enlarged.is_none()), "clicking a visited plan node did not close the modal");
}

#[test]
fn unfolded_eight_step_branching_plan_aligns_scrolls_and_renders_cleanly() {
	for (width, class) in [(1440., Width::Wide), (1100., Width::Medium), (640., Width::Narrow)] {
		let mut lesson = Opened::at(width);
		lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.apply_record(lesson_fixture::eight_step_record(), false, cx)));
		lesson.play(3500);
		settle(&mut lesson.cx, lesson.window);
		lesson.press("plan");
		settle(&mut lesson.cx, lesson.window);
		let breaches = check_frame_rules(&mut lesson.cx, lesson.window, class, false);
		assert!(breaches.is_empty(), "unfolded 8-step plan at {width} failed layout rules:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "unfolded 8-step plan at {width} asked for frames at rest");
		headless::picture(&mut lesson.cx, lesson.window, &format!("plan-strip-8step-{}", width as u32));
	}
	// Verify 125% text zoom renders the plan modal cleanly without clipped text.
	let mut zoomed = Opened::at(1440.);
	zoomed.cx.update(|cx| {
		crate::look::apply_appearance(&crate::look::derive_theme::AppearanceSpec { text_size: 1.25, ..Default::default() }, cx);
		zoomed.page.update(cx, |page, cx| page.apply_record(lesson_fixture::eight_step_record(), false, cx));
	});
	settle(&mut zoomed.cx, zoomed.window);
	zoomed.press("plan-map-open");
	zoomed.play(400);
	settle(&mut zoomed.cx, zoomed.window);
	assert!(zoomed.read(|page| matches!(page.enlarged, Some((Enlarged::Plan, _, _)))), "zoomed plan modal did not open");
	headless::picture(&mut zoomed.cx, zoomed.window, "plan-modal-8step-zoom125");
}

fn check_lesson_model_at_width(width: f32, class: Width) {
	let mut lesson = Opened::at(width);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::Continue { stop_of: Some("c1".into()), words: "Continue".into(), line: Some("Base rates is next.".into()) })), cx);
		});
	});
	lesson.play(300);
	settle(&mut lesson.cx, lesson.window);
	let rest_breaches = check_frame_rules(&mut lesson.cx, lesson.window, class, false);
	assert!(rest_breaches.is_empty(), "lesson model at rest in {width}:\n{}", rest_breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "lesson model at rest in {width} asked for frames");
	headless::picture(&mut lesson.cx, lesson.window, &format!("lesson-model-rest-{}", width as u32));
	let reach_breaches = tab_order::check_reach(&mut lesson.cx, lesson.window, &lesson.frame);
	assert!(reach_breaches.is_empty(), "lesson model reach in {width}:\n{}", reach_breaches.join("\n"));
	settle(&mut lesson.cx, lesson.window);

	lesson.press("model");
	assert!(lesson.shows(reg("menu:lesson-model")), "lesson model menu did not open at {width}");
	let (found, viewport) = lesson.cx.update_window(lesson.window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let hanging = [rules::hanging(&found, viewport), rules::key_in_sight(&found)].concat();
	let part = rules::within(found, "reg:menu:lesson-model");
	assert!(!part.is_empty(), "lesson model menu region not drawn at {width}");
	let open_breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), hanging].concat();
	assert!(open_breaches.is_empty(), "lesson model menu open in {width}:\n{}", open_breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "lesson model menu open in {width} asked for frames");
	headless::picture(&mut lesson.cx, lesson.window, &format!("lesson-model-open-{}", width as u32));
	lesson.press("model");

	// Also verify busy state (Stop + Send + model key) fits without crowding at every width.
	lesson.press("next");
	lesson.play(100);
	assert!(lesson.shows(ctl("lesson", "stop")) && lesson.shows(ctl("lesson", "model")), "Stop and model key must show while busy at {width}");
	let busy_breaches = check_frame_rules(&mut lesson.cx, lesson.window, class, false);
	assert!(busy_breaches.is_empty(), "lesson busy with model key in {width}:\n{}", busy_breaches.join("\n"));
	lesson.press("stop");
}

#[test]
fn the_lessons_model_key_switches_model_and_effort_and_fits_across_widths() {
	let mut lesson = Opened::at(1440.);
	lesson.press("model");
	assert!(lesson.shows(ctl("menu", "lesson-model-0")) && lesson.shows(ctl("menu", "lesson-model-2")) && !lesson.shows(ctl("menu", "lesson-model-3")));
	assert!(lesson.shows(ctl("menu", "lesson-effort-0")) && lesson.shows(ctl("menu", "lesson-effort-3")) && !lesson.shows(ctl("menu", "lesson-effort-4")));
	let heading = ElementId::Name("txt:menu:lesson-effort-heading".into());
	assert!(lesson.shows(heading.clone()), "Effort label did not show for a model with effort levels");
	let model_top = lesson.bounds(ctl("menu", "lesson-model-2")).top();
	let heading_top = lesson.bounds(heading.clone()).top();
	let effort_top = lesson.bounds(ctl("menu", "lesson-effort-0")).top();
	assert!(heading_top > model_top && heading_top < effort_top, "Effort label must sit between models and slider");

	// Pick High effort on the slider -> updates lesson & sticky default live WITHOUT closing popover.
	lesson.press_on("menu", "lesson-effort-3");
	assert!(lesson.shows(reg("menu:lesson-model")), "clicking the Effort slider must keep the popover open");
	assert_eq!(lesson.read(|page| page.chat_effort.as_deref().map(str::to_owned)), Some("high".to_owned()));
	assert_eq!(lesson.cx.update(|cx| lesson.frame.read(cx).feed().read(cx).data().models.default_effort.clone()), Some("high".into()));

	// Left arrow steps effort down live without closing the popover.
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("left", cx)).unwrap();
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(reg("menu:lesson-model")), "Left arrow on Effort must keep the popover open");
	assert_eq!(lesson.read(|page| page.chat_effort.as_deref().map(str::to_owned)), Some("medium".to_owned()));

	// Switch to Haiku (no effort levels) -> updates both the lesson and the sticky default, closes popover, hides Effort.
	lesson.press_on("menu", "lesson-model-2");
	assert!(!lesson.shows(reg("menu:lesson-model")), "picking a model must close the popover");
	assert_eq!(lesson.read(|page| page.chat_model.as_deref().map(str::to_owned)), Some("haiku".to_owned()));
	assert_eq!(lesson.cx.update(|cx| lesson.frame.read(cx).feed().read(cx).data().models.default_model.clone()), Some("haiku".into()));
	lesson.press("model");
	assert!(!lesson.shows(ctl("menu", "lesson-effort-0")) && !lesson.shows(heading), "a model without effort levels must hide Effort");

	// Reset back to Default -> clears both the lesson's pick and the sticky default.
	lesson.press_on("menu", "lesson-model-0");
	assert_eq!(lesson.read(|page| page.chat_model.clone()), None);
	assert_eq!(lesson.cx.update(|cx| lesson.frame.read(cx).feed().read(cx).data().models.default_model.clone()), None);

	for (width, class) in [(1440., Width::Wide), (1100., Width::Medium), (640., Width::Narrow)] {
		check_lesson_model_at_width(width, class);
	}
}

#[test]
fn open_book_your_turn_and_done_for_today_and_short_windows_fit_with_model_key() {
	// 1. OpenBook Your Turn (Waits::Asking) idle & busy at 1440, 1100, and 1028 wide.
	for (width, class) in [(1440., Width::Wide), (1100., Width::Medium), (1028., Width::Medium)] {
		let mut lesson = Opened::at(width);
		settle(&mut lesson.cx, lesson.window);
		assert!(lesson.shows(ctl("lesson", "model")), "Your Turn idle must show model key at {width}");
		let idle = check_frame_rules(&mut lesson.cx, lesson.window, class, false);
		assert!(idle.is_empty(), "Your Turn idle breaches at {width}:\n{}", idle.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "Your Turn idle asked for frames at {width}");
		headless::picture(&mut lesson.cx, lesson.window, &format!("lesson-your-turn-idle-{}", width as u32));

		lesson.press("hint");
		lesson.play(100);
		assert!(lesson.shows(ctl("lesson", "stop")) && !lesson.shows(ctl("lesson", "model")), "Your Turn asking-busy shows Stop without overflowing model key at {width}");
		let busy = check_frame_rules(&mut lesson.cx, lesson.window, class, false);
		assert!(busy.is_empty(), "Your Turn busy breaches at {width}:\n{}", busy.join("\n"));
		headless::picture(&mut lesson.cx, lesson.window, &format!("lesson-your-turn-busy-{}", width as u32));
		lesson.press("stop");
	}

	// 2. DoneForToday at 720 and 640 wide keeps model key crisp with no stacked next_line.
	for width in [720., 640.] {
		let mut lesson = Opened::at(width);
		lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(Some(NextKey::DoneForToday)), cx)));
		lesson.play(300);
		settle(&mut lesson.cx, lesson.window);
		assert!(lesson.shows(ctl("lesson", "model")), "DoneForToday must show model key at {width}");
		assert!(!lesson.shows(ElementId::Name("txt:lesson:next-line".into())), "narrow DoneForToday must not stack next_line at {width}");
		let breaches = check_frame_rules(&mut lesson.cx, lesson.window, Width::Narrow, false);
		assert!(breaches.is_empty(), "DoneForToday breaches at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "DoneForToday asked for frames at {width}");
		headless::picture(&mut lesson.cx, lesson.window, &format!("lesson-done-{}", width as u32));
	}

	// 3. Short narrow 640x560 falls back cleanly to 2-row writing well so placeholder stays readable.
	let (mut cx, window, frame) = open_in(size(px(640.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let question = Asking::new(lesson_fixture::typed_question());
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(question)), cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
	assert!(breaches.is_empty(), "640x560 written question breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "640x560 written question asked for frames");
	headless::picture(&mut cx, window, "lesson-short-written-640x560");
}

#[test]
fn live_frame_propagates_sticky_picks_between_ask_and_lessons_and_refreshes_on_agent_switch() {
	let made = std::env::temp_dir().join(format!("gs-model-live-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	gs_base::fsx::write_text_atomic(&made.join("data/settings.json"), r#"{"version":3,"general":{"startupSound":false,"sounds":false}}"#).unwrap();
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let claude = FakeAgent::new(Vec::new());
	set_folder_agent(&app, FolderAgent::Claude).unwrap();
	use_runtime(&app, claude.runtime());
	let created = app.stores.chats.create_chat("Bayes' rule", Some("study"), None, None, &[]).unwrap();
	let lesson_id = SharedString::from(created["id"].str_or_empty().to_owned());

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	let wait_until = |cx: &mut HeadlessAppContext, what: &str, check: &dyn Fn(&mut HeadlessAppContext) -> bool| {
		for _ in 0..300 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.run_until_parked();
			let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
			if check(cx) {
				return;
			}
			std::thread::sleep(Duration::from_millis(10));
		}
		panic!("timed out waiting for {what}");
	};

	// Feed::new hydrates agent models/defaults on startup before visiting Ask or a Lesson.
	wait_until(&mut cx, "initial Claude agent models", &|cx| cx.update(|cx| frame.read(cx).feed().read(cx).data().models.agent == Some(FolderAgent::Claude)));

	// Pick Sonnet + High inside the lesson -> persists on disk and propagates to Feed + Ask new chat.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(lesson_id.clone()), cx)));
	settle(&mut cx, window);
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| {
			page.pick_model(Some("sonnet".into()), cx);
			page.pick_effort(Some("high".into()), cx);
		});
	});
	wait_until(&mut cx, "sticky Claude model & effort saved to agent-folder.json", &|_cx| {
		let folder = agent_folder_view(&app);
		folder["model"]["claude"].as_str() == Some("sonnet") && folder["effort"]["claude"].as_str() == Some("high")
	});
	assert_eq!(
		cx.update(|cx| {
			let m = &frame.read(cx).feed().read(cx).data().models;
			(m.default_model.clone(), m.default_effort.clone())
		}),
		(Some("sonnet".into()), Some("high".into()))
	);

	// Navigate to new Study composer -> inherits sticky defaults; resetting to Default clears disk and Feed.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Study(None), cx)));
	settle(&mut cx, window);
	cx.update(|cx| frame.read(cx).ask_page().clone().update(cx, |ask, cx| ask.pick_model(None, cx)));
	wait_until(&mut cx, "Default model reset cleared in agent-folder.json", &|_cx| agent_folder_view(&app)["model"]["claude"].is_null());
	assert_eq!(cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_model.clone()), None);

	// Switch agent Claude -> Codex and emit AgentHealth -> Feed switches agent and drops Claude effort.
	let codex = FakeAgent::new(Vec::new());
	set_folder_agent(&app, FolderAgent::Codex).unwrap();
	use_runtime(&app, codex.codex_runtime());
	app.events.emit(EventKind::AgentHealth, json!({}));
	wait_until(&mut cx, "Feed switched to Codex with clean defaults", &|cx| {
		cx.update(|cx| {
			let m = &frame.read(cx).feed().read(cx).data().models;
			m.agent == Some(FolderAgent::Codex) && m.default_model.is_none() && m.default_effort.is_none()
		})
	});

	let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sessions_word_toggles_sidebar_docked_and_covering_cleanly() {
	use crate::pages::ask::AskFixture;
	use crate::records::ask::{AgentHealthSummary, SessionSummary};
	use gs_core::contracts::chat::ChatKind;

	let now = clock::now_ms();
	let sessions = vec![
		SessionSummary {
			id: CHAT_ID.into(),
			title: "Bayes' rule and false positives".into(),
			kind: ChatKind::Study,
			updated_at: now - 300_000,
			agent: Some("claude".into()),
			model: Some("opus".into()),
			space_id: Some("spc_prob".into()),
			running: false,
			asking: false,
		},
		SessionSummary {
			id: "talk_schedule".into(),
			title: "Plan next week's midterm review".into(),
			kind: ChatKind::Talk,
			updated_at: now - 7_200_000,
			agent: Some("claude".into()),
			model: Some("opus".into()),
			space_id: Some("spc_lin".into()),
			running: false,
			asking: true,
		},
		SessionSummary {
			id: "chat_nospace".into(),
			title: "Logarithms quick drill".into(),
			kind: ChatKind::Study,
			updated_at: now - 172_800_000,
			agent: Some("claude".into()),
			model: None,
			space_id: None,
			running: false,
			asking: false,
		},
	];
	for (width, class, expect_back) in [(1440., Width::Wide, false), (1100., Width::Medium, false), (1000., Width::Medium, false), (640., Width::Narrow, true)] {
		let mut lesson = Opened::at(width);
		let (ask, models) = lesson.cx.update(|cx| {
			let f = lesson.frame.read(cx);
			(f.ask_page().clone(), f.feed().read(cx).data().models.models.clone())
		});
		let seeded = sessions.clone();
		lesson.cx.update(|cx| {
			ask.update(cx, |page, cx| {
				page.set_fixture(
					AskFixture { chats: seeded, active_id: None, active: None, models, health: AgentHealthSummary::default(), earlier: Vec::new() },
					cx,
				);
			});
		});
		settle(&mut lesson.cx, lesson.window);
		assert!(lesson.shows(ctl("head", "sessions")), "Sessions word missing in lesson top bar at {width}");
		assert!(!lesson.shows(ctl("study", "new")), "Sessions sidebar should start collapsed on an active lesson at {width}");
		lesson.press_on("head", "sessions");
		assert!(lesson.shows(ctl("study", "new")), "Sessions sidebar did not open on active lesson at {width}");
		assert_eq!(lesson.shows(ctl("study", "back-lesson")), expect_back, "Back to lesson visibility mismatch at {width}");
		let breaches = check_frame_rules(&mut lesson.cx, lesson.window, class, false);
		assert!(breaches.is_empty(), "Lesson with Sessions sidebar open at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "Lesson with Sessions sidebar asked frames at rest at {width}");
		let reach = tab_order::check_reach(&mut lesson.cx, lesson.window, &lesson.frame);
		assert!(reach.is_empty(), "Lesson with Sessions sidebar Tab reach at {width}:\n{}", reach.join("\n"));
		headless::picture(&mut lesson.cx, lesson.window, &format!("lesson-sessions-open-{}", width as u32));
		lesson.press_on("head", "sessions");
		assert!(!lesson.shows(ctl("study", "new")), "Sessions word did not close sidebar at {width}");
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "Lesson after closing Sessions asked frames at rest at {width}");
	}
}

#[test]
fn sessions_sidebar_plays_nicely_with_lesson_docks_and_activity() {
	use crate::derive::lesson_dock::{DockPanelKind, LessonDocument};
	use crate::records::lesson_panels::LessonStatsData;
	use std::collections::HashMap;
	use std::sync::Arc;

	// 1. Sessions + Activity panel at 1440 (docked beside lesson >= 480px) and 1100 (covers cleanly).
	for (width, class, expect_back) in [(1440., Width::Wide, false), (1100., Width::Medium, true)] {
		let mut lesson = Opened::at(width);
		lesson.press_on("nav", "teacher");
		lesson.press_on("head", "sessions");
		assert!(lesson.shows(ctl("study", "new")), "Sessions did not open with Activity open at {width}");
		assert_eq!(lesson.shows(ctl("study", "back-lesson")), expect_back, "Activity + Sessions covering mode mismatch at {width}");
		let breaches = check_frame_rules(&mut lesson.cx, lesson.window, class, true);
		assert!(breaches.is_empty(), "Lesson + Activity + Sessions at {width}:\n{}", breaches.join("\n"));
		if width == 1440. {
			headless::picture(&mut lesson.cx, lesson.window, "p2-lesson-sessions-activity-1440");
		}
	}

	// 2. Sessions and Lesson Document dock mutually exclude each other cleanly (no 3-way squeeze).
	let mut lesson = Opened::at(1440.);
	let doc = LessonDocument { id: "f_slides".into(), name: "Lecture 4.pdf".into(), path: None, pdf: true, pages: Some(1), aspect: Some(1.29) };
	let pages = HashMap::from([((SharedString::from("f_slides"), 1usize), Arc::<[u8]>::from(&b""[..]))]);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |p, cx| p.set_fixture_panels(vec![doc], pages, Vec::new(), None, LessonStatsData::default(), cx));
	});
	settle(&mut lesson.cx, lesson.window);
	lesson.press_on("head", "document");
	assert_eq!(lesson.cx.update(|cx| lesson.page.read(cx).panels.active_dock()), Some(DockPanelKind::Document));
	lesson.press_on("head", "sessions");
	assert!(lesson.shows(ctl("study", "new")), "Sessions did not open when Document dock was active");
	assert_eq!(lesson.cx.update(|cx| lesson.page.read(cx).panels.active_dock()), None, "Opening Sessions should close Document dock");
	let breaches = check_frame_rules(&mut lesson.cx, lesson.window, Width::Wide, false);
	assert!(breaches.is_empty(), "Lesson after switching Document -> Sessions:\n{}", breaches.join("\n"));
	lesson.press_on("head", "document");
	assert_eq!(lesson.cx.update(|cx| lesson.page.read(cx).panels.active_dock()), Some(DockPanelKind::Document));
	assert!(!lesson.shows(ctl("study", "new")), "Opening Document dock should close Sessions rail");

	// 3. Opening a `[[...]]` source citation while Sessions is open closes Sessions and opens Document.
	lesson.press_on("head", "sessions");
	assert!(lesson.shows(ctl("study", "new")));
	assert!(lesson.cx.update(|cx| lesson.page.update(cx, |p, cx| p.open_source_in_document("Lecture 4.pdf, p. 1", cx))));
	settle(&mut lesson.cx, lesson.window);
	assert_eq!(lesson.cx.update(|cx| lesson.page.read(cx).panels.active_dock()), Some(DockPanelKind::Document));
	assert!(!lesson.shows(ctl("study", "new")), "Opening a source citation should close the Sessions rail");
}
