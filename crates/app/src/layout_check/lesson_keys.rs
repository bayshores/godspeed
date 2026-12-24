//! The lesson's keys, pressed as a learner would: each one changes the lesson as it says, sends
//! answers/steers/approvals, leads to the page it names, or leaves the lesson where it is.

use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Context, ElementId, Entity, Focusable as _, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, ScrollDelta, SharedString, Window, point, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::contracts::chat::ChatKind;
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_core::session::turn_cause::TurnCause;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::json;
use gs_runtime::fake::FakeAgent;
use gs_services::app::agent_folder::{agent_folder_view, set_folder_agent};
use gs_services::app::agents::use_runtime;

use super::lesson_fixture::{self, CHAT_ID, SPACE, choice_right};
use super::lesson_views::{load_arrival, play_for, type_in, type_into};
use super::reach::{click_in_sight, press_counted, show_open_problem};
use super::rules::{self, Found};
use super::screens_first_run::unready_health;
use super::screens_lesson_layout::answered_lesson;
use super::screens_settings_agent::{ready_health, sample_folder};
use super::screens_study::due_question;
use super::scroll_glides::cite;
use super::window_drag::press_plain_bar;
use super::{HEIGHT, WIDE, WIDTHS, check_frame_rules, frames_asked_at_rest, heard, hide_sidebar, label_of, open, open_in, settle, sidebar_shown, tab_order, tab_to, ticked, views};
use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::headless;
use crate::kit::lesson::check_card::told_under_choices;
use crate::kit::pan_zoom::view_id;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Answer, Asking, Block, Enlarged, LessonPage, Waits, Work};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_panels::LessonDialogKind;
use crate::pages::lesson_state::{Failed, TryAgain};
use crate::pages::{Place, SpacePage};
use crate::reading::TeacherText;
use crate::reading::cite::Source;
use crate::records::agent_models::ModelList;
use crate::records::feed::tests::RUNTIME;
use crate::records::lesson::{LessonLoad, LessonRecord, LiveWork, PendingQuestion, StepJump};
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_questions::build_pending_question;
use crate::records::lesson_sheets::{OpenProblem, ProblemChoices, ProblemListItem, VisualFigure};
use crate::view_state::{RightTab, dock_key};
use crate::writing::TypedMath;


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

	/// Presses `key` with the keys where they are.
	fn key(&mut self, key: &str) {
		self.cx.update_window(self.window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut self.cx, self.window);
	}

	/// Tabs to the lesson's `thing`, so it has the keys.
	fn tab_to(&mut self, thing: &str) {
		tab_to(&mut self.cx, self.window, &ctl("lesson", thing));
	}

	/// The choices picked for the waiting question.
	fn picks(&mut self) -> Vec<usize> {
		self.read(|page| if let Waits::Asking(asking) = &page.waits { asking.picked_all.clone() } else { Vec::new() })
	}

	fn stuck(&mut self, menu_item: &str) {
		self.press("hint");
		self.press_on("menu", menu_item);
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
		let viewport = self.bounds(reg("scroll:lesson:column"));
		let mut figure = self.bounds(reg("lesson:figure-image"));
		if figure.intersect(&viewport).size.height < px(40.) {
			let dy = f32::from(viewport.center().y - figure.center().y);
			self.cx
				.update_window(self.window, |_, window, cx| {
					window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(dy))), cx);
					window.render_frame(cx);
					window.render_frame(cx);
				})
				.unwrap();
			figure = self.bounds(reg("lesson:figure-image"));
		}
		// Only the part inside the reading column's scroll viewport is visible above the turn panel.
		let shown = figure.intersect(&viewport);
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
	headless::save_picture(&mut lesson.cx, lesson.window, "c-lesson-keys-find");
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
	assert!(lesson.shows(reg("ow-right:plan")), "wide lesson did not show its right-column Plan card");
	assert!(lesson.shows(ElementId::Name("txt:lesson:plan-3".into())), "the right-column plan did not name every step");
	let ink = lesson.paper("c-lesson-keys-ink");
	lesson.press("as-printed");
	let printed = lesson.paper("c-lesson-keys-plan-printed");
	assert!(ink < 0.1 && printed > 0.6, "near white: {ink} in the look's ink, {printed} as printed");
	lesson.press("as-printed");
	assert!(lesson.paper("c-lesson-keys-ink-again") < 0.1, "the page went back to the look's ink");
	// Narrow (< 960 pt) pins the compact 1-line plan bar above the chat stream.
	let mut narrow = Opened::at(720.);
	assert!(narrow.shows(reg("lesson:narrow-plan-bar")), "narrow planned lesson did not show its 1-line plan bar");
	assert!(narrow.shows(ElementId::Name("cut:lesson:plan-current".into())), "narrow plan bar did not show current step");
	assert!(!narrow.shows(ctl("lesson", "end-plan")), "narrow plan bar should not show End plan");
	// With every step done no step is named as the one in progress.
	narrow.cx.update(|cx| {
		narrow.page.update(cx, |page, cx| {
			page.current = None;
			page.plan_visited.fill(true);
			cx.notify();
		})
	});
	narrow.play(200);
	assert!(narrow.shows(ElementId::Name("txt:lesson:plan-count".into())), "the finished plan lost its count");
	assert!(!narrow.shows(ElementId::Name("cut:lesson:plan-current".into())), "the finished plan still names a step in progress");
}

/// Cmd+Enter comes past the locked Answer key, so the answer itself waits for the teacher.
#[test]
fn no_answer_is_sent_while_the_teacher_works() {
	let mut lesson = Opened::at(WIDE);
	lesson.press(&format!("choice-{}", choice_right()));
	lesson.press("sure-3");
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			let work = Work { turn_live: true, cause: TurnCause::Answer, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
			page.set_fixture_work(Some(work), Vec::new(), cx);
			page.submit_answer(cx);
		})
	});
	assert_eq!(lesson.sent(), None, "the answer was sent while the teacher worked");
	assert_eq!(lesson.picks(), [choice_right()], "the pick was lost");
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_work(None, Vec::new(), cx);
			page.submit_answer(cx);
		})
	});
	assert_eq!(lesson.sent(), Some(Answer::Picked(choice_right())));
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
	let said = [1, 2, 3, 4, 5].map(|level| ticked(&mut lesson.cx, lesson.window, ctl("lesson", &format!("sure-{level}"))));
	assert_eq!(said, [false, false, true, false, false].map(Some), "only the level picked says it is picked, though the ones below it are lit too");
	assert!(lesson.shows(ElementId::Name("txt:lesson:plan-1".into())), "right-column plan step 1 is not shown");
	lesson.press("answer");
	assert_eq!(lesson.sent(), Some(Answer::Picked(wrong)));
	assert!(lesson.busy(), "the teacher did not start on the answer");
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, Some(1), cx)));
	lesson.play(300);
	let (record, lit, done) = lesson.read(|page| (page.blocks.iter().find_map(|block| if let Block::Answered(a) = block { a.verdict } else { None }), page.lit.map(|(step, _)| step), page.done));
	assert_eq!((record, lit, done), (Some(Verdict::Wrong), Some(1), 2), "the verdict, the lit step and the steps done");
	// Once step 1 completes and the plan moves on, clicking step 1 in the right Plan card jumps back to its answer.
	let answer = lesson.read(|page| page.blocks.iter().find_map(|block| if let Block::Answered(a) = block { Some(a.tool_call_id.clone()) } else { None })).unwrap();
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.current = Some(2);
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
	lesson.stuck("lesson-hint");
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
	lesson.stuck("lesson-hint");
	assert_eq!(lesson.plates(), ["Give me a hint"]);
	assert!(lesson.busy(), "the hint was not sent");
	lesson.press("stop");
	assert!(!lesson.busy(), "Stop did not end the turn");
	lesson.stuck("lesson-simpler");
	assert_eq!(lesson.plates(), ["Give me a hint", "Explain it simpler"]);
	lesson.press("stop");
	lesson.stuck("lesson-dont-know");
	assert_eq!(lesson.sent(), Some(Answer::DontKnow));
	lesson.press("stop");
	lesson.press("skip");
	assert!(lesson.read(|page| matches!(page.waits, Waits::Nothing(_))), "Skip on the check card did not dismiss the active check");
}

/// The model key's left edge before a change and on each of the 70 frames after it, which hold a
/// leaving key's fade and then its room's glide.
fn model_key_lefts(lesson: &mut Opened) -> Vec<f32> {
	let mut lefts = vec![f32::from(lesson.bounds(ctl("lesson", "model")).left())];
	for _ in 0..70 {
		super::step_frame(&mut lesson.cx, lesson.window);
		lefts.push(f32::from(lesson.bounds(ctl("lesson", "model")).left()));
	}
	lefts
}

/// That the model key made room by sliding: no frame moves it more than 9% of the way, where an
/// even glide on the key move peaks near 8%.
fn slid(what: &str, lefts: &[f32]) {
	let moved = (lefts[lefts.len() - 1] - lefts[0]).abs();
	let step = lefts.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0., f32::max);
	assert!(moved > 20., "the model key did not make room as {what}: {lefts:.1?}");
	assert!(step <= 0.09 * moved, "the model key jumps {step:.1} of {moved:.1} points in one frame as {what}: {lefts:.1?}");
}

#[test]
fn the_key_beside_stop_slides_as_stop_comes_and_goes() {
	let mut lesson = Opened::at(WIDE);
	lesson.press("hint");
	click_in_sight(&mut lesson.cx, lesson.window, ctl("menu", "lesson-hint"));
	slid("Stop comes", &model_key_lefts(&mut lesson));
	click_in_sight(&mut lesson.cx, lesson.window, ctl("lesson", "stop"));
	slid("Stop goes", &model_key_lefts(&mut lesson));
}

/// Send takes no room until there is something to send: the first letter typed brings it in and
/// the model key slides aside for it, and clearing the box slides it back.
#[test]
fn the_key_beside_send_slides_as_send_comes_and_goes() {
	let mut lesson = Opened::at(WIDE);
	assert!(!lesson.shows(ctl("lesson", "send")), "an empty box shows Send");
	let input = lesson.read(|page| page.writing.clone());
	lesson.cx.update_window(lesson.window, |_, window, cx| {
		let input = input.read(cx).input().clone();
		input.update(cx, |input, cx| input.focus(window, cx));
		window.input("A", cx);
	})
	.unwrap();
	slid("Send comes", &model_key_lefts(&mut lesson));
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("backspace", cx)).unwrap();
	slid("Send goes", &model_key_lefts(&mut lesson));
}

#[test]
fn the_key_beside_next_slides_as_next_first_comes() {
	let mut lesson = Opened::at(WIDE);
	assert!(!lesson.shows(ctl("lesson", "next")), "the chat opened with Next already shown");
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(Some(NextKey::Go("Next problem".into()))), cx)));
	slid("Next first comes", &model_key_lefts(&mut lesson));
}

#[test]
fn esc_on_the_page_stops_the_reply_then_asks_before_skipping_the_question() {
	let mut lesson = Opened::at(WIDE);
	let escape = |lesson: &mut Opened| {
		lesson.cx.update_window(lesson.window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut lesson.cx, lesson.window);
	};
	// First Esc while Stuck? menu is open closes only the menu.
	lesson.press("hint");
	assert!(lesson.shows(reg("menu:lesson-stuck")), "Stuck? menu did not open");
	escape(&mut lesson);
	assert!(!lesson.shows(reg("menu:lesson-stuck")), "Esc did not close Stuck? menu");
	assert!(lesson.read(|page| page.panels.dialog.is_none()), "Esc closing Stuck? menu should not open skip dialog");
	// Send a hint -> Esc stops the running reply without opening the skip dialog -> second Esc asks to skip.
	lesson.stuck("lesson-hint");
	assert!(lesson.busy(), "the hint was not sent");
	escape(&mut lesson);
	assert!(!lesson.busy(), "Esc did not stop the reply");
	assert!(lesson.read(|page| page.panels.dialog.is_none()), "Esc stopped the reply and asked too");
	escape(&mut lesson);
	assert!(lesson.read(|page| matches!(page.panels.dialog.as_ref().map(|d| &d.kind), Some(LessonDialogKind::SkipQuestion))), "Esc did not ask to skip the question");
}

/// Puts a message with `files` at the chat's end and gives its place among the blocks.
fn show_sent_files(lesson: &mut Opened, files: Vec<LearnerFile>) -> usize {
	let at = lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).push(Block::Plate("Is this right?".into(), files));
			cx.notify();
			page.blocks.len() - 1
		})
	});
	lesson.play(300);
	at
}

/// A sent PDF whose file is no longer on the computer.
fn gone_pdf() -> LearnerFile {
	LearnerFile::Pdf { name: "Week 3 notes.pdf".into(), path: "/g/files/week-3.pdf".into() }
}

/// A small picture's bytes, as a learner sends one.
pub(super) fn picture_png() -> Vec<u8> {
	let mut png = Vec::new();
	image::RgbaImage::from_pixel(120, 64, image::Rgba([200, 60, 60, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
	png
}

fn sent_picture() -> LearnerFile {
	LearnerFile::Picture(picture_png().into())
}

#[test]
fn a_sent_pdf_that_is_gone_says_so_when_pressed() {
	let mut lesson = Opened::at(WIDE);
	let at = show_sent_files(&mut lesson, vec![gone_pdf()]);
	lesson.press(&format!("msg-pdf-{at}-0"));
	let notices = lesson.cx.update(|cx| lesson.frame.read(cx).notice_words());
	assert_eq!(notices, vec![SharedString::from("Can't find this file on your computer.")]);
}

#[test]
fn a_sent_picture_shows_under_the_words_opens_full_size_and_esc_closes_only_it() {
	let mut lesson = Opened::at(WIDE);
	let at = show_sent_files(&mut lesson, vec![sent_picture(), gone_pdf()]);
	let drawn = |lesson: &mut Opened, id: ElementId| lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(drawn(&mut lesson, ctl("lesson", &format!("msg-picture-{at}-0"))), "the picture is not drawn under the words");
	assert!(drawn(&mut lesson, ctl("lesson", &format!("msg-pdf-{at}-1"))), "the PDF chip is not drawn");
	lesson.press(&format!("msg-picture-{at}-0"));
	lesson.play(400);
	assert!(drawn(&mut lesson, "picture-overlay".into()), "a click did not show the picture full size");
	headless::save_picture(&mut lesson.cx, lesson.window, "lesson-picture-full-size");
	press_counted(&mut lesson.cx, lesson.window, &"picture-overlay".into(), 2);
	lesson.play(400);
	assert!(drawn(&mut lesson, "picture-overlay".into()), "the second press of a double-click closed the picture it had opened");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("escape", cx)).unwrap();
	lesson.play(400);
	assert!(!drawn(&mut lesson, "picture-overlay".into()), "Esc did not close the picture");
	assert!(lesson.read(|page| page.panels.dialog.is_none()), "Esc reached the lesson too");
}

/// The question waits behind the picture, so no key there may change its answer unseen.
#[test]
fn keys_pressed_over_a_sent_picture_leave_the_question_alone() {
	let mut lesson = Opened::at(WIDE);
	let at = show_sent_files(&mut lesson, vec![sent_picture()]);
	let answer = |lesson: &mut Opened| {
		lesson.read(|page| {
			let Waits::Asking(asking) = &page.waits else { panic!("no question waits") };
			(asking.picked_all.clone(), asking.walked, asking.sure)
		})
	};
	lesson.key("2");
	let picked = answer(&mut lesson);
	assert_eq!(picked.0, [1]);
	lesson.press(&format!("msg-picture-{at}-0"));
	lesson.play(400);
	for key in ["space", "1", "down", "right"] {
		lesson.key(key);
	}
	assert_eq!(answer(&mut lesson), picked, "a key changed the answer behind the picture");
	assert!(lesson.shows("picture-overlay".into()), "a key closed the picture");
	lesson.key("escape");
	lesson.play(400);
	lesson.key("1");
	assert_eq!(answer(&mut lesson).0, [0], "the keys do not reach the question once the picture is closed");
}

/// A long chat leaves out the rows far above the part in view. The picture stays when the growing
/// reply takes its message's row away, and closing it gives the keys back to the writing box.
#[test]
fn a_full_size_picture_stays_when_the_reply_grows_past_its_row() {
	let mut lesson = Opened::at(WIDE);
	answered_lesson(&mut lesson.cx, &lesson.page);
	let at = show_sent_files(&mut lesson, vec![sent_picture()]);
	type_in(&mut lesson.cx, lesson.window, &lesson.page, "And this one");
	let picture = format!("msg-picture-{at}-0");
	lesson.press(&picture);
	lesson.play(400);
	assert!(lesson.shows("picture-overlay".into()), "a click did not show the picture full size");
	let page = lesson.page.clone();
	lesson.cx.update(|cx| {
		let reply: Vec<Block> = (0..20)
			.map(|part| {
				let words = format!("Part {part}: a thorough worked derivation explaining why conditional probability shifts under new evidence across repeated observations.");
				Block::Passage { label: None, text: cx.new(|cx| TeacherText::new(&words, None, cx)) }
			})
			.collect();
		page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).extend(reply);
			page.set_fixture_scrolled_up(false, cx);
		});
	});
	lesson.play(1000);
	let row = lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(ctl("lesson", &picture)).is_some()).unwrap();
	assert!(!row, "the picture's row is still drawn, so this shows nothing");
	assert!(lesson.shows("picture-overlay".into()), "the picture closed by itself as the reply grew");
	lesson.key("escape");
	lesson.play(400);
	assert!(!lesson.shows("picture-overlay".into()), "Esc did not close the picture");
	let typing = lesson.cx.update_window(lesson.window, |_, window, cx| page.read(cx).writing.read(cx).input().read(cx).focus_handle(cx).is_focused(window)).unwrap();
	assert!(typing, "the writing box did not get the keys back");
}

/// A picture has no words of its own, so its key says to a screen reader what it opens, and which
/// one when a message has several.
#[test]
fn a_sent_picture_says_which_one_it_opens() {
	let mut lesson = Opened::at(WIDE);
	for (files, names) in [
		(vec![sent_picture(), gone_pdf()], vec![(0, "Open the picture")]),
		(vec![sent_picture(), gone_pdf(), sent_picture()], vec![(0, "Open picture 1"), (2, "Open picture 2")]),
	] {
		let at = show_sent_files(&mut lesson, files);
		for (n, name) in names {
			assert_eq!(label_of(&mut lesson.cx, lesson.window, ctl("lesson", &format!("msg-picture-{at}-{n}"))).as_deref(), Some(name));
		}
	}
}

/// The chat is read again several times in a turn, each time with the picture's bytes made anew.
#[test]
fn a_sent_picture_keeps_its_bytes_when_the_chat_is_read_again() {
	let mut lesson = Opened::at(WIDE);
	let mut read_again = || {
		let mut record = lesson_fixture::plain_chat_record(CHAT_ID, "Bayes' rule", Some(SPACE), false);
		record.items = vec![RecordItem::Learner("Is this right?".into(), vec![LearnerFile::Picture(vec![1u8, 2, 3].into())])];
		lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.apply_record(record, false, cx)));
		lesson
			.read(|page| page.blocks.iter().find_map(|block| if let Block::Plate(_, files) = block { files.first().cloned() } else { None }))
			.expect("the sent picture is in the chat")
	};
	let (LearnerFile::Picture(first), LearnerFile::Picture(again)) = (read_again(), read_again()) else { panic!("the sent file is not a picture") };
	assert!(std::sync::Arc::ptr_eq(&first, &again), "the picture's bytes were replaced, so it is decoded again and blinks");
}

/// Puts a figure at the chat's end and gives its place among the blocks.
fn show_a_figure(lesson: &mut Opened, svg: &'static str) -> usize {
	let at = lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).push(Block::Visual(VisualFigure { tool_call_id: "vis_1".into(), svg: svg.into(), failed: None }));
			cx.notify();
			page.blocks.len() - 1
		})
	});
	lesson.play(300);
	at
}

/// A stored figure that is good HTML and not good XML cannot be drawn here. Its place says so.
#[test]
fn a_stored_figure_that_cannot_be_drawn_says_so() {
	let mut lesson = Opened::at(WIDE);
	let at = show_a_figure(&mut lesson, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 160"><text x="20" y="80">a&nbsp;b</text></svg>"#);
	let notice = reg(&format!("lesson:visual-{at}-failed"));
	let drawn = lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(notice).is_some()).unwrap();
	assert!(drawn, "nothing stands where the figure should be");
}

/// Puts a figure at the chat's end and presses its Enlarge key.
fn enlarge_a_figure(lesson: &mut Opened) {
	let at = show_a_figure(lesson, r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="160"><rect width="320" height="160" fill="var(--ink, #222)"/></svg>"#);
	lesson.press(&format!("visual-{at}-open"));
	lesson.play(400);
	assert!(lesson.read(|page| matches!(page.enlarged, Some((Enlarged::Figure(..), _, _)))), "Enlarge did not enlarge the figure");
}

#[test]
fn a_figure_enlarges_and_esc_closes_it() {
	let mut lesson = Opened::at(WIDE);
	enlarge_a_figure(&mut lesson);
	assert!(lesson.shows(view_id("figure-focus")), "the enlarged figure is not drawn");
	headless::save_picture(&mut lesson.cx, lesson.window, "lesson-figure-fullscreen");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("escape", cx)).unwrap();
	lesson.play(400);
	assert!(lesson.read(|page| page.enlarged.is_none()), "Esc did not close the enlarged figure");
}

/// A press on the top bar takes the keys out of the enlarged view. Esc still closes the view, and
/// the reply under it runs on.
#[test]
fn esc_closes_the_enlarged_view_after_a_press_on_the_top_bar() {
	let mut lesson = Opened::at(WIDE);
	lesson.stuck("lesson-hint");
	enlarge_a_figure(&mut lesson);
	press_plain_bar(&mut lesson.cx, lesson.window);
	settle(&mut lesson.cx, lesson.window);
	let keys = lesson.read(|page| page.enlarged.as_ref().map(|(_, open, _)| open.keys())).expect("the press on the top bar closed the view");
	assert!(!lesson.cx.update_window(lesson.window, |_, window, _| keys.is_focused(window)).unwrap(), "the press on the top bar left the keys in the view");
	assert!(lesson.busy(), "no reply runs under the view");
	lesson.key("escape");
	lesson.play(400);
	assert!(lesson.read(|page| page.enlarged.is_none()), "Esc did not close the enlarged figure");
	assert!(lesson.busy(), "the Esc that closed the view stopped the reply under it too");
}

/// Find searches the chat, so it closes the enlarged view that covers it, and takes the keys.
#[test]
fn find_closes_the_enlarged_view_and_takes_the_keys() {
	let mut lesson = Opened::at(WIDE);
	enlarge_a_figure(&mut lesson);
	lesson.key("secondary-f");
	lesson.play(400);
	assert!(lesson.read(|page| page.enlarged.is_none()), "Find left the enlarged figure over the chat it searches");
	let field = lesson.read(|page| page.find.as_ref().map(|find| find.field.clone())).expect("Find did not open");
	assert!(lesson.cx.update_window(lesson.window, |_, window, cx| field.read(cx).focus_handle(cx).is_focused(window)).unwrap(), "Find's field does not have the keys");
	lesson.key("escape");
	assert!(lesson.read(|page| page.find.is_none()), "Esc did not close Find");
}

#[test]
fn words_sent_while_the_teacher_works_steer_it_and_stop_takes_the_answer_back() {
	let mut lesson = Opened::at(WIDE);
	lesson.press(&format!("choice-{}", choice_right()));
	lesson.press("answer");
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
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::Go("Continue".into()))), cx);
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
fn a_homework_lesson_has_no_go_ahead_and_its_row_opens_any_problem() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_problems(homework(&[("1", true), ("2", false), ("3", false)]), cx)));
	lesson.play(300);
	assert!(lesson.read(|page| matches!(page.waits, Waits::Nothing(None))), "a lesson with a problem list showed a key to go on");
	assert!(!lesson.shows(ctl("lesson", "next")), "a lesson with a problem list showed a key to go on");
	assert!(lesson.shows(reg("ow-right:plan")), "wide homework lesson does not show its right-column Plan card");
	assert_eq!(heard(&mut lesson.cx, lesson.window, &ctl("lesson", "problem-3")).as_deref(), Some("3, Title of 3"), "the right-column plan does not show each problem");
	lesson.press("problem-3");
	assert!(lesson.busy(), "picking a problem did not open it");
	lesson.press("stop");
	// Narrow (< 960 pt) names the next problem inside the compact 1-line plan bar.
	let mut narrow = Opened::at(720.);
	narrow.cx.update(|cx| narrow.page.update(cx, |page, cx| page.set_fixture_problems(homework(&[("1", true), ("2", false), ("3", false)]), cx)));
	narrow.play(300);
	assert!(narrow.shows(ElementId::Name("cut:lesson:plan-current".into())), "narrow plan bar does not name the next problem");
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
		test: None,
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

/// The key pressed is the one that acts, though the number keys walked on a choice before it.
#[test]
fn enter_and_space_press_the_control_with_the_keys_and_not_the_walked_choice() {
	let mut lesson = Opened::at(WIDE);
	lesson.key("2");
	lesson.tab_to("sure-4");
	lesson.key("space");
	assert_eq!(lesson.picks(), [1], "Space on How sure changed the pick");
	assert_eq!(lesson.read(|page| if let Waits::Asking(asking) = &page.waits { asking.sure } else { None }), Some(4), "Space did not press How sure");
	lesson.tab_to("skip");
	lesson.key("enter");
	assert_eq!(lesson.sent(), None, "Enter on Skip sent the picked choice");
	assert!(lesson.read(|page| matches!(page.waits, Waits::Nothing(_))), "Enter on Skip did not skip the question");
}

/// The question behind an open menu or pop-up card holds still, and takes its keys back after.
#[test]
fn the_questions_keys_do_nothing_behind_an_open_menu_or_the_stats_card() {
	let mut lesson = Opened::at(WIDE);
	let answer = |lesson: &mut Opened| {
		let sure = lesson.read(|page| if let Waits::Asking(asking) = &page.waits { asking.sure } else { None });
		(lesson.picks(), sure, lesson.sent())
	};
	lesson.key("1");
	let before = answer(&mut lesson);
	assert_eq!(before.0, [0], "1 did not pick the first choice");

	lesson.press_on("head", "more");
	assert!(lesson.shows(reg("menu:lesson-more")), "More did not open the lesson's menu");
	for key in ["2", "right"] {
		lesson.key(key);
		assert_eq!(answer(&mut lesson), before, "{key} changed the answer behind the open menu");
	}

	lesson.press_on("menu", "lesson-stats");
	assert!(lesson.shows(reg("card:lesson-stats")), "Lesson stats did not open");
	for key in ["2", "enter"] {
		lesson.key(key);
		assert_eq!(answer(&mut lesson), before, "{key} changed or sent the answer behind Lesson stats");
	}

	lesson.key("escape");
	assert!(!lesson.shows(reg("card:lesson-stats")), "Esc did not close Lesson stats");
	lesson.key("2");
	assert_eq!(lesson.picks(), [1], "2 picked nothing once the card was closed");
}

#[test]
fn space_after_an_arrow_picks_the_choice_walked_to() {
	let mut lesson = Opened::at(WIDE);
	lesson.tab_to("choice-0");
	lesson.key("down");
	lesson.key("space");
	assert_eq!(lesson.picks(), [1], "Space did not pick the choice the arrow walked to");
}

/// Lines pasted from the middle of a program go to the teacher as the box showed them.
#[test]
fn pasted_code_is_sent_with_the_indentation_of_its_first_line() {
	let mut lesson = Opened::at(WIDE);
	let page = lesson.page.clone();
	lesson.cx.update(|cx| page.update(cx, |page, cx| page.writing.update(cx, |box_, cx| box_.set_text("\n        total += i\n    return total\n".to_owned(), cx))));
	settle(&mut lesson.cx, lesson.window);
	lesson.press("send");
	let sent = lesson.read(|page| page.blocks.iter().rev().find_map(|block| if let Block::Plate(words, _) = block { Some(words.clone()) } else { None }));
	assert_eq!(sent.as_deref(), Some("        total += i\n    return total"));
}

#[test]
fn a_double_click_on_a_choice_leaves_it_picked() {
	let mut lesson = Opened::at(WIDE);
	for click_count in [1, 2] {
		press_counted(&mut lesson.cx, lesson.window, &ctl("lesson", "choice-1"), click_count);
	}
	assert_eq!(lesson.picks(), [1], "the second press took the pick back");
	press_counted(&mut lesson.cx, lesson.window, &ctl("lesson", "choice-1"), 1);
	assert!(lesson.picks().is_empty(), "a later press of its own takes the pick back");
}

#[test]
fn enter_on_a_choice_picked_with_space_sends_it() {
	let mut lesson = Opened::at(WIDE);
	lesson.tab_to("choice-0");
	lesson.key("space");
	assert_eq!(lesson.picks(), [0], "Space did not pick the choice with the keys");
	lesson.key("enter");
	assert_eq!(lesson.sent(), Some(Answer::Picked(0)));
}

/// The answer's box leaves the screen with the keys in it, and the page takes them back.
#[test]
fn the_apps_keys_work_after_a_written_answer_is_sent_from_its_box() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(lesson_fixture::typed_question()))), cx)));
	lesson.play(300);
	let answer_box = lesson.read(|page| page.written_input.clone());
	type_into(&mut lesson.cx, lesson.window, &answer_box, "One half, since both groups are the same size.");
	lesson.key("secondary-enter");
	assert!(lesson.sent().is_some(), "the written answer was not sent");
	let shown = sidebar_shown(&mut lesson.cx, lesson.window);
	lesson.key("secondary-b");
	assert_ne!(sidebar_shown(&mut lesson.cx, lesson.window), shown, "the sidebar's key did nothing once the answer's box was gone");
}

#[test]
fn a_lessons_panel_is_there_when_a_lesson_opens_again() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.toggle_document(cx)));
	lesson.cx.run_until_parked();
	let mut view = lesson.cx.update(|cx| lesson.frame.read(cx).view_state().clone());
	let dock = view.kept(&dock_key(CHAT_ID)).cloned().expect("the lesson's panel was not kept");
	assert_eq!(dock["panel"].as_str(), Some("document"));
	view.kept.insert(dock_key("chat_other"), dock);
	let shown = lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.open_chat("chat_other".into(), None, None, Vec::new(), &view, cx);
			page.panels.document_asked
		})
	});
	assert!(shown, "the kept panel did not come back");
}

#[test]
fn continue_ideas_and_up_next_work_as_labeled() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::Go("Continue".into()))), cx);
		});
	});
	lesson.play(300);
	// A pick from Ideas starts the teacher at once and puts nothing on the learner's side.
	let plates = lesson.plates().len();
	lesson.press("ideas");
	let card = lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(reg("menu:lesson-ideas")).map(|card| card.bounds())).unwrap();
	let row = lesson.cx.update_window(lesson.window, |_, window, _| window.find(reg("lesson:writing")).bounds()).unwrap();
	assert!(card.is_some_and(|card| card.bottom() <= row.bottom()), "the Ideas list did not open upward from the writing row");
	headless::save_picture(&mut lesson.cx, lesson.window, "c-lesson-ideas-1500");
	// The teacher's working mark is drawn on the first frame after the press.
	let (marked, ideas_off) = lesson
		.cx
		.update_window(lesson.window, |_, window, cx| {
			window.click(ctl("menu", "lesson-ideas-row-1"), cx);
			window.render_frame(cx);
			(window.try_find(reg("lesson:wait")).is_some(), window.try_find(ctl("lesson", "ideas")).and_then(|key| key.disabled()))
		})
		.unwrap();
	assert!(marked, "a pick from Ideas showed nothing at work on its own frame");
	assert_eq!(ideas_off, Some(true), "Ideas did not wait, inactive in its place, while the teacher works");
	lesson.play(300);
	assert_eq!(lesson.plates().len(), plates, "a pick from Ideas put a message on the learner's side");
	assert!(lesson.read(LessonPage::busy), "a pick from Ideas did not start the teacher");
	lesson.press("stop");
	type_in(&mut lesson.cx, lesson.window, &lesson.page, "Why does the base rate matter?");
	lesson.press("send");
	assert_eq!(lesson.plates().last().map(String::as_str), Some("Why does the base rate matter?"));
	lesson.press("stop");
	// With a problem open, Ideas aims at it first; its name row turns the list into the targets in
	// place, and a target turns it back into that target's rows.
	let problem = OpenProblem { tool_call_id: "p1".into(), number: Some("2".into()), statement: "Which is larger?".into(), part: None, piece: None, choices: None, figure: None, test: None };
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
	lesson.play(300);
	lesson.press("ideas");
	lesson.press_on("menu", "lesson-ideas-target");
	let shown = |lesson: &mut Opened, thing: &str| lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(ctl("menu", thing)).is_some()).unwrap();
	assert!(shown(&mut lesson, "lesson-ideas-target-1") && !shown(&mut lesson, "lesson-ideas-row-0"), "the name row did not turn the list into the targets");
	lesson.press_on("menu", "lesson-ideas-target-1");
	assert!(shown(&mut lesson, "lesson-ideas-row-0") && shown(&mut lesson, "lesson-ideas-target"), "a target did not show its rows under its name");
	lesson.press("ideas");
	// Under a question the learner must answer first, Ideas stays: a pick goes beside it, or skips it when the pick asks.
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(lesson_fixture::typed_question()))), cx)));
	lesson.play(300);
	let ideas_off = lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(ctl("lesson", "ideas")).map(|key| key.disabled() == Some(true))).unwrap();
	assert_eq!(ideas_off, Some(false), "Ideas went away or went inactive under a question that must be answered");
	// A topic's end shows Up next in the column with no key to press; the lesson's end shows its
	// line in the foot, again with no key.
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_open_problem(None, cx);
			page.set_fixture_waits(Waits::Nothing(None), cx);
			std::rc::Rc::make_mut(&mut page.blocks).push(Block::UpNext { title: "Base rates".into() });
			page.following = true;
			cx.notify();
		})
	});
	lesson.play(300);
	let at = lesson.read(|page| page.blocks.len() - 1);
	assert!(lesson.shows(reg(&format!("lesson:up-next-{at}"))), "the Up next card did not render");
	assert!(!lesson.shows(ctl("lesson", "next")), "a topic's end showed a key to press");
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.done = 4;
			page.at_end = true;
			page.set_fixture_waits(Waits::Nothing(None), cx);
		});
	});
	lesson.play(600);
	assert!(lesson.shows(ElementId::Name("txt:lesson:end-line".into())), "the lesson's end line did not show");
	assert!(!lesson.shows(ctl("lesson", "next")), "the lesson's end showed a key to press");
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
		lesson.page.update(cx, |page, cx| page.set_fixture_failure(Some(Failed::line("Network error")), cx));
	});
	lesson.play(300);
	assert!(lesson.shows(ctl("lesson", "retry")), "Try again key did not appear");
	lesson.press("retry");
	assert!(lesson.read(|page| page.failure.is_none()), "Try again did not clear failure");
	assert_eq!(lesson.read(|page| page.work.as_ref().map(|work| work.cause)), Some(TurnCause::Retry), "Try again did not start a retry turn");
}

/// A reload of the lesson, holding `record` when given and the record's own saved failure.
fn reload(record: Option<LessonRecord>, failure: Option<&str>) -> LessonLoad {
	LessonLoad { record, model: None, effort: None, extras: Default::default(), work: Default::default(), failure: failure.map(SharedString::from), running: false }
}

/// The load that finds the teacher's turn over brings the go-ahead key and the + key with it. Work
/// that ends before its record is read gives back the + key alone: the key waits for the record.
#[test]
fn the_go_ahead_and_plus_come_back_with_the_load_that_ends_the_turn() {
	let given_up = || LessonRecord { teacher_spoke: true, after_give_up: true, ..lesson_fixture::empty_record() };
	let mut lesson = Opened::at(WIDE);
	let page = lesson.page.clone();
	let begin = |lesson: &mut Opened| {
		lesson.cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.apply_record(given_up(), true, cx);
				let work = LiveWork { live: true, cause: Some(TurnCause::Message), ..Default::default() };
				page.apply_work(work, true, cx);
				page.set_fixture_waits(Waits::Nothing(None), cx);
			})
		});
		assert_eq!(lesson.next_and_plus(), (None, false), "a running turn left a key to press");
	};
	let go = || Some(NextKey::Go("Continue".into()));

	begin(&mut lesson);
	lesson.cx.update(|cx| page.update(cx, |page, cx| page.apply_load(reload(Some(given_up()), None), cx)));
	assert_eq!(lesson.next_and_plus(), (go(), true), "the load that ended the turn left a key out");

	begin(&mut lesson);
	lesson.cx.update(|cx| page.update(cx, |page, cx| page.apply_work(LiveWork::default(), false, cx)));
	assert_eq!(lesson.next_and_plus(), (None, true), "the work's end alone");
	lesson.cx.update(|cx| page.update(cx, |page, cx| page.apply_load(reload(Some(given_up()), None), cx)));
	assert_eq!(lesson.next_and_plus(), (go(), true), "the record after the work's end");
}

impl Opened {
	/// The key that moves the lesson on, and whether the + key can be pressed.
	fn next_and_plus(&mut self) -> (Option<NextKey>, bool) {
		self.cx.update(|cx| {
			let page = self.page.read(cx);
			let next = if let Waits::Nothing(next) = &page.waits { next.clone() } else { None };
			(next, page.writing.read(cx).attach_allowed())
		})
	}

	fn keep_failure(&mut self, kept: &Failed, then: &dyn Fn(&mut LessonPage, &mut gpui_kit::Context<LessonPage>)) -> Option<Failed> {
		self.cx.update(|cx| {
			self.page.update(cx, |page, cx| {
				page.set_fixture_failure(Some(kept.clone()), cx);
				then(page, cx);
			})
		});
		self.read(|page| page.failure.clone())
	}
}

#[test]
fn a_pick_kept_for_try_again_lives_and_goes_with_its_line() {
	let mut lesson = Opened::at(WIDE);
	let kept = Failed { line: "Network error".into(), again: TryAgain::Pick(IdeaPick::QuizMe, IdeaOn::Chat("Sets".into())) };

	// A reload keeps the line and its pick together, even when the record still holds an older
	// turn's failure: the pick never reached the record, so it is the newer one.
	assert_eq!(lesson.keep_failure(&kept, &|page, cx| page.apply_load(reload(None, None), cx)), Some(kept.clone()), "a reload parted the pick from its line");
	assert_eq!(lesson.keep_failure(&kept, &|page, cx| page.apply_load(reload(None, Some("Turn failed")), cx)), Some(kept.clone()), "an older saved failure took the pick's place");

	// The go-ahead drops both.
	assert_eq!(lesson.keep_failure(&kept, &|page, cx| page.send_go_ahead(cx)), None, "the go-ahead left the kept pick");
	// Stop comes into the row as the turn starts.
	lesson.play(300);
	lesson.press("stop");

	// A turn begun elsewhere, a job's result waking the teacher or a line typed in the terminal,
	// reaches the page as TurnStarted, and drops both.
	assert_eq!(lesson.keep_failure(&kept, &|page, cx| page.turn_started(CHAT_ID.into(), cx)), None, "a turn begun elsewhere left the kept pick");

	// Try again sends the kept pick, as the learner's pick and not a plain retry, and the line goes with it.
	lesson.keep_failure(&kept, &|_, _| {});
	lesson.play(300);
	lesson.press("retry");
	assert!(lesson.read(|page| page.failure.is_none()), "Try again left its line");
	assert_eq!(lesson.read(|page| page.work.as_ref().map(|work| work.cause)), Some(TurnCause::Message), "Try again sent a retry in place of the kept pick");
}

/// A line about words that never reached the record is about nothing the record can clear, and only
/// a failed reply's own line follows the record.
#[test]
fn a_line_outlives_a_reload_only_while_the_record_cannot_know_of_it() {
	let mut lesson = Opened::at(WIDE);
	let saved = Failed::line("Turn failed");
	let unsent = Failed { line: "Can't read cut.jpg.".into(), again: TryAgain::SendBox };
	let keyless = Failed { line: "Couldn't save your review answer.".into(), again: TryAgain::Nothing };
	for kept in [&unsent, &keyless] {
		assert_eq!(lesson.keep_failure(kept, &|page, cx| page.apply_load(reload(None, None), cx)).as_ref(), Some(kept), "a reload took the line away");
	}
	assert_eq!(lesson.keep_failure(&unsent, &|page, cx| page.apply_load(reload(None, Some("Turn failed")), cx)), Some(unsent), "an older failed reply took the place of the unsent words' line");
	assert_eq!(lesson.keep_failure(&keyless, &|page, cx| page.apply_load(reload(None, Some("Turn failed")), cx)), Some(saved.clone()), "a line with no key hid the failed reply's Try again");
	assert_eq!(lesson.keep_failure(&saved, &|page, cx| page.apply_load(reload(None, None), cx)), None, "a failed reply's line outlived the failure");
}

/// Try again sends what was refused, which waits in the box, and asks for a failed reply without
/// sending what the learner typed since.
#[test]
fn try_again_sends_the_box_after_a_refusal_and_leaves_it_after_a_failed_reply() {
	let mut lesson = Opened::at(WIDE);
	let fail = |lesson: &mut Opened, again: TryAgain| {
		lesson.keep_failure(&Failed { line: "It failed.".into(), again }, &|_, _| {});
		lesson.play(300);
	};

	fail(&mut lesson, TryAgain::SendBox);
	lesson.press("retry");
	assert!(!lesson.busy() && lesson.read(|page| page.failure.is_none()), "Try again over an emptied box started a turn or left the line");

	type_in(&mut lesson.cx, lesson.window, &lesson.page, "What about Friday?");
	fail(&mut lesson, TryAgain::SendBox);
	lesson.press("retry");
	assert_eq!(lesson.read(|page| page.work.as_ref().map(|work| work.cause)), Some(TurnCause::Message), "Try again did not send the refused words");
	assert_eq!(lesson.plates().iter().filter(|words| *words == "What about Friday?").count(), 1);
	lesson.play(300);
	lesson.press("stop");

	type_in(&mut lesson.cx, lesson.window, &lesson.page, "Half a tho");
	fail(&mut lesson, TryAgain::Reply);
	lesson.press("retry");
	assert_eq!(lesson.read(|page| page.work.as_ref().map(|work| work.cause)), Some(TurnCause::Retry), "Try again did not ask for the reply again");
	let page = lesson.page.clone();
	assert_eq!(lesson.cx.update(|cx| page.read(cx).writing.read(cx).text(cx)), "Half a tho", "Try again took the words still being typed");
}

#[test]
fn a_line_with_nothing_to_try_shows_no_key() {
	let mut lesson = Opened::at(WIDE);
	lesson.keep_failure(&Failed { line: "Couldn't save your review answer.".into(), again: TryAgain::Nothing }, &|_, _| {});
	lesson.play(600);
	assert!(lesson.shows(reg("lesson:error")), "the line did not show");
	assert!(!lesson.shows(ctl("lesson", "retry")), "Try again showed with nothing to try");
}

/// While the agent cannot run, the key that fixes it stands over the writing row. It takes a failed
/// reply's place, as trying again cannot work, and the line is back once it can.
#[test]
fn the_agents_setup_card_shows_while_the_agent_cannot_run_in_place_of_a_failed_reply() {
	for (width, class) in WIDTHS {
		let mut lesson = Opened::at(width);
		let setup = lesson.read(|page| page.setup.clone());
		lesson.cx.update(|cx| setup.update(cx, |setup, cx| setup.set_fixture(Some(unready_health()), Some(sample_folder()), None, cx)));
		lesson.play(600);
		assert!(lesson.shows(reg("agent:compact")), "the setup card did not show at {width}");
		lesson.keep_failure(&Failed::line("Claude Code isn't signed in."), &|_, _| {});
		lesson.play(600);
		assert!(lesson.shows(reg("agent:compact")), "the setup card left at {width}");
		assert!(!lesson.shows(reg("lesson:error")) && !lesson.shows(ctl("lesson", "retry")), "the line stayed beside the setup card at {width}");
		let breaches = check_frame_rules(&mut lesson.cx, lesson.window, class);
		assert!(breaches.is_empty(), "setup card over the writing row at {width}:\n{}", breaches.join("\n"));

		lesson.keep_failure(&Failed { line: "Can't read cut.jpg.".into(), again: TryAgain::SendBox }, &|_, _| {});
		lesson.play(600);
		assert!(lesson.shows(reg("lesson:error")) && lesson.shows(reg("agent:compact")), "the setup card hid why the words were refused at {width}");

		lesson.keep_failure(&Failed::line("Claude Code isn't signed in."), &|_, _| {});
		lesson.cx.update(|cx| setup.update(cx, |setup, cx| setup.set_fixture(Some(ready_health()), Some(sample_folder()), None, cx)));
		lesson.play(600);
		assert!(lesson.shows(ctl("lesson", "retry")) && !lesson.shows(reg("agent:compact")), "Try again did not come back at {width}");
	}
}

#[test]
fn a_kept_pick_goes_once_its_step_or_problem_is_gone() {
	let mut lesson = Opened::at(WIDE);
	let running = lesson_fixture::empty_record();
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.apply_load(reload(Some(running.clone()), None), cx)));
	let step = lesson.read(|page| page.chat_fact().step).expect("the fixture's plan runs a step");
	let on_step = Failed { line: "Network error".into(), again: TryAgain::Pick(IdeaPick::DrawIt, IdeaOn::Step(step.to_string())) };

	// A reload while the step runs keeps it; one that finds the plan over drops it, for the
	// record's own failure when it holds one.
	assert_eq!(lesson.keep_failure(&on_step, &|page, cx| page.apply_load(reload(Some(running.clone()), None), cx)), Some(on_step.clone()));
	let ended = LessonRecord { plan_running: false, ..running.clone() };
	assert_eq!(lesson.keep_failure(&on_step, &|page, cx| page.apply_load(reload(Some(ended.clone()), None), cx)), None, "a step pick outlived its plan");
	assert_eq!(lesson.keep_failure(&on_step, &|page, cx| page.apply_load(reload(Some(ended.clone()), Some("Turn failed")), cx)), Some(Failed::line("Turn failed")));

	// End plan drops it at once.
	lesson.keep_failure(&on_step, &|page, cx| page.apply_load(reload(Some(running.clone()), None), cx));
	let page = lesson.page.clone();
	lesson
		.cx
		.update_window(lesson.window, |_, window, cx| {
			page.update(cx, |page, cx| {
				page.open_dialog(LessonDialogKind::EndPlan, window, cx);
				page.confirm_dialog(window, cx);
			});
		})
		.unwrap();
	assert_eq!(lesson.read(|page| page.failure.clone()), None, "End plan left the kept pick");

	// Discard problem drops a pick on the problem it discards.
	let problem = OpenProblem { tool_call_id: "p1".into(), number: Some("2".into()), statement: "Which is larger?".into(), part: None, piece: None, choices: None, figure: None, test: None };
	let on_problem = Failed { line: "Network error".into(), again: TryAgain::Pick(IdeaPick::TeachMe, IdeaOn::Problem { number: Some("2".into()), warm_up: false }) };
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
	lesson.keep_failure(&on_problem, &|_, _| {});
	let page = lesson.page.clone();
	lesson
		.cx
		.update_window(lesson.window, |_, window, cx| {
			page.update(cx, |page, cx| {
				page.ask_discard_problem(window, cx);
				page.confirm_dialog(window, cx);
			})
		})
		.unwrap();
	assert_eq!(lesson.read(|page| page.failure.clone()), None, "Discard problem left the kept pick");
}

#[test]
fn discard_problem_never_drops_the_next_problem() {
	let problem = |id: &'static str| OpenProblem { tool_call_id: id.into(), number: None, statement: "Which is larger?".into(), part: None, piece: None, choices: None, figure: None, test: None };
	let open = |lesson: &mut Opened, id| lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem(id)), cx)));
	let in_window = |lesson: &mut Opened, act: fn(&mut LessonPage, &mut Window, &mut Context<LessonPage>)| {
		let page = lesson.page.clone();
		lesson.cx.update_window(lesson.window, |_, window, cx| page.update(cx, |page, cx| act(page, window, cx))).unwrap();
	};
	let is_asked = |lesson: &mut Opened| lesson.read(|page| page.panels.dialog.as_ref().is_some_and(|modal| !modal.open.closing()));
	let mut lesson = Opened::at(WIDE);

	// The reply under way ends with the problem done and the next one open.
	open(&mut lesson, "p1");
	in_window(&mut lesson, LessonPage::ask_discard_problem);
	open(&mut lesson, "p2");
	in_window(&mut lesson, LessonPage::confirm_dialog);
	assert!(lesson.read(|page| page.is_open_problem("p2")), "the answer about the first problem dropped the next one");
	lesson.play(600);

	// The question goes by itself once its problem is gone, and stays while a reload brings it back.
	in_window(&mut lesson, LessonPage::ask_discard_problem);
	open(&mut lesson, "p2");
	lesson.play(600);
	assert!(is_asked(&mut lesson), "a reload of the same problem took the question away");
	open(&mut lesson, "p3");
	lesson.play(600);
	assert!(!is_asked(&mut lesson), "the question outlived its problem");

	in_window(&mut lesson, LessonPage::ask_discard_problem);
	in_window(&mut lesson, LessonPage::confirm_dialog);
	assert!(lesson.read(|page| page.homework.open_problem.is_none()), "the problem asked about stayed");
}

#[test]
fn a_line_or_a_pick_sent_under_a_check_the_learner_must_answer_leaves_the_card_and_a_pick_that_asks_or_a_problem_skips_it() {
	let set_aside = |lesson: &mut Opened| lesson.read(|page| !matches!(page.waits, Waits::Asking(_)) || page.blocks.iter().any(|block| matches!(block, Block::Answered(done) if done.verdict == Some(Verdict::Skipped))));
	let under_check = |kind: ChatKind, problems: &[(&str, bool)]| {
		let mut lesson = Opened::at(WIDE);
		let mut record = lesson_fixture::plain_chat_record(CHAT_ID, "Bayes' rule", Some(SPACE), false);
		(record.kind, record.pending, record.must_answer_first) = (kind, Some(lesson_fixture::choice_question()), true);
		lesson.cx.update(|cx| {
			lesson.page.update(cx, |page, cx| {
				if !problems.is_empty() {
					page.set_fixture_problems(homework(problems), cx);
				}
				page.apply_record(record, false, cx);
			})
		});
		lesson.play(300);
		assert!(lesson.read(|page| matches!(page.waits, Waits::Asking(_))), "{kind:?}: no check waits");
		lesson
	};
	for kind in [ChatKind::Practice, ChatKind::Homework] {
		let mut lesson = under_check(kind, &[]);
		type_in(&mut lesson.cx, lesson.window, &lesson.page, "Can we try another example?");
		lesson.press("send");
		assert!(!set_aside(&mut lesson), "{kind:?}: a typed line set aside a check the server keeps open");
		lesson.play(300);
		lesson.press("stop");
		lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.send_idea(IdeaPick::TeachMe, IdeaOn::Chat("Bayes' rule".into()), cx)));
		assert!(!set_aside(&mut lesson), "{kind:?}: a pick set aside a check the server keeps open");
		lesson.play(300);
		lesson.press("stop");
		lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.send_idea(IdeaPick::QuizMe, IdeaOn::Chat("Bayes' rule".into()), cx)));
		assert!(set_aside(&mut lesson), "{kind:?}: Quiz me waited for the check instead of skipping it");
	}
	let mut lesson = under_check(ChatKind::Homework, &[("1", false), ("2", false)]);
	lesson.press("problem-2");
	assert!(set_aside(&mut lesson) && lesson.busy(), "a problem picked under the check did not skip it and open");
}

/// Opens a chat with no plan where `question` waits, which a typed line may pass.
fn plain_chat_asking(question: PendingQuestion) -> Opened {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.apply_record(lesson_fixture::plain_chat_record(CHAT_ID, "Bayes' rule", Some(SPACE), false), false, cx);
			page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(question))), cx);
		})
	});
	lesson.play(600);
	lesson
}

#[test]
fn a_help_key_keeps_the_question_it_is_about_and_a_typed_line_passes_it() {
	for question in [lesson_fixture::choice_question(), due_question()] {
		for item in ["lesson-hint", "lesson-simpler"] {
			let mut lesson = plain_chat_asking(question.clone());
			lesson.stuck(item);
			assert!(lesson.busy(), "{item} was not sent");
			let waits = lesson.read(|page| matches!(&page.waits, Waits::Asking(asking) if asking.question.tool_call_id == question.tool_call_id && asking.sent.is_none()));
			assert!(waits, "{item} took the question off the page");
			assert!(!lesson.read(|page| page.blocks.iter().any(|block| matches!(block, Block::Answered(_)))), "{item} skipped the question");
			lesson.press("stop");
			type_in(&mut lesson.cx, lesson.window, &lesson.page, "Can we talk about something else?");
			lesson.press("send");
			assert!(lesson.read(|page| !matches!(page.waits, Waits::Asking(_))), "a typed line did not pass the question");
		}
	}
}

/// A card from earlier can be answered while the teacher works, and its Stuck? menu then holds only
/// the row that works.
#[test]
fn the_stuck_menu_holds_no_help_row_while_the_teacher_works() {
	for busy in [false, true] {
		let mut lesson = plain_chat_asking(due_question());
		if busy {
			lesson.cx.update(|cx| {
				lesson.page.update(cx, |page, cx| {
					let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
					page.set_fixture_work(Some(work), Vec::new(), cx);
				})
			});
			lesson.play(300);
		}
		lesson.press("hint");
		assert!(lesson.shows(ctl("menu", "lesson-dont-know")), "busy {busy}: I don't know is missing");
		for item in ["lesson-hint", "lesson-simpler"] {
			assert_eq!(lesson.shows(ctl("menu", item)), !busy, "busy {busy}: {item}");
		}
		lesson.press_on("menu", "lesson-dont-know");
		assert_eq!(lesson.sent(), Some(Answer::DontKnow), "busy {busy}: I don't know did nothing");
	}
}

/// What the options cannot show of an answer stands under them once it is sent.
#[test]
fn words_typed_under_the_options_and_i_dont_know_show_once_sent() {
	let ask = || {
		build_pending_question(
			"call_ask",
			None,
			"ask_user_question",
			&json!({ "question": "What should we do next?", "options": [{ "label": "More practice", "value": "practice" }, { "label": "Move on", "value": "on" }] }),
		)
	};
	let told = |lesson: &mut Opened| lesson.read(|page| if let Waits::Asking(asking) = &page.waits { told_under_choices(asking) } else { None });
	for pick in [false, true] {
		let mut lesson = plain_chat_asking(ask());
		assert_eq!(told(&mut lesson), None);
		if pick {
			lesson.key("1");
		}
		let answer_box = lesson.read(|page| page.written_input.clone());
		type_into(&mut lesson.cx, lesson.window, &answer_box, "But slowly");
		lesson.press("answer");
		lesson.play(400);
		assert!(lesson.sent().is_some(), "pick {pick}: the answer was not sent");
		assert_eq!(told(&mut lesson), Some(Answer::Typed(TypedMath::new("But slowly".into()))), "pick {pick}");
		headless::save_picture(&mut lesson.cx, lesson.window, &format!("lesson-own-words-sent-{pick}"));
	}
	let mut lesson = plain_chat_asking(ask());
	lesson.stuck("lesson-dont-know");
	lesson.play(400);
	assert_eq!(told(&mut lesson), Some(Answer::DontKnow));
	headless::save_picture(&mut lesson.cx, lesson.window, "lesson-ask-dont-know");
}

#[test]
fn the_docked_turn_folds_to_its_well_and_opens_again() {
	let mut lesson = Opened::at(720.);
	// Scroll to the bottom where the in-stream check card rests cleanly above the pinned foot composer.
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_scrolled_up(false, cx)));
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(ctl("lesson", "choice-0")), "the in-stream check card shows the question's choices");
	assert!(lesson.shows(ctl("lesson", "writing")), "the foot composer stays pinned at 720");
	// Scrolling up hides the check card naturally while keeping the foot composer pinned and offering Latest.
	lesson.cx.update_window(lesson.window, |_, window, cx| window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(900.))), cx)).unwrap();
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(ctl("lesson", "jump-end")), "scrolling past the in-stream check did not offer Latest");
	assert!(lesson.shows(ctl("lesson", "writing")), "scrolling up hid the pinned foot composer");
	headless::save_picture(&mut lesson.cx, lesson.window, "c-lesson-keys-folded-720");
	lesson.press("jump-end");
	assert!(lesson.shows(ctl("lesson", "choice-0")), "Latest did not return to the in-stream check card");
}

/// A chat in no space is read-only: the keys that write to it show switched off, in the look they
/// have while the teacher works, and neither a press nor a key sends anything.
#[test]
fn a_read_only_chats_writing_keys_show_switched_off_and_send_nothing() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			// A page with no app keeps its space when a record has none, so the space goes here.
			page.space = None;
			cx.notify();
		});
	});
	lesson.play(300);
	let off = |lesson: &mut Opened, thing: &str| lesson.cx.update_window(lesson.window, |_, window, _| window.try_find(ctl("lesson", thing)).and_then(|key| key.disabled())).unwrap() == Some(true);
	// A choice rests as it does while the teacher works: a row with no press.
	let resting = lesson.cx.update_window(lesson.window, |_, window, _| (window.try_find(ctl("lesson", "choice-1")).is_none(), window.try_find(reg("lesson:choice-1")).is_some())).unwrap();
	assert_eq!(resting, (true, true), "choice-1 can be pressed in a read-only chat");
	for thing in ["skip", "hint"] {
		assert!(off(&mut lesson, thing), "{thing} is not switched off in a read-only chat");
	}
	for key in ["2", "enter"] {
		lesson.cx.update_window(lesson.window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut lesson.cx, lesson.window);
	}
	assert_eq!((lesson.busy(), lesson.sent()), (false, None), "a key sent an answer in a read-only chat");
	// Answer stays off even with a pick in hand.
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.pick(0, cx)));
	lesson.play(300);
	assert!(off(&mut lesson, "answer"), "answer is not switched off in a read-only chat");

	// End plan is omitted from More and cannot run in a read-only chat.
	let more_ids = lesson.cx.update(|cx| crate::kit::lesson::more::lesson_more_items(&lesson.page, cx).into_iter().map(|i| i.id.to_string()).collect::<Vec<_>>());
	assert!(!more_ids.iter().any(|id| id == "lesson-end-plan"), "End plan offered in a read-only chat: {more_ids:?}");
	lesson.cx.update_window(lesson.window, |_, window, cx| {
		lesson.page.update(cx, |page, cx| {
			page.open_dialog(crate::pages::lesson_panels::LessonDialogKind::EndPlan, window, cx);
			page.confirm_dialog(window, cx);
		});
	})
	.unwrap();
	assert!(lesson.read(|page| page.plan_running), "End plan ended the plan of a read-only chat");

	// An open problem's choice rows, shown over the chat from the plan bar, and Return.
	let problem = OpenProblem {
		tool_call_id: "p1".into(),
		number: Some("2".into()),
		statement: "Which is larger?".into(),
		part: None,
		piece: None,
		choices: Some(ProblemChoices { labels: vec!["1/2".into(), "2/3".into()], multi_select: false }),
		figure: None,
		test: None,
	};
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
	lesson.play(300);
	show_open_problem(&mut lesson.cx, lesson.window);
	// A chat in no space has no right column, so the keys below reach the problem over the chat.
	assert!(lesson.read(|page| page.has_open_modal()), "the problem is not shown over the chat");
	assert!(off(&mut lesson, "problem-choice-0"), "a problem's choice is not switched off in a read-only chat");
	for key in ["1", "enter"] {
		lesson.cx.update_window(lesson.window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut lesson.cx, lesson.window);
	}
	assert_eq!((lesson.busy(), lesson.read(|page| page.homework.problem_picked.clone())), (false, Vec::new()), "a key picked or sent a problem's choice in a read-only chat");
}

#[test]
fn end_plan_menu_dialog_undo_notice_and_resume_card_work_at_wide_and_narrow() {
	// 1. Wide (1440): Plan header has no End plan button; End plan lives in ⋮ with confirm dialog.
	let mut lesson = Opened::at(1440.);
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(Some(NextKey::Go("Continue".into()))), cx)));
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(reg("ow-right:plan")), "active plan must show right-column Plan card");
	assert!(!lesson.shows(ctl("lesson", "end-plan")), "Plan header must not carry a direct End plan button");

	// Open ⋮ -> End plan -> Cancel keeps the plan running.
	lesson.press_on("head", "more");
	assert!(lesson.shows(ctl("menu", "lesson-end-plan")), "End plan missing from Lesson More menu");
	lesson.press_on("menu", "lesson-end-plan");
	assert!(lesson.shows(reg("dialog:lesson-end-plan")), "End plan confirmation dialog did not open");
	super::check_dialog_rules(&mut lesson.cx, lesson.window, "reg:dialog:lesson-end-plan");
	lesson.press_on("lesson-end-plan", "cancel");
	lesson.play(260);
	assert!(lesson.read(|p| p.plan_running), "Cancel must keep the plan running");

	// Start a turn -> opening End plan dialog and confirming while busy refuses inline and keeps plan.
	lesson.press("next");
	assert!(lesson.busy(), "Continue did not start turn");
	lesson.press_on("head", "more");
	lesson.press_on("menu", "lesson-end-plan");
	lesson.press_on("lesson-end-plan", "confirm");
	assert!(lesson.read(|p| p.plan_running), "confirming End plan while busy must not end the plan");
	assert!(lesson.shows(ElementId::Name("txt:lesson-end-plan:error".into())), "busy refusal must show inline dialog error");
	lesson.press_on("lesson-end-plan", "cancel");
	lesson.play(260);

	// Stop turn -> ⋮ -> End plan -> Confirm ends the plan, raises Undo notice + inline card.
	lesson.press("stop");
	assert!(!lesson.busy());
	lesson.press_on("head", "more");
	lesson.press_on("menu", "lesson-end-plan");
	lesson.press_on("lesson-end-plan", "confirm");
	lesson.play(350);
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.read(|p| !p.plan_running && !p.plan_steps.is_empty()), "End plan must stop plan_running while keeping steps resumable");
	assert_eq!(lesson.cx.update(|cx| lesson.frame.read(cx).view_state().right_tab(SPACE)), RightTab::Deadlines, "End plan did not fall back to Deadlines");
	assert!(lesson.shows(ctl("lesson", "resume-plan")), "inline Study plan ended card missing Resume plan key");
	let undo_ctl = lesson.cx.update_window(lesson.window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.find_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if name.starts_with("ctl:notice:key-") => Some(ElementId::Name(name.clone())),
				_ => None,
			})
	})
	.unwrap()
	.expect("floating Undo notice missing after ending plan");
	let breaches = check_frame_rules(&mut lesson.cx, lesson.window, Width::Wide);
	assert!(breaches.is_empty(), "after End plan breaches at 1440:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "after End plan asked frames at rest");

	// Immediate Undo on the floating notice restores the plan and removes the ended card.
	lesson.cx.update_window(lesson.window, |_, window, cx| window.click(undo_ctl, cx)).unwrap();
	lesson.play(350);
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.read(|p| p.plan_running), "Undo notice did not restore the plan");
	assert!(!lesson.shows(ctl("lesson", "resume-plan")), "Undo must remove the trailing Study plan ended card");
	assert_eq!(lesson.cx.update(|cx| lesson.frame.read(cx).view_state().right_tab(SPACE)), RightTab::Plan, "Undo did not restore Plan tab");
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "after Undo asked frames at rest");

	// End again, then click Resume plan directly while Undo notice is up -> notice dismisses (Say it once).
	lesson.press_on("head", "more");
	lesson.press_on("menu", "lesson-end-plan");
	lesson.press_on("lesson-end-plan", "confirm");
	lesson.play(350);
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(ctl("lesson", "resume-plan")));
	assert!(lesson.read(|p| p.plan_ended_notice.is_some()), "Undo notice should be tracked on LessonPage");
	lesson.press("resume-plan");
	lesson.play(350);
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.read(|p| p.plan_running && p.plan_ended_notice.is_none()), "Resume plan must restore plan and dismiss Undo notice");
}

#[test]
fn end_plan_resumes_after_free_chat_under_reduce_motion_and_at_narrow_width() {
	// 1. Wide (1440): End -> free-chat message -> Resume settles card cleanly and adds Plan resumed aside.
	let mut lesson = Opened::at(1440.);
	lesson.press_on("head", "more");
	lesson.press_on("menu", "lesson-end-plan");
	lesson.press_on("lesson-end-plan", "confirm");
	lesson.play(350);
	settle(&mut lesson.cx, lesson.window);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |p, cx| {
			p.push_block(Block::Plate("Quick free chat question".into(), Vec::new()), cx);
			cx.notify();
		});
	});
	settle(&mut lesson.cx, lesson.window);
	lesson.press("resume-plan");
	lesson.play(350);
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.read(|p| p.plan_running), "Resume after free chat did not restore plan");
	assert!(!lesson.shows(ctl("lesson", "resume-plan")), "settled Study plan ended card must drop Resume plan key");
	assert!(lesson.read(|p| p.blocks.iter().any(|b| matches!(b, Block::Aside(line) if line.as_ref() == "Plan resumed"))), "Plan resumed aside missing");
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "settled Plan ended card asked frames at rest");

	// Reduce Motion snaps card settlement with 0 frames at rest.
	lesson.cx.update(|cx| cx.set_reduce_motion(true));
	lesson.press_on("head", "more");
	lesson.press_on("menu", "lesson-end-plan");
	lesson.press_on("lesson-end-plan", "confirm");
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(ctl("lesson", "resume-plan")));
	lesson.press("resume-plan");
	settle(&mut lesson.cx, lesson.window);
	assert!(!lesson.shows(ctl("lesson", "resume-plan")));
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "Reduce Motion Resume asked frames at rest");

	// 2. Narrow (720): narrow_plan_bar omits End plan; ⋮ -> End plan -> Confirm clears the bar and shows inline card.
	let mut narrow = Opened::at(720.);
	assert!(narrow.shows(reg("lesson:narrow-plan-bar")));
	assert!(!narrow.shows(ctl("lesson", "end-plan")));
	narrow.press_on("head", "more");
	assert!(narrow.shows(ctl("menu", "lesson-end-plan")));
	narrow.press_on("menu", "lesson-end-plan");
	narrow.press_on("lesson-end-plan", "confirm");
	narrow.play(350);
	settle(&mut narrow.cx, narrow.window);
	assert!(!narrow.shows(reg("lesson:narrow-plan-bar")), "narrow End plan did not clear the plan bar");
	assert!(narrow.shows(ctl("lesson", "resume-plan")), "narrow inline Study plan ended card missing Resume plan key");
	let narrow_breaches = check_frame_rules(&mut narrow.cx, narrow.window, Width::Narrow);
	assert!(narrow_breaches.is_empty(), "after narrow End plan breaches at 720:\n{}", narrow_breaches.join("\n"));
	narrow.press("resume-plan");
	narrow.play(350);
	settle(&mut narrow.cx, narrow.window);
	assert!(narrow.shows(reg("lesson:narrow-plan-bar")), "narrow Resume plan did not restore the plan bar");
	let narrow_resumed_breaches = check_frame_rules(&mut narrow.cx, narrow.window, Width::Narrow);
	assert!(narrow_resumed_breaches.is_empty(), "after narrow Resume plan breaches at 720:\n{}", narrow_resumed_breaches.join("\n"));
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
fn a_source_mark_of_a_file_outside_the_space_keeps_the_chat_and_says_so() {
	let mut lesson = Opened::at(WIDE);
	assert_eq!(lesson.open_source(), Place::SavedLesson(CHAT_ID.into()), "the mark left the chat");
	let notices = lesson.cx.update(|cx| lesson.frame.read(cx).notice_words());
	assert_eq!(notices, vec![SharedString::from("Couldn't open Week 6 slides.pdf. It isn't in this space's files.")]);
}

#[test]
fn a_web_source_mark_opens_its_page_in_the_browser_and_keeps_the_chat() {
	for (in_space, url) in [(true, "https://example.com/mark-in-a-space"), (false, "https://example.com/mark-in-no-space")] {
		let mut lesson = Opened::at(WIDE);
		if !in_space {
			lesson.cx.update(|cx| lesson.page.update(cx, |page, _| page.space = None));
		}
		cite(&mut lesson.cx, &lesson.page, Source::Web { url: url.to_owned() });
		lesson.cx.run_until_parked();
		assert_eq!(lesson.place(), Place::SavedLesson(CHAT_ID.into()), "{url} left the chat");
		assert!(crate::os::open::started().iter().any(|line| line.contains(url)), "{url} was not opened");
	}
}

#[test]
fn a_branching_plans_map_opens_the_plan_which_pans_zooms_and_fits() {
	let mut lesson = Opened::at(WIDE);
	lesson.cx.update(|cx| lesson.page.update(cx, |page, cx| page.apply_record(lesson_fixture::eight_step_record(), false, cx)));
	settle(&mut lesson.cx, lesson.window);
	assert!(lesson.shows(reg("ow-right:plan")), "branching plan did not render in right Plan card");
	assert!(lesson.shows(ctl("lesson", "plan-map-open")), "the right-column branching plan has no direct Plan map key");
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
		hide_sidebar(&mut lesson.cx, lesson.window);
		if width >= 960. {
			assert!(lesson.shows(reg("ow-right:plan")), "8-step plan missing right Plan card at {width}");
		} else {
			assert!(lesson.shows(reg("lesson:narrow-plan-bar")), "8-step plan missing narrow plan bar at {width}");
		}
		let breaches = check_frame_rules(&mut lesson.cx, lesson.window, class);
		assert!(breaches.is_empty(), "8-step plan at {width} failed layout rules:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "8-step plan at {width} asked for frames at rest");
		headless::save_picture(&mut lesson.cx, lesson.window, &format!("plan-strip-8step-{}", width as u32));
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
	headless::save_picture(&mut zoomed.cx, zoomed.window, "plan-modal-8step-zoom125");
}

fn check_lesson_model_at_width(width: f32, class: Width) {
	let mut lesson = Opened::at(width);
	lesson.cx.update(|cx| {
		lesson.page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(Some(NextKey::Go("Continue".into()))), cx);
		});
	});
	lesson.play(300);
	settle(&mut lesson.cx, lesson.window);
	let rest_breaches = check_frame_rules(&mut lesson.cx, lesson.window, class);
	assert!(rest_breaches.is_empty(), "lesson model at rest in {width}:\n{}", rest_breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "lesson model at rest in {width} asked for frames");
	headless::save_picture(&mut lesson.cx, lesson.window, &format!("lesson-model-rest-{}", width as u32));
	let reach_breaches = tab_order::check_reach(&mut lesson.cx, lesson.window, &lesson.frame);
	assert!(reach_breaches.is_empty(), "lesson model reach in {width}:\n{}", reach_breaches.join("\n"));
	settle(&mut lesson.cx, lesson.window);

	lesson.press("model");
	assert!(lesson.shows(reg("menu:lesson-model")), "lesson model menu did not open at {width}");
	let (found, viewport) = lesson.cx.update_window(lesson.window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let hanging = [rules::hanging(&found, viewport), rules::key_in_sight(&found), rules::bars_in_sight(&found)].concat();
	let part = rules::within(found, "reg:menu:lesson-model");
	assert!(!part.is_empty(), "lesson model menu region not drawn at {width}");
	let open_breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), hanging].concat();
	assert!(open_breaches.is_empty(), "lesson model menu open in {width}:\n{}", open_breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "lesson model menu open in {width} asked for frames");
	headless::save_picture(&mut lesson.cx, lesson.window, &format!("lesson-model-open-{}", width as u32));
	lesson.press("model");

	// Also verify busy state (Stop + Send + model key) fits without crowding at every width.
	lesson.press("next");
	lesson.play(100);
	assert!(lesson.shows(ctl("lesson", "stop")) && lesson.shows(ctl("lesson", "model")), "Stop and model key must show while busy at {width}");
	let busy_breaches = check_frame_rules(&mut lesson.cx, lesson.window, class);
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
	let (model, word, slider) = (lesson.bounds(ctl("menu", "lesson-model-2")), lesson.bounds(heading.clone()), lesson.bounds(reg("lesson:effort-slider")));
	assert!(word.top() > model.bottom() && word.right() <= slider.left(), "Effort must stand under the models, beside its slider");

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
fn return_picks_the_lit_model_after_the_model_list_changes() {
	let mut lesson = Opened::at(1440.);
	lesson.press("model");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("end", cx)).unwrap();
	settle(&mut lesson.cx, lesson.window);
	let feed = lesson.cx.update(|cx| lesson.frame.read(cx).feed().clone());
	lesson.cx.update(|cx| feed.update(cx, |feed, cx| feed.change(|data| data.models.list = ModelList::Ready(data.models.list.models().iter().filter(|model| model.id == "haiku").cloned().collect()), cx)));
	settle(&mut lesson.cx, lesson.window);
	assert!(!lesson.shows(ctl("menu", "lesson-model-2")), "the list did not get shorter");
	lesson.cx.update_window(lesson.window, |_, window, cx| window.press("enter", cx)).unwrap();
	settle(&mut lesson.cx, lesson.window);
	assert_eq!(lesson.read(|page| page.chat_model.as_deref().map(str::to_owned)), Some("haiku".to_owned()));
}

#[test]
fn open_book_your_turn_and_done_for_today_and_short_windows_fit_with_model_key() {
	// 1. OpenBook Your Turn (Waits::Asking) idle & busy at 1440, 1100, and 1028 wide.
	for (width, class) in [(1440., Width::Wide), (1100., Width::Medium), (1028., Width::Medium)] {
		let mut lesson = Opened::at(width);
		settle(&mut lesson.cx, lesson.window);
		assert!(lesson.shows(ctl("lesson", "model")), "Your Turn idle must show model key at {width}");
		let idle = check_frame_rules(&mut lesson.cx, lesson.window, class);
		assert!(idle.is_empty(), "Your Turn idle breaches at {width}:\n{}", idle.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "Your Turn idle asked for frames at {width}");
		headless::save_picture(&mut lesson.cx, lesson.window, &format!("lesson-your-turn-idle-{}", width as u32));

		lesson.stuck("lesson-hint");
		lesson.play(100);
		assert!(lesson.shows(ctl("lesson", "stop")) && lesson.shows(ctl("lesson", "model")), "Busy foot composer shows Stop and model key cleanly at {width}");
		let busy = check_frame_rules(&mut lesson.cx, lesson.window, class);
		assert!(busy.is_empty(), "Your Turn busy breaches at {width}:\n{}", busy.join("\n"));
		headless::save_picture(&mut lesson.cx, lesson.window, &format!("lesson-your-turn-busy-{}", width as u32));
		lesson.press("stop");
	}

	// 2. The lesson's end at 720 and 640 wide keeps model key crisp with its line beside the keys.
	for width in [720., 640.] {
		let mut lesson = Opened::at(width);
		lesson.cx.update(|cx| {
			lesson.page.update(cx, |page, cx| {
				page.at_end = true;
				page.set_fixture_waits(Waits::Nothing(None), cx);
			})
		});
		lesson.play(300);
		settle(&mut lesson.cx, lesson.window);
		headless::save_picture(&mut lesson.cx, lesson.window, &format!("lesson-done-{}", width as u32));
		assert!(lesson.shows(ctl("lesson", "model")), "the lesson's end must show model key at {width}");
		// The line sits beside the keys, never on a line of its own.
		let (line, key) = (lesson.bounds(ElementId::Name("txt:lesson:end-line".into())), lesson.bounds(ctl("lesson", "model")));
		assert!(line.center().y > key.top() && line.center().y < key.bottom(), "the end line stacks at {width}: {line:?}, model key {key:?}");
		let breaches = check_frame_rules(&mut lesson.cx, lesson.window, Width::Narrow);
		assert!(breaches.is_empty(), "the lesson's end breaches at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut lesson.cx, lesson.window), 0, "the lesson's end asked for frames at {width}");
	}

	// 3. Short narrow 640x560 falls back cleanly to 2-row writing well so placeholder stays readable.
	let (mut cx, window, frame) = open_in(size(px(640.), px(560.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let question = Asking::new(lesson_fixture::typed_question());
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(question)), cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	assert!(breaches.is_empty(), "640x560 written question breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "640x560 written question asked for frames");
	let (column, answer) = cx.update_window(window, |_, window, _| (window.find(reg("scroll:lesson:column")).bounds(), window.find(ctl("lesson", "answer")).bounds())).unwrap();
	assert!(answer.top() >= column.top() && answer.bottom() <= column.bottom(), "the Answer key {answer:?} is cut by the column {column:?}");
	headless::save_picture(&mut cx, window, "lesson-short-written-640x560");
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
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
	let created = app.stores.chats.create_chat("Bayes' rule", Some("study"), Some(&space_id), None, &[]).unwrap();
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

	// Navigate to the space's composer -> inherits sticky defaults; resetting to Default clears disk and Feed.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space_id.clone().into(), page: SpacePage::Progress }, cx)));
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
