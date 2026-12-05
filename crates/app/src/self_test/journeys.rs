//! Real-backend interactive journey checks for `godspeed-app --self-test`:
//! - Creating/opening a deadline and running Write the mock opens `Place::Mock` without panicking.
//! - Opening Graph with topics and calling `pick_topic` keeps the picked cluster in view.
//!
//! Uses a temporary space inside the app's data folder and removes it afterward. In release builds
//! without a stand-in agent, temporarily guards `agent-folder.json` with a non-existent Codex start
//! command so `create_mock` never invokes Claude or touches the network, then restores it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, AsyncApp, Entity};
use gs_base::fsx::{write_atomic, write_text_atomic};
use gs_json::{json, stringify};
use gs_services::spaces::{add_copied_file, add_space_deadline};

use super::{Run, browser, draw_now, ms, report};
use crate::derive::graph::project;
use crate::frame::Frame;
use crate::pages::{Place, SpacePage};

pub(super) const DEADLINE_MOCK: &str = "Deadline Write the mock navigates cleanly to the mock page";
pub(super) const GRAPH_PICK: &str = "Graph pick_topic keeps the picked topic cluster in view";

const FLIGHT_STEP: Duration = Duration::from_millis(60);
const FLIGHT_TIMEOUT: Duration = Duration::from_secs(3);

const SEED_TOPICS: [&str; 12] = [
	"Vector Spaces",
	"Linear Maps",
	"Row Reduction",
	"Determinants",
	"Eigenvalues",
	"Diagonalization",
	"Inner Products",
	"Orthogonality",
	"Gram-Schmidt",
	"Least Squares",
	"Symmetric Matrices",
	"Singular Values",
];

/// Seeds a multi-topic graph (`nodes.jsonl`, `chains.jsonl`, `topics.jsonl`) for `space_id`,
/// returning the created topic ids. Shared by `--self-test` and headless journey tests.
pub(crate) fn seed_graph_ledger(app: &gs_services::App, space_id: &str) -> Result<Vec<String>, String> {
	let graph_dir = app.paths.spaces.join(space_id).join("graph");
	std::fs::create_dir_all(&graph_dir).map_err(|err| format!("could not create graph folder: {err}"))?;
	let mut node_lines = Vec::new();
	let mut chain_lines = Vec::new();
	let mut topics_json = Vec::new();
	let mut topic_ids = Vec::new();
	for (i, name) in SEED_TOPICS.iter().enumerate() {
		let tid = format!("t_{i:02}");
		topic_ids.push(tid.clone());
		let mut members = Vec::new();
		let count = 3 + (i % 3);
		for m in 0..count {
			let fid = format!("f_{i:02}_{m}");
			members.push(fid.clone());
			let node = json!({
				"id": fid,
				"name": format!("{name} fact {}", m + 1),
				"statement": format!("Core property {} of {name}.", m + 1),
				"aliases": [],
				"createdAt": "2026-11-10T10:00:00.000Z",
				"provenance": [{ "chatId": "chat_seed", "messageId": "m_1" }]
			});
			node_lines.push(stringify(&node));
		}
		if i > 0 {
			let chain = json!({
				"id": format!("arg_{i:02}"),
				"premises": [format!("f_{:02}_0", i - 1)],
				"conclusion": format!("f_{i:02}_0"),
				"createdAt": "2026-11-10T10:00:00.000Z",
				"provenance": [{ "chatId": "chat_seed", "messageId": "m_1" }]
			});
			chain_lines.push(stringify(&chain));
		}
		topics_json.push(json!({ "id": tid, "name": *name, "members": members }));
	}
	let topics_entry = json!({ "at": "2026-11-10T10:00:00.000Z", "topics": topics_json });
	write_text_atomic(&graph_dir.join("nodes.jsonl"), &format!("{}\n", node_lines.join("\n"))).map_err(|err| err.to_string())?;
	write_text_atomic(&graph_dir.join("chains.jsonl"), &format!("{}\n", chain_lines.join("\n"))).map_err(|err| err.to_string())?;
	write_text_atomic(&graph_dir.join("topics.jsonl"), &format!("{}\n", stringify(&topics_entry))).map_err(|err| err.to_string())?;
	Ok(topic_ids)
}

struct SeededSelfTest {
	space_id: String,
	deadline_id: String,
	first_topic: String,
	agent_file: Option<(PathBuf, Option<Vec<u8>>)>,
}

fn seed_temp_space(app: &Arc<gs_services::App>) -> Result<SeededSelfTest, String> {
	let agent_file = if gs_services::app::agents::plays_on_stand_in(app) {
		None
	} else {
		let path = app.paths.data.join("agent-folder.json");
		let previous = std::fs::read(&path).ok();
		// A nonexistent Codex command fails fast with zero network or Claude calls during release smoke tests.
		write_text_atomic(&path, r#"{"agent":"codex","startCommands":{"codex":"godspeed-self-test-disabled"}}"#).map_err(|err| err.to_string())?;
		Some((path, previous))
	};
	let space = app.stores.spaces.create_space(&json!({ "name": "Self-test space" }))?;
	let space_id = space["id"].str_or_empty().to_owned();
	let about = add_copied_file(app, &space_id, "about.md", b"## Format\n\nShort self-test mock.\n").map_err(|err| err.error)?;
	let about_id = about["id"].str_or_empty().to_owned();
	let deadline = add_space_deadline(
		app,
		&space_id,
		&json!({
			"name": "Self-test exam",
			"kind": "exam",
			"date": "2099-05-01",
			"fileIds": [about_id],
			"aboutFileId": about_id
		}),
	)
	.map_err(|err| err.error)?;
	let deadline_id = deadline["id"].str_or_empty().to_owned();
	let topic_ids = seed_graph_ledger(app, &space_id)?;
	let first_topic = topic_ids.into_iter().next().ok_or_else(|| "seeded graph had no topics".to_owned())?;
	Ok(SeededSelfTest { space_id, deadline_id, first_topic, agent_file })
}

async fn cleanup_temp_space(window: AnyWindowHandle, frame: &Entity<Frame>, services: &Arc<gs_services::App>, seeded: SeededSelfTest, cx: &mut AsyncApp) {
	cx.update(|cx| {
		frame.update(cx, |frame, cx| frame.open_at(Place::Home, cx));
		if let Err(why) = draw_now(window, cx) {
			eprintln!("[self-test] return Home draw failed: {why}");
		}
	});
	if let Err(err) = gs_services::spaces::delete_space(services, &seeded.space_id).await {
		eprintln!("[self-test] failed to delete temporary space {}: {}", seeded.space_id, err.error);
	}
	if let Some((path, previous)) = seeded.agent_file {
		match previous {
			Some(bytes) => {
				if let Err(err) = write_atomic(&path, &bytes, None) {
					eprintln!("[self-test] failed to restore {}: {err}", path.display());
				}
			}
			None => {
				if let Err(err) = std::fs::remove_file(&path)
					&& err.kind() != std::io::ErrorKind::NotFound
				{
					eprintln!("[self-test] failed to remove {}: {err}", path.display());
				}
			}
		}
	}
}

/// Runs the real-backend Deadline -> Write the mock and Graph -> `pick_topic` checks in the hidden window.
pub(super) async fn check(window: AnyWindowHandle, frame: &Entity<Frame>, services: &Arc<gs_services::App>, run: &Rc<RefCell<Run>>, cx: &mut AsyncApp) {
	let seeded = match seed_temp_space(services) {
		Ok(seeded) => seeded,
		Err(why) => {
			report(run, DEADLINE_MOCK, Err(why.clone()));
			report(run, GRAPH_PICK, Err(why));
			return;
		}
	};
	let mock_result = check_deadline_write_mock(window, frame, &seeded, cx).await;
	report(run, DEADLINE_MOCK, mock_result);
	let graph_result = check_graph_pick_topic(window, frame, &seeded, cx).await;
	// Clean up before reporting the final check, because `report` exits the process once `waiting` empties.
	cleanup_temp_space(window, frame, services, seeded, cx).await;
	report(run, GRAPH_PICK, graph_result);
}

async fn check_deadline_write_mock(window: AnyWindowHandle, frame: &Entity<Frame>, seeded: &SeededSelfTest, cx: &mut AsyncApp) -> Result<String, String> {
	let deadline_id = seeded.deadline_id.clone();
	cx.update(|cx| {
		frame.update(cx, |frame, cx| frame.open_at(Place::Deadline(deadline_id.into()), cx));
		draw_now(window, cx)
	})?;
	browser::until(cx, "deadline detail loaded", browser::STEP, |cx| frame.read(cx).deadline_detail().read(cx).detail().is_some().then_some(())).await?;
	cx.update(|cx| {
		let detail = frame.read(cx).deadline_detail().clone();
		detail.update(cx, |page, cx| page.write_mock(cx));
	});
	browser::until(cx, "Place::Mock navigation after write_mock", browser::STEP, |cx| {
		if let Some(err) = frame.read(cx).deadline_detail().read(cx).mock_error.clone() {
			return Some(Err(format!("write_mock failed: {err}")));
		}
		match frame.read(cx).place() {
			Place::Mock { space, .. } if space.as_ref() == seeded.space_id => Some(Ok(())),
			_ => None,
		}
	})
	.await??;
	// Draw twice after flight settles so `last_scene` reflects final post-slip canvas bounds.
	cx.update(|cx| draw_now(window, cx))?;
	let took = cx.update(|cx| draw_now(window, cx))?;
	Ok(format!("Place::Mock drawn in {}", ms(took)))
}

async fn check_graph_pick_topic(window: AnyWindowHandle, frame: &Entity<Frame>, seeded: &SeededSelfTest, cx: &mut AsyncApp) -> Result<String, String> {
	let place = Place::Space { id: seeded.space_id.clone().into(), page: SpacePage::Graph };
	cx.update(|cx| {
		frame.update(cx, |frame, cx| frame.open_at(place, cx));
		draw_now(window, cx)
	})?;
	browser::until(cx, "seeded graph topics loaded", browser::STEP, |cx| {
		frame.read(cx).graph().read(cx).data.ready().is_some_and(|d| d.topics.len() >= 10).then_some(())
	})
	.await?;
	// Draw twice so `last_canvas_bounds` reflects the full canvas before picking a topic.
	cx.update(|cx| draw_now(window, cx))?;
	cx.update(|cx| draw_now(window, cx))?;
	let topic_id = seeded.first_topic.clone();
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some(topic_id.into()), cx));
	});
	let started = Instant::now();
	loop {
		cx.update(|cx| draw_now(window, cx))?;
		let settled = cx.update(|cx| {
			let g = frame.read(cx).graph().read(cx);
			g.flight.is_none() && g.pending_flight.is_none()
		});
		if settled {
			break;
		}
		if started.elapsed() > FLIGHT_TIMEOUT {
			return Err("graph camera flight did not settle".to_owned());
		}
		cx.background_executor().timer(FLIGHT_STEP).await;
	}
	// Draw twice after flight settles so `last_scene` reflects final post-slip canvas bounds.
	cx.update(|cx| draw_now(window, cx))?;
	let took = cx.update(|cx| draw_now(window, cx))?;
	let topic_id = seeded.first_topic.as_str();
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow().clone().ok_or_else(|| "no cached graph scene after pick_topic".to_owned())?;
		let cam = g.cam.ok_or_else(|| "no camera set after pick_topic".to_owned())?;
		let iv = g.in_view(&scene.sky, scene.frame, cam, scene.nn, &scene.figures).ok_or_else(|| format!("pick_topic did not zoom in: cam={cam:?}"))?;
		if iv.topics < 1 || iv.facts < 1 {
			return Err(format!("pick_topic landed on empty void: in_view={iv:?}, cam={cam:?}"));
		}
		let cluster = scene.sky.cluster(topic_id).ok_or_else(|| format!("picked topic {topic_id} missing from sky"))?;
		let (sx, sy) = project(cam, scene.frame).screen(cluster.cx, cluster.cy);
		if sx < 0. || sx > scene.frame.w || sy < 0. || sy > scene.frame.h {
			return Err(format!("picked topic ({sx:.1}, {sy:.1}) outside canvas (0..{:.1}, 0..{:.1}), cam={cam:?}", scene.frame.w, scene.frame.h));
		}
		Ok(format!("{} topics, {} facts in view, drawn in {}", iv.topics, iv.facts, ms(took)))
	})
}
