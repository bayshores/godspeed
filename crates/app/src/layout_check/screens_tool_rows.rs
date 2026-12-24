//! Headless layout, motion, interaction, and live-service checks for inline collapsible glass
//! tool rows in chat:
//! - Collapsed single tool & multi-tool burst rows at 640 pt, 720 pt, and 1440 pt (0 frames at rest)
//! - Unfolded single command tool (monospace well + 40 pt Copy key + bounded trimmed output)
//! - Unfolded multi-tool burst (`Checked New space, updated space map`, vertical stack, no hairlines)
//! - Running shimmer state (suppressing bottom wait sentence & duplicate `pdf` background job row)
//! - Approval pause state (static `"Waiting to run command"`, no shimmer beside approval card)
//! - Error state (`tokens.error_ink` contrast compliance)
//! - Live-to-saved continuity via real `gs_services` + `FakeAgent` (preserving space name & zero jump)

use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_core::contracts::chat::ChatKind;
use gs_core::session::tool_activity::ToolCategory;
use gs_core::session::turn_cause::TurnCause;
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::turns::is_turn_running;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::{QUIET, load_arrival, play_for};
use super::reach::click_in_sight;
use super::{HEIGHT, check_frame_rules, frames_asked_at_rest, label_of, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::lesson::{Block, LessonPage, Work};
use crate::records::feed::tests::RUNTIME;
use crate::records::lesson::{BackgroundJob, LessonPlan, LessonRecord, LiveWork};
use crate::records::lesson_approvals::ApprovalItem;
use crate::records::lesson_items::{RecordItem, ToolCallItem, ToolGroupRecord};

pub(super) fn burst_group(running: bool) -> ToolGroupRecord {
	ToolGroupRecord {
		first_call_id: "call_read_1".into(),
		items: vec![
			ToolCallItem {
				call_id: "call_read_1".into(),
				tool_name: "read_space".into(),
				category: ToolCategory::Space,
				running_label: "Looking at New space".into(),
				settled_label: "Checked New space".into(),
				running: false,
				is_error: false,
				input_preview: Some("New space".into()),
				input_is_code: false,
				copy_text: None,
				output_preview: Some("Space: New space\nFiles: 3\nTopics: 0".into()),
				output_trimmed: false,
			},
			ToolCallItem {
				call_id: "call_upd_2".into(),
				tool_name: "update_space".into(),
				category: ToolCategory::Space,
				running_label: "Updating space map".into(),
				settled_label: "Updated space map".into(),
				running,
				is_error: false,
				input_preview: Some("Name: Machine Learning\nTopics (5): Linear Algebra, Probability, Gradient Descent, Neural Networks, Generalization".into()),
				input_is_code: false,
				copy_text: None,
				output_preview: (!running).then(|| SharedString::from("Updated space map.")),
				output_trimmed: false,
			},
		],
	}
}

fn command_group(running: bool, is_error: bool) -> ToolGroupRecord {
	ToolGroupRecord {
		first_call_id: "call_bash_1".into(),
		items: vec![ToolCallItem {
			call_id: "call_bash_1".into(),
			tool_name: "Bash".into(),
			category: ToolCategory::Command,
			running_label: "Running a command".into(),
			settled_label: if is_error { "The command failed" } else { "Ran a command" }.into(),
			running,
			is_error,
			input_preview: Some("cargo test -p gs-core --lib tool_activity".into()),
			input_is_code: true,
			copy_text: Some("cargo test -p gs-core --lib tool_activity".into()),
			output_preview: (!running).then(|| {
				if is_error {
					SharedString::from("error[E0425]: cannot find value `x` in this scope\nExit code 101")
				} else {
					SharedString::from("running 4 tests\ntest session::tool_activity::tests::classifies_hidden_inline_and_failed_tools ... ok\ntest result: ok. 4 passed; 0 failed")
				}
			}),
			output_trimmed: !running && !is_error,
		}],
	}
}

fn sample_record(items: Vec<RecordItem>) -> LessonRecord {
	LessonRecord {
		id: CHAT_ID.into(),
		title: "Machine Learning".into(),
		space_id: Some("spc_prob".into()),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: false,
		must_answer_first: false,
		plan: LessonPlan::default(),
		items,
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: Default::default(),
	}
}

fn open_with_items(width: f32, items: Vec<RecordItem>, running: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>, Entity<LessonPage>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_record(sample_record(items), running, cx);
		});
	});
	play_for(&mut cx, window, QUIET);
	settle(&mut cx, window);
	(cx, window, frame, page)
}

#[test]
fn tool_rows_collapsed_unfolded_burst_and_error_pass_layout_and_rest_at_narrow_and_wide() {
	let items = vec![
		RecordItem::Learner("Help me learn machine learning from scratch.".into(), Vec::new()),
		RecordItem::Teacher("Let me check your space and sketch out a clean topic map first.".into()),
		RecordItem::ToolGroup(burst_group(false)),
		RecordItem::Teacher("I sketched your map from linear algebra through generalization. Let me run a quick check on the workspace.".into()),
		RecordItem::ToolGroup(command_group(false, false)),
		RecordItem::Teacher("Everything looks ready. What math background are you starting from?".into()),
	];

	for (width, class, tag) in [(1440., Width::Wide, "1440"), (720., Width::Narrow, "720"), (640., Width::Narrow, "640")] {
		let (mut cx, window, frame, _) = open_with_items(width, items.clone(), false);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "collapsed tool rows must ask 0 frames at rest ({width})");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "collapsed tool rows breaches at {width}:\n{}", breaches.join("\n"));
		settle(&mut cx, window);
		if (width - 1440.).abs() < 1. {
			headless::save_picture(&mut cx, window, "tool-rows-collapsed-1440");
		} else {
			headless::save_picture(&mut cx, window, &format!("tool-rows-narrow-{tag}"));
		}

		// Unfold the multi-tool burst (index 2 in blocks).
		click_in_sight(&mut cx, window, ctl("lesson", "tool-group-2"));
		play_for(&mut cx, window, QUIET);
		settle(&mut cx, window);
		let burst_breaches = check_frame_rules(&mut cx, window, class);
		assert!(burst_breaches.is_empty(), "unfolded burst breaches at {width}:\n{}", burst_breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "unfolded burst must ask 0 frames at rest ({width})");
		if (width - 1440.).abs() < 1. {
			headless::save_picture(&mut cx, window, "tool-rows-unfolded-burst-1440");
		}

		// Collapse burst and unfold single command tool (index 4 in blocks) with Copy key + Trimmed note.
		click_in_sight(&mut cx, window, ctl("lesson", "tool-group-2"));
		click_in_sight(&mut cx, window, ctl("lesson", "tool-group-4"));
		play_for(&mut cx, window, QUIET);
		settle(&mut cx, window);
		let copy = label_of(&mut cx, window, ctl("lesson", "tool-copy-4-0"));
		assert_eq!(copy.as_deref(), Some("Copy command: cargo test -p gs-core --lib tool_activity"), "the command's Copy key is missing or does not say what it copies");
		assert!(cx.update_window(window, |_, w, _| w.try_find(ElementId::Name("txt:lesson:tool-trim-4-0".into())).is_some()).unwrap(), "Trimmed note missing");
		let single_breaches = check_frame_rules(&mut cx, window, class);
		assert!(single_breaches.is_empty(), "unfolded single command breaches at {width}:\n{}", single_breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "unfolded single command must ask 0 frames at rest ({width})");
		if (width - 1440.).abs() < 1. {
			headless::save_picture(&mut cx, window, "tool-rows-unfolded-single-1440");
		}
	}

	// Error state: collapsed and unfolded with tokens.error_ink.
	let err_items = vec![
		RecordItem::Learner("Run the test suite.".into(), Vec::new()),
		RecordItem::Teacher("Running the unit tests now.".into()),
		RecordItem::ToolGroup(command_group(false, true)),
		RecordItem::Teacher("There is a missing variable `x` in that file.".into()),
	];
	let (mut cx, window, _, _) = open_with_items(1440., err_items, false);
	click_in_sight(&mut cx, window, ctl("lesson", "tool-group-2"));
	play_for(&mut cx, window, QUIET);
	settle(&mut cx, window);
	let err_breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(err_breaches.is_empty(), "error tool row breaches:\n{}", err_breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "error tool row must rest at 0 frames");
	headless::save_picture(&mut cx, window, "tool-rows-error-1440");
}

#[test]
fn running_tool_row_suppresses_wait_shimmer_and_duplicate_pdf_job_and_pauses_for_approval() {
	let pdf_running = ToolGroupRecord {
		first_call_id: "call_pdf_1".into(),
		items: vec![ToolCallItem {
			call_id: "call_pdf_1".into(),
			tool_name: "pdf".into(),
			category: ToolCategory::File,
			running_label: "Reading HW7.pdf".into(),
			settled_label: "Read HW7.pdf".into(),
			running: true,
			is_error: false,
			input_preview: Some("HW7.pdf".into()),
			input_is_code: false,
			copy_text: None,
			output_preview: None,
			output_trimmed: false,
		}],
	};
	let items = vec![
		RecordItem::Learner("Check HW7.pdf for me.".into(), Vec::new()),
		RecordItem::Teacher("Sure, looking through HW7.pdf now.".into()),
		RecordItem::ToolGroup(pdf_running),
	];
	let (mut cx, window, _, page) = open_with_items(1440., items, true);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_work(
				LiveWork {
					live: true,
					cause: Some(TurnCause::Message),
					steps: Vec::new(),
					approvals: Vec::new(),
					jobs: vec![BackgroundJob { id: "job_pdf_1".into(), kind: "pdf".into(), line: "Reading HW7.pdf".into() }],
					reading_file_id: None,
				},
				true,
				cx,
			);
		});
	});
	play_for(&mut cx, window, 320);
	// Strictly ONE shimmering element: bottom wait sentence is suppressed while inline tool row runs.
	assert!(cx.update_window(window, |_, w, _| w.try_find(ElementId::Name("txt:lesson:wait-sentence".into())).is_none()).unwrap(), "wait sentence must be hidden while inline tool row runs");
	// Duplicate pdf background job row is suppressed during the active turn.
	assert!(cx.update_window(window, |_, w, _| w.try_find(reg("lesson:bg-jobs")).is_none()).unwrap(), "duplicate pdf bg job must be hidden while inline pdf tool row runs");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "running shimmer tool row breaches:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "tool-rows-running-shimmer-1440");

	// Beside a background job's card the reply's own command goes on, and its row says so. The
	// reply's own card pauses the shimmer, and the row says that it waits.
	for (from_job, words) in [(true, "Running a command"), (false, "Waiting to run command")] {
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.apply_record(
					sample_record(vec![
						RecordItem::Learner("Run ls.".into(), Vec::new()),
						RecordItem::ToolGroup(command_group(true, false)),
					]),
					true,
					cx,
				);
				let work = Work {
					turn_live: true,
					cause: TurnCause::Message,
					number: None,
					opened: Moment::now(cx),
					writing: None,
					approvals: vec![ApprovalItem { from_job, ..lesson_fixture::approval_item() }],
					reading: None,
					jobs: Vec::new(),
				};
				page.set_fixture_work(Some(work), Vec::new(), cx);
			});
		});
		play_for(&mut cx, window, QUIET);
		assert_eq!(label_of(&mut cx, window, ctl("lesson", "tool-group-1")).as_deref(), Some(words), "a job's card: {from_job}");
		let appr_breaches = check_frame_rules(&mut cx, window, Width::Wide);
		assert!(appr_breaches.is_empty(), "tool row beside an approval breaches:\n{}", appr_breaches.join("\n"));
	}
}

#[test]
fn live_turn_streams_inline_tool_between_paragraphs_and_preserves_space_name_after_settle() {
	let made = std::env::temp_dir().join(format!("gs-tool-rows-live-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root: PathBuf = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let agent = FakeAgent::new(vec![vec![
		FakeStep::Text("Let me check your space first.".into()),
		FakeStep::Tool { name: "read_space".into(), args: json!({}) },
		FakeStep::OwnTool { name: "Bash".into(), input: json!({ "command": "echo ready" }) },
		FakeStep::Text("Everything is set up for you.".into()),
	]]);
	let runtime = agent.runtime();
	set_folder_agent(&app, runtime.agent()).unwrap();
	use_runtime(&app, runtime);

	let space = app.stores.spaces.create_space(&json!({ "name": "New space" })).unwrap();
	let space_id = space["id"].str_or_empty().to_owned();
	let chat = app.stores.chats.create_chat("First chat", Some("chat"), Some(&space_id), None, &[]).unwrap();
	let chat_id = chat["id"].str_or_empty().to_owned();

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::SavedLesson(chat_id.clone().into()), cx)));
	settle(&mut cx, window);

	let sent = RUNTIME.block_on(gs_services::turns::handle_chat_input(
		&app,
		&chat_id,
		gs_core::messages::input_events::TurnInput::Chat(gs_core::messages::input_events::ChatInput::Text { text: "Help me start".into(), attachments: None, about: None }),
		Some(gs_services::turns::learner_sent::SentFrom::Window),
	));
	assert_eq!(sent, gs_services::turns::TurnStartOutcome::Accepted);

	for _ in 0..400 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.run_until_parked();
		let _ = cx.update_window(window, |_, w, cx| w.render_frame(cx));
		let settled_ok = !is_turn_running(&app, &chat_id)
			&& cx.update(|cx| {
				let lesson = frame.read(cx).lesson().read(cx);
				lesson.blocks.iter().any(|b| matches!(b, Block::ToolGroup(_)))
					&& lesson.blocks.iter().filter(|b| matches!(b, Block::Passage { .. })).count() >= 2
			});
		if settled_ok {
			settle(&mut cx, window);
			break;
		}
		std::thread::sleep(Duration::from_millis(15));
	}

	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().read(cx);
		let kinds: Vec<&str> = lesson
			.blocks
			.iter()
			.map(|b| match b {
				Block::Plate(..) => "plate",
				Block::Passage { .. } => "passage",
				Block::ToolGroup(_) => "tool_group",
				_ => "other",
			})
			.collect();
		assert_eq!(kinds, ["plate", "passage", "tool_group", "passage"], "interleaved order must survive TurnSettled");
		let Block::ToolGroup(group) = &lesson.blocks[2] else { panic!("expected tool group") };
		assert_eq!(group.items.len(), 2);
		assert_eq!(group.items[0].settled_label.as_ref(), "Checked New space", "space name must NOT jump to 'Checked a space' after settle");
		assert_eq!(group.items[1].settled_label.as_ref(), "Ran a command");
	});
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "live settled tool row breaches:\n{}", breaches.join("\n"));
	let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_live_tool_row_that_fails_says_so() {
	let (mut cx, _window, _frame, page) = open_with_items(1440., vec![RecordItem::Teacher("Adding your deadline.".into())], true);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let call = gs_services::turns::StreamToolCall {
				call_id: "call_add".into(),
				tool_name: "add_space_deadline".into(),
				category: ToolCategory::Space,
				running_label: "Adding deadline “Midterm”".into(),
				settled_label: "Added deadline “Midterm”".into(),
				input_preview: None,
				input_is_code: false,
				copy_text: None,
			};
			page.handle_tool_start(call, cx);
			page.handle_tool_end("call_add", true, Some("bad date".into()), false, cx);
			let Some(Block::ToolGroup(group)) = page.blocks.last() else { panic!("expected tool group") };
			assert_eq!(group.items[0].settled_label.as_ref(), "Couldn't add deadline “Midterm”");
		});
	});
}

#[test]
fn live_tool_group_survives_mid_turn_reload_and_never_replays_rise_in_on_settle() {
	let base_items = vec![
		RecordItem::Learner("Help me start".into(), Vec::new()),
		RecordItem::Teacher("Checking your space.".into()),
	];
	let (mut cx, _window, _frame, page) = open_with_items(1440., base_items.clone(), true);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let settled_before = page.blocks.len();
			let live_call = gs_services::turns::StreamToolCall {
				call_id: "call_live_only".into(),
				tool_name: "read_space".into(),
				category: ToolCategory::Space,
				running_label: "Looking at New space".into(),
				settled_label: "Checked New space".into(),
				input_preview: None,
				input_is_code: false,
				copy_text: None,
			};
			page.handle_tool_start(live_call, cx);
			assert_eq!(page.blocks.len(), settled_before + 1);
			assert!(page.moves.arrivals.of(settled_before).is_some(), "new live ToolGroup registers its own arrival");

			// Mid-turn RecordChanged (running = true) keeps the live ToolGroup appended.
			let _ = page.rebuild_blocks(base_items.clone(), &std::collections::HashMap::new(), true, cx);
			assert_eq!(page.blocks.len(), settled_before + 1, "mid-turn reload must preserve live ToolGroup");

			// TurnSettled (running = false) with that same ToolGroup persisted excludes it from `gained`.
			let mut final_items = base_items;
			final_items.push(RecordItem::ToolGroup(ToolGroupRecord {
				first_call_id: "call_live_only".into(),
				items: vec![ToolCallItem {
					call_id: "call_live_only".into(),
					tool_name: "read_space".into(),
					category: ToolCategory::Space,
					running_label: "Looking at New space".into(),
					settled_label: "Checked New space".into(),
					running: false,
					is_error: false,
					input_preview: None,
					input_is_code: false,
					copy_text: None,
					output_preview: None,
					output_trimmed: false,
				}],
			}));
			let gained = page.rebuild_blocks(final_items, &std::collections::HashMap::new(), false, cx);
			assert!(!gained.contains(&settled_before), "already-shown live ToolGroup must be excluded from gained on TurnSettled");
		});
	});
}
