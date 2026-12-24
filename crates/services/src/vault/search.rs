//! `search_vault`: the teacher's only way to read the learner's vault. A query finds notes by
//! their words; a path reads one note whole.

use std::path::{Component, Path};

use gs_base::fsx;
use gs_base::text::composed;
use gs_core::vault::frontmatter::{Doc, Owner};
use gs_core::vault::note_file::name_at;
use gs_core::vault::note_tool::{SEARCH_DEFAULT_LIMIT, SEARCH_MAX_LIMIT, WHOLE_NOTE_CHARS};
use gs_engine::turn::tool_execute::TextSize;
use gs_json::{Json, json};
use gs_search::vault::{VaultOwner, first_chars};

use super::{NO_VAULT, VaultError, rescan, with_reader};
use crate::App;

fn owner_word(owned_by_godspeed: bool) -> &'static str {
	if owned_by_godspeed { "godspeed" } else { "you" }
}

/// `path` as two paths are compared. A Mac and Windows take a folder renamed only in its capital
/// letters for the same one, so its new name is not in the record.
fn folded(path: &str) -> String {
	composed(path).to_lowercase()
}

pub(crate) fn search_vault(app: &App, args: &Json) -> Result<Json, String> {
	let vault = super::setup::setting(app)?.path.ok_or(NO_VAULT)?;
	if let Some(path) = args["path"].as_str().filter(|p| !p.is_empty()) {
		let vault_dir = Path::new(&vault);
		if !vault_dir.is_dir() {
			return Err(VaultError::Missing.message());
		}
		return read_note(vault_dir, path);
	}
	match rescan(app) {
		Ok(_) => {}
		Err(VaultError::NoVault) => return Err(NO_VAULT.to_owned()),
		Err(err) => return Err(err.message()),
	}
	let query = args["query"].as_str().map(str::trim).filter(|q| !q.is_empty()).ok_or("Send a query or a path.")?;
	let limit = args["limit"].as_i64().map_or(SEARCH_DEFAULT_LIMIT, |n| n.clamp(1, SEARCH_MAX_LIMIT as i64) as usize);
	// A space's notes are the ones in its folder, which the learner cannot change by editing a key.
	let folder = match args["space_id"].as_str().filter(|s| !s.is_empty()) {
		Some(id) => {
			app.stores.spaces.get_space(id).ok_or_else(|| crate::spaces::space_actions::no_space_text(id))?;
			Some(app.stores.vault_notes.read()["folders"][id].as_str().map(|f| folded(&format!("{f}/"))).unwrap_or_default())
		}
		None => None,
	};
	with_reader(app, |reader| {
		// Every match is ranked before a space narrows them, or better matches elsewhere hide its notes.
		let hits = reader.search(query, if folder.is_some() { reader.len() } else { limit });
		let notes: Vec<Json> = hits
			.into_iter()
			.filter_map(|hit| {
				let note = reader.note(&hit.path)?;
				if folder.as_deref().is_some_and(|prefix| prefix.is_empty() || !folded(&hit.path).starts_with(prefix)) {
					return None;
				}
				let mut out = json!({ "name": hit.name, "path": hit.path, "owner": owner_word(hit.owner == VaultOwner::Godspeed), "snippet": hit.snippet });
				if let Some(fields) = out.as_obj_mut() {
					if let Some(class) = &note.space {
						fields.insert("class", class.as_str());
					}
					if let Some(confidence) = note.standing.as_deref().filter(|c| !c.is_empty()) {
						fields.insert("confidence", confidence);
					}
				}
				Some(out)
			})
			.take(limit)
			.collect();
		json!({ "notes": notes, "indexed": reader.len() })
	})
	.map_err(|e| e.message())
}

/// `path` names a Markdown file relative to the vault and stays inside it.
pub(super) fn is_note_path(path: &str) -> bool {
	Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) && path.to_lowercase().ends_with(".md")
}

/// What a cut adds to a note's answer.
const CUT_FIELD: &str = r#""cut":true,"#;

/// One note whole, or as much of it as one answer holds.
fn read_note(vault: &Path, path: &str) -> Result<Json, String> {
	if !is_note_path(path) {
		return Err("That path is not a note in the vault. Use a path from a query, relative to the vault.".to_owned());
	}
	let text = fsx::read_text(&vault.join(path)).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "There is no note at that path.".to_owned() } else { format!("The note could not be read: {e}") })?;
	let owned_by_godspeed = matches!(Doc::parse(&text).owner(), Some(Owner::Topic(_)));
	let answer = |shown: &str| {
		let mut out = json!({ "name": name_at(path), "path": path, "owner": owner_word(owned_by_godspeed) });
		if let Some(fields) = out.as_obj_mut() {
			if shown.len() < text.len() {
				fields.insert("cut", true);
			}
			fields.insert("text", shown);
		}
		out
	};
	let mut shown = first_chars(&text, WHOLE_NOTE_CHARS);
	// A note in Chinese or Japanese is over the answer's bytes long before that many characters.
	let over = TextSize::of(&gs_json::stringify(&answer(&shown))).less(TextSize::ANSWER);
	let over = over.chars.max(over.bytes);
	if over > 0 {
		shown.truncate(shown.floor_char_boundary(shown.len().saturating_sub(over + CUT_FIELD.len())));
	}
	Ok(answer(&shown))
}

#[cfg(test)]
mod tests {
	use super::super::test_support::Fixture;
	use super::*;

	#[test]
	fn a_query_finds_notes_and_says_whose_they_are() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Pigeonhole.md", "Pigeonhole principle, my words.\n");
		super::super::write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range, pigeonhole style." }))).unwrap();
		let found = search_vault(&fx.app, &json!({ "query": "pigeonhole" })).unwrap();
		assert_eq!(found["indexed"].as_i64(), Some(2));
		let owner = |name: &str| found["notes"].items().iter().find(|n| n["name"].as_str() == Some(name)).map(|n| n["owner"].as_str().unwrap().to_owned());
		assert_eq!((owner("Pigeonhole").as_deref(), owner("Binary search").as_deref()), (Some("you"), Some("godspeed")));
		fx.write("Mine/Claims.md", "---\nclass: CSE 21\n---\nPigeonhole, claiming the class.\n");
		let only = search_vault(&fx.app, &json!({ "query": "pigeonhole", "space_id": fx.space_id })).unwrap();
		assert_eq!(only["notes"].items().len(), 1, "only the notes in that space's folder, whatever their class key says");
		assert_eq!(only["notes"][0]["name"].as_str(), Some("Binary search"));
		assert_eq!(search_vault(&fx.app, &json!({ "query": "pigeonhole", "space_id": "space_nope" })).unwrap_err(), crate::spaces::space_actions::no_space_text("space_nope"));
		assert_eq!(search_vault(&fx.app, &json!({ "query": "pigeonhole", "limit": 1 })).unwrap()["notes"].items().len(), 1);
	}

	#[cfg(any(target_os = "macos", windows))]
	#[test]
	fn a_spaces_notes_are_found_after_its_folder_is_renamed_only_in_capital_letters() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		super::super::write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range, pigeonhole style." }))).unwrap();
		std::fs::rename(fx.vault.join("CSE 21"), fx.vault.join("Cse 21")).unwrap();
		super::super::minute_check(&fx.app);
		let found = search_vault(&fx.app, &json!({ "query": "pigeonhole", "space_id": fx.space_id })).unwrap();
		assert_eq!(found["notes"][0]["path"].as_str(), Some("Cse 21/Binary search.md"));
	}

	#[test]
	fn a_spaces_note_is_found_behind_many_better_matches_elsewhere() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		for n in 0..150 {
			fx.write(&format!("Mine/{n}.md"), "pigeonhole pigeonhole pigeonhole\n");
		}
		let text = format!("Halve the range, pigeonhole style. {}", "Compare the middle value and drop one side. ".repeat(20));
		super::super::write_vault_note(&fx.app, &fx.request("t1", json!({ "text": text }))).unwrap();
		let found = search_vault(&fx.app, &json!({ "query": "pigeonhole", "space_id": fx.space_id })).unwrap();
		assert_eq!(found["notes"].items().len(), 1);
		assert_eq!(found["notes"][0]["name"].as_str(), Some("Binary search"));
	}

	#[test]
	fn a_path_reads_the_whole_note_and_stays_inside_the_vault() {
		let fx = Fixture::new(&[]);
		fx.write("Mine/Long.md", &"x".repeat(WHOLE_NOTE_CHARS + 5));
		fx.write("Mine/Short.md", "short");
		let long = search_vault(&fx.app, &json!({ "path": "Mine/Long.md" })).unwrap();
		assert_eq!((long["text"].as_str().unwrap().len(), long["cut"].as_bool()), (WHOLE_NOTE_CHARS, Some(true)));
		let short = search_vault(&fx.app, &json!({ "path": "Mine/Short.md" })).unwrap();
		assert_eq!((short["text"].as_str(), short["owner"].as_str(), short.get("cut")), (Some("short"), Some("you"), None));
		for path in ["../outside.md", "/etc/passwd.md", "Mine/../../x.md", "Mine/Short.txt"] {
			assert!(search_vault(&fx.app, &json!({ "path": path })).unwrap_err().contains("not a note in the vault"), "{path}");
		}
		assert_eq!(search_vault(&fx.app, &json!({ "path": "Mine/Nope.md" })).unwrap_err(), "There is no note at that path.");
	}

	#[test]
	fn a_long_note_in_japanese_is_cut_to_what_one_answer_holds_and_says_so() {
		let fx = Fixture::new(&[]);
		// Most are a few bytes under or over what fits, less than what saying "cut" takes.
		for times in (4_915..4_945).chain([6_600]) {
			let words = "\u{5B66}\u{3076}\n".repeat(times);
			fx.write("Mine/Long.md", &words);
			let note = search_vault(&fx.app, &json!({ "path": "Mine/Long.md" })).unwrap();
			let answer = gs_json::stringify(&note);
			assert!(TextSize::of(&answer).fits(TextSize::ANSWER), "{times}: {:?}", TextSize::of(&answer));
			assert!(answer.len() > 37_500, "{times}: only {} bytes are shown", answer.len());
			let shown = note["text"].str_or_empty();
			assert!(words.starts_with(shown));
			assert_eq!(answer.contains(r#""cut":true,"text":"#), shown.len() < words.len(), "{times}: the cut is said ahead of the words");
		}
	}

	#[test]
	fn path_read_skips_full_vault_rescan_and_reports_missing_vault() {
		let fx = Fixture::new(&[]);
		fx.write("Mine/Direct.md", "direct read");
		super::super::clear_reader(&fx.app);
		assert!(fx.app.vault.reader.lock().snapshot.is_none());
		let note = search_vault(&fx.app, &json!({ "path": "Mine/Direct.md" })).unwrap();
		assert_eq!(note["text"].as_str(), Some("direct read"));
		assert!(fx.app.vault.reader.lock().snapshot.is_none(), "reading one path must not open or walk the whole vault");
		std::fs::remove_dir_all(&fx.vault).unwrap();
		assert_eq!(search_vault(&fx.app, &json!({ "path": "Mine/Direct.md" })).unwrap_err(), VaultError::Missing.message());
	}

	#[test]
	fn no_vault_and_no_question_are_refused() {
		let root = crate::app::test_support::scratch_dir("vault-search-none");
		let app = crate::app::test_support::test_app(&root);
		assert_eq!(search_vault(&app, &json!({ "query": "x" })).unwrap_err(), NO_VAULT);
		let fx = Fixture::new(&[]);
		assert!(search_vault(&fx.app, &json!({})).is_err());
	}
}
