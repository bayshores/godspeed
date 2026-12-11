//! Real-backend interactive journey gates: boots an isolated `gs_services::App` in a temporary
//! folder (`sounds: false, startupSound: false`) inside headless GPUI `Frame::new`, seeds real
//! space, deadline, graph, and homework records, and drives the interactive UI flows end to end.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_base::fsx::write_text_atomic;
use gs_json::json;
use gs_runtime::fake::FakeAgent;
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::spaces::add_copied_file;

use super::lesson_fixture::PAGE_BYTES;
use super::reach::click_in_sight;
use super::rules::Found;
use super::{HEIGHT, check_frame_rules, settle};
use crate::derive::graph::project;
use crate::derive::lesson_dock::LessonDocument;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::graph_spaces::Spaces;
use crate::pages::lesson::Waits;
use crate::pages::{Place, SpacePage};
use crate::records::feed::tests::{self as feed_tests, Scratch};
use crate::records::lesson_panels::LessonStatsData;
use crate::records::lesson_sheets::{OpenProblem, ProblemPiece};
use crate::self_test::journeys::seed_graph_ledger;

struct Seeded {
	_scratch: Scratch,
	app: Arc<gs_services::App>,
	space_id: String,
	deadline_id: String,
	chat_id: String,
	topic_ids: Vec<String>,
}

pub(super) fn silent_scratch_app() -> (Scratch, Arc<gs_services::App>) {
	let (root, app) = feed_tests::scratch_app();
	write_text_atomic(&app.paths.settings_file, r#"{"sounds":false,"startupSound":false}"#).unwrap();
	let runtime = FakeAgent::default().runtime();
	set_folder_agent(&app, runtime.agent()).unwrap();
	use_runtime(&app, runtime);
	(root, app)
}

fn seed_backend() -> Seeded {
	let (scratch, app) = silent_scratch_app();
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].str_or_empty().to_owned();
	let about = add_copied_file(&app, &space_id, "about.md", b"## Format\n\nFive short problems on eigenvalues and matrices.\n").unwrap();
	let about_id = about["id"].str_or_empty().to_owned();
	let deadline_id = app
		.stores
		.spaces
		.add_deadline(
			&space_id,
			&json!({
				"name": "Midterm 1",
				"kind": "exam",
				"date": "2099-05-01",
				"fileIds": [about_id],
				"aboutFileId": about_id
			}),
		)
		.unwrap()["id"]
		.str_or_empty()
		.to_owned();
	let topic_ids = seed_graph_ledger(&app, &space_id).unwrap();

	let chat_id = app.stores.chats.create_chat("Eigenvalues homework", Some("homework"), Some(&space_id), Some(&deadline_id), &[]).unwrap()["id"].str_or_empty().to_owned();
	let now = clock::now_ms();
	let matrix_q = "Find the eigenvalues of $A = \\begin{pmatrix} 4 & 1 \\\\ -1 & 2 \\end{pmatrix}$.";
	let messages = vec![
		json!({
			"role": "assistant",
			"id": "m_1",
			"content": [
				{ "type": "text", "text": "Let's check the characteristic polynomial for this matrix." },
				{ "type": "toolCall", "id": "q_matrix", "name": "quiz", "arguments": { "type": "check", "question": matrix_q, "correctAnswer": "3" } }
			],
			"timestamp": now
		}),
		json!({
			"role": "toolResult",
			"toolCallId": "q_matrix",
			"toolName": "quiz",
			"isError": false,
			"details": {
				"kind": "quiz",
				"dontKnow": false,
				"correct": true,
				"answers": [],
				"givenText": "$\\lambda = 3$",
				"rightText": "$\\lambda = 3$",
				"questionText": matrix_q,
				"answeredAt": "2026-11-10T10:05:00.000Z"
			},
			"timestamp": now + 1
		}),
	];
	app.stores.chats.save_messages(&chat_id, &messages).unwrap();

	Seeded { _scratch: scratch, app, space_id, deadline_id, chat_id, topic_ids }
}

pub(super) fn open_live(app: Arc<gs_services::App>, width: f32, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, frame) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::new(app, window, cx);
			frame.open_at(place, cx);
			frame
		})
	});
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	(cx, window, frame)
}

pub(super) fn wait_until(cx: &mut HeadlessAppContext, window: AnyWindowHandle, what: &str, ready: impl Fn(&mut HeadlessAppContext) -> bool) {
	for _ in 0..200 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		if ready(cx) {
			settle(cx, window);
			return;
		}
		std::thread::sleep(Duration::from_millis(15));
	}
	panic!("timed out waiting for {what}");
}

/// The seeded graph again in `space_id` under other fact and topic ids, so no fact is in two spaces.
fn seed_other_graph(app: &gs_services::App, space_id: &str) {
	seed_graph_ledger(app, space_id).unwrap();
	let dir = app.paths.spaces.join(space_id).join("graph");
	for file in ["nodes.jsonl", "chains.jsonl", "topics.jsonl"] {
		let path = dir.join(file);
		let text = std::fs::read_to_string(&path).unwrap().replace("\"f_", "\"g_").replace("\"t_", "\"u_");
		write_text_atomic(&path, &text).unwrap();
	}
}

/// With All spaces on, deleting every fact of two spaces through the services leaves none drawn:
/// the read with no facts turns All spaces off, and the open space is read again alone.
#[test]
fn deleting_every_fact_with_all_spaces_on_leaves_none_drawn() {
	let (_scratch, app) = silent_scratch_app();
	let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
	let (open, other) = (space("Linear Algebra"), space("Spanish"));
	seed_graph_ledger(&app, &open).unwrap();
	seed_other_graph(&app, &other);
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::Space { id: open.into(), page: SpacePage::Graph });
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	wait_until(&mut cx, window, "the open space's graph and the list of spaces", |cx| {
		cx.update(|cx| graph.read(cx).data.ready().is_some_and(|d| !d.facts.is_empty()) && frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.len() >= 2))
	});
	cx.update(|cx| graph.update(cx, |g, cx| g.set_all_spaces(true, cx)));
	wait_until(&mut cx, window, "both spaces' facts", |cx| cx.update(|cx| graph.read(cx).data.ready().is_some_and(|d| d.blocks.len() == 2 && d.facts.iter().any(|f| f.id.starts_with("g_")))));

	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			let every: Vec<String> = g.data.ready().map(|d| d.facts.iter().map(|f| f.id.to_string()).collect()).unwrap_or_default();
			g.set_picked(every, true, cx);
			g.ask_delete_picked(cx);
			g.confirm_delete(cx);
		});
	});
	wait_until(&mut cx, window, "the deleted facts to leave the page", |cx| {
		cx.update(|cx| {
			let g = graph.read(cx);
			g.spaces == Spaces::One && g.data.ready().is_some_and(|d| d.facts.is_empty() && d.blocks.is_empty())
		})
	});
	let (picked, asked) = cx.update(|cx| (graph.read(cx).picked_facts.len(), graph.read(cx).delete_ask.is_some()));
	assert_eq!((picked, asked), (0, false), "no deleted fact stays picked or asked about");
}

#[test]
fn deadline_write_mock_transitions_cleanly_to_mock_without_reentrancy_panic() {
	let seeded = seed_backend();
	let (mut cx, window, frame) = open_live(seeded.app.clone(), 1500., Place::Deadline(seeded.deadline_id.clone().into()));
	wait_until(&mut cx, window, "deadline detail ready", |cx| cx.update(|cx| frame.read(cx).deadline_detail().read(cx).detail().is_some()));

	cx.update(|cx| {
		let detail = frame.read(cx).deadline_detail().clone();
		detail.update(cx, |page, cx| page.write_mock(cx));
	});

	wait_until(&mut cx, window, "Place::Mock navigation after write_mock", |cx| {
		cx.update(|cx| {
			if let Some(err) = frame.read(cx).deadline_detail().read(cx).mock_error.clone() {
				panic!("write_mock failed unexpectedly: {err}");
			}
			matches!(frame.read(cx).place(), Place::Mock { .. })
		})
	});

	let place = cx.update(|cx| frame.read(cx).place());
	assert!(
		matches!(place, Place::Mock { ref space, .. } if space.as_ref() == seeded.space_id),
		"expected Place::Mock in space {}, got {place:?}",
		seeded.space_id
	);
}

#[test]
fn graph_pick_topic_frames_cluster_in_view_above_bottom_drawer() {
	let seeded = seed_backend();
	let place = Place::Space { id: seeded.space_id.clone().into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_live(seeded.app.clone(), 1500., place);
	wait_until(&mut cx, window, "real graph ready", |cx| {
		cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().is_some_and(|d| d.topics.len() >= 10))
	});

	for topic_id in [seeded.topic_ids[0].as_str(), seeded.topic_ids[5].as_str(), seeded.topic_ids[11].as_str()] {
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_topic(Some(topic_id.to_owned().into()), cx));
		});
		// Step through the camera flight frames so `last_canvas_bounds` updates after the slip opens.
		for _ in 0..8 {
			cx.background_executor.advance_clock(Duration::from_millis(120));
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		settle(&mut cx, window);

		let (cam, cam_frame, in_view, sx, sy) = cx.update(|cx| {
			let g = frame.read(cx).graph().read(cx);
			let scene = g.last_scene.borrow().clone().expect("graph scene cached after pick_topic");
			let cam = g.cam.expect("camera set after pick_topic");
			let in_view = g.in_view(&scene.sky, scene.frame, cam, scene.nn, &scene.figures);
			let cluster = scene.sky.cluster(topic_id).expect("picked topic cluster present").clone();
			let (sx, sy) = project(cam, scene.frame).screen(cluster.cx, cluster.cy);
			(cam, scene.frame, in_view, sx, sy)
		});
		let iv = in_view.unwrap_or_else(|| panic!("pick_topic({topic_id}) did not zoom in: cam={cam:?}"));
		assert!(
			iv.topics >= 1 && iv.facts >= 1,
			"pick_topic({topic_id}) landed on empty void: in_view={iv:?}, cam={cam:?}, frame={cam_frame:?}, projected=({sx:.1}, {sy:.1})"
		);
		assert!(
			sx >= 0. && sx <= cam_frame.w && sy >= 0. && sy <= cam_frame.h,
			"pick_topic({topic_id}) projected cluster center ({sx:.1}, {sy:.1}) outside visible canvas (0..{:.1}, 0..{:.1}), cam={cam:?}",
			cam_frame.w,
			cam_frame.h
		);
	}
}

#[test]
fn homework_pdf_problem_renders_visible_image_when_document_panel_narrows_to_strip() {
	let seeded = seed_backend();
	let (mut cx, window, frame) = open_live(seeded.app.clone(), 880., Place::SavedLesson(seeded.chat_id.clone().into()));
	wait_until(&mut cx, window, "homework lesson and panels loaded", |cx| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			lesson.chat_id.as_deref() == Some(seeded.chat_id.as_str()) && !lesson.blocks.is_empty() && lesson.panels.stats.total_messages > 0
		})
	});

	let docs = vec![LessonDocument {
		id: SharedString::from("f_hw1"),
		name: SharedString::from("Problem set 6"),
		path: Some(SharedString::from("Problem set 6.pdf")),
		pdf: true,
		pages: Some(2),
		aspect: Some(1200. / 640.),
	}];
	let bytes: Arc<[u8]> = Arc::from(PAGE_BYTES);
	let pages = HashMap::from([((SharedString::from("f_hw1"), 1), bytes.clone()), ((SharedString::from("f_hw1"), 2), bytes.clone())]);
	let stats = LessonStatsData { replies: 1, context_tokens: Some(2_000.), summarize_at: Some(40_000.), providers: vec![], covered_count: 1, total_messages: 2, extracting: false };
	let problem = OpenProblem {
		tool_call_id: SharedString::from("p_hw_pdf"),
		number: Some(SharedString::from("1")),
		statement: SharedString::from("Find the eigenvalues of $A$."),
		part: None,
		piece: Some(ProblemPiece {
			file_id: SharedString::from("f_hw1"),
			page: 1,
			crop: [0.05, 0.1, 0.95, 0.55],
			// Whole-page portrait aspect paired with landscape cropped bytes catches strip blank-crop regressions.
			aspect: 612. / 792.,
			bytes: Some(bytes),
			caption: SharedString::from("Page 1"),
		}),
		choices: None,
		figure: None,
		sent_after_open: true, test: None,
	};

	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| {
			page.set_fixture_panels(docs, pages, stats, cx);
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(Some(problem), cx);
		});
	});
	settle(&mut cx, window);

	// Open the docked Document panel so the lesson narrows below 1000 px into strip mode.
	click_in_sight(&mut cx, window, ctl("head", "document"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:problem-strip")).is_some()).unwrap(), "lesson did not enter strip mode beside Document panel");

	for mode in ["folded", "expanded"] {
		if mode == "expanded" {
			click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
			settle(&mut cx, window);
		}
		let (img_bounds, strip_bounds, scroll_bounds, bg) = cx
			.update_window(window, |_, window, cx| {
				let els = window.elements();
				let img = els.iter().find(|el| el.path().last() == Some(&reg("lesson:problem-piece-image"))).map(|el| el.bounds());
				let strip = els.iter().find(|el| el.path().last() == Some(&reg("lesson:problem-strip"))).map(|el| el.bounds());
				let scroll = els.iter().find(|el| el.path().last() == Some(&reg("scroll:lesson:problem"))).map(|el| el.bounds());
				(img, strip, scroll, cx.look().tokens.surface.well)
			})
			.unwrap();
		let bounds = img_bounds.unwrap_or_else(|| panic!("lesson:problem-piece-image missing in strip ({mode}) mode"));
		let shot = headless::picture(&mut cx, window, &format!("journey-hw-strip-{mode}"));
		let visible = strip_bounds.map_or(bounds, |sb| bounds.intersect(&sb));
		let visible = scroll_bounds.map_or(visible, |sc| visible.intersect(&sc));
		let ink = headless::differing(&shot, visible, headless::pixel_of(bg), 12);
		let (w, h) = (f32::from(visible.size.width), f32::from(visible.size.height));
		assert!(w >= 120., "lesson:problem-piece-image collapsed horizontally in {mode} strip mode: {w:.1}x{h:.1}");
		assert!(h >= 40., "lesson:problem-piece-image collapsed vertically in {mode} strip mode: {w:.1}x{h:.1}");
		assert!(ink >= 200, "lesson:problem-piece-image painted blank in {mode} strip mode (ink={ink}, visible={visible:?})");
	}
}

#[test]
fn collapsed_answered_row_with_2x2_matrix_has_no_vertical_clipping() {
	let seeded = seed_backend();
	let (mut cx, window, frame) = open_live(seeded.app.clone(), 1500., Place::SavedLesson(seeded.chat_id.clone().into()));
	wait_until(&mut cx, window, "lesson with answered 2x2 matrix loaded", |cx| {
		cx.update(|cx| !frame.read(cx).lesson().read(cx).blocks.is_empty())
	});

	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "collapsed answered 2x2 matrix layout breaches:\n{}", breaches.join("\n"));

	// Verify no `txt:math` inside the collapsed answered row is vertically clipped by its holder or card.
	let clipped = cx
		.update_window(window, |_, window, _| {
			let elements = window.elements();
			let found = Found::all(&elements);
			let row = found.iter().find(|el| el.name.starts_with("reg:lesson:answered-")).expect("collapsed answered row present");
			let mut issues = Vec::new();
			for el in &elements {
				let path = el.path();
				let in_row = path.iter().any(|id| matches!(id, gpui_kit::ElementId::Name(n) if n.starts_with("reg:lesson:answered-")));
				let is_math = matches!(path.last(), Some(gpui_kit::ElementId::Name(n)) if n.as_ref() == "txt:math");
				if !in_row || !is_math {
					continue;
				}
				let mb = el.bounds();
				let rb = row.bounds;
				if f32::from(mb.top()) < f32::from(rb.top()) - 0.5 || f32::from(mb.bottom()) > f32::from(rb.bottom()) + 0.5 {
					issues.push(format!("txt:math y={:.1}..{:.1} clipped by answered row y={:.1}..{:.1}", f32::from(mb.top()), f32::from(mb.bottom()), f32::from(rb.top()), f32::from(rb.bottom())));
				}
				for clip in &found {
					if clip.name.starts_with("reg:clip:") && path.iter().any(|id| matches!(id, gpui_kit::ElementId::Name(n) if n.as_ref() == clip.name)) {
						let cb = clip.bounds;
						if f32::from(mb.top()) < f32::from(cb.top()) - 0.5 || f32::from(mb.bottom()) > f32::from(cb.bottom()) + 0.5 {
							issues.push(format!("txt:math y={:.1}..{:.1} clipped vertically by {} y={:.1}..{:.1}", f32::from(mb.top()), f32::from(mb.bottom()), clip.name, f32::from(cb.top()), f32::from(cb.bottom())));
						}
					}
				}
			}
			issues
		})
		.unwrap();
	assert!(clipped.is_empty(), "collapsed answered row vertically clipped 2x2 matrix:\n{}", clipped.join("\n"));
}
