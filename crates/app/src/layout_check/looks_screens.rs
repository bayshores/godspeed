//! The screens the looks sweep opens (`looks_sweep.rs`): the gate's own list (`screens::all`) and
//! one or two screens for each test in `screens::NAMED`, which stand for the parts that test opens
//! (a menu, a dialog, a pop-up, a notice, a sheet, a fact card, each Settings section and the rest).

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, SharedString};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;
use gs_json::json;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::{QUIET, load_arrival, play_for};
use super::reach::click_in_sight;
use super::screens::{self, Screen};
use super::{
	click_and_settle, progress_views, screens_ask, screens_diagrams, screens_files, screens_first_run, screens_graph, screens_home_live, screens_lesson_layout, screens_lesson_panels, screens_mock, screens_one_window,
	screens_plugins_demos, screens_questions, screens_settings, screens_sync, screens_tab_row, screens_teacher, settle, teacher_key,
};
use crate::derive::activity::ReadyLesson;
use crate::derive::settings_agent::AgentHealthSummary;
use crate::frame::Frame;
use crate::kit::notice::NoticeSpec;
use crate::kit::{ctl, popup};
use crate::magnifier::Camera;
use crate::motion::moment::Moment;
use crate::pages::ask::AskFixture;
use crate::pages::files_state::SelectedNode;
use crate::pages::lesson::Work;
use crate::pages::settings::SettingsSection;
use crate::pages::{Place, SpacePage};
use crate::records::feed::Snapshot;
use crate::records::lesson::PendingQuestion;
use crate::records::lesson_questions::review_pending_question;

/// Every screen the sweep opens.
pub(super) fn swept() -> Vec<Screen> {
	screens::all().into_iter().chain(more_screens().into_iter().map(|(_, screen)| screen)).collect()
}

/// Screens the gate's own list lacks, each with the test in `screens::NAMED` whose parts it
/// stands for, or "top-bar" for the folded tabs no test there opens.
pub(super) fn more_screens() -> Vec<(&'static str, Screen)> {
	let screen = |name, place, prepare: screens::Prepare| Screen { name, place, data: screens::with_data, prepare, animating: false, lesson: false };
	let with = |name, place, data: fn(Instant) -> Snapshot| Screen { name, place, data, prepare: |_, _, _| {}, animating: false, lesson: false };
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let progress = || space("spc_prob", SpacePage::Progress);
	let lesson = || Place::SavedLesson(CHAT_ID.into());
	vec![
		("popups:all", screen("app-menu", Place::Home, |cx, window, _| click_and_settle(cx, window, ctl("nav", "app")))),
		("popups:all", screen("space-tab-menu", Place::Home, |cx, window, _| open_popup(cx, window, "space-more:spc_prob"))),
		("popups:all", screen("lesson-stats", lesson(), |cx, window, _| open_popup(cx, window, crate::kit::lesson::more::LESSON_STATS_POPUP))),
		("popups:all", screen("ask-first", Place::Home, ask_first)),
		("popups:all", screen("notices", Place::Home, notices)),
		("popups:all", screen("search", Place::Home, |cx, window, _| press(cx, window, "secondary-shift-f"))),
		("shortcuts:dialog", screen("shortcuts", Place::Home, |cx, window, _| press(cx, window, "?"))),
		("graph:all", screen("graph-fact", space("spc_prob", SpacePage::Graph), graph_fact)),
		("graph-facts:all", screen("graph-all-facts", space("spc_prob", SpacePage::Graph), |cx, window, frame| {
			screens_graph::prepare_space_graph(cx, window, frame);
			click_and_settle(cx, window, ctl("graph", "all-facts"));
		})),
		("graph-shapes:topic", screen("graph-topic", space("spc_prob", SpacePage::Graph), graph_topic)),
		("graph-shapes:empty", screen("graph-empty", space("spc_prob", SpacePage::Graph), |cx, window, frame| screens_graph::prepare_empty_graph(cx, window, frame, Some("spc_prob")))),
		("teacher:all", Screen { data: |_| screens_teacher::no_gaps_snapshot(clock::now_ms()), ..screen("teacher-sheet", Place::Home, teacher_sheet) }),
		("first-run:all", screen("onboarding", Place::Home, onboarding)),
		("settings:all", screen("settings-appearance", Place::Settings, settings_appearance)),
		("settings-agent:all", screen("settings-teacher", Place::Settings, |cx, window, frame| settings_tab(cx, window, frame, SettingsSection::Teacher))),
		("settings-agent:all", screen("settings-teaching", Place::Settings, |cx, window, frame| settings_tab(cx, window, frame, SettingsSection::Teaching))),
		("settings-agent:all", screen("settings-plugins", Place::Settings, |cx, window, frame| settings_tab(cx, window, frame, SettingsSection::Plugins))),
		("approvals:all", Screen { lesson: true, ..screen("plan-approval", lesson(), plan_approval) }),
		("ask:all", screen("model-menu", Place::Home, model_menu)),
		("deadlines:all", screen("add-deadline", progress(), add_deadline)),
		("diagrams:all", screen("diagrams", lesson(), |cx, window, frame| screens_diagrams::show_passage(cx, window, frame, screens_diagrams::DIAGRAM_PASSAGE))),
		("files:all", screen("file-drawer", space("spc_prob", SpacePage::Graph), file_drawer)),
		("home-live:all", with("overdue-card", space("spc_span", SpacePage::Progress), |_| screens_home_live::floating_overdue_snapshot(clock::now_ms(), true))),
		("lesson-layout:all", screen("open-problem", lesson(), open_problem)),
		("lesson-panels:all", screen("lesson-more", lesson(), lesson_more)),
		("mock:all", screen("mock-end", screens_mock::mock_place(), |cx, window, frame| {
			screens_mock::prepare_running_text(cx, window, frame);
			click_in_sight(cx, window, ctl("mock", "end"));
			settle(cx, window);
		})),
		("one-window:all", with("home-teacher-question", Place::Home, |_| screens_one_window::one_window_snapshot(clock::now_ms(), 0, true, true))),
		("plugins-demos:all", screen("demo-cards", lesson(), demo_cards)),
		("questions:all", screen("choice-question", lesson(), |cx, window, frame| ask_question(cx, window, frame, screens_questions::multi_choice_question()))),
		("questions:all", screen("code-question", lesson(), |cx, window, frame| ask_question(cx, window, frame, screens_questions::code_question()))),
		("sound:all", screen("noise-on", Place::Home, |cx, window, frame| {
			cx.update(|cx| frame.update(cx, |frame, cx| frame.toggle_noise(cx)));
			settle(cx, window);
		})),
		("space_dialogs:all", Screen { data: |_| progress_views::progress_full(clock::now_ms()), ..screen("add-space", progress(), add_space) }),
		("state:all", screen("magnified", Place::Home, |cx, window, frame| {
			cx.update(|cx| frame.update(cx, |frame, cx| frame.set_magnifier(Camera { x: -100., y: -60., zoom: 1.5 }, cx)));
			settle(cx, window);
		})),
		("study:all", Screen { data: |_| progress_views::progress_full(clock::now_ms()), ..screen("quick-check", progress(), quick_check) }),
		("sync:all", screen("sync-files", progress(), sync_files)),
		("top-bar", with("top-bar-more", progress(), |_| screens_tab_row::with_spaces(12, clock::now_ms()))),
	]
}

fn ask_first(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.ask_delete_space("spc_span".into(), "Spanish".into(), window, cx))).unwrap();
	settle(cx, window);
}

fn notices(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let undo: popup::OnAction = Rc::new(|_, _| {});
	cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			frame.notify_notice(NoticeSpec { space_color: Some(2), words: "Closed Spanish.".into(), error: false, undo: Some(undo) }, cx);
			frame.notify_notice(NoticeSpec { space_color: Some(0), words: "Couldn't mark it done. Try again.".into(), error: true, undo: None }, cx);
		});
	});
	settle(cx, window);
}

fn graph_fact(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	screens_graph::prepare_space_graph(cx, window, frame);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |graph, cx| graph.pick_fact("f_bayes".into(), cx));
	});
	settle(cx, window);
}

fn graph_topic(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	screens_graph::prepare_space_graph(cx, window, frame);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |graph, cx| graph.pick_topic(Some("t_bayes".into()), cx));
	});
	settle(cx, window);
}

/// The teacher's sheet open while it works, as its own test's busiest state shows it.
fn teacher_sheet(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let now = clock::now_ms();
	let ready = vec![ReadyLesson { id: "chat_a".into(), title: "Conditional probability".into() }];
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(screens_teacher::rich_activity_snapshot(now), vec!["talk_done".into()], ready, vec!["Scan new slides".into()], cx)));
	settle(cx, window);
	click_and_settle(cx, window, teacher_key());
}

fn onboarding(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.open_onboarding_fixture(window, cx))).unwrap();
	settle(cx, window);
}

fn settings_appearance(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let snap = screens_settings::sample_settings();
	cx.update(|cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |page, cx| page.set_fixture(snap, SettingsSection::Appearance, cx));
	});
	settle(cx, window);
}

/// Opens Settings at `tab` as its key does. Whether the key can be seen is judged on the Settings
/// screen itself, so a large text size that hides it does not stop the tab being swept.
fn settings_tab(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, tab: SettingsSection) {
	screens_first_run::seed_all_five_settings_tabs(cx, window, frame);
	cx.update(|cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |page, cx| page.select_section(tab, cx));
	});
	settle(cx, window);
}

fn plan_approval(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let page = load_arrival(cx, frame);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: vec![lesson_fixture::plan_approval_item()], reading: None, jobs: Vec::new() };
			page.set_fixture_work(Some(work), vec![SharedString::from("Checked Probability space")], cx);
		});
	});
	play_for(cx, window, QUIET);
}

fn model_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: screens_ask::sample_models(), health: AgentHealthSummary::default() }, cx));
	});
	settle(cx, window);
	click_in_sight(cx, window, ctl("study", "model"));
	settle(cx, window);
}

fn add_deadline(cx: &mut HeadlessAppContext, window: AnyWindowHandle, _: &Entity<Frame>) {
	click_in_sight(cx, window, ctl("progress", "add-deadline"));
	settle(cx, window);
	// Saving with nothing typed shows the dialog's error line.
	cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "save"), cx)).unwrap();
	settle(cx, window);
}

fn file_drawer(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let drawer = cx.update(|cx| frame.read(cx).file_tree().clone());
	cx.update(|cx| {
		drawer.update(cx, |drawer, cx| {
			let picked = SelectedNode::File { rel_path: "Lectures/Lecture 1 - Bayes Rule.pdf".into(), copied_id: None };
			drawer.set_fixture("spc_prob".into(), screens_files::sample_tree_data(), Some(picked), cx);
			drawer.browse.expanded.insert("Lectures".into());
		});
	});
	settle(cx, window);
	press(cx, window, "secondary-b");
}

fn open_problem(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let page = load_arrival(cx, frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(screens_lesson_layout::long_homework_problem()), cx)));
	settle(cx, window);
}

fn lesson_more(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	screens_lesson_panels::seed_panels(cx, frame);
	settle(cx, window);
	click_in_sight(cx, window, ctl("head", "more"));
	settle(cx, window);
}

fn demo_cards(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	screens_plugins_demos::seed_fixture_bar(cx, window, frame);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.apply_record(screens_plugins_demos::lesson_record_with_demos(), false, cx);
			page.following = false;
			page.column.scroll_to_top_of_item(4);
		});
	});
	settle(cx, window);
}

/// The lesson's first steps with `question` waiting for its answer.
fn ask_question(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, question: PendingQuestion) {
	let mut record = lesson_fixture::arrival_record();
	record.pending = Some(question);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(cx, window);
}

fn add_space(cx: &mut HeadlessAppContext, window: AnyWindowHandle, _: &Entity<Frame>) {
	click_in_sight(cx, window, ctl("nav", "add-space"));
	settle(cx, window);
	// Saving with no name shows the dialog's error line.
	click_in_sight(cx, window, ctl("space-dialog", "save"));
	settle(cx, window);
}

fn quick_check(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let item = review_pending_question(&json!({
		"of": { "chatId": "chat_1", "messageId": "m1", "toolCallId": "q1" },
		"nodeId": "tpc_bayes", "topic": "Bayes' rule",
		"quiz": {
			"question": "If a disease affects 1% of people and a test has 5% false positives, what dominates a positive result?",
			"options": [ { "label": "False positives from the 99% healthy base rate" }, { "label": "True positives because sensitivity is high" } ],
			"correctAnswer": "False positives from the 99% healthy base rate",
			"explanation": "With a 1% prior, 99% * 5% = 4.95% false positives outweigh about 1% true positives."
		}
	}))
	.expect("a valid review question");
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![item], false, cx));
	});
	settle(cx, window);
	click_in_sight(cx, window, ctl("progress", "quick-check"));
	settle(cx, window);
	click_in_sight(cx, window, ctl("study", "quick-choice-0"));
	settle(cx, window);
}

fn sync_files(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	screens_sync::seed_overview(cx, window, frame, screens_sync::mixed_sync_overview());
	// As the space tab's menu row Sync files now does; the tab may be folded away at a large text size.
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_sync_dialog(window, cx))).unwrap();
	settle(cx, window);
}

/// Opens the pop-up `id`. Where its key is folded away (a large text size in a narrow window), it
/// stays shut and the screen is judged as it is; its own test opens it at the usual size.
fn open_popup(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: &str) {
	cx.update_window(window, |_, window, cx| popup::open(id, window, cx)).unwrap();
	settle(cx, window);
}

pub(super) fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, keys: &str) {
	cx.update_window(window, |_, window, cx| window.press(keys, cx)).unwrap();
	settle(cx, window);
}
