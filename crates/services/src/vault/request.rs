//! A `write_vault_note` request, read from what the teacher sent and checked against the limits.

use gs_core::vault::mistakes::MAX_KINDS;
use gs_core::vault::note_tool::{LINKS_MAX, MISTAKE_KIND_MAX, MISTAKE_TEXT_MAX, RECALL_MAX, TEXT_MAX, TITLE_MAX};
use gs_json::Json;

use crate::spaces::space_actions::MISSING_SPACE_ID;

pub(super) struct Request {
	pub space_id: String,
	pub topic_id: String,
	pub title: Option<String>,
	pub text: Option<String>,
	pub recall: Option<String>,
	pub mistakes: Vec<(String, String)>,
	/// The ids the notes block gave the mistakes, so a later block leaves them out.
	pub mistake_ids: Vec<String>,
	pub source: Option<String>,
	pub links: Vec<String>,
	pub covered_by: Option<String>,
	/// The learner asked for this note, so a note they removed is written again.
	pub asked: bool,
	/// Typed at a lesson end; the tools cannot send it.
	pub words: Option<String>,
}

fn limited(args: &Json, key: &str, max: usize) -> Result<Option<String>, String> {
	match args[key].as_str().map(str::trim).filter(|s| !s.is_empty()) {
		Some(s) if s.chars().count() > max => Err(format!("{key} is at most {max} characters.")),
		Some(s) => Ok(Some(s.to_owned())),
		None => Ok(None),
	}
}

fn required(args: &Json, key: &str) -> Result<String, String> {
	args[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(|| format!("{key} is needed."))
}

impl Request {
	pub fn parse(args: &Json) -> Result<Request, String> {
		let mistakes = args["mistakes"].items().iter().map(|m| Ok((limited(m, "kind", MISTAKE_KIND_MAX)?.ok_or("Each mistake needs a kind.")?, limited(m, "text", MISTAKE_TEXT_MAX)?.ok_or("Each mistake needs text.")?))).collect::<Result<Vec<_>, String>>()?;
		if mistakes.len() > MAX_KINDS {
			return Err(format!("Send at most {MAX_KINDS} mistakes."));
		}
		let mistake_ids = args["mistakes"].items().iter().filter_map(|m| m["id"].as_str().filter(|id| !id.is_empty()).map(str::to_owned)).collect();
		let links: Vec<String> = args["links"].items().iter().filter_map(|l| l.as_str().map(str::to_owned)).collect();
		if links.len() > LINKS_MAX {
			return Err(format!("Link at most {LINKS_MAX} notes."));
		}
		let request = Request {
			space_id: args["space_id"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(|| MISSING_SPACE_ID.to_owned())?,
			topic_id: required(args, "topic_id")?,
			title: limited(args, "title", TITLE_MAX)?,
			text: limited(args, "text", TEXT_MAX)?,
			recall: limited(args, "recall", RECALL_MAX)?,
			mistakes,
			mistake_ids,
			source: args["source"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
			links,
			covered_by: args["covered_by"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
			asked: args["asked"].truthy(),
			words: None,
		};
		if request.covered_by.is_some() && request.has_content() {
			return Err("Send nothing else with covered_by.".to_owned());
		}
		Ok(request)
	}

	fn has_content(&self) -> bool {
		self.title.is_some() || self.text.is_some() || self.recall.is_some() || !self.mistakes.is_empty() || self.source.is_some() || !self.links.is_empty()
	}

	/// It is more than a key refresh, which has nothing to lose and comes again the next day.
	pub fn worth_keeping(&self) -> bool {
		self.has_content() || self.covered_by.is_some() || self.asked
	}
}
