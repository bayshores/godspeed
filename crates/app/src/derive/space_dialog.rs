//! Pure rules for the Edit space dialog and SpaceCheck corner cards: changed-field diffing,
//! name validation, rule normalization, icon lookup, saved-rule timestamps, and upkeep check
//! lines/undo wording. Also the line the terminal and the Move dialog say while every space is
//! closed.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_core::contracts::space::{Replies, SIGNATURE_MAX, clean_signature, is_space_icon};
use gs_core::spaces::work_weight::WeightTier;
use gs_json::{Json, Obj, json};

use super::progress::join_and;

/// The three signature kinds a space supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignatureKind {
	Math,
	Code,
	Text,
}

impl SignatureKind {
	pub(crate) const ALL: [SignatureKind; 3] = [SignatureKind::Math, SignatureKind::Code, SignatureKind::Text];

	pub(crate) fn as_str(self) -> &'static str {
		match self {
			SignatureKind::Math => "math",
			SignatureKind::Code => "code",
			SignatureKind::Text => "text",
		}
	}

	pub(crate) fn parse(raw: &str) -> Self {
		match raw {
			"code" => SignatureKind::Code,
			"text" => SignatureKind::Text,
			_ => SignatureKind::Math,
		}
	}

	pub(crate) fn index(self) -> usize {
		match self {
			SignatureKind::Math => 0,
			SignatureKind::Code => 1,
			SignatureKind::Text => 2,
		}
	}

	pub(crate) fn from_index(idx: usize) -> Self {
		match idx {
			1 => SignatureKind::Code,
			2 => SignatureKind::Text,
			_ => SignatureKind::Math,
		}
	}

	pub(crate) fn label(self) -> &'static str {
		match self {
			SignatureKind::Math => "Math",
			SignatureKind::Code => "Code",
			SignatureKind::Text => "Text",
		}
	}

	pub(crate) fn placeholder(self) -> &'static str {
		match self {
			SignatureKind::Math => r"LaTeX, for example \binom{n}{k} = \frac{n!}{k!(n-k)!}",
			SignatureKind::Code => "For example int *p = &x;",
			SignatureKind::Text => "For example a line from a source, a date",
		}
	}
}

/// One-line signature draft stored on a space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceSignatureDraft {
	pub(crate) kind: SignatureKind,
	pub(crate) value: String,
}

impl SpaceSignatureDraft {
	pub(crate) fn to_json(&self) -> Json {
		json!({ "kind": self.kind.as_str(), "value": self.value.as_str() })
	}
}

/// Editable fields of a space, compared against the initial seeded snapshot on save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceFields {
	pub(crate) name: String,
	pub(crate) description: String,
	pub(crate) signature: Option<SpaceSignatureDraft>,
	pub(crate) icon: Option<String>,
	pub(crate) rules: Vec<String>,
	pub(crate) replies: Replies,
}

impl SpaceFields {
	/// Reads editable fields from a full space record JSON.
	pub(crate) fn from_record(record: &Json) -> Self {
		let name = record["name"].str_or_empty().to_owned();
		let description = record["description"].str_or_empty().to_owned();
		let signature = record["signature"].as_obj().and_then(|obj| {
			let value = obj.get("value")?.as_str()?.trim();
			if value.is_empty() {
				return None;
			}
			let kind = obj.get("kind").and_then(Json::as_str).map_or(SignatureKind::Math, SignatureKind::parse);
			Some(SpaceSignatureDraft { kind, value: value.to_owned() })
		});
		let icon = is_space_icon(&record["icon"]).then(|| record["icon"].str_or_empty().to_owned());
		let rules = record["rules"].items().iter().filter_map(|r| r.as_str().map(str::to_owned)).collect();
		Self { name, description, signature, icon, rules, replies: Replies::of(record) }
	}

	/// The fields as `from_record` reads them back.
	pub(crate) fn to_record(&self) -> Json {
		json!({
			"name": self.name,
			"description": self.description,
			"signature": self.signature.as_ref().map(SpaceSignatureDraft::to_json),
			"icon": self.icon,
			"rules": self.rules,
			"replies": self.replies.as_str(),
		})
	}
}

/// What the terminal and the Move dialog say while every space is closed.
pub(crate) const ALL_CLOSED: &str = "Every space is closed.";
/// The word that reopens a closed space, in the Menu and under an empty space's Ask box.
pub(crate) const REOPEN: &str = "Reopen";

/// Validates a space's name before creating or saving.
pub(crate) fn validate_space_name(name: &str) -> Result<(), &'static str> {
	if name.trim().is_empty() { Err("A space needs a name.") } else { Ok(()) }
}

/// Validates an optional signature draft against `SIGNATURE_MAX` using `gs_core::clean_signature`.
pub(crate) fn validate_signature(sig: Option<&SpaceSignatureDraft>) -> Result<Option<Json>, String> {
	let Some(sig) = sig else { return Ok(None) };
	if sig.value.trim().is_empty() {
		return Ok(None);
	}
	clean_signature(&sig.to_json())
		.map(Some)
		.ok_or_else(|| format!("A signature is one line of at most {SIGNATURE_MAX} characters."))
}

/// Builds a minimal JSON patch holding only the fields of `now` that differ from `seed`, so an
/// agent's concurrent change to another field is never overwritten. Rules go as the ones added and
/// the ones removed, since the teacher may save one of its own while the dialog is open.
pub(crate) fn changed_fields(seed: &SpaceFields, now: &SpaceFields) -> Obj {
	let mut patch = Obj::new();
	if now.name != seed.name {
		patch.insert("name", now.name.as_str());
	}
	if now.description != seed.description {
		patch.insert("description", now.description.as_str());
	}
	if now.signature != seed.signature {
		match &now.signature {
			Some(sig) if !sig.value.trim().is_empty() => {
				if let Some(cleaned) = clean_signature(&sig.to_json()) {
					patch.insert("signature", cleaned);
				} else {
					patch.insert("signature", sig.to_json());
				}
			}
			_ => {
				patch.insert("signature", Json::Null);
			}
		}
	}
	if now.icon != seed.icon
		&& let Some(icon) = &now.icon
	{
		patch.insert("icon", icon.as_str());
	}
	let only_in = |list: &[String], other: &[String]| -> Vec<String> { list.iter().filter(|rule| !other.contains(rule)).cloned().collect() };
	for (key, rules) in [("addRules", only_in(&now.rules, &seed.rules)), ("removeRules", only_in(&seed.rules, &now.rules))] {
		if !rules.is_empty() {
			patch.insert(key, rules);
		}
	}
	if now.replies != seed.replies {
		patch.insert("replies", now.replies.as_str());
	}
	patch
}

pub(crate) fn has_unsaved_edit(seed: &SpaceFields, now: &SpaceFields) -> bool {
	!changed_fields(seed, now).is_empty()
}

/// Appends the clean line `rule` to `rules` if it says something and is unique.
pub(crate) fn add_rule(rules: &mut Vec<String>, rule: String) -> bool {
	if rule.is_empty() || rules.iter().any(|existing| existing == &rule) {
		return false;
	}
	rules.push(rule);
	true
}

/// Extracts `{ rule_text -> iso_timestamp }` for agent-saved rules belonging to `space_id`.
pub(crate) fn saved_rule_times(marks: &[Json], space_id: &str) -> HashMap<String, String> {
	let mut out = HashMap::new();
	for mark in marks {
		if mark["where"]["spaceId"].as_str() == Some(space_id)
			&& let (Some(text), Some(at)) = (mark["text"].as_str(), mark["at"].as_str())
			&& !text.is_empty()
		{
			out.insert(text.to_owned(), at.to_owned());
		}
	}
	out
}

/// Most lines a SpaceCheck corner card shows before counting the rest.
const MAX_CHECK_LINES: usize = 3;

/// One background upkeep check event emitted on `EventKind::SpaceChecked`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceCheckCard {
	pub(crate) run: SharedString,
	pub(crate) space_id: SharedString,
	pub(crate) lines: Vec<SharedString>,
	pub(crate) said: Option<SharedString>,
}

impl SpaceCheckCard {
	pub(crate) fn from_event(payload: &Json) -> Option<Self> {
		let run = payload["run"].as_str().filter(|s| !s.is_empty())?;
		let space_id = payload["spaceId"].as_str().filter(|s| !s.is_empty())?;
		let lines: Vec<SharedString> = payload["lines"]
			.items()
			.iter()
			.filter_map(|line| line.as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned())))
			.collect();
		let said = payload["said"].as_str().filter(|s| !s.trim().is_empty()).map(|s| SharedString::from(s.to_owned()));
		Some(Self { run: SharedString::from(run.to_owned()), space_id: SharedString::from(space_id.to_owned()), lines, said })
	}
}

/// A space check the services propose and the learner has not run or skipped yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceCheckOffer {
	pub(crate) space_id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) tier: WeightTier,
	/// How much the check reads, as the services word it ("2 items, ~3k tokens").
	pub(crate) scope: SharedString,
	pub(crate) reasons: Vec<SharedString>,
}

/// The space checks in the services' list of proposals, in its order.
pub(crate) fn check_offers(listed: &Json) -> Vec<SpaceCheckOffer> {
	let text = |value: &Json| value.as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	listed["proposals"]
		.items()
		.iter()
		.filter(|proposal| proposal["kind"].as_str() == Some("space-check"))
		.filter_map(|proposal| {
			Some(SpaceCheckOffer {
				space_id: text(&proposal["spaceId"])?,
				title: text(&proposal["title"])?,
				tier: proposal["weight"]["tier"].as_str().and_then(WeightTier::parse)?,
				scope: text(&proposal["weight"]["label"]).unwrap_or_default(),
				reasons: proposal["reasons"].items().iter().filter_map(text).collect(),
			})
		})
		.collect()
}

/// A second check in the same space replaces the earlier card for that space.
pub(crate) fn add_check(checks: &mut Vec<SpaceCheckCard>, next: SpaceCheckCard) {
	checks.retain(|c| c.space_id != next.space_id);
	checks.push(next);
}

/// Lines shown on the check card and how many more were left out.
pub(crate) fn card_lines(lines: &[SharedString]) -> (&[SharedString], usize) {
	let shown = lines.len().min(MAX_CHECK_LINES);
	(&lines[..shown], lines.len().saturating_sub(shown))
}

/// Wording shown once `undo_check` answers: title and optional sentence about items left alone.
pub(crate) fn undone_words(answer: &Json) -> (SharedString, Option<SharedString>) {
	let undone = answer["undone"].as_f64().unwrap_or(0.) > 0.;
	let mut seen = HashSet::new();
	let mut kept: Vec<SharedString> = Vec::new();
	for key in ["changedSince", "inUse"] {
		for item in answer[key].items() {
			if let Some(name) = item.as_str().filter(|s| !s.is_empty())
				&& seen.insert(name.to_owned())
			{
				kept.push(SharedString::from(name.to_owned()));
			}
		}
	}
	let title = SharedString::from(if undone { "Undone" } else { "Nothing was undone" });
	let left = (!kept.is_empty()).then(|| {
		let pronoun = if kept.len() == 1 { "it is" } else { "they are" };
		SharedString::from(format!("Left {} as {pronoun}.", join_and(&kept)))
	});
	(title, left)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn sample_fields() -> SpaceFields {
		SpaceFields {
			name: "Probability".to_owned(),
			description: "Undergrad course".to_owned(),
			signature: Some(SpaceSignatureDraft { kind: SignatureKind::Math, value: "P(A|B)".to_owned() }),
			icon: Some("sigma".to_owned()),
			rules: vec!["Show steps".to_owned()],
			replies: Replies::Short,
		}
	}

	#[test]
	fn check_offers_are_the_space_checks_of_the_proposals() {
		let listed = json!({ "proposals": [
			{ "id": "files:spc_a", "kind": "files", "spaceId": "spc_a", "title": "1 new file in Algebra", "weight": { "tier": "light", "label": "1 file" }, "files": [] },
			{ "id": "check:spc_a", "kind": "space-check", "spaceId": "spc_a", "title": "Check Algebra", "reasons": ["Quiz 2 has no linked study files yet"], "weight": { "tier": "medium", "label": "1 item, ~7k tokens" }, "askPrompt": "Update Algebra" },
			{ "id": "check:spc_b", "kind": "space-check", "spaceId": "spc_b", "title": "Check Git", "reasons": [], "weight": { "tier": "huge" } },
		] });
		assert_eq!(
			check_offers(&listed),
			[SpaceCheckOffer { space_id: "spc_a".into(), title: "Check Algebra".into(), tier: WeightTier::Medium, scope: "1 item, ~7k tokens".into(), reasons: vec!["Quiz 2 has no linked study files yet".into()] }]
		);
	}

	#[test]
	fn changed_fields_sends_only_modified_keys_and_nulls_cleared_signature() {
		let seed = sample_fields();
		assert!(changed_fields(&seed, &seed).is_empty());
		assert!(!has_unsaved_edit(&seed, &seed));

		let mut edited = seed.clone();
		edited.name = "Probability II".to_owned();
		edited.signature = None;
		let patch = changed_fields(&seed, &edited);
		assert_eq!(patch.len(), 2);
		assert_eq!(patch.get("name").and_then(Json::as_str), Some("Probability II"));
		assert_eq!(patch.get("signature"), Some(&Json::Null));
		assert!(has_unsaved_edit(&seed, &edited));

		let ruled = SpaceFields { rules: vec!["Use examples".to_owned()], ..seed.clone() };
		assert_eq!(
			gs_json::stringify(&Json::Obj(changed_fields(&seed, &ruled))),
			r#"{"addRules":["Use examples"],"removeRules":["Show steps"]}"#,
			"the whole list would write over a rule the teacher saved meanwhile"
		);

		let all = SpaceFields { description: "Dice and cards".to_owned(), icon: Some("atom".to_owned()), replies: Replies::Longer, ..ruled };
		for fields in [&seed, &edited, &all] {
			assert_eq!(&SpaceFields::from_record(&fields.to_record()), fields, "an edit kept unsaved came back different");
		}

		let longer = SpaceFields { replies: Replies::Longer, ..seed.clone() };
		assert_eq!(gs_json::stringify(&Json::Obj(changed_fields(&seed, &longer))), r#"{"replies":"longer"}"#, "a reply length change sends only that field");
		assert_eq!(SpaceFields::from_record(&json!({ "name": "Spanish", "replies": "longer" })).replies, Replies::Longer);
		assert_eq!(SpaceFields::from_record(&json!({ "name": "Spanish" })).replies, Replies::Short, "a space without the field reads as Short");
	}

	#[test]
	fn validation_rules_and_saved_times_work_as_expected() {
		assert!(validate_space_name("   ").is_err());
		assert!(validate_space_name("Math").is_ok());
		assert!(validate_signature(Some(&SpaceSignatureDraft { kind: SignatureKind::Text, value: "a".repeat(SIGNATURE_MAX + 1) })).is_err());

		let mut rules = vec!["Show steps".to_owned()];
		assert!(!add_rule(&mut rules, "Show steps".to_owned()));
		assert!(add_rule(&mut rules, "Use examples".to_owned()));
		assert_eq!(rules, vec!["Show steps", "Use examples"]);

		let marks = vec![
			json!({ "where": { "spaceId": "spc_a" }, "text": "Show steps", "at": "2026-11-20T12:00:00Z" }),
			json!({ "where": { "spaceId": "spc_b" }, "text": "Other", "at": "2026-11-20T12:00:00Z" }),
		];
		let times = saved_rule_times(&marks, "spc_a");
		assert_eq!(times.get("Show steps").map(String::as_str), Some("2026-11-20T12:00:00Z"));
		assert!(!times.contains_key("Other"));
	}

	#[test]
	fn space_check_helpers_match_space_notice_model() {
		let mut checks = Vec::new();
		add_check(&mut checks, SpaceCheckCard { run: "r1".into(), space_id: "spc_1".into(), lines: vec!["Added Quiz 5".into()], said: None });
		add_check(
			&mut checks,
			SpaceCheckCard {
				run: "r2".into(),
				space_id: "spc_1".into(),
				lines: vec!["A".into(), "B".into(), "C".into(), "D".into()],
				said: Some("Updated dates".into()),
			},
		);
		assert_eq!(checks.len(), 1);
		assert_eq!(checks[0].run.as_ref(), "r2");
		let (shown, more) = card_lines(&checks[0].lines);
		assert_eq!((shown.len(), more), (3, 1));

		let (title, left) = undone_words(&json!({ "undone": 1, "changedSince": ["Midterm 2"], "inUse": ["Quiz 4", "Midterm 2"] }));
		assert_eq!(title.as_ref(), "Undone");
		assert_eq!(left.as_deref(), Some("Left Midterm 2 and Quiz 4 as they are."));
		let (title2, left2) = undone_words(&json!({ "undone": 0, "changedSince": ["Midterm 2"] }));
		assert_eq!(title2.as_ref(), "Nothing was undone");
		assert_eq!(left2.as_deref(), Some("Left Midterm 2 as it is."));
	}
}
