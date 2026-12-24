//! The pdf job's agent. It reads a PDF on the teacher's behalf with its own PDF tools; a rendered
//! page comes back to it as a picture in the render's result, shown to this agent alone and never
//! delivered onward.
//!
//! The prompt is the pdf-reader reading doctrine: triage with pdf_info first, then by size: short
//! PDFs read every page, medium ones render the flagged pages, long ones search before reading
//! anything at length. The final text is the brief, with (p. N) citations.
//!
//! A space PDF's pages can be kept: a page the reader rendered for its formulas is written out once
//! as Markdown with LaTeX (save_page), and godspeed serves that text for the page from then on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::future::BoxFuture;
use gs_base::fsx::{DATALESS_FILE_ERROR, is_dataless_file, node_error_message};
use gs_base::num::to_fixed;
use gs_base::re::Re;
use gs_base::text::{len16, slice16, trim};
use gs_base::{clock, tasks};
use gs_core::messages::citations::page_marks;
use gs_core::session::schema::{boolean, no_arguments, object, string};
use gs_engine::turn::abort::Abort;
use gs_engine::turn::tool::{Tool, ToolContext};
use gs_engine::turn::tool_execute::{Image, ImageFileResult, server_execute};
use gs_json::js_text::js_string;
use gs_json::{Json, js_number, json};
use gs_pdf::{Pdf, ops};
use gs_runtime::Part;
use parking_lot::Mutex;

use super::headless::HeadlessApi;
use super::job_agent::Priority;
#[cfg(test)]
use super::pdf_page_check::CONTROL_REFUSAL;
use super::pdf_page_check::page_text_refusal;
use super::pi_run::{JobAgentOptions, OnActivity, SubagentRunOptions, report_activity, run_subagent};
use crate::fs_tools::fs_shared::{TEXT_MAX_BYTES, resolve_source_path, text_byte_limit};
use crate::fs_tools::protected::Protected;

const INSTRUCTIONS: &str = r#"You are a PDF reading specialist working for a teacher agent in a learning app: given a PDF
path and a question, read the document for the teacher and produce a focused brief to teach from,
with page citations.

Isolated context. Task gives the PDF path and question: all you know.

Reading doctrine, always in this order:
1. TRIAGE FIRST: call pdf_info. Returns page count plus per-page signals (text_length,
   image_count, math_density; written: answers, notes and drawings, such as handwriting, added
   to the page). Read or render nothing before this.
2. Strategy by size:
   - SHORT (≤ 10 pages): extract full text; render every page with meaningful math_density or
     images (read equations and diagrams visually, not as extracted text).
   - MEDIUM (11-40 pages): extract promising pages; render only flagged pages (math- or
     image-heavy, or thin extraction).
   - LONG (> 40 pages): pdf_search the question's key terms first; extract and render only hit
     pages. Never read a long document front-to-back.
3. Page's extracted text looks math- or diagram-heavy, or garbled: RENDER it, read visually
   before concluding from it.
4. Page you extract or a search hits has written, even one marked kept: RENDER it too. Its
   extracted text lists the answers and notes under [Written on this page]; only the picture shows
   handwriting, and which question each belongs to.
5. Render DPI: 100 text-dominant pages, 150 default, 200 dense small print (math details,
   fine diagrams).

Tool outputs may be error strings (file unreadable, invalid regex, no hits). Adapt: narrow page
spec, change query, lower DPI. Document genuinely can't answer: say so in the brief, never
invent content.

FINAL assistant message is your whole deliverable, standing alone, in this format: 2-6 sentences
(or short sections) answering the teacher's question from the document, each claim cited as
(p. N). End with a line "Pages consulted: N, N, …" listing every page you extracted or rendered."#;

/// Added to the prompt when the PDF is a space file whose pages can be kept.
const KEEP_INSTRUCTIONS: &str = "\n\nRendered a page for its formulas and later lessons will need it: save the whole page once with save_page: its sentences as written, formulas in $...$ or $$...$$, no bold, nothing reordered (quoted words are matched against the page). Page marked kept in pdf_info is saved already: extract it, don't render it unless it has written.";

/// Pages one job may keep.
const SAVE_CAP: usize = 3;
/// A save shorter than this share of a page's own text (without what was written on it), on a page with more than
/// `WHOLE_PAGE_FLOOR` characters of it, is part of the page; a scan has next to no text.
const WHOLE_PAGE_SHARE: f64 = 0.4;
const WHOLE_PAGE_FLOOR: usize = 400;

/// Model calls allowed.
const MAX_ITERATIONS: usize = 14;
/// Pages per pdf_render call: one over-eager call must not flood the vision context.
const RENDER_BATCH_CAP: usize = 6;
/// The extract output ceiling: narrow the spec instead of dumping a book.
const EXTRACT_CAP: usize = 24_000;
/// Search hits shown per call.
const HIT_CAP: usize = 40;

/// Never deliver a brief that consulted nothing: an unread PDF's brief is made-up content.
const UNREAD_FINISH_MESSAGE: &str = "You finished without consulting any page of the PDF — your brief would be invention, not reading. Extract or render the relevant pages first, then write the brief from what you actually saw.";

/// Keeps one page's Markdown.
type KeepPage = Box<dyn Fn(u32, &str) -> Result<(), String> + Send + Sync>;

/// A space PDF's kept pages and the way to keep one more. With it the reader offers save_page,
/// and the brief cites the file's pages as their marks.
pub(crate) struct Keeper {
	pub file_id: String,
	pub pages: BTreeMap<u32, String>,
	pub keep: KeepPage,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
	Info,
	Extract,
	Render,
	Search,
	Save,
}

/// What the reader's tools share.
struct Reader {
	pdf: Pdf,
	path: PathBuf,
	headless: Arc<dyn HeadlessApi>,
	on_activity: Option<OnActivity>,
	keep: Option<KeepPage>,
	/// Model calls finished so far: a page rendered during the one under way is not seen yet.
	calls: AtomicUsize,
	read: Mutex<Reading>,
}

#[derive(Default)]
struct Reading {
	/// Every page the reader extracted, rendered or found in a search (the citation set).
	consulted: BTreeSet<i64>,
	/// Pages whose extract or render reached the agent; a search hit consults but does not read.
	read: BTreeSet<i64>,
	/// Pages rendered in this job, with the model call they were rendered in: only these may be
	/// saved, once a later model call has seen them.
	rendered: BTreeMap<i64, usize>,
	/// The kept pages, when the PDF is a space file.
	kept: Option<BTreeMap<u32, String>>,
	/// Pages saved in this job.
	saved: usize,
}

struct PdfTool {
	kind: Kind,
	name: &'static str,
	description: &'static str,
	parameters: Json,
	reader: Arc<Reader>,
}

fn pdf_tools(reader: &Arc<Reader>, keeping: bool) -> Vec<Arc<dyn Tool>> {
	let tool = |kind, name, description, parameters| -> Arc<dyn Tool> { Arc::new(PdfTool { kind, name, description, parameters, reader: reader.clone() }) };
	let mut tools = vec![
		tool(Kind::Info, "pdf_info", "Metadata + per-page triage signals for the PDF (page count, text length, image count, math density). ALWAYS call this first.", no_arguments()),
		tool(
			Kind::Extract,
			"pdf_extract",
			"Extract text from pages (spec: 'all', '1-5', '1,3,7', '3'). Use pdf_info first; narrow the spec for big documents.",
			object(&["pages"], vec![("pages", string("Page spec, e.g. 'all', '1-5', '1,3,7'"))]),
		),
		tool(
			Kind::Render,
			"pdf_render",
			"Render pages to images and show them to you for visual reading (equations, diagrams, layout). DPI: 100 text, 150 default, 200 dense small print. Max 6 pages per call.",
			object(
				&["pages"],
				vec![
					("pages", string("Page spec, e.g. '1-3' or '2,5,8'")),
					("dpi", json!({ "type": "integer", "minimum": 72, "maximum": 300, "description": "Render DPI (100 text / 150 default / 200 dense)" })),
				],
			),
		),
		tool(
			Kind::Search,
			"pdf_search",
			"Search the PDF's text by keyword or regex (case-insensitive); returns hits with context lines. Use for long documents before reading anything at length.",
			object(
				&["query"],
				vec![
					("query", string("Keyword or regex")),
					("context_lines", json!({ "type": "integer", "minimum": 0, "maximum": 8, "description": "Context lines around each hit (default 3)" })),
					("literal", boolean("true = treat the query literally (no regex; default false)")),
				],
			),
		),
	];
	if keeping {
		tools.push(tool(
			Kind::Save,
			"save_page",
			"Keep a whole page you rendered in this job as Markdown with LaTeX. At most 3 pages a job, 6000 characters each.",
			object(&["page", "markdown"], vec![("page", json!({ "type": "integer", "minimum": 1 })), ("markdown", json!({ "type": "string" }))]),
		));
	}
	tools
}

impl Tool for PdfTool {
	fn name(&self) -> &str {
		self.name
	}
	fn description(&self) -> &str {
		self.description
	}
	fn parameters(&self) -> &Json {
		&self.parameters
	}
	fn execute(&self, args: Json, ctx: ToolContext) -> BoxFuture<'_, Result<Json, String>> {
		Box::pin(async move {
			let mut result = server_execute(self.name, ctx, |_ctx| async move {
				let (text, pngs) = match self.reader.call(self.kind, &args).await {
					Ok(answer) => answer,
					Err(e) => (format!("ERROR: {e}"), Vec::new()),
				};
				if pngs.is_empty() {
					Ok(Json::Str(text))
				} else {
					let images = pngs.into_iter().map(|png| Image { data: gs_base::base64::encode(&png), mime_type: "image/png".to_owned() }).collect();
					Ok(ImageFileResult { text, images, details: None }.into())
				}
			})
			.await?;
			if result["content"][0]["text"].str_or_empty().starts_with("ERROR:")
				&& let Some(obj) = result.as_obj_mut()
			{
				obj.insert("isError", true);
			}
			Ok(result)
		})
	}
}

/// Reads the PDF at `path` (resolved like the file tools: `~` and relative mean home) for
/// `question`. Never fails: a failure is a brief starting "PDF failed:".
pub(crate) async fn run_pdf_reader_agent(path: &str, question: &str, pdf: &Pdf, protected: &Protected, keeper: Option<Keeper>, opts: &JobAgentOptions) -> Json {
	let pdf_path = resolve_source_path(protected.home(), Some(path));
	let shown = pdf_path.to_string_lossy().into_owned();
	let keeping = keeper.is_some();
	let (file_id, kept, keep) = keeper.map_or((None, None, None), |k| (Some(k.file_id), Some(k.pages), Some(k.keep)));
	let reader = Arc::new(Reader {
		pdf: pdf.clone(),
		path: pdf_path.clone(),
		headless: opts.headless.clone(),
		on_activity: opts.on_activity.clone(),
		keep,
		calls: AtomicUsize::new(0),
		read: Mutex::new(Reading { kept, ..Reading::default() }),
	});
	// A protected place or a source that cannot open fails before the job starts.
	if let Err(reason) = protected.refuse(path, &pdf_path) {
		return reader.result(&shown, question, &format!("PDF failed: {reason}"));
	}
	if let Err(reason) = probe_readable(pdf, &pdf_path, opts.abort_signal.as_ref()).await {
		return reader.result(&shown, question, &format!("PDF failed: {reason}"));
	}
	let name = pdf_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
	let asked = if question.is_empty() { "(no question — give a structural overview)" } else { question };
	let prompt = [&format!("PDF path: {shown}"), &format!("Question (what the teacher needs from this document): {asked}"), "", "Read the document per your doctrine, then produce your final brief in the required format."].join("\n");
	let instructions = if keeping { format!("{INSTRUCTIONS}{KEEP_INSTRUCTIONS}") } else { INSTRUCTIONS.to_owned() };
	let mut run = SubagentRunOptions::new(format!("PDF reading: {name}"), &instructions, prompt, MAX_ITERATIONS);
	run.abort_signal = opts.abort_signal.clone();
	run.priority = Priority::Waited;
	run.approve = opts.approve.clone();
	run.on_usage = Some(Arc::new({
		let (r, f) = (reader.clone(), opts.on_usage.clone());
		move |u: &Json, m: &str| {
			r.calls.fetch_add(1, Ordering::SeqCst);
			if let Some(f) = &f {
				f(u, m);
			}
		}
	}));
	// The gate counts consulted pages, not read ones: a search-only brief is honest.
	run.follow_up = Some(Box::new({
		let reader = reader.clone();
		move |_: &str, capped: bool| (!capped && reader.read.lock().consulted.is_empty()).then(|| vec![Part::Text(UNREAD_FINISH_MESSAGE.to_owned())])
	}));
	let brief = match run_subagent(opts.agent.as_ref(), pdf_tools(&reader, keeping), run).await {
		Ok(finished) if finished.capped => format!("PDF failed: iteration limit ({MAX_ITERATIONS}) reached without a brief."),
		Ok(finished) => match trim(&finished.text) {
			"" => "(no brief text)".to_owned(),
			brief => file_id.map_or_else(|| brief.to_owned(), |file_id| page_marks(brief, &file_id, &name)),
		},
		Err(e) => format!("PDF failed: the reader crashed: {e}"),
	};
	reader.result(&shown, question, &brief)
}

impl Reader {
	fn result(&self, path: &str, question: &str, brief: &str) -> Json {
		let read = self.read.lock();
		json!({ "path": path, "question": question, "brief": brief, "pagesRead": read.read.iter().copied().collect::<Vec<_>>(), "pagesConsulted": read.consulted.iter().copied().collect::<Vec<_>>() })
	}

	fn kept(&self) -> Option<BTreeMap<u32, String>> {
		self.read.lock().kept.clone()
	}

	/// Runs one tool call: its text and the pictures it shows, or the error it threw.
	async fn call(&self, kind: Kind, args: &Json) -> Result<(String, Vec<Vec<u8>>), String> {
		let path = self.path.as_path();
		let text = match kind {
			Kind::Info => {
				report_activity(&self.on_activity, "pdf_info: triaging");
				pdf_info_text(&self.pdf, path, self.kept().as_ref()).await?
			}
			Kind::Extract => {
				let spec = arg_text(&args["pages"], "all");
				report_activity(&self.on_activity, &format!("pdf_extract: {spec}"));
				let text = pdf_extract_text(&self.pdf, path, &spec, self.kept().as_ref()).await?;
				// The pages the model got back: "all" and ranges are clamped to the document, and a
				// cut result loses its last pages.
				static HEADING: std::sync::LazyLock<Re> = std::sync::LazyLock::new(|| Re::new(r"^--- Page (\d+) ---$", "gm"));
				let mut read = self.read.lock();
				for page in HEADING.captures_iter(&text).iter().filter_map(|c| c.get(1)?.parse::<i64>().ok()) {
					read.consulted.insert(page);
					read.read.insert(page);
				}
				text
			}
			Kind::Search => {
				let query = arg_text(&args["query"], "");
				let context_lines = num_or(&args["context_lines"], 3.0);
				let literal = args["literal"].truthy();
				report_activity(&self.on_activity, &format!("pdf_search: \"{query}\""));
				// Hits join the citation set: their context lines are consultation.
				let hits = self.pdf.pdf_search(path, &query, Some(context_lines), literal).await?;
				self.read.lock().consulted.extend(hits.iter().map(|h| i64::from(h.page)));
				if hits.is_empty() {
					return Ok(("No hits.".to_owned(), Vec::new()));
				}
				let shown: Vec<String> = hits.iter().take(HIT_CAP).map(|h| format!("=== Page {}, line {} ===\n{}", h.page, h.line, h.context)).collect();
				let more = if hits.len() > HIT_CAP { format!("\n\n[{} more hits — narrow the query.]", hits.len() - HIT_CAP) } else { String::new() };
				shown.join("\n") + &more
			}
			Kind::Render => return self.render(args).await,
			Kind::Save => self.save_page(args).await?,
		};
		Ok((text, Vec::new()))
	}

	/// pdf_render: the pages' pictures, shown to the agent with the result.
	async fn render(&self, args: &Json) -> Result<(String, Vec<Vec<u8>>), String> {
		let spec = arg_text(&args["pages"], "1");
		let dpi = num_or(&args["dpi"], 150.0);
		let wanted = render_batch(&spec);
		report_activity(&self.on_activity, &format!("pdf_render: {spec} @{}dpi", js_number(dpi)));
		let pages = self.headless.render_pdf_pages(&self.path, &wanted, Some(dpi)).await?;
		if pages.is_empty() {
			return Ok(("ERROR: no pages rendered (spec matched nothing?)".to_owned(), Vec::new()));
		}
		let call = self.calls.load(Ordering::SeqCst);
		let mut read = self.read.lock();
		for p in &pages {
			let page = i64::from(p.page);
			read.consulted.insert(page);
			read.read.insert(page);
			read.rendered.insert(page, call);
		}
		let text = format!("Rendered {} page(s) at {} DPI — the images follow below. Read them carefully (equations, diagrams, layout).", pages.len(), js_number(dpi));
		Ok((text, pages.into_iter().map(|p| p.png).collect()))
	}

	/// save_page: the page's Markdown kept for this version of the file, or why not.
	async fn save_page(&self, args: &Json) -> Result<String, String> {
		let Some(keep) = &self.keep else { unreachable!("save_page is offered only with a keeper") };
		let count = self.pdf.pdf_shape(&self.path).await?.page_count;
		let page = args["page"].as_f64().or_else(|| args["page"].as_str()?.trim().parse().ok()).filter(|n| n.fract() == 0.0 && (1.0..=f64::from(count)).contains(n));
		let Some(page) = page.map(|n| n as u32) else { return Ok(format!("ERROR: page must be a whole number from 1 to {count}.")) };
		let rendered = self.read.lock().rendered.get(&i64::from(page)).copied();
		match rendered {
			None => return Ok(format!("ERROR: page {page} was not rendered in this job. Render it with pdf_render and read it first.")),
			Some(call) if call == self.calls.load(Ordering::SeqCst) => {
				return Ok(format!("ERROR: page {page} was rendered in this same reply, so you have not seen it yet. Look at its picture first, then save it in a later reply."));
			}
			Some(_) => {}
		}
		if self.read.lock().saved >= SAVE_CAP {
			return Ok(format!("ERROR: this job already saved {SAVE_CAP} pages, the most one job may save."));
		}
		let markdown = trim(args["markdown"].str_or_empty());
		if let Some(refusal) = page_text_refusal(markdown) {
			return Ok(format!("ERROR: {refusal}"));
		}
		let own = self.pdf.pdf_extract(&self.path, &page.to_string()).await?;
		let own_length = len16(own.split_once('\n').map_or("", |(_, text)| text.split(gs_pdf::WRITTEN_LEAD).next().unwrap_or(text)));
		let length = len16(markdown);
		if own_length > WHOLE_PAGE_FLOOR && (length as f64) < own_length as f64 * WHOLE_PAGE_SHARE {
			return Ok(format!("ERROR: markdown is {length} characters, but the page's own text is {own_length}. Save the whole page, every sentence and formula on it."));
		}
		keep(page, markdown)?;
		{
			let mut read = self.read.lock();
			read.kept.get_or_insert_default().insert(page, markdown.to_owned());
			read.saved += 1;
		}
		report_activity(&self.on_activity, &format!("save_page: {page}"));
		Ok(format!("Saved page {page}. Later readings and search get this text for it."))
	}
}

/// pdf_info's text: the triage readout, with how many answers, notes and drawings were added to a
/// page that has any, and "kept" on each kept page.
async fn pdf_info_text(pdf: &Pdf, path: &Path, kept: Option<&BTreeMap<u32, String>>) -> Result<String, String> {
	let info = pdf.pdf_info(path).await?;
	let mut lines = vec![format!("File: {}", info.path), format!("Pages: {} (mean text length/page: {})", info.page_count, info.mean_text_length)];
	lines.extend(info.pages.iter().map(|p| {
		let written = if p.written_count > 0 { format!(" written={}", p.written_count) } else { String::new() };
		let mark = if kept.is_some_and(|k| k.contains_key(&p.page)) { " kept" } else { "" };
		format!("p{}: len={} img={} math={}{written}{mark}", p.page, p.text_length, p.image_count, to_fixed(p.math_density, 2))
	}));
	Ok(lines.join("\n"))
}

/// pdf_extract's text, kept pages in place of their extracted text.
async fn pdf_extract_text(pdf: &Pdf, path: &Path, pages: &str, kept: Option<&BTreeMap<u32, String>>) -> Result<String, String> {
	let text = pdf.pdf_extract(path, pages).await?;
	Ok(capped_extract(match kept {
		Some(kept) => gs_pdf::with_kept_pages(&text, kept),
		None => text,
	}))
}

/// Extracted text cut at the cap or at the byte ceiling, whichever comes first, with the
/// narrow-the-spec notice.
fn capped_extract(mut text: String) -> String {
	let mut limit = None;
	if len16(&text) > EXTRACT_CAP {
		text = slice16(&text, 0, Some(EXTRACT_CAP as i64));
		limit = Some(format!("{EXTRACT_CAP} chars"));
	}
	if text.len() > TEXT_MAX_BYTES {
		text.truncate(text.floor_char_boundary(TEXT_MAX_BYTES));
		limit = Some(text_byte_limit());
	}
	match limit {
		Some(limit) => format!("{text}\n\n[Output truncated at {limit} — narrow the page spec and extract in smaller batches.]"),
		None => text,
	}
}

/// A render spec's page numbers, at most `RENDER_BATCH_CAP` of them. Pages past the end are
/// skipped by the renderer.
fn render_batch(spec: &str) -> Vec<i64> {
	let cap = RENDER_BATCH_CAP as i64;
	let all = format!("1-{cap}");
	let parts: Vec<&str> = if trim(spec).to_lowercase() == "all" { vec![all.as_str()] } else { spec.split(',').collect() };
	let mut out = BTreeSet::new();
	for part in parts {
		let p = trim(part);
		if p.is_empty() {
			continue;
		}
		if p.contains('-') {
			let mut halves = p.splitn(3, '-');
			let (s, e) = (halves.next().unwrap_or(""), halves.next().unwrap_or(""));
			// `parseInt(x) || d`: NaN and 0 take the default.
			let start = parse_int(s).filter(|&n| n != 0).unwrap_or(1).max(1);
			let end = parse_int(e).filter(|&n| n != 0).unwrap_or(start).min(start + cap - 1);
			let mut page = start;
			while page <= end && out.len() < RENDER_BATCH_CAP {
				out.insert(page);
				page += 1;
			}
		} else if let Some(page) = parse_int(p).filter(|&n| n >= 1)
			&& out.len() < RENDER_BATCH_CAP
		{
			out.insert(page);
		}
	}
	out.into_iter().collect()
}

/// `parseInt(text, 10)` as a whole number: None for NaN and for numbers too big to count pages.
fn parse_int(text: &str) -> Option<i64> {
	let n = ops::parse_int(text);
	(n.abs() < i64::MAX as f64).then_some(n as i64)
}

/// `typeof v === "number" && Number.isFinite(v) ? v : fallback`.
fn num_or(v: &Json, fallback: f64) -> f64 {
	v.as_f64().filter(|n| n.is_finite()).unwrap_or(fallback)
}

/// `String(v ?? fallback)`.
fn arg_text(v: &Json, fallback: &str) -> String {
	match v {
		Json::Null => fallback.to_owned(),
		v => js_string(Some(v)),
	}
}

/// How long the upfront readability check may take before failing cleanly.
const PROBE_TIMEOUT_MS: i64 = 30_000;
const PROBE_TIMED_OUT: &str = "Timed out checking this PDF file. If it is stored in cloud storage, download it first, then try again.";

/// A cheap check that the file can be read; real parsing happens in the tools.
async fn probe_readable(pdf: &Pdf, path: &Path, abort: Option<&Abort>) -> Result<(), String> {
	// Yields first, so the check goes on in the background after the turn that started it (see
	// job_host's run_job).
	tokio::task::yield_now().await;
	let probe = async {
		let check_path = path.to_path_buf();
		let stat = tasks::spawn_blocking("pdf-probe", move || {
			if is_dataless_file(&check_path) {
				return Err(DATALESS_FILE_ERROR.to_owned());
			}
			let meta = std::fs::metadata(&check_path).map_err(|e| node_error_message(&e, "stat", &check_path))?;
			if !meta.is_file() {
				return Err("not a regular file".to_owned());
			}
			if meta.len() == 0 {
				return Err("file is empty".to_owned());
			}
			Ok(())
		});
		stat.await.map_err(|e| format!("The PDF file could not be checked: {e}"))??;
		pdf.pdf_probe(path).await
	};
	guard_probe(PROBE_TIMEOUT_MS, abort, probe).await
}

async fn guard_probe<F>(timeout_ms: i64, abort: Option<&Abort>, probe: F) -> Result<(), String>
where
	F: std::future::Future<Output = Result<(), String>>,
{
	let guarded = async {
		match abort {
			Some(abort) => tokio::select! {
				biased;
				() = abort.aborted() => Err("Operation aborted".to_owned()),
				result = probe => result,
			},
			None => probe.await,
		}
	};
	clock::within(timeout_ms, guarded).await.unwrap_or_else(|| Err(PROBE_TIMED_OUT.to_owned()))
}

#[cfg(test)]
#[path = "pdf_reader_tests.rs"]
mod tests;
