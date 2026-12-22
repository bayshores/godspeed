//! Words-first prompt, context card, tool description and schema guard: none of the six composed
//! lesson prompts, `no_topics_text`, `space_card_text`, or any lesson tool description or
//! parameter schema tells the agent to run setup tools, search files, use `pdf` for ordinary
//! space PDFs, or draw a plot before writing its first words to the learner, sends off-map checks
//! to `ask_user_question`, or both forbids further tool calls and asks for `topic_done`.

use std::collections::HashSet;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_agent::fs_tools::protected::Protected;
use gs_agent::teacher::prompt_segments::AgentKind;
use gs_agent::teacher::teacher_agent::compose_instructions;
use gs_agent::tools::homework::{HomeworkToolContext, ProblemList, homework_tools};
use gs_agent::tools::jobs::JobToolContext;
use gs_agent::tools::lesson::{ChatToolContext, ProberToolContext, TeacherToolContext, chat_tools, prober_tools, teacher_tools};
use gs_agent::tools::plan::PlanContext;
use gs_agent::tools::ports::{ChatPort, JobPort, ProblemPages};
use gs_agent::tools::practice::{PracticeToolContext, practice_tools};
use gs_agent::tools::probe::ProbeDoneContext;
use gs_agent::tools::side::LessonSide;
use gs_agent::tools::space::{SpaceSearch, SpaceToolContext};
use gs_agent::tools::space_actions::LessonDeadlines;
use gs_base::config::Paths;
use gs_core::messages::citations::CheckedMarks;
use gs_core::messages::native_messages::space_card_text;
use gs_core::session::question_core::study_quiz_input_object;
use gs_core::spaces::space_tools::ToolOutcome;
use gs_core::study::study::no_topics_text;
use gs_engine::turn::tool::Tool;
use gs_json::{Json, json, stringify};
use gs_store::prompt_overrides::PromptOverrides;

use AgentKind::{Chat, ChatFiles, Homework, Practice, Prober, Teacher};

const ALL_KINDS: [AgentKind; 6] = [Prober, Teacher, Practice, Chat, ChatFiles, Homework];

/// Lowercase banned phrases matched case-insensitively across prompts, cards, tool descriptions
/// and serialized tool schemas.
const BANNED: [&str; 18] = [
	"before writing any prose",
	"call `work_plan` first",
	"open with `plot`",
	"before bringing in",
	"dispatch before",
	"emit zero text before",
	"find what's in them with search_space_files",
	"call `plan_init` silently with zero setup narration and start",
	"off-map checks use ask_user_question",
	"off-map checks (no node fits): ask_user_question",
	"call it first when",
	"call once before teaching",
	"emit no preamble text about setting up",
	"a space file, a page whose formulas read broken",
	"where you left off",
	"skip, start the lesson",
	"send other deadline changes to the ask page",
	"other deadline changes happen on the study page",
];

/// Lowercase banned phrases specific to Chat and ChatFiles (which run workspace tools directly
/// and do not carry work_plan).
const CHAT_BANNED: [&str; 2] = ["outside lessons", "work_plan"];

fn banned_in(text: &str) -> Vec<&'static str> {
	let lower = text.to_ascii_lowercase();
	BANNED.iter().copied().filter(|phrase| lower.contains(phrase)).collect()
}

fn chat_banned_in(text: &str) -> Vec<&'static str> {
	let lower = text.to_ascii_lowercase();
	CHAT_BANNED.iter().copied().filter(|phrase| lower.contains(phrase)).collect()
}

fn has_conclude_topic_done_contradiction(description: &str) -> bool {
	let lower = description.to_ascii_lowercase();
	lower.contains("no further tool calls") && lower.contains("topic_done")
}

struct StubPort;

impl ChatPort for StubPort {
	fn get_chat(&self, _id: &str) -> Option<Json> {
		None
	}
	fn save_tree(&self, _id: &str, _tree: &Json) -> Result<(), String> {
		Ok(())
	}
}

impl JobPort for StubPort {
	fn find_job_by_tool_call_id(&self, _chat_id: &str, _tool_call_id: &str) -> Option<Json> {
		None
	}
	fn create_job(&self, _kind: &str, _chat_id: &str, _tool_call_id: &str, _input: &Json) -> Result<Json, String> {
		Err("stub".to_owned())
	}
}

impl ProblemPages for StubPort {
	fn find<'a>(&'a self, _source: &'a Json, _typed: Option<&'a str>) -> BoxFuture<'a, Result<Json, String>> {
		Box::pin(async { Err("stub".to_owned()) })
	}
	fn changed<'a>(&'a self, _piece: &'a Json) -> BoxFuture<'a, Option<String>> {
		Box::pin(async { None })
	}
}

impl ProblemList for StubPort {
	fn problems(&self) -> Vec<Json> {
		Vec::new()
	}
	fn post(&self, _problems: &[Json]) -> Option<String> {
		None
	}
	fn mark_done(&self, _number: &str) {}
	fn file_id(&self) -> Option<String> {
		None
	}
}

fn full_side() -> LessonSide {
	LessonSide {
		space: Some(SpaceToolContext {
			space_card: Arc::new(|| Ok(None)),
			today_note: Some(Arc::new(String::new)),
			search: Some(Arc::new(SpaceSearch {
				search_files: Box::new(|_, _| Box::pin(async { Ok(String::new()) })),
				read_passage: Box::new(|_| String::new()),
			})),
			set_note: Some(Arc::new(|_| String::new())),
			lookup_file: None,
		}),
		search_graph: Some(Arc::new(|_| Box::pin(async { Ok(json!({ "totalFacts": 0, "facts": [], "chains": [] })) }))),
		save_rule: Some(Arc::new(|_, _, _| Json::Null)),
		deadlines: Some(LessonDeadlines::Any(Arc::new(|_, _| Box::pin(async { ToolOutcome::Err("stub".to_owned()) })))),
		open_page: None,
		write_vault_note: None,
		visual: None,
	}
}

fn shipped_instructions(kind: AgentKind) -> String {
	let none = std::env::temp_dir().join("gs-words-first-no-overrides");
	compose_instructions(kind, &PromptOverrides::new(&Paths::new(none.clone(), none.clone(), none.clone(), none)))
}

#[test]
fn shipped_prompts_cards_and_quiz_schema_stay_words_first() {
	for kind in ALL_KINDS {
		let text = shipped_instructions(kind);
		let found = banned_in(&text);
		assert!(found.is_empty(), "{kind:?} instructions contain banned phrase(s): {found:?}");
		let is_chat = matches!(kind, Chat | ChatFiles);
		assert_eq!(text.contains("# Chat"), is_chat, "{kind:?} chat/10-chat.md inclusion");
		assert_eq!(text.contains("# Workspace, memory and spaces"), is_chat, "{kind:?} chat/20-workspace.md inclusion");
		if is_chat {
			let chat_found = chat_banned_in(&text);
			assert!(chat_found.is_empty(), "{kind:?} instructions contain chat-banned phrase(s): {chat_found:?}");
			assert!(text.contains("only when the learner asks for one, in words or by pressing Note this, never on your own"), "{kind:?} instructions do not say when a chat writes a note");
		}
	}

	let no_topics = no_topics_text("Bayes' rule", &[]);
	let found = banned_in(&no_topics);
	assert!(found.is_empty(), "no_topics_text contains banned phrase(s): {found:?}");

	let card = space_card_text(&json!({
		"name": "OS",
		"files": [
			{ "name": "notes.pdf", "kind": "study", "path": "/a/notes.pdf" },
			{ "name": "syllabus.pdf", "kind": "info", "path": "/a/syllabus.pdf" },
			{ "name": "hw1.pdf", "kind": "study", "path": "/a/hw1.pdf" },
		],
	}));
	assert!(card.contains("Space files:"), "space_card_text did not emit its Space files line: {card}");
	let found = banned_in(&card);
	assert!(found.is_empty(), "space_card_text contains banned phrase(s): {found:?}");

	let quiz_schema = stringify(&study_quiz_input_object());
	let found = banned_in(&quiz_schema);
	assert!(found.is_empty(), "study_quiz_input_object contains banned phrase(s): {found:?}");
}

#[test]
fn every_lesson_tool_description_and_schema_stays_words_first_and_consistent() {
	let stub = Arc::new(StubPort);
	let side = full_side();
	let protected = Arc::new(Protected::new(&std::env::temp_dir().join("gs-words-home"), &std::env::temp_dir().join("gs-words-data")));
	let plan = PlanContext::new("lesson".to_owned(), stub.clone());
	let jobs = JobToolContext { chat_id: "lesson".to_owned(), job_store: stub.clone(), spawn: Arc::new(|_, _| {}) };
	let teacher = TeacherToolContext { plan: plan.clone(), jobs: jobs.clone(), side: side.clone(), protected: protected.clone() };
	let prober = ProberToolContext {
		probe: ProbeDoneContext { chat_id: "lesson".to_owned(), chat_store: stub.clone(), deliver: Arc::new(|_| {}) },
		jobs: jobs.clone(),
		side: side.clone(),
		protected: protected.clone(),
	};
	let chat_plain = ChatToolContext {
		teacher: teacher.clone(),
		graph_nodes: None,
		check_marks: Arc::new(|text: &str| CheckedMarks { text: text.to_owned(), ..CheckedMarks::default() }),
		pages: stub.clone(),
		problems: None,
		workspace_tools: Vec::new(),
		lookup_file: None,
		folder_file: None,
	};
	let chat_files = ChatToolContext { problems: Some(stub.clone()), ..chat_plain.clone() };
	let practice = PracticeToolContext { chat_id: "lesson".to_owned(), chat_store: stub.clone(), graph_nodes: None, jobs: Some(jobs.clone()), side: side.clone(), pages: stub.clone(), protected: protected.clone() };
	let homework = HomeworkToolContext { chat_id: "lesson".to_owned(), chat_store: stub.clone(), homework: stub.clone(), jobs: Some(jobs), side, pages: stub, protected };
	let explain = json!({ "explain": true });

	let registries = [
		("prober", prober_tools(&prober, None)),
		("prober recall", prober_tools(&prober, Some(&explain))),
		("teacher", teacher_tools(&teacher, None)),
		("teacher explain", teacher_tools(&teacher, Some(&explain))),
		("chat plain", chat_tools(&chat_plain, None)),
		("chat plain explain", chat_tools(&chat_plain, Some(&explain))),
		("chat files", chat_tools(&chat_files, None)),
		("chat files explain", chat_tools(&chat_files, Some(&explain))),
		("practice", practice_tools(&practice, None)),
		("homework", homework_tools(&homework, None)),
	];
	let mut seen = HashSet::new();
	for (registry, tools) in registries {
		for tool in tools {
			seen.insert(tool.name().to_owned());
			let desc = tool.description();
			let schema = stringify(tool.parameters());
			let desc_hits = banned_in(desc);
			assert!(desc_hits.is_empty(), "{registry} tool `{}` description contains banned phrase(s): {desc_hits:?}\n{desc}", tool.name());
			let schema_hits = banned_in(&schema);
			assert!(schema_hits.is_empty(), "{registry} tool `{}` parameters contain banned phrase(s): {schema_hits:?}\n{schema}", tool.name());
			if registry.starts_with("chat ") {
				let chat_desc_hits = chat_banned_in(desc);
				assert!(chat_desc_hits.is_empty(), "{registry} tool `{}` description contains chat-banned phrase(s): {chat_desc_hits:?}\n{desc}", tool.name());
				let chat_schema_hits = chat_banned_in(&schema);
				assert!(chat_schema_hits.is_empty(), "{registry} tool `{}` parameters contain chat-banned phrase(s): {chat_schema_hits:?}\n{schema}", tool.name());
			}
			assert!(
				!has_conclude_topic_done_contradiction(desc),
				"{registry} tool `{}` contains both \"no further tool calls\" and \"topic_done\": {desc}",
				tool.name(),
			);
		}
	}
	for required in ["work_plan", "plan_init", "pdf", "quiz", "explain", "probe", "recall", "conclude", "topic_done", "read_space", "search_space_files", "read_passage", "search_graph"] {
		assert!(seen.contains(required), "expected to inspect tool `{required}` across lesson registries");
	}
}

#[test]
fn the_words_first_checker_catches_reverted_regressions_and_passes_clean_text() {
	let regressions: [(&str, &str); 18] = [
		("Call `plan_init` silently BEFORE WRITING ANY PROSE, then begin with the first node.", "before writing any prose"),
		("Reply needs more than one step: Call `work_plan` first with 3 to 6 short items.", "call `work_plan` first"),
		("No plot yet in this topic. If its idea is a curve, Open with `plot`.", "open with `plot`"),
		("Before bringing in a method, term or notation: search space files.", "before bringing in"),
		("1. Dispatch before the fact crosses your lips, keep teaching.", "dispatch before"),
		("Emit zero text before or between setup tool calls (`plan_init`, `work_plan`).", "emit zero text before"),
		("Space files: 2 study material, 1 space info. Find what's in them with search_space_files.", "find what's in them with search_space_files"),
		("Note says space has no topics for this: Call `plan_init` silently with zero setup narration and start its first node.", "call `plan_init` silently with zero setup narration and start"),
		("For off-map checks use ask_user_question.", "off-map checks use ask_user_question"),
		("Move on by asking about next one. Off-map checks (no node fits): ask_user_question.", "off-map checks (no node fits): ask_user_question"),
		("Call it first when the reply needs more than one step (checking their notes, reading a file).", "call it first when"),
		("Call once before teaching to establish the plan map.", "call once before teaching"),
		("Call silently: emit no preamble text about setting up or creating the plan.", "emit no preamble text about setting up"),
		("Use it when you need a PDF's content: a space file, a page whose formulas read broken, or a PDF they give you.", "a space file, a page whose formulas read broken"),
		("Find spaces under \"Where you left off\" in the first message.", "where you left off"),
		("When they send \"Skip, start the lesson\", carry on.", "skip, start the lesson"),
		("Send other deadline changes to the Ask page.", "send other deadline changes to the ask page"),
		("Other deadline changes happen on the Study page.", "other deadline changes happen on the study page"),
	];
	let mut covered = HashSet::new();
	for (sample, want) in regressions {
		assert_eq!(banned_in(sample), vec![want], "sample did not match expected banned phrase: {sample}");
		covered.insert(want);
	}
	assert_eq!(covered.len(), BANNED.len(), "every BANNED entry must have its own regression sample");
	for phrase in BANNED {
		assert!(covered.contains(phrase), "missing regression sample for BANNED phrase: {phrase}");
	}
	assert!(banned_in("Write your opening sentences to the learner first, then search space files with search_space_files or read_passage when a step needs them.").is_empty());
	assert_eq!(chat_banned_in("Other space changes happen outside lessons."), vec!["outside lessons"]);
	assert_eq!(chat_banned_in("Emit zero narration about tool calls (`plan_init`, `work_plan`)."), vec!["work_plan"]);
	assert!(chat_banned_in("Use workspace tools directly when a learner asks to update a space.").is_empty());
	assert!(has_conclude_topic_done_contradiction("END YOUR TURN, with No Further Tool Calls. Then call topic_done in its own reply."));
	assert!(!has_conclude_topic_done_contradiction("END YOUR TURN, with no further tool calls."));
	assert!(!has_conclude_topic_done_contradiction("When the result says a topic finished, call topic_done."));
}
