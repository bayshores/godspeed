//! One message of a cheat sheet's chat as one short job on the single-submit seam. The agent may
//! look things up in the space's files, makes or changes the PDF with its own tools in the sheet's
//! working folder (the learner allows its commands on the sheet's page), and answers with one
//! sheet_reply call: its words, and the new PDF's path and any rules the learner set when there
//! are some.
//!
//! Only the model talks here; what the app sends and keeps, and how a PDF is checked and taken,
//! is the cheat-sheets service.

use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_core::records::teaching_areas::RULE_MAX_CHARS;
use gs_core::study::cheat_sheet::MAX_PAGES;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::{Approve, RunError};
use gs_engine::turn::tool::Tool;
use gs_json::{Json, Obj, json};
use parking_lot::Mutex;

use super::job_agent::{JobAgent, Priority};
use super::pi_run::{CHEAT_SHEET_BUILTIN_TOOLS, builtin_list};
use crate::extraction::submit_agent::{SubmitAgentOptions, run_submit_agent};

/// Enough model calls for checking tools, writing LaTeX, compiling twice, inspecting rendered pages,
/// fixing layout issues, and calling `sheet_reply`.
const MAX_CALLS: usize = 24;

const CHEAT_SHEET_INSTRUCTIONS: &str = r#"You help a learner with their cheat sheet: notes they may bring into one exam, a real PDF you make in a working folder. These instructions are short to save tokens. Write to the learner in full, plain sentences. Each request = one learner message about it, with the exam, its topics, their mistakes, the sheet's rules and chat so far. Reply with one sheet_reply call.

- A question ("what does pool mean?"): answer in plain words in text, leave the sheet alone. Sheet's wording caused the confusion: also fix the sheet.
- A change, or something on the sheet wrong or confusing to a beginner: edit the source in the working folder, compile, check it (below), send the PDF as pdf_path with a short note in text of what changed.
- Learner says something that should hold for every later change ("A4, both sides", "no slang"): put it in new_rules, one short line each. Follow every one of the sheet's rules.
- Write for a beginner who barely studied: plain words, no slang, no notation the space doesn't use. Methods that work for any problem of a kind, never one practice problem's details. A mistake becomes the rule it broke. Where one part depends on another, say where to look ("see card 4").
- Reply says where something on the sheet comes from: passage id in double square brackets right after that sentence in text, like [[f_1a2b3c4d5e6f:7]]. Only in text, never on the sheet. Learner can click it to see the passage.
- Sheet's rules don't settle the space's rules for this exam (paper size, sides, what's allowed): find them with search_space_files and read_passage. Never break them.
- Keep source in the working folder (LaTeX works well: sheet.tex with latexmk, tectonic or pdflatex). A change edits it; don't start over. One PDF page per side. Black on white unless asked. No em-dashes.
- Before sending a PDF, check it: count pages and check size (pdfinfo); render each page to an image (pdftoppm -r 60 -png), look at every one; nothing runs off a page, overlaps or is too small to read; every formula and method agrees with the space's material. Fix what you find first."#;

fn reply_schema() -> Json {
	json!({
		"type": "object",
		"required": ["text"],
		"properties": {
			"text": { "type": "string", "minLength": 1, "description": "Your answer to the learner, in markdown with $LaTeX$ math. When you changed the sheet, say what changed in a line or two." },
			"pdf_path": { "type": "string", "minLength": 1, "description": format!("Only when you made or changed the sheet: the new PDF, inside the working folder (absolute, or relative to it). 1 to {MAX_PAGES} pages.") },
			"new_rules": {
				"type": "array",
				"items": { "type": "string", "minLength": 1, "maxLength": RULE_MAX_CHARS },
				"description": "Requirements the learner just set that should hold for every later change of this sheet, one short line each.",
			},
		},
	})
}

/// A PDF godspeed checked and read.
#[derive(Debug, Clone, PartialEq)]
pub struct TakenPdf {
	pub bytes: Vec<u8>,
	/// The sheet's pages, as JSON records.
	pub pages: Vec<Json>,
	/// Its real path, in the working folder.
	pub file: String,
}

/// Checks and reads the PDF at a path: it, or why it cannot be used.
type TakePdf = Box<dyn Fn(String) -> BoxFuture<'static, Result<TakenPdf, String>> + Send + Sync>;

/// Checks the source marks in the reply text: the text to keep, and the marks that point at
/// nothing.
type CheckText = Box<dyn Fn(&str) -> (String, Vec<String>) + Send + Sync>;

pub struct SheetRequest {
	/// "CSE 21 Midterm": names the job in the log.
	pub title: String,
	/// The request (core `cheat_sheet_request_text`), with the learner's pictures.
	pub prompt: Json,
	pub lookups: Vec<Arc<dyn Tool>>,
	pub check_text: CheckText,
	pub take_pdf: TakePdf,
	/// The sheet's working folder, where the agent works.
	pub folder: PathBuf,
	/// The sheet's page answers the agent's permission questions.
	pub approve: Approve,
	pub signal: Abort,
}

/// The agent's answer to one message.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetReply {
	pub text: String,
	pub pdf: Option<TakenPdf>,
	pub rules: Vec<String>,
}

/// Answers one message about the sheet; fails when the agent never sends a usable reply.
pub async fn reply_on_sheet(agent: &dyn JobAgent, input: SheetRequest) -> Result<SheetReply, RunError> {
	let pdf: Arc<Mutex<Option<TakenPdf>>> = Arc::default();
	let text: Arc<Mutex<String>> = Arc::default();
	let mut opts = SubmitAgentOptions::new(
		"sheet_reply",
		"Answer the learner: your words, and the new PDF's path when you made or changed the sheet.",
		reply_schema(),
		CHEAT_SHEET_INSTRUCTIONS.to_owned(),
		input.prompt,
		"the agent never answered",
	);
	opts.fill = Some(Box::new(|raw: Json| {
		let mut out = Obj::new();
		out.insert("text", raw["text"].clone());
		if raw["pdf_path"].truthy() {
			out.insert("path", raw["pdf_path"].clone());
		}
		out.insert("rules", if raw["new_rules"].is_null() { json!([]) } else { raw["new_rules"].clone() });
		Json::Obj(out)
	}));
	// The PDF is read here, once, so what was checked is what is kept.
	opts.validate = Some(Box::new({
		let (pdf, text, check_text, take_pdf) = (pdf.clone(), text.clone(), input.check_text, input.take_pdf);
		move |value: &Json| {
			*pdf.lock() = None;
			let (checked, removed) = check_text(value["text"].str_or_empty());
			if !removed.is_empty() {
				let problem = format!("These source marks don't point at a passage of a space file: {}. Use ids from search_space_files, or leave them out.", removed.join(", "));
				return Box::pin(async move { Some(problem) });
			}
			*text.lock() = checked;
			let taking = value["path"].as_str().map(|path| take_pdf(path.to_owned()));
			let pdf = pdf.clone();
			Box::pin(async move {
				match taking?.await {
					Ok(taken) => {
						*pdf.lock() = Some(taken);
						None
					}
					Err(problem) => Some(problem),
				}
			})
		}
	}));
	opts.lookups = input.lookups;
	opts.run.max_calls = MAX_CALLS;
	opts.run.builtin_tools = builtin_list(CHEAT_SHEET_BUILTIN_TOOLS);
	opts.run.label = format!("Cheat sheet: {}", input.title);
	// The learner asked for it.
	opts.run.priority = Priority::Waited;
	opts.run.cwd = Some(input.folder);
	opts.run.approve = Some(input.approve);
	opts.run.abort_signal = Some(input.signal);
	let reply = run_submit_agent(agent, opts).await?;
	let rules = reply["rules"].items().iter().filter_map(|r| r.as_str().map(str::to_owned)).collect();
	let pdf = pdf.lock().take();
	let text = std::mem::take(&mut *text.lock());
	Ok(SheetReply { text, pdf, rules })
}

#[cfg(test)]
mod tests {
	use gs_runtime::fake::FakeStep;
	use gs_runtime::{Ask, Verdict};

	use super::*;
	use crate::subagents::test_support::{result_texts, says, stand_in, tool};

	fn request(asked: Arc<Mutex<Vec<Ask>>>) -> SheetRequest {
		SheetRequest {
			title: "Space Midterm".to_owned(),
			prompt: Json::from("Make it A4."),
			lookups: Vec::new(),
			check_text: Box::new(|text: &str| if text.contains("[[f_000000000000:9]]") { (String::new(), vec!["f_000000000000:9".to_owned()]) } else { (text.replace("[[f_000000000000:1]]", "[[f_000000000000/p. 3/notes.pdf]]"), Vec::new()) }),
			take_pdf: Box::new(|path: String| {
				Box::pin(async move { if path == "bad.pdf" { Err("The PDF has 9 pages; a cheat sheet has 1 to 4.".to_owned()) } else { Ok(TakenPdf { bytes: b"%PDF".to_vec(), pages: vec![json!({ "w": 1, "h": 1 })], file: format!("/work/{path}") }) } })
			}),
			folder: PathBuf::from("/work"),
			approve: Arc::new(move |ask| {
				asked.lock().push(ask);
				Box::pin(async { Verdict { allow: true, message: None } })
			}),
			signal: Abort::new(),
		}
	}

	#[tokio::test]
	async fn a_refused_pdf_goes_back_and_the_retry_is_kept() {
		let latexmk = FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "latexmk sheet.tex" }) };
		let (agent, fake) = stand_in(vec![vec![
			latexmk,
			tool("sheet_reply", json!({ "text": "Done.", "pdf_path": "bad.pdf" })),
			tool("sheet_reply", json!({ "text": "Fixed.", "pdf_path": "sheet.pdf", "new_rules": ["A4, both sides"] })),
		]]);
		let asked = Arc::new(Mutex::new(Vec::new()));
		let reply = reply_on_sheet(agent.as_ref(), request(asked.clone())).await.unwrap();
		assert_eq!(reply.text, "Fixed.");
		assert_eq!(reply.rules, vec!["A4, both sides"]);
		assert_eq!(reply.pdf.unwrap().file, "/work/sheet.pdf");
		assert!(result_texts(&fake)[0].contains("The PDF has 9 pages; a cheat sheet has 1 to 4."));
		assert_eq!(*asked.lock(), [Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": "latexmk sheet.tex" }) }], "the sheet's page is asked");
		assert_eq!(fake.sent()[0]["cwd"].as_str(), Some("/work"), "the agent works in the sheet's folder");
		assert_eq!(fake.sent()[0]["builtinTools"], json!(["Bash", "Read", "Write", "Edit"]), "the cheat sheet writer gets its compile and inspect tools");
	}

	#[tokio::test]
	async fn an_answer_without_a_pdf_and_no_answer_at_all() {
		let (agent, _) = stand_in(vec![vec![tool("sheet_reply", json!({ "text": "Pool means max." }))]]);
		let reply = reply_on_sheet(agent.as_ref(), request(Arc::default())).await.unwrap();
		assert_eq!(reply, SheetReply { text: "Pool means max.".to_owned(), pdf: None, rules: Vec::new() });

		let (agent, _) = stand_in(vec![vec![says("hi")], vec![says("hi again")]]);
		assert_eq!(reply_on_sheet(agent.as_ref(), request(Arc::default())).await, Err(RunError::Failed("the agent never answered".to_owned())));
	}

	#[tokio::test]
	async fn a_mark_that_points_at_nothing_goes_back_and_the_checked_text_is_kept() {
		let (agent, fake) = stand_in(vec![vec![tool("sheet_reply", json!({ "text": "It adds up. [[f_000000000000:9]]" })), tool("sheet_reply", json!({ "text": "It adds up. [[f_000000000000:1]]" }))]]);
		let reply = reply_on_sheet(agent.as_ref(), request(Arc::default())).await.unwrap();
		assert_eq!(reply.text, "It adds up. [[f_000000000000/p. 3/notes.pdf]]");
		assert!(result_texts(&fake)[0].contains("These source marks don't point at a passage of a space file: f_000000000000:9. Use ids from search_space_files, or leave them out."));
	}

	#[test]
	fn the_reply_schema_is_typebox_shaped() {
		let schema = gs_json::stringify(&reply_schema());
		assert!(schema.starts_with(r#"{"type":"object","required":["text"],"properties":{"text":{"type":"string","minLength":1,"description":"#));
		assert!(schema.contains(r#""new_rules":{"type":"array","items":{"type":"string","minLength":1,"maxLength":200},"description":"#));
		assert!(schema.contains("1 to 4 pages."));
	}

	#[tokio::test]
	async fn realistic_twelve_step_compile_inspect_and_reply_flow_succeeds() {
		use gs_runtime::Usage;
		let used = Usage { input: 200, cached: 100, written: 0, output: 30 };
		let own = |name: &str, input: Json| FakeStep::OwnTool { name: name.to_owned(), input };
		let bash = |cmd: &str| own("Bash", json!({ "command": cmd }));
		// 12 model calls: which, kpsewhich, Write, pdflatex x2, pdfinfo, pdftoppm, Read x2, Edit, pdflatex, sheet_reply.
		let steps = vec![
			FakeStep::Usage(used),
			bash("which pdflatex pdfinfo pdftoppm"),
			FakeStep::Usage(used),
			bash("kpsewhich multicol.sty geometry.sty"),
			FakeStep::Usage(used),
			own("Write", json!({ "file_path": "/work/sheet.tex", "content": "\\documentclass{article}" })),
			FakeStep::Usage(used),
			bash("pdflatex -interaction=nonstopmode sheet.tex"),
			FakeStep::Usage(used),
			bash("pdflatex -interaction=nonstopmode sheet.tex"),
			FakeStep::Usage(used),
			bash("pdfinfo sheet.pdf"),
			FakeStep::Usage(used),
			bash("pdftoppm -r 60 -png sheet.pdf page"),
			FakeStep::Usage(used),
			own("Read", json!({ "file_path": "/work/page-1.png" })),
			FakeStep::Usage(used),
			own("Read", json!({ "file_path": "/work/page-2.png" })),
			FakeStep::Usage(used),
			own("Edit", json!({ "file_path": "/work/sheet.tex" })),
			FakeStep::Usage(used),
			bash("pdflatex -interaction=nonstopmode -jobname=v1 sheet.tex"),
			FakeStep::Usage(used),
			tool("sheet_reply", json!({ "text": "Built v1 on two pages.", "pdf_path": "v1.pdf" })),
		];
		let (agent, _) = stand_in(vec![steps]);
		let reply = reply_on_sheet(agent.as_ref(), request(Arc::default())).await.unwrap();
		assert_eq!(reply.text, "Built v1 on two pages.");
		assert_eq!(reply.pdf.unwrap().file, "/work/v1.pdf");
	}
}
