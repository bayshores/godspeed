//! The research job's agent, separate from the teacher, with web_fetch and the PDF tools, so
//! fetch churn never reaches the teacher's context. With the person's Tavily key it also gets
//! web_search; without one it may use the agent's own search, or addresses it knows.

use std::path::Path;
use std::sync::Arc;

use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::{Approve, OnToolStart, RunError};
use gs_engine::turn::tool::Tool;
use gs_pdf::Pdf;
use gs_runtime::Part;
use parking_lot::Mutex;

use super::job_agent::{JobAgent, Priority};
use super::pi_run::{OnUsage, RESEARCH_BUILTIN_TOOLS, SubagentRunOptions, builtin_list, run_subagent};
use crate::fs_tools::pdf_read::create_pdf_read_tools;
use crate::fs_tools::web::{web_search_tool, web_tools};

const INSTRUCTIONS: &str = r#"You are a research specialist working for a teacher agent in a learning app: given a
research question, do thorough web research and produce a focused, well-sourced brief to teach from.

Isolated context: no knowledge of the lesson or prior conversation. All needed context is in the task.

Process:
1. Break the question into 2-4 facets.
2. {find_sources}
   Follow links in fetched pages to deeper sources.
3. Find what's well covered and what has gaps. First round doesn't fully answer: fetch more pages
   targeting the gaps.
4. PDF sources: web_fetch says a URL is a PDF → web_fetch_pdf on it (downloads and triages: page
   count, size, flagged pages). Then read with pdf_extract; long ones: pdf_search first, extract only
   hit pages. Cite claims from a PDF as (p. N).
5. Synthesize into a brief that directly answers the question.

Keep vs drop:
- Official docs and primary sources outweigh blog posts and forum threads.
- Recent outweighs stale.
- Directly on the question outweighs tangential.
- Drop SEO filler, outdated info, beginner tutorials (unless that's the audience).

Tool outputs may be error strings (page failed to fetch, URL doesn't exist). Adapt: try another URL;
research genuinely impossible → say so in the brief, never invent facts. Never invent sources.

FINAL assistant message is your whole deliverable, standing alone, in this format:

## Summary
2-3 sentence direct answer.

## Findings
Numbered findings with inline source citations:
1. **Finding** — explanation. [Source](url)

## Sources
- Kept: Source Title (url) — why relevant
- Dropped: Source Title — why excluded

## Gaps
What couldn't be answered. Suggested next steps."#;

/// Step 2 without a search key.
const OWN_SEARCH: &str = "For each facet, find sources and read them with web_fetch. If you have a web search of your
   own, use it to find pages. With no search of your own, pick source URLs you know exist
   (official docs, specs, standards bodies, encyclopedia articles such as Wikipedia, primary
   sources).";

/// Step 2 while the person's search key gives the job web_search.
const WEB_SEARCH: &str = "For each facet, search with web_search, then read the best results with web_fetch. Use
   web_search, not a web search of your own. If web_search fails, carry on with your own web
   search if you have one, or pick source URLs you know exist (official docs, specs, standards
   bodies, encyclopedia articles such as Wikipedia, primary sources).";

/// Model calls allowed.
const MAX_TURNS: usize = 12;

/// Sent once when the researcher reached its limit, so what it read still becomes a brief.
const LIMIT_MESSAGE: &str = "You reached your step limit. Use no more tools. Write the final brief now, in the required format, from what you already read. Put what you could not check under Gaps.";

pub(crate) struct ResearcherRunOptions<'a> {
	pub pdf: &'a Pdf,
	/// The job's temporary folder: web_fetch_pdf downloads land here and every PDF tool is
	/// scoped to it. The runner makes and removes it.
	pub pdf_dir: &'a Path,
	pub abort_signal: Option<Abort>,
	pub on_usage: Option<OnUsage>,
	pub on_tool_start: Option<OnToolStart>,
	/// Names the job in the log.
	pub label: String,
	/// The person's Tavily key; with it the job gets web_search.
	pub search_key: Option<String>,
	/// The lesson that asked answers the agent's permission questions.
	pub approve: Option<Approve>,
}

fn instructions(searching: bool) -> String {
	INSTRUCTIONS.replace("{find_sources}", if searching { WEB_SEARCH } else { OWN_SEARCH })
}

fn research_tools(pdf: &Pdf, pdf_dir: &Path, search_key: Option<String>) -> Vec<Arc<dyn Tool>> {
	let mut tools = web_tools();
	tools.extend(search_key.map(web_search_tool));
	tools.extend(create_pdf_read_tools(pdf, pdf_dir));
	tools
}

/// Runs the researcher to the end: its last text is the brief. At its limit it is asked once for the
/// brief, since its last text is then only a remark it made on the way.
pub(crate) async fn run_researcher_agent(agent: &dyn JobAgent, prompt: &str, opts: ResearcherRunOptions<'_>) -> Result<String, RunError> {
	let system_prompt = instructions(opts.search_key.is_some());
	let tools = research_tools(opts.pdf, opts.pdf_dir, opts.search_key);
	let mut run = SubagentRunOptions::new(opts.label, &system_prompt, prompt.to_owned(), MAX_TURNS);
	run.abort_signal = opts.abort_signal;
	run.on_usage = opts.on_usage;
	run.on_tool_start = opts.on_tool_start;
	run.priority = Priority::Waited;
	run.approve = opts.approve;
	run.builtin_tools = builtin_list(RESEARCH_BUILTIN_TOOLS);
	let remark: Arc<Mutex<Option<String>>> = Arc::default();
	run.follow_up = Some(Box::new({
		let remark = remark.clone();
		move |text: &str, capped: bool| {
			capped.then(|| {
				*remark.lock() = Some(text.to_owned());
				vec![Part::Text(LIMIT_MESSAGE.to_owned())]
			})
		}
	}));
	let finished = run_subagent(agent, tools, run).await?;
	// The same text again means the researcher wrote nothing when it was asked for the brief.
	if finished.capped || remark.lock().as_ref() == Some(&finished.text) {
		return Err(RunError::Failed(format!("iteration limit ({MAX_TURNS}) reached without a brief")));
	}
	Ok(finished.text)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn names(search_key: Option<&str>) -> Vec<String> {
		let pdf = Pdf::new(Path::new("/nonexistent"));
		research_tools(&pdf, Path::new("/nonexistent"), search_key.map(str::to_owned)).iter().map(|tool| tool.name().to_owned()).collect()
	}

	#[test]
	fn web_search_is_offered_only_with_a_key() {
		assert!(!names(None).contains(&"web_search".to_owned()));
		assert_eq!(names(Some("tvly-key"))[..2], ["web_fetch", "web_search"]);
		assert_eq!(names(Some("tvly-key")).len(), names(None).len() + 1);
	}

	#[test]
	fn without_a_key_the_agent_may_use_its_own_search() {
		let text = instructions(false);
		assert!(text.contains("If you have a web search of your\n   own, use it to find pages."));
		assert!(text.contains("With no search of your own, pick source URLs you know exist"));
		assert!(!text.contains("web_search") && !text.contains("{find_sources}"));
	}

	#[test]
	fn with_a_key_the_agent_uses_web_search_and_falls_back_when_it_fails() {
		let text = instructions(true);
		assert!(text.contains("2. For each facet, search with web_search, then read the best results with web_fetch."));
		assert!(text.contains("web_search, not a web search of your own"));
		assert!(text.contains("If web_search fails, carry on with your own web\n   search if you have one, or pick"));
		assert!(!text.contains("{find_sources}"));
	}

	#[tokio::test]
	async fn researcher_disallows_builtin_shell_and_file_tools_but_keeps_web_search() {
		use gs_runtime::fake::FakeStep;
		let (agent, fake) = crate::subagents::test_support::stand_in(vec![vec![FakeStep::Text("Brief.".into())]]);
		let pdf = Pdf::new(Path::new("/nonexistent"));
		let opts = ResearcherRunOptions {
			pdf: &pdf,
			pdf_dir: Path::new("/nonexistent"),
			abort_signal: None,
			on_usage: None,
			on_tool_start: None,
			label: "Research: test".to_owned(),
			search_key: None,
			approve: None,
		};
		let brief = run_researcher_agent(agent.as_ref(), "Check topic", opts).await.unwrap();
		assert_eq!(brief, "Brief.");
		let open = fake.sent().into_iter().find(|m| m["type"].as_str() == Some("open")).expect("open message");
		assert_eq!(open["builtinTools"], gs_json::json!(["WebSearch"]), "researcher allows only WebSearch as a built-in tool");
		assert_eq!(open["webSearch"], gs_json::json!(true), "the helper leaves its web search in");
		assert!(open.get("disallowedTools").is_none(), "block-list is replaced by builtinTools allow-list");
	}
}
