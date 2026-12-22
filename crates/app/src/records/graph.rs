//! Single owner for reading and mutating the Knowledge Graph via `gs_services`:
//! parses `progress_for` (topics, topic links, fact progress, grouping flags) and `graph_view`
//! (propositions, chains, session titles, file sources), imports No-space notes files, and
//! resolves fact source files on disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::encoding::{decode_text, looks_binary};
use gs_base::fsx::plain_reason;
use gs_core::graph::topics::MIN_FACTS_FOR_TOPICS;
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::study::Tally;
use gs_core::study::progress::TopicStatus;
use gs_json::Json;
use gs_services::graph::extraction::{NotesImportInput, extraction};
use gs_services::graph::graph::graph_view;
use gs_services::graph::progress::progress_for;
use gs_services::spaces::file_links::space_file_links;
use gs_services::spaces::space_card::space_file_path;
use gs_services::vault::space_vault_notes;

use super::JsonExt as _;
use super::files_ops::{NotesFolder, notes_folder};
use super::space_study::{Outcome, Path as StudyPath};
use crate::derive::space_sky::{PathTopicMeta, Teach, graph_topics};

/// One answer recorded on a fact, with its outcome and timestamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GraphAnswer {
	pub(crate) outcome: Outcome,
	pub(crate) answered_at: Option<i64>,
	pub(crate) level: Option<u8>,
}

/// One topic cluster from `progress_for`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GraphTopicRecord {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) members: Vec<SharedString>,
	pub(crate) ungrouped: bool,
	pub(crate) column: i32,
	pub(crate) status: TopicStatus,
	pub(crate) rate: Option<f64>,
	pub(crate) right: usize,
	pub(crate) hinted: usize,
	/// Those of `hinted` that are answers graded partly right.
	pub(crate) partial: usize,
	pub(crate) answered: usize,
	pub(crate) sure_misses: u32,
}

impl GraphTopicRecord {
	/// The counts its score is worded from; the misses are not told apart here.
	pub(crate) fn tally(&self) -> Tally {
		Tally { answered: self.answered, right: self.right, hinted: self.hinted, partial: self.partial, wrong: 0, dont_know: 0, rate: self.rate }
	}
}

/// A weighted dependency edge between two topics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GraphTopicLink {
	pub(crate) from: SharedString,
	pub(crate) to: SharedString,
	pub(crate) weight: u32,
}

/// One fact row from `progress_for`, with derived moon phase and rate.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GraphFactRecord {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) statement: SharedString,
	pub(crate) topic_id: Option<SharedString>,
	pub(crate) born: Option<SharedString>,
	pub(crate) in_lessons: bool,
	pub(crate) answers: Vec<GraphAnswer>,
	pub(crate) right: usize,
	pub(crate) hinted: usize,
	/// Those of `hinted` that are answers graded partly right.
	pub(crate) partial: usize,
	pub(crate) answered: usize,
	pub(crate) rate: Option<f64>,
	pub(crate) latest: Option<Outcome>,
	/// Count of right answers among the last four answers (0 to 4).
	pub(crate) moon_phase: u8,
}

/// One proposition from `graph_view`, as All facts lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GraphProposition {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) statement: SharedString,
	pub(crate) aliases: Vec<SharedString>,
	pub(crate) created_at: SharedString,
	pub(crate) born: Option<SharedString>,
}

/// One stored reasoning chain (`premises -> conclusion`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GraphChainRecord {
	pub(crate) premises: Vec<SharedString>,
	pub(crate) conclusion: SharedString,
}

/// Raw snapshot from `graph_view`: propositions, chains, session titles, and file paths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GraphSnapshotView {
	pub(crate) propositions: Vec<GraphProposition>,
	pub(crate) chains: Vec<GraphChainRecord>,
	pub(crate) sessions: HashMap<String, String>,
	pub(crate) file_sources: HashMap<String, String>,
}

/// One space file linked to a Knowledge Graph topic (from extracted facts or local 0-token matching).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GraphTopicFile {
	pub(crate) file_id: SharedString,
	pub(crate) file_name: SharedString,
	pub(crate) from_facts: bool,
	pub(crate) can_build_facts: bool,
}

/// A space's topics, the links between them and their facts, as `progress_for` sends them: what
/// the Graph page draws, and the sky behind the space's chats.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TopicGraph {
	pub(crate) topics: Vec<GraphTopicRecord>,
	pub(crate) links: Vec<GraphTopicLink>,
	pub(crate) facts: Vec<GraphFactRecord>,
}

impl TopicGraph {
	pub(crate) fn of(progress: &Json) -> TopicGraph {
		let links = progress["topicLinks"]
			.items()
			.iter()
			.filter_map(|l| {
				let from = l["from"].as_str()?;
				let to = l["to"].as_str()?;
				let weight = l["weight"].as_f64().map_or(1, |w| w.max(1.) as u32);
				Some(GraphTopicLink { from: SharedString::from(from.to_owned()), to: SharedString::from(to.to_owned()), weight })
			})
			.collect();
		TopicGraph { topics: progress["topics"].items().iter().map(parse_topic).collect(), links, facts: progress["facts"].items().iter().map(parse_fact).collect() }
	}
}

/// Complete read model for the Graph page of one scope.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GraphData {
	pub(crate) scope: Option<SharedString>,
	pub(crate) grouping: bool,
	pub(crate) min_facts_for_topics: usize,
	pub(crate) topics: Vec<GraphTopicRecord>,
	pub(crate) topic_links: Vec<GraphTopicLink>,
	pub(crate) facts: Vec<GraphFactRecord>,
	/// None when `graph_view` failed; the constellation still renders without source links.
	pub(crate) snapshot: Option<GraphSnapshotView>,
	/// Topic id -> absolute disk path of that topic's vault note, when a notes folder is linked.
	pub(crate) topic_notes: HashMap<SharedString, SharedString>,
	/// True when the linked notes folder is an Obsidian vault.
	pub(crate) vault_obsidian: bool,
	/// Topic id -> linked files (locally matched searchable files and extracted sources).
	pub(crate) topic_files: HashMap<SharedString, Vec<GraphTopicFile>>,
	/// All spaces only: the spaces drawn, the open one first, `None` being Unsorted, the facts in no space.
	pub(crate) blocks: Vec<Option<SharedString>>,
	/// All spaces only: the space of each topic and fact, by id.
	pub(crate) homes: HashMap<SharedString, Option<SharedString>>,
	/// All spaces only: a topic renamed because an earlier space holds its id, to the id its own
	/// space knows it by.
	pub(crate) own_ids: HashMap<SharedString, SharedString>,
	/// Path topic id -> metadata (`covers`, `teach`, `sketched_stars`) when a space has a
	/// teacher-sketched path.
	pub(crate) path_topics: HashMap<SharedString, PathTopicMeta>,
}

impl GraphData {
	/// The space the topic or fact `id` belongs to.
	pub(crate) fn home(&self, id: &str) -> Option<SharedString> {
		self.homes.get(id).cloned().unwrap_or_else(|| self.scope.clone())
	}

	/// True when `topic_id` comes from a teacher-sketched path and still uses synthetic placeholder
	/// stars rather than real Graph facts.
	pub(crate) fn is_sketched_topic(&self, topic_id: &str) -> bool {
		self.path_topics.get(topic_id).is_some_and(|meta| meta.sketched_stars)
	}

	/// True when `fact` is a synthetic placeholder star belonging to a sketched-only path topic.
	pub(crate) fn fact_is_sketched(&self, fact: &GraphFactRecord) -> bool {
		fact.topic_id.as_deref().is_some_and(|tid| self.is_sketched_topic(tid))
	}

	/// Number of real Graph facts (excluding synthetic placeholder stars of sketched-only topics).
	pub(crate) fn real_fact_count(&self) -> usize {
		self.facts.iter().filter(|f| !self.fact_is_sketched(f)).count()
	}

	/// True while there is no picture to draw, so the page says how a graph starts.
	pub(crate) fn is_empty(&self) -> bool {
		self.topics.is_empty() || self.facts.is_empty()
	}

	/// True when the Graph snapshot holds at least one real proposition for the All facts sheet.
	pub(crate) fn can_list_facts(&self) -> bool {
		self.snapshot.as_ref().is_some_and(|s| !s.propositions.is_empty())
	}

	/// One-line `covers` description for a path topic, if non-empty.
	pub(crate) fn topic_covers(&self, topic_id: &str) -> Option<&str> {
		self.path_topics.get(topic_id).map(|meta| meta.covers.as_ref()).filter(|s| !s.trim().is_empty())
	}

	/// The lesson `Teach me` / `Study` starts for `topic_id`: on its real Graph topic when one
	/// exists, or on the sketched path topic when it has none.
	pub(crate) fn teach_for(&self, topic_id: &str) -> Teach {
		if let Some(meta) = self.path_topics.get(topic_id) {
			return meta.teach.clone();
		}
		let own = self.own_ids.get(topic_id).cloned().unwrap_or_else(|| SharedString::from(topic_id.to_owned()));
		Teach::Topic(own)
	}
}

/// Outcome of importing one notes file into the No-space graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NotesImportResult {
	pub(crate) file_name: String,
	pub(crate) error: Option<String>,
}

fn parse_answers(raw: &Json) -> Vec<GraphAnswer> {
	raw.items()
		.iter()
		.map(|a| GraphAnswer { outcome: Outcome::of(a), answered_at: a["answeredAt"].date_ms(), level: a["level"].as_f64().map(|v| v as u8) })
		.collect()
}

fn parse_topic(raw: &Json) -> GraphTopicRecord {
	let answers = parse_answers(&raw["answers"]);
	let sure_misses = answers.iter().filter(|a| a.outcome == Outcome::Wrong && a.level.is_some_and(|l| l >= 4)).count() as u32;
	let count = |key: &str| raw[key].as_f64().map_or(0, |n| n as usize);
	GraphTopicRecord {
		id: raw["id"].shared(),
		name: raw["name"].shared(),
		members: raw["members"].items().iter().filter_map(|m| m.as_str().map(|s| SharedString::from(s.to_owned()))).collect(),
		ungrouped: raw["ungrouped"].truthy(),
		column: raw["column"].as_f64().map_or(0, |n| n as i32),
		status: raw["status"].as_str().and_then(TopicStatus::parse).unwrap_or(TopicStatus::Untested),
		rate: raw["rate"].as_f64(),
		right: count("right"),
		hinted: count("hinted"),
		partial: count("partial"),
		answered: count("answered"),
		sure_misses,
	}
}

fn parse_fact(raw: &Json) -> GraphFactRecord {
	let answers = parse_answers(&raw["answers"]);
	let tally = Tally::of(raw["answers"].items());
	let latest = answers.last().map(|a| a.outcome);
	let tail_start = answers.len().saturating_sub(4);
	let moon_phase = answers[tail_start..].iter().filter(|a| a.outcome == Outcome::Right).count() as u8;
	GraphFactRecord {
		id: raw["id"].shared(),
		name: raw["name"].shared(),
		statement: raw["statement"].shared(),
		topic_id: raw["topicId"].opt_shared(),
		born: raw["born"].opt_shared(),
		in_lessons: raw["inLessons"].truthy(),
		answers,
		right: tally.right,
		hinted: tally.hinted,
		partial: tally.partial,
		answered: tally.answered,
		rate: tally.rate,
		latest,
		moon_phase,
	}
}

fn parse_string_map(raw: &Json) -> HashMap<String, String> {
	let Some(obj) = raw.as_obj() else { return HashMap::new() };
	obj.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect()
}

/// Parses a `graph_view` JSON payload into `GraphSnapshotView`.
pub(crate) fn parse_graph_snapshot(raw: &Json) -> GraphSnapshotView {
	let propositions = raw["propositions"]
		.items()
		.iter()
		.filter_map(|n| {
			let id = n["id"].opt_shared()?;
			let born = n["provenance"].items().first().and_then(|p| p["chatId"].opt_shared());
			Some(GraphProposition {
				id,
				name: n["name"].shared(),
				statement: n["statement"].shared(),
				aliases: n["aliases"].items().iter().filter_map(|a| a.as_str().map(|s| SharedString::from(s.to_owned()))).collect(),
				created_at: n["createdAt"].shared(),
				born,
			})
		})
		.collect();
	let chains = raw["chains"]
		.items()
		.iter()
		.filter_map(|c| {
			let conclusion = c["conclusion"].opt_shared()?;
			let premises = c["premises"].items().iter().filter_map(|p| p.as_str().map(|s| SharedString::from(s.to_owned()))).collect();
			Some(GraphChainRecord { premises, conclusion })
		})
		.collect();
	GraphSnapshotView {
		propositions,
		chains,
		sessions: parse_string_map(&raw["sessions"]),
		file_sources: parse_string_map(&raw["fileSources"]),
	}
}

/// Parses a `progress_for` payload paired with an optional `graph_view` snapshot, returning the
/// `GraphData` plus absorbed Graph topic ids (`graph_topic_id -> path_topic_id`) for remapping
/// linked notes and files.
fn parse_graph_with_absorbed(scope: Option<SharedString>, progress: &Json, snapshot: Option<&Json>) -> (GraphData, HashMap<SharedString, SharedString>) {
	let path = StudyPath::of(&progress["path"]);
	let merged = graph_topics(path.as_ref(), TopicGraph::of(progress));
	let data = GraphData {
		scope,
		grouping: progress["grouping"].truthy(),
		min_facts_for_topics: progress["minFactsForTopics"].as_f64().map_or(MIN_FACTS_FOR_TOPICS, |n| n as usize),
		topics: merged.graph.topics,
		topic_links: merged.graph.links,
		facts: merged.graph.facts,
		snapshot: snapshot.map(parse_graph_snapshot),
		topic_notes: HashMap::new(),
		vault_obsidian: false,
		topic_files: HashMap::new(),
		blocks: Vec::new(),
		homes: HashMap::new(),
		own_ids: HashMap::new(),
		path_topics: merged.path_topics,
	};
	(data, merged.absorbed)
}

/// Loads both progress, raw snapshot, and any linked topic vault notes for `scope` directly from `gs_services`.
pub(crate) fn load_graph_data(app: &Arc<gs_services::App>, scope: Option<&str>) -> Result<GraphData, String> {
	read_space_graph(app, scope)?.ok_or_else(|| "No such space".to_owned())
}

/// `scope`'s graph, or None when the space is gone.
pub(super) fn read_space_graph(app: &Arc<gs_services::App>, scope: Option<&str>) -> Result<Option<GraphData>, String> {
	let Some(progress) = progress_for(app, scope, None)? else {
		return Ok(None);
	};
	let snapshot = match graph_view(app, scope) {
		Ok(raw) => Some(raw),
		Err(err) => {
			eprintln!("[graph] snapshot read failed: {err}");
			None
		}
	};
	let (mut data, absorbed) = parse_graph_with_absorbed(scope.map(|s| SharedString::from(s.to_owned())), &progress, snapshot.as_ref());
	if let Some(space_id) = scope {
		let remap = |id: SharedString| absorbed.get(&id).cloned().unwrap_or(id);
		let (topic_notes, vault_obsidian) = load_topic_notes(app, space_id);
		data.topic_notes = topic_notes.into_iter().map(|(id, path)| (remap(id), path)).collect();
		data.vault_obsidian = vault_obsidian;
		data.topic_files = load_topic_files(app, space_id).into_iter().map(|(id, files)| (remap(id), files)).collect();
	}
	Ok(Some(data))
}

fn load_topic_files(app: &gs_services::App, space_id: &str) -> HashMap<SharedString, Vec<GraphTopicFile>> {
	let Some(space) = app.stores.spaces.get_space(space_id) else {
		return HashMap::new();
	};
	let by_id: HashMap<&str, (&str, bool)> = space["files"]
		.items()
		.iter()
		.filter_map(|f| {
			let id = f["id"].as_str()?;
			let name = f["name"].as_str()?;
			let kind = FileKind::of(f);
			let status = FileStatus::of(f);
			let skipped = f["factsSkipped"].as_bool() == Some(true);
			let can_build = kind.zip(status).is_some_and(|(k, s)| super::files::can_build_facts_of(k, s, skipped));
			Some((id, (name, can_build)))
		})
		.collect();
	let links = space_file_links(app, space_id);
	links
		.topic_files
		.iter()
		.filter_map(|(tid, files)| {
			let items: Vec<GraphTopicFile> = files
				.iter()
				.filter_map(|link| {
					let &(name, can_build) = by_id.get(link.file_id.as_str())?;
					Some(GraphTopicFile {
						file_id: SharedString::from(link.file_id.clone()),
						file_name: SharedString::from(name.to_owned()),
						from_facts: link.from_facts,
						can_build_facts: can_build,
					})
				})
				.collect();
			(!items.is_empty()).then(|| (SharedString::from(tid.clone()), items))
		})
		.collect()
}

/// Reads saved custom normalized cluster positions for `scope` from `layout.json`. None when they
/// could not be read, which the log says, so the picture keeps the places it shows.
pub(crate) fn read_graph_layout(app: &Arc<gs_services::App>, scope: Option<&str>) -> Option<HashMap<String, [f32; 2]>> {
	app.stores.graphs.read_layout(scope).inspect_err(|err| eprintln!("[graph] layout read failed: {err}")).ok()
}

fn load_topic_notes(app: &gs_services::App, space_id: &str) -> (HashMap<SharedString, SharedString>, bool) {
	let NotesFolder { obsidian, root: Some(root) } = notes_folder(app, "graph") else {
		return (HashMap::new(), false);
	};
	let raw = match space_vault_notes(app, space_id) {
		Ok(Some(v)) => v,
		Ok(None) => return (HashMap::new(), obsidian),
		Err(err) => {
			eprintln!("[graph] space vault notes read failed: {err}");
			return (HashMap::new(), obsidian);
		}
	};
	let mut map = HashMap::new();
	for note in raw["notes"].items() {
		let Some(topic_id) = note["topicId"].opt_shared() else { continue };
		let Some(rel) = note["path"].non_empty() else { continue };
		if let Some(full) = super::files_ops::resolve_vault_note_path(rel, Some(&root)) {
			map.insert(topic_id, full);
		}
	}
	(map, obsidian)
}

/// Imports text notes files into the No-space graph through `gs_services::graph::extraction`.
pub(crate) async fn import_notes_files(app: Arc<gs_services::App>, paths: Vec<PathBuf>) -> Vec<NotesImportResult> {
	let mut results = Vec::new();
	for path in paths {
		let file_name = path.file_name().and_then(|n| n.to_str()).map_or_else(|| path.display().to_string(), ToOwned::to_owned);
		// All the bytes are looked at, not only the first: a PDF can start with a long stretch of letters.
		let text = match std::fs::read(&path) {
			Ok(bytes) if !looks_binary(&bytes) => decode_text(&bytes),
			unread => {
				let (why, reason) = match unread {
					Ok(_) => ("it is not text".to_owned(), "It isn't plain text."),
					Err(err) => (err.to_string(), plain_reason(&err)),
				};
				eprintln!("[graph] could not read the notes {}: {why}", path.display());
				results.push(NotesImportResult { file_name, error: Some(format!("Couldn't read it. {reason}")) });
				continue;
			}
		};
		let input = NotesImportInput { file_path: path.display().to_string(), text, scope: None, source_id: None, may_be_space_info: false };
		match extraction(&app).import_notes(input).await {
			Ok(_) => results.push(NotesImportResult { file_name, error: None }),
			Err(err) => results.push(NotesImportResult { file_name, error: Some(err.message) }),
		}
	}
	results
}

/// Resolves a fact's source file on disk and whether it should open directly (PDF) or reveal in Finder.
pub(crate) fn resolve_fact_file(app: &Arc<gs_services::App>, scope: Option<&str>, born: &str, file_path: &str) -> Result<(PathBuf, bool), String> {
	let resolved = if let Some(space_id) = scope {
		let space = app.stores.spaces.get_space(space_id).ok_or_else(|| "No such space".to_owned())?;
		let file_entry = space["files"].items().iter().find(|f| f["sourceId"].as_str() == Some(born) || format!("src_{space_id}_{}", f["id"].str_or_empty()) == born);
		let found = file_entry.and_then(|file| space_file_path(app, &space, file)).map(PathBuf::from);
		match found {
			Some(p) if p.exists() => p,
			_ => {
				let direct = PathBuf::from(file_path);
				if direct.exists() { direct } else { return Err("This file is no longer on this computer.".to_owned()) }
			}
		}
	} else {
		let direct = PathBuf::from(file_path);
		if direct.exists() { direct } else { return Err("This file is no longer on this computer.".to_owned()) }
	};
	let opens = resolved.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
	Ok((resolved, opens))
}

/// Opens a file with the system default viewer (`open = true`) or reveals it in the file browser.
pub(crate) fn show_file_on_disk(path: &Path, open: bool) -> Result<(), String> {
	super::files_ops::reveal_or_open_path(&path.to_string_lossy(), !open)
}

#[cfg(test)]
mod tests {
	use gs_base::config::Paths;

	use super::*;
	use crate::records::feed::tests::{RUNTIME, scratch_app};

	/// The notes here are blank, so an import that reads them ends well without asking the agent.
	#[test]
	fn notes_in_utf16_or_an_older_encoding_are_read_and_a_pdf_is_not() {
		let (_scratch, app) = scratch_app();
		let pdf = [b"%PDF-1.7\n".as_slice(), &[b'a'; 9000], b"\0\xff"].concat();
		let files: [(&str, &[u8]); 3] = [("utf16.txt", b"\xff\xfe\n\0"), ("latin.txt", b"\xa0"), ("slides.pdf", &pdf)];
		let paths = files.map(|(name, bytes)| {
			let path = app.paths.tmp.join(name);
			gs_base::fsx::write_atomic(&path, bytes, None).unwrap();
			path
		});
		let read: Vec<_> = RUNTIME.block_on(import_notes_files(app.clone(), paths.to_vec())).into_iter().map(|file| (file.file_name, file.error)).collect();
		let refused = Some("Couldn't read it. It isn't plain text.".to_owned());
		assert_eq!(read, [("utf16.txt".to_owned(), None), ("latin.txt".to_owned(), None), ("slides.pdf".to_owned(), refused)]);
	}

	#[test]
	fn loads_graph_data_and_deletes_node_through_live_services() {
		let dir = std::env::temp_dir().join(format!("gs-graph-rec-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		let paths = Paths::new(dir.clone(), dir.join("godspeed"), dir.join("tmp"), dir.join("res"));
		std::fs::create_dir_all(&paths.graph).unwrap();
		let nodes = concat!(
			r#"{"id":"n_bayes","name":"Bayes' theorem","statement":"Relates conditional probabilities.","aliases":["Bayes rule"],"createdAt":"2026-11-20T10:00:00.000Z","provenance":[{"chatId":"c_1","messageId":"m_1"}]}"#,
			"\n",
			r#"{"id":"n_cond","name":"Conditional probability","statement":"P(A|B) = P(A and B) / P(B).","aliases":[],"createdAt":"2026-11-19T10:00:00.000Z","provenance":[{"chatId":"c_1","messageId":"m_1"}]}"#,
			"\n"
		);
		let chains = concat!(
			r#"{"id":"arg_1","premises":["n_cond"],"conclusion":"n_bayes","createdAt":"2026-11-20T10:00:00.000Z","provenance":[{"chatId":"c_1","messageId":"m_1"}]}"#,
			"\n"
		);
		gs_base::fsx::write_text_atomic(&paths.graph.join("nodes.jsonl"), nodes).unwrap();
		gs_base::fsx::write_text_atomic(&paths.graph.join("chains.jsonl"), chains).unwrap();
		let app = Arc::new(gs_services::App::new(paths, None));

		let data = load_graph_data(&app, None).unwrap();
		assert_eq!(data.facts.len(), 2);
		let snap = data.snapshot.as_ref().unwrap();
		assert_eq!(snap.propositions.len(), 2);
		assert_eq!(snap.chains.len(), 1);

		let outcome = gs_services::graph::graph::delete_graph_nodes(&app, &[("n_cond".to_owned(), None)]);
		assert_eq!(outcome.error, None);
		assert_eq!(outcome.deleted, vec!["n_cond".to_owned()]);

		let after = load_graph_data(&app, None).unwrap();
		assert_eq!(after.facts.len(), 1);
		assert_eq!(after.snapshot.as_ref().unwrap().chains.len(), 0);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn loads_sketched_path_for_zero_file_space_and_preserves_real_graph_facts() {
		use gs_base::events::EventKind;
		use gs_json::json;

		let dir = std::env::temp_dir().join(format!("gs-graph-path-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		let paths = Paths::new(dir.clone(), dir.join("godspeed"), dir.join("tmp"), dir.join("res"));
		let app = Arc::new(gs_services::App::new(paths.clone(), None));
		let mut events = app.events.subscribe();

		// 1. Brand-new space with no path and no files -> empty GraphData.
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Calc 1" })).unwrap()["id"].str_or_empty().to_owned();
		let empty = load_graph_data(&app, Some(&space_id)).unwrap();
		assert!(empty.topics.is_empty() && empty.facts.is_empty() && empty.real_fact_count() == 0);

		// Drain create event, then sketch a Calc 1 path on the 0-file space.
		while events.try_recv().is_ok() {}
		let path = json!({
			"goal": "Calculus 1",
			"topics": [
				{ "id": "pth_lim", "name": "Limits", "covers": "Limit laws and continuity." },
				{ "id": "pth_der", "name": "Derivatives", "covers": "Rates of change and tangent lines.", "after": ["pth_lim"] }
			]
		});
		app.stores.spaces.update_space(&space_id, &json!({ "path": path })).unwrap();
		let emitted: Vec<EventKind> = std::iter::from_fn(|| events.try_recv().ok()).map(|e| e.kind).collect();
		assert!(emitted.contains(&EventKind::SpacesChanged), "updating a space's path must emit SpacesChanged for live Graph refresh");

		// 2. load_graph_data returns the sketched constellation with 0 real facts.
		let sketched = load_graph_data(&app, Some(&space_id)).unwrap();
		assert_eq!(sketched.topics.len(), 2);
		assert_eq!(sketched.topic_links.len(), 1);
		assert_eq!(sketched.real_fact_count(), 0);
		assert!(sketched.is_sketched_topic("pth_lim"));
		assert!(sketched.facts.iter().find(|f| f.id.as_ref() == "pth_lim#0").is_some_and(|f| sketched.fact_is_sketched(f)));
		assert_eq!(sketched.topic_covers("pth_der"), Some("Rates of change and tangent lines."));
		assert_eq!(sketched.teach_for("pth_der"), Teach::PathTopic("pth_der".into()));
		assert!(sketched.snapshot.as_ref().is_some_and(|s| s.propositions.is_empty()));

		// 3. Add real Graph nodes (one matching "Limits", one extra topic not on the path).
		let space_graph = paths.spaces.join(&space_id).join("graph");
		std::fs::create_dir_all(&space_graph).unwrap();
		let nodes = concat!(
			r#"{"id":"n_lim","name":"Epsilon-delta","statement":"Formal definition of a limit.","aliases":[],"createdAt":"2026-12-01T10:00:00.000Z","provenance":[{"chatId":"c_1","messageId":"m_1"}]}"#,
			"\n",
			r#"{"id":"n_series","name":"Geometric series","statement":"Sum of a r^k converges when |r| < 1.","aliases":[],"createdAt":"2026-12-01T10:05:00.000Z","provenance":[{"chatId":"c_1","messageId":"m_2"}]}"#,
			"\n"
		);
		let topics_line = concat!(
			r#"{"at":"2026-12-01T10:10:00.000Z","topics":[{"id":"tpc_lim","name":"Limits","members":["n_lim"]},{"id":"tpc_series","name":"Infinite Series","members":["n_series"]}]}"#,
			"\n"
		);
		gs_base::fsx::write_text_atomic(&space_graph.join("nodes.jsonl"), nodes).unwrap();
		gs_base::fsx::write_text_atomic(&space_graph.join("topics.jsonl"), topics_line).unwrap();

		let mixed = load_graph_data(&app, Some(&space_id)).unwrap();
		assert_eq!(mixed.real_fact_count(), 2, "both real facts stay visible");
		assert!(!mixed.is_sketched_topic("pth_lim"), "Limits lent its real Graph fact");
		assert!(mixed.is_sketched_topic("pth_der"), "Derivatives stays sketched");
		assert_eq!(mixed.teach_for("pth_lim"), Teach::Topic("tpc_lim".into()));
		assert_eq!(mixed.teach_for("pth_der"), Teach::PathTopic("pth_der".into()));
		assert!(mixed.topics.iter().any(|t| t.id.as_ref() == "tpc_series"), "real topic outside the sketched path is kept");
		assert!(mixed.facts.iter().any(|f| f.id.as_ref() == "n_series"), "real fact outside the sketched path is kept");
		let _ = std::fs::remove_dir_all(&dir);
	}
}
