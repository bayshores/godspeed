//! The prober's, teacher's and chat session's registries. The prober
//! and the teacher are different agents with different tools. Their question tools share a name
//! family but are different tools: the prober's quiz has no nodeId at all, the teacher's carries
//! the validated one, and the chat quiz checks nodeId only while a plan is running.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use gs_core::messages::pending::is_question_tool;
use gs_engine::turn::tool::Tool;
use gs_engine::turn::tool_execute::invalid_input_result;
use gs_json::Json;

use super::fn_tool::FnTool;
use super::grade::grade_answer_tool;
use super::heal::heal_tool_record;
use super::homework::ProblemList;
use super::jobs::{JobToolContext, demo_tool, pdf_tool, research_tool};
use super::plan::{PlanContext, plan_init_tool};
use super::ports::{FolderFile, ProblemPages};
use super::practice::{GraphNodes, PlanNodes, PoseExtras, TurnGate, problem_is_active, study_problem_tools};
use super::probe::{ProbeDoneContext, ProbeGate, probe_done_tool};
use super::questions::{PlanOrder, ask_user_question_tool, chat_explain_tool, chat_quiz_tool, chat_write_code_tool, plan_node_ids, probe_explain_tool, probe_quiz_tool, teach_explain_tool, teach_quiz_tool, write_code_tool};
use super::side::{LessonSide, file_tools, file_tools_with_lookup, filter_enabled};
use super::topic_done::{CheckMarks, topic_done_tool};
use crate::fs_tools::fs_shared::SpaceFileLookup;
use crate::fs_tools::protected::Protected;

/// What the prober's registry closes over: probe_done's needs and the job dispatch, since
/// research and pdf are in the probe phase too.
#[derive(Clone)]
pub struct ProberToolContext {
	pub probe: ProbeDoneContext,
	pub jobs: JobToolContext,
	pub side: LessonSide,
	pub protected: Arc<Protected>,
}

#[derive(Clone)]
pub struct TeacherToolContext {
	pub plan: PlanContext,
	pub jobs: JobToolContext,
	pub side: LessonSide,
	pub protected: Arc<Protected>,
}

/// A chat session's tools close over the teacher's context, the graph its problem targets
/// are checked against, the source mark check of topic_done's lead, optional file problems, and
/// the workspace tools supplied by services.
#[derive(Clone)]
pub struct ChatToolContext {
	pub teacher: TeacherToolContext,
	pub graph_nodes: Option<GraphNodes>,
	pub check_marks: CheckMarks,
	pub pages: Arc<dyn ProblemPages>,
	/// A session on files: its first file's problem list.
	pub problems: Option<Arc<dyn ProblemList>>,
	/// Space, lesson, memory, vault and approval tools supplied by services.
	pub workspace_tools: Vec<FnTool>,
	/// Maps a path on disk to its space file so `read` and `grep` steer space PDFs to
	/// `read_passage` whenever `read_passage` is registered.
	pub lookup_file: Option<SpaceFileLookup>,
	/// A folder chat's look at the file a coding problem names.
	pub folder_file: Option<FolderFile>,
}

/// `explain: true` in the resolved settings arms free-recall checks (explain or recall, quiz or
/// probe dropped); anything else is multiple choice.
fn free_recall(enabled: Option<&Json>) -> bool {
	enabled.is_some_and(|e| e["explain"] == Json::Bool(true))
}

/// The prober's question tools under this turn's gate: refused once probe_done succeeded, and a
/// clean pose marks a question open so a probe_done later in the same batch is refused. A failed
/// pose leaves the gate alone, so the prober can retry.
fn with_probe_gate(gate: &Arc<ProbeGate>, tool: FnTool) -> FnTool {
	if !is_question_tool(tool.name()) {
		return tool;
	}
	let (gate, name) = (gate.clone(), tool.name().to_owned());
	tool.with_run(move |run| {
		Arc::new(move |args, ctx| {
			let (run, gate, name) = (run.clone(), gate.clone(), name.clone());
			Box::pin(async move {
				if gate.concluded.load(Ordering::SeqCst) {
					return Ok(invalid_input_result(&name, &["The probe is already concluded; no more questions.".to_owned()]));
				}
				let result = run(args, ctx).await?;
				if !result["isError"].truthy() {
					gate.question_posed.store(true, Ordering::SeqCst);
				}
				Ok(result)
			})
		})
	})
}

/// The prober's tools: the probe quiz (recall under free recall), ask, write_code and the
/// grade_answer their typed answers need, the learner's files, research and pdf, the lesson's side tools, and probe_done. `enabled` drops any
/// tool explicitly off; probe_done is added after the filter, since a prober that can never
/// conclude is a lockout.
pub fn prober_tools(ctx: &ProberToolContext, enabled: Option<&Json>) -> Vec<FnTool> {
	let gate = Arc::new(ProbeGate::default());
	let mut tools = vec![if free_recall(enabled) { probe_explain_tool() } else { probe_quiz_tool() }, ask_user_question_tool(), write_code_tool()];
	tools.push(grade_answer_tool(&PlanContext::new(ctx.probe.chat_id.clone(), ctx.probe.chat_store.clone()), None));
	tools.extend(file_tools(&ctx.side, &ctx.protected));
	tools.extend([research_tool(&ctx.jobs), pdf_tool(&ctx.jobs)]);
	tools.extend(ctx.side.tools());
	let mut tools = filter_enabled(tools, enabled);
	tools.push(probe_done_tool(&ctx.probe, &gate));
	heal_tool_record(tools.into_iter().map(|tool| with_probe_gate(&gate, tool)).collect())
}

/// The teacher's tools: the teach questions (validated nodeId), plan, jobs and the learner's
/// files. `enabled` drops any tool explicitly off.
pub fn teacher_tools(ctx: &TeacherToolContext, enabled: Option<&Json>) -> Vec<FnTool> {
	let question = if free_recall(enabled) { teach_explain_tool(&ctx.plan) } else { teach_quiz_tool(&ctx.plan) };
	let mut tools = vec![question, ask_user_question_tool(), write_code_tool(), grade_answer_tool(&ctx.plan, None)];
	tools.extend(file_tools(&ctx.side, &ctx.protected));
	tools.push(plan_init_tool(&ctx.plan));
	tools.extend([research_tool(&ctx.jobs), demo_tool(&ctx.jobs), pdf_tool(&ctx.jobs)]);
	tools.extend(ctx.side.tools());
	heal_tool_record(filter_enabled(tools, enabled))
}

/// A chat session's tools: quiz (always available; validated against the plan while one runs),
/// explain when free recall is on, ask_user_question, write_code, grade_answer, file tools,
/// plan_init (always available), jobs, side tools, problem and conclude, topic_done, and the
/// workspace tools supplied by services.
pub fn chat_tools(ctx: &ChatToolContext, enabled: Option<&Json>) -> Vec<FnTool> {
	let plan = ctx.teacher.plan.clone();
	let plan_nodes: PlanNodes = Arc::new(move || plan_node_ids(&plan));
	let record = ctx.teacher.plan.clone();
	let gate = TurnGate::new(problem_is_active(&record.chat_store, &record.chat_id));
	let order = PlanOrder::new(&record);
	let mut tools = vec![chat_quiz_tool(&ctx.teacher.plan, &order)];
	if free_recall(enabled) {
		tools.push(chat_explain_tool(&ctx.teacher.plan, &order));
	}
	tools.extend([ask_user_question_tool(), chat_write_code_tool(&ctx.teacher.plan, &order), grade_answer_tool(&ctx.teacher.plan, Some(gate.clone()))]);
	let lookup = ctx.lookup_file.clone().filter(|_| ctx.workspace_tools.iter().any(|t| t.name() == "read_passage"));
	tools.extend(file_tools_with_lookup(lookup, &ctx.teacher.protected));
	tools.push(plan_init_tool(&ctx.teacher.plan));
	tools.extend([research_tool(&ctx.teacher.jobs), demo_tool(&ctx.teacher.jobs), pdf_tool(&ctx.teacher.jobs)]);
	tools.extend(ctx.teacher.side.tools());
	let mut tools = filter_enabled(tools, enabled);
	let extras = PoseExtras { figures: ctx.teacher.side.figures(enabled), folder_file: ctx.folder_file.clone() };
	tools.extend(study_problem_tools(&gate, record.clone(), ctx.graph_nodes.clone(), (plan_nodes.clone(), order), &ctx.pages, ctx.problems.as_ref(), extras));
	tools.push(topic_done_tool(record, &gate, ctx.check_marks.clone(), plan_nodes));
	tools.extend(ctx.workspace_tools.clone());
	heal_tool_record(tools)
}

#[cfg(test)]
mod tests {
	use gs_core::messages::citations::CheckedMarks;
	use gs_json::json;

	use super::*;
	use crate::tools::ports::JobPort;
	use crate::tools::test_record::{FakePages, record};

	struct NoJobs;

	impl JobPort for NoJobs {
		fn find_job_by_tool_call_id(&self, _chat_id: &str, _tool_call_id: &str) -> Option<Json> {
			None
		}
		fn create_job(&self, _kind: &str, _chat_id: &str, _tool_call_id: &str, _input: &Json) -> Result<Json, String> {
			Err("stub".to_owned())
		}
	}

	fn chat_ctx() -> ChatToolContext {
		let plan = record(Vec::new());
		let jobs = JobToolContext { chat_id: "c".to_owned(), job_store: Arc::new(NoJobs), spawn: Arc::new(|_, _| {}) };
		let workspace = FnTool::immediate("read_space", "Read a space.", json!({ "type": "object", "properties": {} }), |_| json!({ "content": [] }));
		let protected = Arc::new(Protected::new(&std::env::temp_dir().join("gs-lesson-home"), &std::env::temp_dir().join("gs-lesson-data")));
		ChatToolContext {
			teacher: TeacherToolContext { plan, jobs, side: LessonSide::default(), protected },
			graph_nodes: None,
			check_marks: Arc::new(|text: &str| CheckedMarks { text: text.to_owned(), ..CheckedMarks::default() }),
			pages: FakePages::new(Err("no pages".to_owned())),
			problems: None,
			workspace_tools: vec![workspace],
			lookup_file: None,
			folder_file: None,
		}
	}

	#[test]
	fn chat_tools_always_carry_quiz_plan_init_and_workspace() {
		let ctx = chat_ctx();
		let names = |enabled: Option<&Json>| chat_tools(&ctx, enabled).into_iter().map(|t| t.name().to_owned()).collect::<Vec<_>>();

		let default = names(None);
		for wanted in ["quiz", "plan_init", "write_code", "topic_done", "problem", "conclude", "read_space"] {
			assert!(default.contains(&wanted.to_owned()), "missing {wanted} in {default:?}");
		}
		assert!(!default.contains(&"explain".to_owned()));

		let free = names(Some(&json!({ "explain": true, "demo": false })));
		for wanted in ["quiz", "explain", "plan_init", "read_space"] {
			assert!(free.contains(&wanted.to_owned()), "missing {wanted} in {free:?}");
		}
		assert!(!free.contains(&"demo".to_owned()));
	}

	#[test]
	fn a_call_the_learner_reads_keeps_no_source_mark_and_any_other_call_does() {
		let ctx = chat_ctx();
		let tools = chat_tools(&ctx, Some(&json!({ "explain": true })));
		let marked = "Weights are kept small. [[f_1a2b3c4d5e6f:7]]";
		for (name, field) in [("quiz", "question"), ("explain", "correctAnswer"), ("ask_user_question", "question"), ("write_code", "question"), ("problem", "modelSolution"), ("conclude", "verdict"), ("research", "question")] {
			let tool = tools.iter().find(|tool| tool.name() == name).unwrap_or_else(|| panic!("no {name}"));
			let mut args = Json::Obj(Default::default());
			args.as_obj_mut().unwrap().insert(field, marked);
			let wanted = if name == "research" { marked } else { "Weights are kept small." };
			assert_eq!(tool.prepare_arguments(args).unwrap()[field].as_str(), Some(wanted), "{name}");
		}
	}

	/// A typed answer is graded only through grade_answer, so whoever can ask for one holds it.
	#[test]
	fn every_agent_that_asks_for_a_typed_answer_can_grade_it() {
		let ctx = chat_ctx();
		let TeacherToolContext { plan, jobs, side, protected } = ctx.teacher.clone();
		let probe = ProbeDoneContext { chat_id: plan.chat_id, chat_store: plan.chat_store, deliver: Arc::new(|_| {}) };
		let prober = ProberToolContext { probe, jobs, side, protected };
		for enabled in [None, Some(json!({ "explain": true }))] {
			let enabled = enabled.as_ref();
			for (agent, tools) in [("prober", prober_tools(&prober, enabled)), ("teacher", teacher_tools(&ctx.teacher, enabled)), ("chat", chat_tools(&ctx, enabled))] {
				let has = |name: &str| tools.iter().any(|t| t.name() == name);
				assert!(has("write_code") && has("grade_answer"), "{agent}, free recall {}", enabled.is_some());
			}
		}
	}

	#[tokio::test]
	async fn chat_tools_redirect_space_pdfs_only_when_read_passage_is_registered() {
		use gs_engine::turn::abort::Abort;
		use gs_engine::turn::tool::ToolContext;

		use crate::fs_tools::fs_shared::SpaceFileMatch;
		use crate::fs_tools::tests::TempDir;

		let dir = TempDir::new("chat-pdf-gate");
		dir.put("HW7.pdf", "%PDF-1.4\nbody");
		let lookup: SpaceFileLookup = Arc::new(|_: &std::path::Path| Some(SpaceFileMatch { id: "f_hw7".to_owned(), name: "HW7.pdf".to_owned() }));

		let mut without = chat_ctx();
		without.lookup_file = Some(lookup.clone());
		let tools_without = chat_tools(&without, None);
		let read_without = tools_without.iter().find(|t| t.name() == "read").unwrap();
		let res = read_without.execute(json!({ "path": dir.text("HW7.pdf") }), ToolContext { tool_call_id: "c1".to_owned(), abort: Abort::new() }).await.unwrap();
		assert!(res["content"][0]["text"].str_or_empty().contains("dispatch a pdf job"), "{res:?}");

		let mut with = chat_ctx();
		with.lookup_file = Some(lookup);
		with.workspace_tools.push(FnTool::immediate("read_passage", "Read a passage.", json!({ "type": "object", "properties": {} }), |_| json!({ "content": [] })));
		let tools_with = chat_tools(&with, None);
		let read_with = tools_with.iter().find(|t| t.name() == "read").unwrap();
		let res = read_with.execute(json!({ "path": dir.text("HW7.pdf") }), ToolContext { tool_call_id: "c2".to_owned(), abort: Abort::new() }).await.unwrap();
		assert!(res["content"][0]["text"].str_or_empty().contains("read_passage(file_id: \"f_hw7\", range: \"p. 1\")"), "{res:?}");
		let grep_with = tools_with.iter().find(|t| t.name() == "grep").unwrap();
		let res = grep_with.execute(json!({ "pattern": "body", "path": dir.text("HW7.pdf") }), ToolContext { tool_call_id: "c3".to_owned(), abort: Abort::new() }).await.unwrap();
		let text = res["content"][0]["text"].str_or_empty();
		assert!(text.contains("read_passage(file_id: \"f_hw7\", range: \"p. 1\")") && text.contains("search_space_files"), "{res:?}");
	}
}
