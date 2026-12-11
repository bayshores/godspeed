//! Deleting a lesson's, a notes file's or one fact's traces from the ledgers.

use gs_core::graph::graph_deletion::{ChatDeleteMode, delete_chat_traces, delete_node_traces, delete_source_traces};
use gs_json::{Json, json};

use crate::ledgers::{Ledgers, State};

fn error(message: String) -> Json {
	json!({ "error": message })
}

fn chat_step(state: &mut State, step: &Json) -> Json {
	let id = step["id"].as_str().unwrap();
	let result = if step["kind"].as_str() == Some("source") {
		delete_source_traces(&state.view(), id)
	} else {
		let mode = match step["mode"].as_str() {
			Some("preserve-graph") => ChatDeleteMode::PreserveGraph,
			Some("delete-nodes") => ChatDeleteMode::DeleteNodes,
			other => panic!("unknown mode {other:?}"),
		};
		Ok(delete_chat_traces(&state.view(), id, mode))
	};
	match result {
		Ok((stats, delta)) => {
			state.apply(delta);
			stats.to_json()
		}
		Err(message) => error(message),
	}
}

pub fn run(op: &str, input: &Json) -> Json {
	let mut state = Ledgers::load(&input["ledgers"]).state();
	let results: Json = if op == "delete_chats" {
		input["steps"].as_arr().unwrap().iter().map(|step| chat_step(&mut state, step)).collect()
	} else {
		input["ids"]
			.as_arr()
			.unwrap()
			.iter()
			.map(|id| match delete_node_traces(&state.view(), id.as_str().unwrap()) {
				Some((stats, delta)) => {
					state.apply(delta);
					json!({ "chainsRemoved": stats.chains_removed })
				}
				None => Json::Null,
			})
			.collect()
	};
	json!({ "results": results, "rewrites": state.rewrite_log(), "ledgers": state.marks() })
}
