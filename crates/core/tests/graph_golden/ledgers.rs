//! The ledgers a case starts from: a fixture space by name, or the ledgers inline.

use std::path::PathBuf;

use gs_core::graph::graph::{GraphDelta, GraphLedgers};
use gs_json::{Json, Obj, parse};

const KEYS: [&str; 7] = ["nodes", "chains", "coverage", "checkpoints", "sources", "chats", "topics"];

fn fixtures() -> PathBuf {
	PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/graph"))
}

fn jsonl(path: PathBuf) -> Json {
	let text = std::fs::read_to_string(&path).unwrap_or_default();
	text.lines().filter(|line| !line.is_empty()).map(|line| parse(line).unwrap()).collect()
}

fn json_file(path: PathBuf) -> Json {
	parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A fixture transcript.
pub fn transcript(id: &str) -> Vec<Json> {
	json_file(fixtures().join("transcripts").join(format!("{id}.json"))).as_arr().unwrap().clone()
}

/// Mutable in-memory ledgers for golden merge/deletion cases, applying pure `GraphDelta`s and
/// logging which ledgers each rewrite step replaced.
pub struct State {
	pub nodes: Vec<Json>,
	pub chains: Vec<Json>,
	pub coverage: Vec<Json>,
	pub checkpoints: Vec<Json>,
	pub sources: Vec<Json>,
	rewrites: Vec<Vec<&'static str>>,
}

impl State {
	pub fn view(&self) -> GraphLedgers<'_> {
		GraphLedgers { nodes: &self.nodes, chains: &self.chains, coverage: &self.coverage, checkpoints: &self.checkpoints }
	}

	pub fn apply(&mut self, delta: GraphDelta) {
		if delta.rewrite_nodes.is_none() {
			self.nodes.extend(delta.append_nodes);
		}
		if delta.rewrite_chains.is_none() {
			self.chains.extend(delta.append_chains);
		}
		if delta.rewrite_coverage.is_none() {
			self.coverage.extend(delta.append_coverage);
		}
		if delta.rewrite_checkpoints.is_none() {
			self.checkpoints.extend(delta.append_checkpoints);
		}
		let mut log = Vec::new();
		for (name, rows, target) in [
			("nodes", delta.rewrite_nodes, &mut self.nodes),
			("chains", delta.rewrite_chains, &mut self.chains),
			("coverage", delta.rewrite_coverage, &mut self.coverage),
			("checkpoints", delta.rewrite_checkpoints, &mut self.checkpoints),
		] {
			if let Some(rows) = rows {
				*target = rows;
				log.push(name);
			}
		}
		if !log.is_empty() {
			self.rewrites.push(log);
		}
		if let Some(id) = delta.remove_source_id {
			self.sources.retain(|s| s["id"].as_str() != Some(id.as_str()));
		}
	}

	pub fn marks(&self) -> Json {
		let mut out = Obj::new();
		out.insert("nodes", self.nodes.clone());
		out.insert("chains", self.chains.clone());
		out.insert("coverage", self.coverage.clone());
		out.insert("checkpoints", self.checkpoints.clone());
		out.insert("sources", self.sources.clone());
		Json::Obj(out)
	}

	pub fn rewrite_log(&self) -> Json {
		self.rewrites.iter().map(|keys| keys.iter().map(|k| Json::from(*k)).collect::<Json>()).collect()
	}
}

/// The seven ledgers of one case: `nodes`, `chains`, `coverage`, `checkpoints`, `sources`, `chats`, `topics`.
pub struct Ledgers(pub Obj);

impl Ledgers {
	/// `spec` is a fixture name or the ledgers object.
	pub fn load(spec: &Json) -> Ledgers {
		let mut all = Obj::new();
		if let Some(name) = spec.as_str() {
			let dir = fixtures().join(name);
			all.insert("nodes", jsonl(dir.join("nodes.jsonl")));
			all.insert("chains", jsonl(dir.join("chains.jsonl")));
			all.insert("coverage", jsonl(dir.join("coverage.jsonl")));
			all.insert("checkpoints", jsonl(dir.join("sessions.jsonl")));
			all.insert("sources", json_file(dir.join("sources.json")));
			all.insert("chats", json_file(fixtures().join("chats.json")));
			all.insert("topics", jsonl(dir.join("topics.jsonl")));
		} else {
			for key in KEYS {
				all.insert(key, spec.get(key).cloned().unwrap_or_else(|| Json::Arr(Vec::new())));
			}
		}
		Ledgers(all)
	}

	pub fn part(&self, key: &str) -> Vec<Json> {
		self.0.get(key).and_then(Json::as_arr).cloned().unwrap_or_default()
	}

	pub fn state(&self) -> State {
		State {
			nodes: self.part("nodes"),
			chains: self.part("chains"),
			coverage: self.part("coverage"),
			checkpoints: self.part("checkpoints"),
			sources: self.part("sources"),
			rewrites: Vec::new(),
		}
	}
}
