//! Sub-agent job usage and the steer messages
//! that hand a finished (or aborted) job's result back to the teacher.

use std::sync::LazyLock;

use gs_base::{clock, re::Re, text};
use gs_json::{Json, Obj, json};

use gs_json::js_text::{field_text, js_string};
use crate::contracts::space::base_name;
use crate::messages::role::Role;
use crate::records::agent_actions::LABEL_MAX;
use crate::session::lesson_steps::pdf_progress;

/// The background job kinds; the job tool of each kind has the kind's name. A record of a kind
/// that no longer runs (the old figure job) has none.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JobKind {
	Research,
	Demo,
	Pdf,
}

impl JobKind {
	pub const fn name(self) -> &'static str {
		match self {
			JobKind::Research => "research",
			JobKind::Demo => "demo",
			JobKind::Pdf => "pdf",
		}
	}

	pub fn of(name: &str) -> Option<JobKind> {
		[JobKind::Research, JobKind::Demo, JobKind::Pdf].into_iter().find(|kind| kind.name() == name)
	}
}

fn number(v: &Json, key: &str) -> Option<f64> {
	v.get(key).and_then(Json::as_f64)
}

/// Adds `key` only when the value exists, as JSON.stringify leaves out `undefined`.
fn put(out: &mut Obj, key: &str, value: Option<f64>) {
	if let Some(n) = value {
		out.insert(key, n);
	}
}

/// The usage pi-ai reports (input, output, cacheRead, cacheWrite, cacheWrite1h, reasoning)
/// as the per-call shape `accumulate_job_usage` folds.
pub fn pi_usage_to_step(usage: &Json) -> Json {
	let mut out = Obj::new();
	put(&mut out, "inputTokens", number(usage, "input"));
	put(&mut out, "outputTokens", number(usage, "output"));
	let mut input = Obj::new();
	put(&mut input, "cacheReadTokens", number(usage, "cacheRead"));
	put(&mut input, "cacheWriteTokens", number(usage, "cacheWrite"));
	input.insert("cacheWrite1hTokens", number(usage, "cacheWrite1h").unwrap_or(0.0));
	out.insert("inputTokenDetails", input);
	if let Some(reasoning) = number(usage, "reasoning") {
		out.insert("outputTokenDetails", json!({ "reasoningTokens": reasoning }));
	}
	Json::Obj(out)
}

/// Sums two counts where "neither reported" stays unreported.
fn add(a: Option<f64>, b: Option<f64>) -> Option<f64> {
	if a.is_none() && b.is_none() { None } else { Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)) }
}

/// Folds one model call's usage into the run's running total.
pub fn accumulate_job_usage(total: Option<&Json>, model: &str, step: &Json) -> Json {
	let details = &step["inputTokenDetails"];
	let mut call = Obj::new();
	put(&mut call, "inputTokens", number(step, "inputTokens"));
	put(&mut call, "outputTokens", number(step, "outputTokens"));
	put(&mut call, "cacheReadTokens", number(details, "cacheReadTokens"));
	put(&mut call, "cacheWriteTokens", number(details, "cacheWriteTokens"));
	put(&mut call, "cacheWrite1hTokens", number(details, "cacheWrite1hTokens"));
	put(&mut call, "reasoningTokens", number(&step["outputTokenDetails"], "reasoningTokens"));
	let call = Json::Obj(call);

	let before = |key: &str| total.and_then(|t| number(t, key));
	let unknown_split = |writes: Option<f64>, split: Option<f64>| writes.unwrap_or(0.0) > 0.0 && split.is_none();

	let mut out = Obj::new();
	out.insert("model", model);
	put(&mut out, "inputTokens", add(before("inputTokens"), number(step, "inputTokens")));
	put(&mut out, "outputTokens", add(before("outputTokens"), number(step, "outputTokens")));
	put(&mut out, "cacheReadTokens", add(before("cacheReadTokens"), number(details, "cacheReadTokens")));
	put(&mut out, "cacheWriteTokens", add(before("cacheWriteTokens"), number(details, "cacheWriteTokens")));
	put(&mut out, "reasoningTokens", add(before("reasoningTokens"), number(&step["outputTokenDetails"], "reasoningTokens")));
	let split = if unknown_split(before("cacheWriteTokens"), before("cacheWrite1hTokens")) || unknown_split(number(&call, "cacheWriteTokens"), number(&call, "cacheWrite1hTokens")) {
		None
	} else {
		add(before("cacheWrite1hTokens"), number(&call, "cacheWrite1hTokens"))
	};
	put(&mut out, "cacheWrite1hTokens", split);
	out.insert("steps", before("steps").unwrap_or(0.0) + 1.0);
	let calls = total.and_then(|t| t.get("calls"));
	if total.is_none() || calls.is_some_and(Json::truthy) {
		let mut all = calls.and_then(Json::as_arr).cloned().unwrap_or_default();
		all.push(call.clone());
		out.insert("calls", all);
	}
	out.insert("lastStep", call);
	Json::Obj(out)
}

/// Whether a job's result is the failure shape (nothing built, or a failure brief).
pub fn is_subagent_failure(kind: &str, result: &Json) -> bool {
	static RESEARCH_FAILED: LazyLock<Re> = LazyLock::new(|| Re::new("^Research failed:", "i"));
	static PDF_FAILED: LazyLock<Re> = LazyLock::new(|| Re::new("^PDF failed:", "i"));
	let failed_brief = |prefix: &Re| prefix.test(&field_text(result, "brief"));
	let empty = |key: &str| result[key].as_str().is_none_or(str::is_empty);
	match JobKind::of(kind) {
		Some(JobKind::Research) => result["sources"].as_arr().is_some_and(Vec::is_empty) && failed_brief(&RESEARCH_FAILED),
		Some(JobKind::Pdf) => failed_brief(&PDF_FAILED),
		Some(JobKind::Demo) => empty("html"),
		// The old figure job's record.
		None => empty("svg"),
	}
}

/// `notes ?? fallback`.
pub fn notes_or(result: &Json, fallback: &str) -> Json {
	match result.get("notes") {
		None | Some(Json::Null) => Json::from(fallback),
		Some(notes) => notes.clone(),
	}
}

/// `notes ?? fallback` printed.
fn notes_text(result: &Json, fallback: &str) -> String {
	js_string(Some(&notes_or(result, fallback)))
}

/// The model-facing text of a steer: what the result is and what to do with it.
fn steer_text(kind: &str, result: &Json) -> String {
	let brief = field_text(result, "brief");
	let known = JobKind::of(kind);
	if is_subagent_failure(kind, result) {
		return match known {
			Some(JobKind::Research) => format!("{brief}\n\nContinue with what you can establish and flag the uncertainty to the learner."),
			Some(JobKind::Pdf) => format!("{brief}\n\nContinue with what you can establish from the session and flag the gap to the learner."),
			Some(JobKind::Demo) => format!("The demo \"{}\" could not be built: {}. Fall back to explaining in prose; if the brief was the problem, re-call demo with a tighter one.", field_text(result, "title"), notes_text(result, "unknown reason")),
			None => format!("The figure could not be made: {}. Fall back to prose or mermaid, or draw it with visual.", notes_text(result, "unknown reason")),
		};
	}
	match known {
		Some(JobKind::Research) => format!("Research complete \u{2014} the researcher's full brief follows. Weave it into the lesson and cite its sources when you use its findings:\n\n{brief}"),
		Some(JobKind::Pdf) => format!("PDF reading complete \u{2014} the reader's brief on \"{}\" follows. Weave it into the lesson, and copy its page citations exactly as they are written when you use it:\n\n{brief}", base_name(&field_text(result, "path"))),
		Some(JobKind::Demo) => format!("The demo \"{}\" is built, headlessly tested, and rendered in the lesson. Builder notes: {}.\nTeach with it \u{2014} reference its controls by name and point the learner at what to try.", field_text(result, "title"), notes_text(result, "(none)")),
		None => format!("The figure is drawn, verified by inspection, and rendered in the lesson. Maker notes: {}.\nReference its elements as you teach.", notes_text(result, "(none)")),
	}
}

/// What the teacher reads when the learner aborted a job.
fn abort_text(kind: &str) -> &'static str {
	match JobKind::of(kind) {
		Some(JobKind::Research) => "Research aborted \u{2014} the learner aborted the research job, so no brief is coming. Acknowledge it in one line and continue teaching without it (or offer to re-dispatch it).",
		Some(JobKind::Demo) => "The demo job was aborted by the learner \u{2014} no demo is coming. Acknowledge it in one line and teach the topic in prose instead (a re-dispatch is fine if the learner wants it).",
		Some(JobKind::Pdf) => "The PDF reading job was aborted by the learner \u{2014} no brief is coming. Acknowledge it in one line and continue without it (a re-dispatch is fine if the learner wants it).",
		None => "The figure job was aborted by the learner \u{2014} no figure is coming. Acknowledge it in one line and teach without it (a re-dispatch is fine if the learner wants it).",
	}
}

/// A custom message for the teacher about a job; its id is per job (`steer_<jobId>`), so a second
/// delivery is recognized by `steer_delivered`. `last` is the details field that ends the message.
fn steer(job: &Json, custom_type: &str, content: String, last: (&str, Json)) -> Json {
	let mut details = Obj::new();
	details.insert_present("jobId", job.get("id"));
	details.insert_present("kind", job.get("kind"));
	details.insert_present("toolCallId", job.get("toolCallId"));
	details.insert(last.0, last.1);
	json!({
		"id": format!("steer_{}", field_text(job, "id")),
		"role": Role::Custom.as_str(),
		"customType": custom_type,
		"content": content,
		"display": true,
		"details": Json::Obj(details),
		"timestamp": clock::now_ms(),
	})
}

/// The steer for a finished job.
pub fn build_subagent_steer(job: &Json, result: &Json) -> Json {
	steer(job, "subagent-steer", steer_text(job["kind"].str_or_empty(), result), ("result", result.clone()))
}

/// The steer for an aborted job, in the same id space as the result steer so exactly one lands.
pub fn build_abort_steer(job: &Json) -> Json {
	steer(job, "subagent-abort", abort_text(job["kind"].str_or_empty()).to_owned(), ("aborted", Json::Bool(true)))
}

/// Whether the transcript already carries this steer.
pub fn steer_delivered(messages: &[Json], steer_id: &str) -> bool {
	messages.iter().any(|m| m["id"].as_str() == Some(steer_id))
}

/// The job's own subject for the status rows of the teacher's sheet and the lesson: the PDF
/// filename, demo title, or research question, so rows describe what the job is working on rather
/// than the chat's title.
pub fn job_subject(job: &Json) -> Option<String> {
	let input = &job["input"];
	match JobKind::of(job["kind"].str_or_empty())? {
		JobKind::Pdf => input["path"]
			.as_str()
			.map(text::trim)
			.filter(|p| !p.is_empty())
			.map(|p| text::one_line(base_name(p), LABEL_MAX)),
		JobKind::Demo => input["title"]
			.as_str()
			.map(text::trim)
			.filter(|t| !t.is_empty())
			.map(|t| text::one_line(t, LABEL_MAX)),
		JobKind::Research => input["question"]
			.as_str()
			.map(text::trim)
			.filter(|q| !q.is_empty())
			.map(|q| text::one_line(q, LABEL_MAX)),
	}
}

/// One plain status line for a running background job (no em-dashes or dot dividers).
pub fn job_status_line(job: &Json) -> String {
	let subject = job_subject(job);
	let activity = text::trim(job["activity"].str_or_empty());
	job_status_line_parts(job["kind"].as_str(), subject.as_deref(), activity)
}

/// Formats one plain status line from a job's kind, optional subject, and live activity string.
/// Shared between `job_status_line` and the teacher's sheet's rows so both always agree.
pub fn job_status_line_parts(kind: Option<&str>, subject: Option<&str>, activity: &str) -> String {
	let subject = subject.map(text::trim).filter(|s| !s.is_empty());
	let activity = text::trim(activity);
	match kind.and_then(JobKind::of) {
		Some(JobKind::Pdf) => {
			let name = subject.unwrap_or("PDF");
			if let Some((step, _)) = pdf_progress(activity, name) {
				return step.text;
			}
			subject.map_or_else(|| "Reading a PDF".to_owned(), |name| format!("Reading {name}"))
		}
		Some(JobKind::Demo) => {
			let base = subject.map_or_else(|| "Building a demo".to_owned(), |title| format!("Building {title}"));
			if activity.is_empty() || activity == "building demo" || activity == "starting" {
				base
			} else if let Some(rest) = activity.strip_prefix("write_demo:") {
				format!("{base}, writing ({})", text::trim(rest))
			} else if activity.starts_with("run_demo") {
				format!("{base}, testing")
			} else {
				text::one_line(&format!("{base}, {activity}"), LABEL_MAX)
			}
		}
		Some(JobKind::Research) => {
			if let Some(host) = activity.strip_prefix("web_fetch:").map(text::trim).filter(|h| !h.is_empty()) {
				return text::one_line(&format!("Checking {host}"), LABEL_MAX);
			}
			subject.map_or_else(|| "Checking the web".to_owned(), |q| text::one_line(&format!("Researching {q}"), LABEL_MAX))
		}
		None => subject.map_or_else(|| "Working in the background".to_owned(), str::to_owned),
	}
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;

	#[test]
	fn usage_folds_and_keeps_unreported_fields_absent() {
		let step = pi_usage_to_step(&json!({ "input": 10, "output": 5, "cacheRead": 0, "cacheWrite": 0 }));
		assert_eq!(stringify(&step), r#"{"inputTokens":10,"outputTokens":5,"inputTokenDetails":{"cacheReadTokens":0,"cacheWriteTokens":0,"cacheWrite1hTokens":0}}"#);
		let first = accumulate_job_usage(None, "agent:x", &step);
		let second = accumulate_job_usage(Some(&first), "agent:x", &step);
		assert_eq!(second["inputTokens"].as_f64(), Some(20.0));
		assert_eq!(second["steps"].as_f64(), Some(2.0));
		assert_eq!(second["calls"].as_arr().map(Vec::len), Some(2));
		assert!(second.get("reasoningTokens").is_none());
		let written_step = pi_usage_to_step(&json!({ "input": 2, "output": 37, "cacheRead": 0, "cacheWrite": 23_614 }));
		assert_eq!(written_step["inputTokenDetails"]["cacheWriteTokens"].as_f64(), Some(23_614.0));
		let folded = accumulate_job_usage(None, "agent:x", &written_step);
		assert_eq!(folded["cacheWriteTokens"].as_f64(), Some(23_614.0));
		assert_eq!(folded["lastStep"]["cacheWriteTokens"].as_f64(), Some(23_614.0));
	}

	#[test]
	fn a_write_without_the_one_hour_split_stays_unknown() {
		let step = json!({ "inputTokens": 1, "inputTokenDetails": { "cacheWriteTokens": 4 } });
		let out = accumulate_job_usage(None, "m", &step);
		assert!(out.get("cacheWrite1hTokens").is_none());
		assert_eq!(out["cacheWriteTokens"].as_f64(), Some(4.0));
	}

	#[test]
	fn steers_say_what_to_do() {
		let job = json!({ "id": "j1", "kind": "demo", "toolCallId": "c1" });
		let ok = build_subagent_steer(&job, &json!({ "title": "T", "html": "<p/>", "notes": null }));
		assert_eq!(ok["id"].as_str(), Some("steer_j1"));
		assert!(ok["content"].as_str().unwrap().contains("Builder notes: (none)."));
		let failed = build_subagent_steer(&job, &json!({ "title": "T", "html": "" }));
		assert!(failed["content"].as_str().unwrap().starts_with("The demo \"T\" could not be built: unknown reason."));
		assert_eq!(build_abort_steer(&job)["details"]["aborted"], Json::Bool(true));
		assert!(steer_delivered(std::slice::from_ref(&ok), "steer_j1"));
		assert!(is_subagent_failure("research", &json!({ "sources": [], "brief": "research failed: no" })));
	}

	#[test]
	fn an_old_figure_job_is_judged_by_its_figure_and_told_as_one() {
		let job = json!({ "id": "j2", "kind": "figure", "toolCallId": "c2" });
		let drawn = json!({ "svg": "<svg/>", "notes": "two panels" });
		assert!(!is_subagent_failure("figure", &drawn));
		assert!(build_subagent_steer(&job, &drawn)["content"].as_str().unwrap().starts_with("The figure is drawn, verified by inspection, and rendered in the lesson. Maker notes: two panels."));
		let failed = json!({ "svg": "" });
		assert!(is_subagent_failure("figure", &failed));
		assert_eq!(build_subagent_steer(&job, &failed)["content"].as_str(), Some("The figure could not be made: unknown reason. Fall back to prose or mermaid, or draw it with visual."));
	}

	#[test]
	fn job_subject_and_status_line_describe_the_job_plainly() {
		let pdf = json!({ "kind": "pdf", "input": { "path": "/Users/a/Downloads/CSE29 Guide.pdf" }, "activity": "pdf_render: 29 @150dpi" });
		assert_eq!(job_subject(&pdf).as_deref(), Some("CSE29 Guide.pdf"));
		assert_eq!(job_status_line(&pdf), "Looking closely at page 29 of CSE29 Guide.pdf");

		let pdf_start = json!({ "kind": "pdf", "input": { "path": "/a/Notes.pdf" }, "activity": "reading pdf" });
		assert_eq!(job_status_line(&pdf_start), "Reading Notes.pdf");

		let demo = json!({ "kind": "demo", "input": { "title": "Wave interference" }, "activity": "run_demo" });
		assert_eq!(job_subject(&demo).as_deref(), Some("Wave interference"));
		assert_eq!(job_status_line(&demo), "Building Wave interference, testing");

		let res = json!({ "kind": "research", "input": { "question": "POSIX fork semantics" }, "activity": "web_fetch: man7.org" });
		assert_eq!(job_subject(&res).as_deref(), Some("POSIX fork semantics"));
		assert_eq!(job_status_line(&res), "Checking man7.org");
	}
}
