//! `godspeed-app --self-test`: the app as it starts on its data folder, with its window opened
//! hidden (no Dock icon and no menu bar on the Mac). The window reads the folder's spaces through
//! the services, a lesson runs on the stand-in teacher and lays out its text, the lesson's first
//! plugin and its demo each open in a hidden browser window, the demo check finds the faults of a
//! demo made to fail it, then the window draws a frame after each move between places, a key of the
//! app's list pressed in the window leads where it goes, and last the data folder holds the spaces
//! and chats it held when the run began. One line on stderr says how each check went, with how long
//! the frames it drew took, which no check holds to a limit, and the exit code is 0 when all
//! passed, else 1. `measure` is the hidden measure run,
//! which shares its window and its way of waiting.

mod browser;
pub(crate) mod journeys;
pub(crate) mod measure;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, AsyncApp, Entity, Keystroke, SharedString};
use gs_json::json;

use crate::frame::Frame;
use crate::kit::lesson::more::{LESSON_MORE_POPUP, LESSON_STATS_POPUP};
use crate::kit::{keymap, popup, search};
use crate::pages::Place;
use crate::pages::lesson::Waits;
use crate::records::Read;

/// How long the checks may take, from the window's opening. The browser checks run first and the
/// plugin's handshake alone may take `READY_WITHIN`, so the others still get their time after it.
const RUN_LIMIT: Duration = Duration::from_secs(40);
/// Topic played by `scripts/layout-helper.mjs` with inline math formulas.
const SELF_TEST_TOPIC: &str = "Two-step equations";

const SPACES: &str = "the window reads the data folder's spaces";
const LESSON: &str = "the hidden window lays out the lesson text";
const MOVES: &str = "the window draws a frame after each move between places";
const LESSON_UI: &str = "the lesson opens its More menu, stats card, and picks a choice";
const KEYS: &str = "Open Settings' key, pressed on the start page, opens Settings";
const POPUPS: &str = "the app menu and Search chats open in the hidden window";
const LEFT: &str = "the run leaves the data folder's spaces and chats as it found them";

/// The checks without a result yet, and whether one has failed.
struct Run {
	waiting: Vec<&'static str>,
	failed: bool,
	lesson_chat: Option<SharedString>,
	/// Whether the lesson laid out its text: without it no question comes to answer.
	lesson_ran: bool,
	/// The space the lesson plays in, deleted before the run ends.
	lesson_space: Option<SharedString>,
	/// The data folder's spaces and chats when the run began.
	found: Vec<String>,
}

/// Ends the run once every check answered, or with a failure for each still waiting after RUN_LIMIT.
pub(crate) fn watch(window: AnyWindowHandle, frame: &Entity<Frame>, services: &Arc<gs_services::App>, cx: &mut App) {
	let started = Instant::now();
	let run = Rc::new(RefCell::new(Run {
		waiting: vec![SPACES, LESSON, browser::PLUGIN, browser::DEMO, browser::DEMO_CHECK, MOVES, LESSON_UI, KEYS, POPUPS, journeys::DEADLINE_MOCK, journeys::GRAPH_PICK, LEFT],
		failed: false,
		lesson_chat: None,
		lesson_ran: false,
		lesson_space: None,
		found: held(services),
	}));
	// A lesson plays only on the stand-in teacher: a self-test must not reach the account's agent.
	// Every lesson is in a space, and the self-test's folder starts with none, so it makes one.
	let lesson = if gs_services::app::agents::plays_on_stand_in(services) {
		services.stores.spaces.create_space(&json!({ "name": "Self-test lesson" })).map(|space| SharedString::from(space["id"].str_or_empty().to_owned()))
	} else {
		Err("no stand-in teacher, so no lesson played".to_owned())
	};
	if let Ok(space) = &lesson {
		run.borrow_mut().lesson_space = Some(space.clone());
		frame.update(cx, |frame, cx| frame.study_topic(Some(space.clone()), SELF_TEST_TOPIC.to_owned(), cx));
	}
	let (feed, lesson_entity, bar) = {
		let frame = frame.read(cx);
		(frame.feed().clone(), frame.lesson().clone(), frame.bar().cloned())
	};
	cx.observe(&feed, {
		let run = run.clone();
		move |feed, cx| match &feed.read(cx).data().spaces {
			Read::Waiting { .. } => {}
			Read::Ready(spaces) => report(&run, SPACES, Ok(format!("{} read", spaces.len()))),
			Read::Failed(why) => report(&run, SPACES, Err(why.clone())),
		}
	})
	.detach();
	match lesson {
		Ok(_) => watch_lesson(window, frame.clone(), lesson_entity, run.clone(), cx),
		Err(why) => report(&run, LESSON, Err(why)),
	}
	moves(window, frame.clone(), services.clone(), run.clone(), cx);
	match bar {
		Some(bar) => browser::check(bar, run.clone(), started, cx),
		None => {
			for check in [browser::PLUGIN, browser::DEMO, browser::DEMO_CHECK] {
				report(&run, check, Err("the frame has no lesson bar".to_owned()));
			}
		}
	}
	cx.spawn(async move |cx| {
		cx.background_executor().timer(RUN_LIMIT).await;
		let waiting = run.borrow().waiting.clone();
		for check in waiting {
			report(&run, check, Err(format!("no answer within {} s", RUN_LIMIT.as_secs())));
		}
	})
	.detach();
}

/// Waits for the real lesson to open and lay out its teacher passage in the hidden window.
fn watch_lesson(window: AnyWindowHandle, frame: Entity<Frame>, lesson: Entity<crate::pages::lesson::LessonPage>, run: Rc<RefCell<Run>>, cx: &mut App) {
	cx.spawn(async move |cx| {
		let outcome = browser::until(cx, "lesson passage layout", RUN_LIMIT, |cx| {
			let (chat_id, failure, has_blocks) = {
				let page = lesson.read(cx);
				(page.chat_id.clone(), page.failure.as_ref().map(|failed| failed.line.clone()), !page.blocks.is_empty())
			};
			if let Some(chat_id) = chat_id {
				run.borrow_mut().lesson_chat = Some(chat_id);
			}
			if let Some(why) = failure {
				return Some(Err(why.to_string()));
			}
			if has_blocks && matches!(frame.read(cx).place(), Place::SavedLesson(_)) {
				let _ = draw_now(window, cx);
			}
			match lesson.read(cx).passage_readout(cx)? {
				Ok(formulas) => Some(draw_now(window, cx).map(|took| format!("{formulas} formulas, 0 errors, its frame drawn in {}", ms(took)))),
				Err(why) => Some(Err(why)),
			}
		})
		.await
		.and_then(|inner| inner);
		run.borrow_mut().lesson_ran = outcome.is_ok();
		report(&run, LESSON, outcome);
	})
	.detach();
}

/// Once every other check has answered, so none of them is drawn away from, goes to the start page
/// (the first open space's Progress, or the "+" page with none), to Settings, and back to the
/// lesson, with no change of page in motion. Then the start page again, where the frame has the
/// keys, and Open Settings' key.
fn moves(window: AnyWindowHandle, frame: Entity<Frame>, services: Arc<gs_services::App>, run: Rc<RefCell<Run>>, cx: &mut App) {
	cx.spawn(async move |cx| {
		let alone = |run: &Rc<RefCell<Run>>| run.borrow().waiting == [MOVES, LESSON_UI, KEYS, POPUPS, journeys::DEADLINE_MOCK, journeys::GRAPH_PICK, LEFT];
		if let Err(why) = browser::until(cx, "the other checks", RUN_LIMIT, |_| alone(&run).then_some(())).await {
			return report(&run, MOVES, Err(why));
		}
		let start = cx.update(|cx| frame.read(cx).start_place(cx));
		let chat = run.borrow().lesson_chat.clone().unwrap_or_else(|| SharedString::from("chat_self_test"));
		let places = [("the start page".to_owned(), start.clone()), ("Settings".to_owned(), Place::Settings), ("the lesson".to_owned(), Place::SavedLesson(chat))];
		let mut drawn = Vec::new();
		for (name, place) in places {
			let took = cx.update(|cx| {
				frame.update(cx, |frame, cx| frame.open_at(place, cx));
				draw_now(window, cx)
			});
			match took {
				Ok(took) => drawn.push(format!("{name} in {}", ms(took))),
				Err(why) => return report(&run, MOVES, Err(why)),
			}
		}
		report(&run, MOVES, Ok(drawn.join(", ")));
		// A lesson that never ran asks nothing: waiting for its question would spend the run's time
		// the checks after this one need.
		let lesson_ui = if run.borrow().lesson_ran {
			let lesson_entity = cx.update(|cx| frame.read(cx).lesson().clone());
			let ready = browser::until(cx, "waiting choice question after returning to the lesson", RUN_LIMIT, |cx| {
				matches!(&lesson_entity.read(cx).waits, Waits::Asking(asking) if asking.question.is_choice()).then_some(())
			})
			.await;
			ready.and_then(|()| cx.update(|cx| check_lesson_ui(window, &frame, cx)))
		} else {
			Err("the lesson did not lay out its text, so no question came".to_owned())
		};
		report(&run, LESSON_UI, lesson_ui);
		// The frame takes the keys once the move is over, as it does for a learner.
		let moved = cx.update(|cx| {
			frame.update(cx, |frame, cx| frame.open_at(start, cx));
			draw_now(window, cx)
		});
		let pressed = moved.and_then(|_| cx.update(|cx| press_open_settings(window, &frame, cx)));
		report(&run, KEYS, pressed);
		let popups = cx.update(|cx| open_menu_and_search(window, &frame, cx));
		report(&run, POPUPS, popups);
		journeys::check(window, &frame, &services, &run, cx).await;
		let left = leave_as_found(&services, &run, cx).await;
		report(&run, LEFT, left);
	})
	.detach();
}

/// The ids of the data folder's spaces and chats, sorted. A new space left as it was made is not
/// counted, since the window removes it when it moves on.
fn held(services: &gs_services::App) -> Vec<String> {
	let untouched = gs_services::spaces::untouched_space_ids(services);
	let spaces = services.stores.spaces.list_spaces().into_iter().map(|space| space["id"].str_or_empty().to_owned()).filter(|id| !untouched.contains(id)).map(|id| format!("space {id}"));
	let chats = services.stores.chats.list_chats().into_iter().map(|chat| format!("chat {}", chat["id"].str_or_empty()));
	let mut held: Vec<String> = spaces.chain(chats).collect();
	held.sort();
	held
}

/// Deletes the lesson's space, waiting out a turn its last answer may still have running, then
/// compares the data folder's spaces and chats with those it held when the run began.
async fn leave_as_found(services: &Arc<gs_services::App>, run: &Rc<RefCell<Run>>, cx: &mut AsyncApp) -> Result<String, String> {
	let space = run.borrow().lesson_space.clone();
	if let Some(space) = space {
		let until = Instant::now() + browser::STEP;
		while let Err(err) = gs_services::spaces::delete_space(services, &space).await {
			if Instant::now() >= until {
				return Err(format!("the lesson's space {space} was not deleted: {}", err.error));
			}
			cx.background_executor().timer(Duration::from_millis(100)).await;
		}
	}
	let (found, now) = (run.borrow().found.clone(), held(services));
	if now == found {
		return Ok(format!("{} as found", found.len()));
	}
	let added: Vec<&String> = now.iter().filter(|id| !found.contains(id)).collect();
	let lost: Vec<&String> = found.iter().filter(|id| !now.contains(id)).collect();
	Err(format!("left behind {added:?}, lost {lost:?}"))
}

/// Exercises lesson controls in the hidden window: opens the More menu, opens the Lesson stats
/// pop-up card, closes them, and picks a choice on the waiting quiz.
fn check_lesson_ui(window: AnyWindowHandle, frame: &Entity<Frame>, cx: &mut App) -> Result<String, String> {
	let more_open = window
		.update(cx, |_, window, cx| popup::open(LESSON_MORE_POPUP, window, cx) && popup::is_shown(LESSON_MORE_POPUP, cx))
		.map_err(|why| format!("the window is gone: {why}"))?;
	if !more_open {
		return Err("Lesson More menu did not open".to_owned());
	}
	let more_took = draw_now(window, cx)?;
	let stats_open = window
		.update(cx, |_, window, cx| {
			popup::close(LESSON_MORE_POPUP, window, cx);
			popup::open(LESSON_STATS_POPUP, window, cx) && popup::is_shown(LESSON_STATS_POPUP, cx)
		})
		.map_err(|why| format!("the window is gone: {why}"))?;
	if !stats_open {
		return Err("Lesson stats card did not open".to_owned());
	}
	let stats_took = draw_now(window, cx)?;
	let _ = window.update(cx, |_, window, cx| popup::close(LESSON_STATS_POPUP, window, cx));

	let lesson = frame.read(cx).lesson().clone();
	let has_choice = matches!(&lesson.read(cx).waits, Waits::Asking(asking) if asking.question.is_choice());
	if !has_choice {
		return Err("waiting choice question was not ready on the lesson".to_owned());
	}
	lesson.update(cx, |page, cx| page.pick(0, cx));
	if !lesson.read(cx).box_view(cx).answer_ready {
		return Err("picking choice 0 did not enable Answer".to_owned());
	}
	let pick_took = draw_now(window, cx)?;
	Ok(format!("More in {}, stats in {}, pick in {}", ms(more_took), ms(stats_took), ms(pick_took)))
}

/// Opens the app menu, draws a frame, then presses Search chats' key and draws a frame in the
/// hidden window.
fn open_menu_and_search(window: AnyWindowHandle, frame: &Entity<Frame>, cx: &mut App) -> Result<String, String> {
	frame.update(cx, |frame, cx| frame.open_at(Place::NewSpace, cx));
	draw_now(window, cx)?;
	let opened = window
		.update(cx, |_, window, cx| popup::open("app-menu", window, cx) && popup::is_shown("app-menu", cx))
		.map_err(|why| format!("the window is gone: {why}"))?;
	if !opened {
		return Err("app menu did not open".to_owned());
	}
	let menu_took = draw_now(window, cx)?;
	let action = keymap::action("chats-search").ok_or("the list has no Search chats")?;
	let os = cx.platform_info().os;
	let key = Keystroke::parse_with_os(&action.gpui_keys(), os).map_err(|why| format!("{} is no key: {why}", action.key))?;
	window.update(cx, |_, window, cx| window.dispatch_keystroke(key, cx)).map_err(|why| format!("the window is gone: {why}"))?;
	let search_took = draw_now(window, cx)?;
	if !popup::is_open(search::SHEET, cx) {
		return Err("Search chats did not open".to_owned());
	}
	Ok(format!("app menu in {}, Search chats in {}", ms(menu_took), ms(search_took)))
}

/// Presses the key the app's list binds to Open Settings, as the keyboard sends it, and reads where
/// the window is once it has drawn.
fn press_open_settings(window: AnyWindowHandle, frame: &Entity<Frame>, cx: &mut App) -> Result<String, String> {
	let action = keymap::action("open-settings").ok_or("the list has no Open Settings")?;
	let os = cx.platform_info().os;
	let key = Keystroke::parse_with_os(&action.gpui_keys(), os).map_err(|why| format!("{} is no key: {why}", action.key))?;
	let text = key.unparse(os);
	window.update(cx, |_, window, cx| window.dispatch_keystroke(key, cx)).map_err(|why| format!("the window is gone: {why}"))?;
	let took = draw_now(window, cx)?;
	match frame.read(cx).place() {
		Place::Settings => Ok(format!("{text}, its frame drawn in {}", ms(took))),
		other => Err(format!("{text} led to {other:?}")),
	}
}

/// Draws the hidden window's frame, which the screen never asks it for, and says how long it took.
fn draw_now(window: AnyWindowHandle, cx: &mut App) -> Result<Duration, String> {
	let drawn = window.update(cx, |_, window, cx| {
		let began = Instant::now();
		window.draw(cx).clear(cx);
		began.elapsed()
	});
	drawn.map_err(|why| format!("the window is gone: {why}"))
}

fn ms(took: Duration) -> String {
	format!("{:.1} ms", took.as_secs_f64() * 1000.)
}

/// Writes a check's line once, and exits when no check is waiting. AppKit's quit always exits
/// with 0, so the code is set here.
fn report(run: &Rc<RefCell<Run>>, check: &'static str, outcome: Result<String, String>) {
	let mut run = run.borrow_mut();
	let Some(at) = run.waiting.iter().position(|waiting| *waiting == check) else { return };
	run.waiting.remove(at);
	match outcome {
		Ok(found) => eprintln!("self-test: pass: {check} ({found})"),
		Err(why) => {
			run.failed = true;
			eprintln!("self-test: FAIL: {check}: {why}");
		}
	}
	if run.waiting.is_empty() {
		crate::leave(i32::from(run.failed))
	}
}

/// Ends a run whose window could not be made.
pub(crate) fn fail(why: &str) -> ! {
	eprintln!("self-test: FAIL: the hidden window opens: {why}");
	crate::leave(1)
}
