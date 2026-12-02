//! Headless layout and live-service checks for the Study page (`/new`):
//! - Responsive 2-column layout (`Wide`, `VeryWide`) and single-column stack (`Narrow`, `Medium`)
//!   with TopicBox, Coming up (3 deadlines + "All N"), and Suggested for `<space>`
//! - "Start from facts" modal dialog: filter, toggle picks, chip count + "Clear", Esc close, and
//!   clearing picks when switching spaces
//! - TopicBox file attachment accept (PNG) and refusal (HEIC)
//! - Live `gs_services` `FakeAgent` end-to-end start from Study with picked graph facts -> opens
//!   `Place::SavedLesson` with persisted `graph-context` message and live Turn 1.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, Keystroke, SharedString, px, size};
use gs_base::clock;
use gs_base::config::{GraphFiles, Paths};
use gs_base::fsx::write_atomic;
use gs_base::ids;
use gs_core::messages::role::is_custom;
use gs_json::{json, stringify};
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::turns::turn_liveness::is_turn_running;

use super::progress_views::{FULL, progress_full};
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, tab_order};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::Place;
use crate::pages::study::FactPick;
use crate::records::feed::tests::RUNTIME;

const TINY_PNG: &[u8] = include_bytes!("fixtures/page-12.png");

#[test]
pub(super) fn study_page_screens_pass_at_all_four_widths() {
	check_study_layout_and_facts_picker();
	check_study_attachments_and_space_switch();
	check_live_study_with_picked_facts();
}

fn open_study_on_full(width: f32, reduce_motion: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Study);
	cx.update(|cx| cx.set_reduce_motion(reduce_motion));
	cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			frame.set_active_space(Some(SharedString::from(FULL)), cx);
			frame.study().update(cx, |study, cx| {
				study.open(Some(SharedString::from(FULL)), cx);
				study.facts = vec![
					FactPick { id: "f_bayes".into(), name: "Bayes' rule".into(), statement: "P(A | B) = P(B | A) P(A) / P(B).".into() },
					FactPick { id: "f_base".into(), name: "Base rate fallacy".into(), statement: "Ignoring prior prevalence distorts posterior probability.".into() },
					FactPick { id: "f_indep".into(), name: "Independence".into(), statement: "Events A and B are independent when P(A and B) = P(A) P(B).".into() },
				];
				cx.notify();
			});
		});
	});
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(&mut cx, window);
	(cx, window, frame)
}

fn check_study_layout_and_facts_picker() {
	for reduce_motion in [false, true] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_study_on_full(width, reduce_motion);
			if !reduce_motion && width == 1500. {
				headless::picture(&mut cx, window, "study-page-1500");
			}
			if !reduce_motion && width == 720. {
				headless::picture(&mut cx, window, "study-narrow-720");
			}
			let mut breaches = check_frame_rules(&mut cx, window, class, false);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "study page breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "study page asks frames at rest ({width})");

			// Open "Start from facts" dialog, pick two facts, inspect layout, close with Esc.
			click_in_sight(&mut cx, window, ctl("study", "facts-chip"));
			settle(&mut cx, window);
			assert!(cx.update(|cx| frame.read(cx).study().read(cx).is_picker_open()), "FactsPicker did not open");
			click_in_sight(&mut cx, window, ctl("study", "fact-0"));
			click_in_sight(&mut cx, window, ctl("study", "fact-1"));
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| frame.read(cx).study().read(cx).picks.len()), 2);
			let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
			let part = rules::within(found, "reg:dialog:facts-picker");
			assert!(!part.is_empty(), "facts picker dialog region not drawn at {width}");
			let dialog_breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), rules::under_the_scrollbar(&part), rules::almost_fits(&part), rules::control_over_region(&part)].concat();
			assert!(dialog_breaches.is_empty(), "facts picker breaches at {width} (reduce={reduce_motion}):\n{}", dialog_breaches.join("\n"));
			if !reduce_motion && width == 1500. {
				headless::picture(&mut cx, window, "study-facts-picker-1500");
			}

			let esc = Keystroke::parse("escape").unwrap();
			cx.update_window(window, |_, window, cx| window.dispatch_keystroke(esc, cx)).unwrap();
			settle(&mut cx, window);
			assert!(!cx.update(|cx| frame.read(cx).study().read(cx).is_picker_open()), "Esc did not close FactsPicker");
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "facts-clear")).is_some()).unwrap(), "Clear chip missing with 2 picks");

			// Clear resets picks cleanly.
			click_in_sight(&mut cx, window, ctl("study", "facts-clear"));
			settle(&mut cx, window);
			assert!(cx.update(|cx| frame.read(cx).study().read(cx).picks.is_empty()), "Clear did not reset picks");
		}
	}
}

fn check_study_attachments_and_space_switch() {
	// Fresh launch: opening Study when last_space is None selects the first open space automatically.
	{
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Home);
		click_in_sight(&mut cx, window, ctl("nav", "add-space"));
		settle(&mut cx, window);
		click_in_sight(&mut cx, window, ctl("menu", "study-new"));
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Study);
		assert_eq!(cx.update(|cx| frame.read(cx).study().read(cx).space.clone()), Some(SharedString::from(FULL)), "opening Study with no last_space should pick the first open space");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:coming-up")).is_some()).unwrap(), "Coming up should show for default first open space");
	}

	let (mut cx, window, frame) = open_study_on_full(1500., false);
	let study = cx.update(|cx| frame.read(cx).study().clone());

	// Pick a fact, then switch space -> both picks and stale facts clear.
	click_in_sight(&mut cx, window, ctl("study", "facts-chip"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("study", "fact-0"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| study.read(cx).picks.len()), 1);
	assert!(!cx.update(|cx| study.read(cx).facts.is_empty()));
	cx.update(|cx| study.update(cx, |s, cx| s.choose_space(Some(SharedString::from("spc_span")), cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| study.read(cx).picks.is_empty()), "switching space did not clear picked facts");
	assert!(cx.update(|cx| study.read(cx).facts.is_empty()), "switching space did not clear stale loaded facts");

	// Attach valid PNG and unsupported HEIC -> chip + refusal line appear cleanly.
	let temp = std::env::temp_dir().join(format!("gs-study-att-{}", ids::uuid()));
	std::fs::create_dir_all(&temp).unwrap();
	let png = temp.join("diagram.png");
	let heic = temp.join("phone.heic");
	write_atomic(&png, TINY_PNG, None).unwrap();
	write_atomic(&heic, b"fake heic", None).unwrap();
	cx.update(|cx| study.update(cx, |s, cx| s.add_paths(&[png.clone(), heic.clone()], cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| study.read(cx).attachments.files().len()), 1);
	assert!(cx.update(|cx| study.read(cx).attachments.error().is_some()));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:attachment-tray")).is_some()).unwrap());
	let _ = std::fs::remove_dir_all(&temp);
}

struct LiveEnv {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveEnv {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveEnv {
	fn until(&mut self, what: &str, check: impl Fn(&mut HeadlessAppContext, &Entity<Frame>) -> bool) {
		for _ in 0..400 {
			self.cx.background_executor.advance_clock(Duration::from_millis(20));
			self.cx.run_until_parked();
			let _ = self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx));
			if check(&mut self.cx, &self.frame) {
				settle(&mut self.cx, self.window);
				return;
			}
			std::thread::sleep(Duration::from_millis(15));
		}
		panic!("waited 6 s for {what}");
	}
}

fn check_live_study_with_picked_facts() {
	let made = std::env::temp_dir().join(format!("gs-live-study-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let agent = FakeAgent::new(vec![vec![FakeStep::Text("Let's review Bayes' rule from your graph.".to_owned())]]);
	let runtime = agent.runtime();
	set_folder_agent(&app, runtime.agent()).unwrap();
	use_runtime(&app, runtime);

	let space = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
	let space_id = SharedString::from(space["id"].str_or_empty().to_owned());
	let fact = json!({
		"id": "n_bayes",
		"name": "Bayes' rule",
		"statement": "P(A|B) = P(B|A)P(A)/P(B)",
		"aliases": [],
		"createdAt": "2026-11-29T00:00:00Z",
		"provenance": []
	});
	let nodes_path = GraphFiles::new(&app.paths.spaces.join(space_id.as_ref()).join("graph")).nodes;
	std::fs::create_dir_all(nodes_path.parent().unwrap()).unwrap();
	write_atomic(&nodes_path, format!("{}\n", stringify(&fact)).as_bytes(), None).unwrap();

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);

	let mut env = LiveEnv { root, app, cx, window, frame };
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.study_in(space_id.clone(), cx)));
	env.until("Study page to load graph facts", |cx, frame| {
		cx.update(|cx| frame.read(cx).place() == Place::Study && !frame.read(cx).study().read(cx).facts.is_empty())
	});

	// Pick the fact from FactsPicker and click Study -> real lesson with graph-context starts & settles.
	click_in_sight(&mut env.cx, env.window, ctl("study", "facts-chip"));
	settle(&mut env.cx, env.window);
	click_in_sight(&mut env.cx, env.window, ctl("study", "fact-0"));
	settle(&mut env.cx, env.window);
	click_in_sight(&mut env.cx, env.window, ctl("study", "picker-done"));
	settle(&mut env.cx, env.window);
	click_in_sight(&mut env.cx, env.window, ctl("study", "start"));

	let app_check = env.app.clone();
	env.until("started lesson to settle with reply", |cx, frame| {
		cx.update(|cx| match frame.read(cx).place() {
			Place::SavedLesson(chat_id) => {
				let lesson = frame.read(cx).lesson().read(cx);
				!is_turn_running(&app_check, chat_id.as_ref()) && !lesson.busy() && !lesson.blocks.is_empty()
			}
			_ => false,
		})
	});
	let chat_id = env.cx.update(|cx| match env.frame.read(cx).place() {
		Place::SavedLesson(id) => id,
		other => panic!("expected SavedLesson, got {other:?}"),
	});
	let chat = env.app.stores.chats.get_chat(chat_id.as_ref()).expect("created chat");
	assert!(chat["messages"].items().iter().any(|m| is_custom(m, "graph-context")), "picked graph facts should persist as graph-context");
}
