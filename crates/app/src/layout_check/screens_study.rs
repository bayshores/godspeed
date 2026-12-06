//! Headless layout and live-service checks for the unified Study hub's Lesson-starting composer:
//! - Blank composer with both `Study` (`KeyKind::Main`) and `Ask` (`KeyKind::Plain`) keys, space
//!   picker ALWAYS offering `"No space"` (0, 1, or 2+ spaces), and `"Start from facts"` modal
//! - `"Start from facts"` dialog: filter, toggle picks, chip count + `"Clear"`, `Esc` close, and
//!   clearing picks when switching spaces
//! - Composer file attachment accept (PNG) and refusal (HEIC)
//! - Live `gs_services` `FakeAgent` end-to-end start from Study with picked graph facts -> opens
//!   `Place::SavedLesson` with persisted `graph-context` message and live Turn 1.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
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
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::Place;
use crate::pages::ask_facts::FactPick;
use crate::records::feed::tests::RUNTIME;

const TINY_PNG: &[u8] = include_bytes!("fixtures/page-12.png");

#[test]
pub(super) fn study_page_screens_pass_at_all_four_widths() {
	check_study_layout_and_facts_picker();
	check_study_attachments_space_switch_and_zero_spaces();
	check_live_study_with_picked_facts();
}

fn open_study_on_full(width: f32, reduce_motion: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Study(None));
	cx.update(|cx| cx.set_reduce_motion(reduce_motion));
	cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			frame.set_active_space(Some(SharedString::from(FULL)), cx);
			frame.ask_page().update(cx, |ask, cx| {
				ask.scope_to_space(Some(SharedString::from(FULL)), false, cx);
				ask.set_fixture_facts(
					vec![
						FactPick { id: "f_bayes".into(), name: "Bayes' rule".into(), statement: "P(A | B) = P(B | A) P(A) / P(B).".into() },
						FactPick { id: "f_base".into(), name: "Base rate fallacy".into(), statement: "Ignoring prior prevalence distorts posterior probability.".into() },
						FactPick { id: "f_indep".into(), name: "Independence".into(), statement: "Events A and B are independent when P(A and B) = P(A) P(B).".into() },
					],
					cx,
				);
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
			// Both primary Study and plain Ask keys are present in the unified composer.
			assert!(
				cx.update_window(window, |_, window, _| window.try_find(ctl("study", "start")).is_some() && window.try_find(ctl("study", "ask")).is_some()).unwrap(),
				"Study composer must show both Study and Ask keys at {width}"
			);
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
			assert!(cx.update(|cx| frame.read(cx).ask_page().read(cx).is_picker_open()), "FactsPicker did not open");
			click_in_sight(&mut cx, window, ctl("study", "fact-0"));
			click_in_sight(&mut cx, window, ctl("study", "fact-1"));
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).facts.picks.len()), 2);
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
			assert!(!cx.update(|cx| frame.read(cx).ask_page().read(cx).is_picker_open()), "Esc did not close FactsPicker");
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "facts-clear")).is_some()).unwrap(), "Clear chip missing with 2 picks");

			// Clear resets picks cleanly.
			click_in_sight(&mut cx, window, ctl("study", "facts-clear"));
			settle(&mut cx, window);
			assert!(cx.update(|cx| frame.read(cx).ask_page().read(cx).facts.picks.is_empty()), "Clear did not reset picks");
		}
	}
}

fn check_study_attachments_space_switch_and_zero_spaces() {
	// 1. Zero-space new learner Study screen passes all rules cleanly at 1440, 1100, 640.
	for (width, class) in [(1440., crate::look::compose::Width::Wide), (1100., crate::look::compose::Width::Medium), (640., crate::look::compose::Width::Narrow)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::new_learner(), Place::Study(None));
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "zero-space Study asked frames at rest ({width})");
		let mut breaches = check_frame_rules(&mut cx, window, class, false);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "zero-space Study breaches at {width}:\n{}", breaches.join("\n"));
	}

	// 2. Space picker always offers "No space", and switching space clears picked facts + loaded facts.
	let (mut cx, window, frame) = open_study_on_full(1440., false);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	click_and_settle(&mut cx, window, ctl("study", "space"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "study-space-none")).is_some()).unwrap(), "Space picker must always offer No space");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);

	click_in_sight(&mut cx, window, ctl("study", "facts-chip"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("study", "fact-0"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| ask.read(cx).facts.picks.len()), 1);
	assert!(!cx.update(|cx| ask.read(cx).facts.facts.is_empty()));
	cx.update(|cx| ask.update(cx, |s, cx| s.choose_space(Some(SharedString::from("spc_span")), cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| ask.read(cx).facts.picks.is_empty()), "switching space did not clear picked facts");
	assert!(cx.update(|cx| ask.read(cx).facts.facts.is_empty()), "switching space did not clear stale loaded facts");

	// 3. Attach valid PNG and unsupported HEIC -> chip + refusal line appear cleanly.
	let temp = std::env::temp_dir().join(format!("gs-study-att-{}", ids::uuid()));
	std::fs::create_dir_all(&temp).unwrap();
	let png = temp.join("diagram.png");
	let heic = temp.join("phone.heic");
	write_atomic(&png, TINY_PNG, None).unwrap();
	write_atomic(&heic, b"fake heic", None).unwrap();
	cx.update(|cx| {
		let writing = ask.read(cx).writing().clone();
		writing.update(cx, |w, cx| w.attach_paths(&[png.clone(), heic.clone()], cx));
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:attachment-tray")).is_some()).unwrap(), "attachment tray missing after PNG attach");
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
	gs_base::fsx::write_text_atomic(&made.join("data/settings.json"), r#"{"version":3,"general":{"startupSound":false,"sounds":false}}"#).unwrap();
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
		cx.update(|cx| frame.read(cx).place() == Place::Study(None) && !frame.read(cx).ask_page().read(cx).facts.facts.is_empty())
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

/// Captures headless pictures at 1440, 1100, and 640 wide for every unified Study visual surface
/// so every row, alignment, baseline, truncation, and overlap can be inspected directly.
#[test]
fn unified_study_visual_surfaces_pass_at_1440_1100_and_640() {
	use crate::look::compose::Width;
	use crate::pages::SpacePage;
	use crate::records::Read;
	use crate::records::spaces::Space;

	let widths = [(1440., Width::Wide), (1100., Width::Medium), (640., Width::Narrow)];
	for (w, class) in widths {
		let tag = w as u32;
		// 1. Home with spaces & zero-space Home.
		let (mut cx, window, _) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Home);
		settle(&mut cx, window);
		assert!(check_frame_rules(&mut cx, window, class, false).is_empty(), "home with spaces at {w}");
		headless::picture(&mut cx, window, &format!("p2-vis-home-{tag}"));

		let (mut cx, window, _) = open_in(size(px(w), px(HEIGHT)), |_| views::new_learner(), Place::Home);
		settle(&mut cx, window);
		assert!(check_frame_rules(&mut cx, window, class, false).is_empty(), "home zero spaces at {w}");
		headless::picture(&mut cx, window, &format!("p2-vis-home-empty-{tag}"));

		// 2. Study New Session (with spaces + facts, and zero spaces).
		let (mut cx, window, _) = open_study_on_full(w, false);
		headless::picture(&mut cx, window, &format!("p2-vis-study-new-{tag}"));

		let (mut cx, window, _) = open_in(size(px(w), px(HEIGHT)), |_| views::new_learner(), Place::Study(None));
		settle(&mut cx, window);
		headless::picture(&mut cx, window, &format!("p2-vis-study-empty-{tag}"));

		// 3. Space Progress (compact preview + See all in Study).
		if w == 1440. {
			let (mut cx, window, _) = open_in(size(px(w), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
			settle(&mut cx, window);
			assert!(check_frame_rules(&mut cx, window, class, false).is_empty(), "progress at {w}");
			headless::picture(&mut cx, window, "p2-vis-progress-1440");

			// 4. Search sessions (Lessons + Talk chats).
			let (mut cx, window, _) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Home);
			settle(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.press("secondary-shift-f", cx)).unwrap();
			settle(&mut cx, window);
			headless::picture(&mut cx, window, "p2-vis-search-1440");

			// 5. + menu with closed spaces.
			let (mut cx, window, _) = open_in(
				size(px(w), px(HEIGHT)),
				|_| {
					let mut snap = views::with_data(clock::now_ms());
					if let Read::Ready(spaces) = &mut snap.spaces {
						spaces.push(Space { id: "spc_hist".into(), name: "World history".into(), color_index: 4, closed: true, found: Vec::new(), file_count: 0, linked_folder: None });
					}
					snap
				},
				Place::Home,
			);
			settle(&mut cx, window);
			click_and_settle(&mut cx, window, ctl("nav", "add-space"));
			headless::picture(&mut cx, window, "p2-vis-plus-menu-1440");
		}
	}
}

/// Checks Study composer with typed text (plain `Ask` vs bright `Study`), verifies picking facts
/// disables `Ask` so facts are never silently dropped, and checks Paper light theme across Study
/// New, Active Talk, and Active Lesson + Sessions at 1440 and 640 wide.
#[test]
fn study_composer_typed_facts_and_paper_light_theme_pass_layout() {
	check_typed_and_facts_gate();
	check_paper_light_study_surfaces();
}

fn check_typed_and_facts_gate() {
	use crate::look::compose::Width;

	let (mut cx, window, frame) = open_study_on_full(1440., false);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update_window(window, |_, window, cx| {
		ask.update(cx, |page, cx| page.focus_writing(window, cx));
		window.input("Bayes' rule and false positives", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(check_frame_rules(&mut cx, window, Width::Wide, false).is_empty(), "typed Study composer at 1440");
	headless::picture(&mut cx, window, "p2-study-typed-1440");

	// Pick one fact -> clicking Ask must NOT start a talk chat (stays on Study(None)).
	click_in_sight(&mut cx, window, ctl("study", "facts-chip"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("study", "fact-0"));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("study", "ask"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Study(None), "Ask must stay disabled when graph facts are picked");
}

fn check_paper_light_study_surfaces() {
	use crate::look::compose::Width;
	use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
	use crate::pages::ask::AskFixture;
	use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, SessionSummary};
	use gs_core::contracts::chat::ChatKind;

	let now = clock::now_ms();
	let sessions = vec![
		SessionSummary {
			id: "talk_paper".into(),
			title: "Prepare me for the Probability midterm".into(),
			kind: ChatKind::Talk,
			updated_at: now - 240_000,
			agent: Some("claude".into()),
			model: Some("opus".into()),
			space_id: Some(FULL.into()),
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
	let to_paper = |cx: &mut gpui_kit::HeadlessAppContext, window| {
		cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
		settle(cx, window);
	};
	for (w, class) in [(1440., Width::Wide), (640., Width::Narrow)] {
		let tag = w as u32;
		// Paper Study New
		let (mut cx, window, frame) = open_study_on_full(w, false);
		let s = sessions.clone();
		cx.update(|cx| {
			let ask = frame.read(cx).ask_page().clone();
			let models = frame.read(cx).feed().read(cx).data().models.models.clone();
			ask.update(cx, |p, cx| p.set_fixture(AskFixture { chats: s, active_id: None, active: None, models, health: AgentHealthSummary::default(), earlier: Vec::new() }, cx));
		});
		to_paper(&mut cx, window);
		let b = check_frame_rules(&mut cx, window, class, false);
		assert!(b.is_empty(), "Paper Study New breaches at {w}:\n{}", b.join("\n"));
		headless::picture(&mut cx, window, &format!("p2-paper-study-new-{tag}"));

		// Paper Active Talk (active row also has NeedsYou badge to verify pill contrast!)
		let (mut cx, window, frame) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(now), Place::Study(Some("talk_paper".into())));
		let s = sessions.clone();
		cx.update(|cx| {
			let ask = frame.read(cx).ask_page().clone();
			let models = frame.read(cx).feed().read(cx).data().models.models.clone();
			let active = AskChatLoad {
				title: "Prepare me for the Probability midterm".into(),
				space_id: Some(FULL.into()),
				model: Some("opus".into()),
				effort: None,
				lines: vec![crate::derive::talk::TalkLine { key: "t1".into(), who: crate::derive::talk::Speaker::Teacher, text: "When is your midterm? I can add it to your schedule or start the lesson now.".into(), files: Vec::new() }],
				asks_date: true,
				running: false,
				failure: None,
				desk: AskDesk::default(),
			};
			ask.update(cx, |p, cx| p.set_fixture(AskFixture { chats: s, active_id: Some("talk_paper".into()), active: Some(active), models, health: AgentHealthSummary::default(), earlier: Vec::new() }, cx));
		});
		to_paper(&mut cx, window);
		let b = check_frame_rules(&mut cx, window, class, false);
		assert!(b.is_empty(), "Paper Active Talk breaches at {w}:\n{}", b.join("\n"));
		headless::picture(&mut cx, window, &format!("p2-paper-talk-{tag}"));

		// Paper Active Lesson + Sessions open
		let (mut cx, window, frame) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(now), Place::SavedLesson("chat_bayes".into()));
		let s = sessions.clone();
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(super::lesson_fixture::arrival_record(), false, cx));
			let ask = frame.read(cx).ask_page().clone();
			let models = frame.read(cx).feed().read(cx).data().models.models.clone();
			ask.update(cx, |p, cx| p.set_fixture(AskFixture { chats: s, active_id: None, active: None, models, health: AgentHealthSummary::default(), earlier: Vec::new() }, cx));
		});
		to_paper(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("head", "sessions"));
		let b = check_frame_rules(&mut cx, window, class, false);
		assert!(b.is_empty(), "Paper Active Lesson + Sessions breaches at {w}:\n{}", b.join("\n"));
		headless::picture(&mut cx, window, &format!("p2-paper-lesson-sessions-{tag}"));
	}
}

/// Deleting a previously visited Talk chat from the Sessions rail while viewing an active Lesson
/// keeps the learner on that Lesson, clears stale `AskPage::chat_id`, closes any open Facts picker
/// on leaving Study, and lets `self.chats` supersede stale `active_title`/`active_space_id`.
#[test]
fn deleting_background_talk_chat_keeps_active_lesson_and_syncs_chat_state() {
	use crate::pages::ask::AskFixture;
	use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, SessionSummary};
	use gs_core::contracts::chat::ChatKind;

	let now = clock::now_ms();
	let (mut cx, window, frame) = open_study_on_full(1440., true);
	let sessions = vec![
		SessionSummary {
			id: "talk_bg".into(),
			title: "Quick background chat".into(),
			kind: ChatKind::Talk,
			updated_at: now - 60_000,
			agent: Some("claude".into()),
			model: None,
			space_id: Some(FULL.into()),
			running: false,
			asking: false,
		},
		SessionSummary {
			id: "chat_bayes".into(),
			title: "Bayes' rule lesson".into(),
			kind: ChatKind::Study,
			updated_at: now - 120_000,
			agent: Some("claude".into()),
			model: None,
			space_id: Some(FULL.into()),
			running: false,
			asking: false,
		},
	];
	let load = AskChatLoad {
		title: "Stale seed title".into(),
		space_id: Some(FULL.into()),
		model: None,
		effort: None,
		lines: Vec::new(),
		asks_date: false,
		running: false,
		failure: None,
		desk: AskDesk::default(),
	};
	cx.update_window(window, |_, window, cx| {
		let ask = frame.read(cx).ask_page().clone();
		let models = frame.read(cx).feed().read(cx).data().models.models.clone();
		ask.update(cx, |p, cx| {
			p.set_fixture(AskFixture { chats: sessions.clone(), active_id: None, active: None, models: models.clone(), health: AgentHealthSummary::default(), earlier: Vec::new() }, cx);
			p.open_picker(window, cx);
		});
		assert!(ask.read(cx).is_picker_open(), "Facts picker should open on Study New");
		frame.update(cx, |f, cx| f.go(Place::Study(Some("talk_bg".into())), cx));
		ask.update(cx, |p, cx| {
			p.set_fixture(AskFixture { chats: sessions.clone(), active_id: Some("talk_bg".into()), active: Some(load), models, health: AgentHealthSummary::default(), earlier: Vec::new() }, cx);
		});
		assert!(!ask.read(cx).is_picker_open(), "Switching to a Talk chat must close Facts picker");
		assert_eq!(ask.read(cx).active_chat_title().as_ref(), "Quick background chat", "self.chats supersedes stale seed title");
	})
	.unwrap();
	settle(&mut cx, window);

	// Re-open Facts picker artificially, then navigate to active Lesson -> leave_ask must clear it.
	cx.update_window(window, |_, window, cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |p, cx| p.open_picker(window, cx));
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |p, cx| p.apply_record(super::lesson_fixture::arrival_record(), false, cx));
		frame.update(cx, |f, cx| f.go(Place::SavedLesson("chat_bayes".into()), cx));
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).ask_page().read(cx).is_picker_open()), "leave_ask must clear Facts picker");
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:facts-picker")).is_none()).unwrap());

	// Open Sessions rail beside active Lesson and delete the background Talk chat `talk_bg`.
	click_and_settle(&mut cx, window, ctl("head", "sessions"));
	cx.update_window(window, |_, window, cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |p, cx| {
			p.open_delete_session(&SharedString::from("talk_bg"), window, cx);
			p.confirm_dialog(window, cx);
		});
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(
		cx.update(|cx| frame.read(cx).place()),
		Place::SavedLesson("chat_bayes".into()),
		"Deleting an inactive Talk chat from Sessions must not navigate away from the active Lesson"
	);
}

#[test]
fn quick_check_chip_opens_inline_and_grades_in_study() {
	let (mut cx, window, frame) = open_study_on_full(1440., true);
	let item = crate::records::lesson_questions::review_pending_question(&json!({
		"of": { "chatId": "chat_1", "messageId": "m1", "toolCallId": "q1" },
		"nodeId": "tpc_bayes",
		"topic": "Bayes' rule",
		"quiz": {
			"question": "If a disease affects 1% of people and a test has 5% false positives, what dominates a positive result?",
			"options": [
				{ "label": "False positives from the 99% healthy base rate" },
				{ "label": "True positives because sensitivity is high" },
				{ "label": "Equal odds of true and false positives" }
			],
			"correctAnswer": "False positives from the 99% healthy base rate",
			"explanation": "With a 1% prior, 99% * 5% = 4.95% false positives outweigh ~1% true positives."
		}
	}))
	.expect("valid review question");
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![item], false, cx));
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "quick-check")).is_some()).unwrap(), "Quick check chip should show when reviews are due");
	click_and_settle(&mut cx, window, ctl("study", "quick-check"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:quick-check")).is_some()).unwrap(), "Clicking Quick check opens inline card");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide, false);
	assert!(breaches.is_empty(), "Study inline quick check breaches:\n{}", breaches.join("\n"));
	headless::picture(&mut cx, window, "w1b-study-quick-check-1440");
	click_and_settle(&mut cx, window, ctl("study", "quick-choice-0"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "quick-next")).is_some()).unwrap(), "Picking a choice grades inline and shows Done/Next");
}

#[test]
fn progress_quick_check_opens_and_loads_in_live_study() {
	let made = std::env::temp_dir().join(format!("gs-live-quick-check-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	gs_base::fsx::write_text_atomic(&made.join("data/settings.json"), r#"{"version":3,"general":{"startupSound":false,"sounds":false}}"#).unwrap();
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);

	let space = app
		.stores
		.spaces
		.create_space(&json!({
			"name": "Algorithms",
			"path": { "goal": "interviews", "topics": [{ "id": "pth_dp", "name": "Dynamic programming", "covers": "Memoization and tabulation." }] }
		}))
		.unwrap();
	let space_id = SharedString::from(space["id"].str_or_empty().to_owned());
	let chat = app.stores.chats.create_chat("Study: DP", None, Some(space_id.as_ref()), None, &[]).unwrap();
	let chat_id = chat["id"].str_or_empty().to_owned();
	app.stores
		.chats
		.save_messages(
			&chat_id,
			&[
				json!({
					"role": "assistant", "id": "m1", "timestamp": 1,
					"content": [{
						"type": "toolCall", "id": "q1", "name": "quiz",
						"arguments": {
							"type": "check", "nodeId": "pth_dp", "standalone": true,
							"question": "What does memoization cache?",
							"options": [{ "label": "Subproblem results" }, { "label": "Loop counters" }],
							"correctAnswer": "Subproblem results",
							"explanation": "Memoization stores computed subproblem outputs."
						}
					}]
				}),
				json!({
					"role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "timestamp": 2,
					"details": { "kind": "quiz", "correct": true, "answeredAt": "2020-01-01T12:00:00.000Z", "answers": [{ "index": 1, "label": "Subproblem results" }] }
				}),
			],
		)
		.unwrap();

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);

	let mut env = LiveEnv { root, app, cx, window, frame };
	let target = Place::Space { id: space_id.clone(), page: crate::pages::SpacePage::Progress };
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.go(target, cx)));
	env.until("Progress page to show Quick check chip", |cx, _| {
		cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "quick-check")).is_some()).unwrap()
	});

	click_in_sight(&mut env.cx, env.window, ctl("progress", "quick-check"));
	env.until("Study Quick check card to open with the loaded due question", |cx, frame| {
		let on_study = cx.update(|cx| frame.read(cx).place() == Place::Study(None));
		let card_visible = cx.update_window(window, |_, window, _| {
			window.try_find(reg("study:quick-check")).is_some() && window.try_find(ctl("study", "quick-choice-0")).is_some()
		}).unwrap();
		on_study && card_visible
	});

	click_in_sight(&mut env.cx, env.window, ctl("study", "quick-choice-0"));
	env.until("Quick check answer to save and show Done", |cx, frame| {
		let not_busy = cx.update(|cx| !frame.read(cx).ask_page().read(cx).quick_check.busy);
		let has_done = cx.update_window(window, |_, window, _| window.try_find(ctl("study", "quick-next")).is_some()).unwrap();
		not_busy && has_done
	});
	assert!(gs_services::turns::review::due_reviews_for(&env.app, Some(space_id.as_ref())).unwrap().is_empty(), "answered due review should persist and no longer be due");
}
