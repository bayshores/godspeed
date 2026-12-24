//! Typed approval cards (`permission` and `plan`) parsed from `gs_services::turns::turn_work::lesson_work`.
//! Reuses `gs_core::spaces::work_weight::WeightTier` so tier names stay owned by the server crate.

use gpui_kit::SharedString;
use gs_core::spaces::work_weight::WeightTier;
use gs_json::Json;

use super::JsonExt as _;

/// What a permission approval card is about, matching `APPROVAL_SUBJECTS` in `gs_core`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApprovalSubjectKind {
	Command,
	File,
	Site,
	Search,
	Tool,
	Words,
}

impl ApprovalSubjectKind {
	fn parse(raw: &str) -> Self {
		match raw {
			"command" => Self::Command,
			"file" => Self::File,
			"site" => Self::Site,
			"search" => Self::Search,
			"tool" => Self::Tool,
			_ => Self::Words,
		}
	}
}

/// The subject displayed under a permission approval sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ApprovalSubject {
	pub(crate) kind: ApprovalSubjectKind,
	pub(crate) text: SharedString,
}

/// One checkable step inside an interactive Plan Card proposed by `propose_plan`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlanApprovalItem {
	pub(crate) id: SharedString,
	pub(crate) label: SharedString,
	pub(crate) detail: Option<SharedString>,
}

/// The two desk approval card forms matching `APPROVAL_KINDS` (`permission` and `plan`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ApprovalKind {
	Permission {
		subject: Option<ApprovalSubject>,
	},
	Plan {
		title: SharedString,
		summary: Option<SharedString>,
		weight_tier: WeightTier,
		weight_label: Option<SharedString>,
		items: Vec<PlanApprovalItem>,
	},
}

/// A waiting permission question or interactive Plan Card on the lesson desk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ApprovalItem {
	pub(crate) id: SharedString,
	pub(crate) text: SharedString,
	pub(crate) kind: ApprovalKind,
	/// A background job asks, so the reply goes on meanwhile.
	pub(crate) from_job: bool,
}

impl ApprovalItem {
	/// The permission subject text, or empty for plan cards and subject-less permissions.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn subject_text(&self) -> &str {
		match &self.kind {
			ApprovalKind::Permission { subject: Some(subject) } => subject.text.as_ref(),
			_ => "",
		}
	}
}

/// Parses one entry from `lesson_work()["approvals"]` into a typed `ApprovalItem`.
pub(crate) fn parse_approval(item: &Json) -> Option<ApprovalItem> {
	let id = item["id"].opt_shared()?;
	let text = item["text"].shared();
	let kind = match item["kind"].as_str() {
		Some("plan") => {
			let title = item["title"].as_str().filter(|t| !t.trim().is_empty()).map_or_else(|| text.clone(), |t| SharedString::from(t.to_owned()));
			let summary = item["summary"].trimmed_shared();
			let weight_tier = item["weight"]["tier"].as_str().and_then(WeightTier::parse).unwrap_or(WeightTier::Medium);
			let weight_label = item["weight"]["label"].trimmed_shared();
			let items = item["items"]
				.items()
				.iter()
				.filter_map(|step| Some(PlanApprovalItem { id: step["id"].trimmed_shared()?, label: step["label"].trimmed_shared()?, detail: step["detail"].trimmed_shared() }))
				.collect();
			ApprovalKind::Plan { title, summary, weight_tier, weight_label, items }
		}
		_ => {
			let subject = if let Some(words) = item["subject"]["text"].opt_shared() {
				Some(ApprovalSubject { kind: ApprovalSubjectKind::parse(item["subject"]["kind"].str_or_empty()), text: words })
			} else {
				item["subject"].opt_shared().map(|text| ApprovalSubject { kind: ApprovalSubjectKind::Words, text })
			};
			ApprovalKind::Permission { subject }
		}
	};
	Some(ApprovalItem { id, text, kind, from_job: item["job"].as_bool() == Some(true) })
}

#[cfg(test)]
mod tests {
	use gs_core::session::approval_card::approval_card;
	use gs_json::json;

	use super::*;

	#[test]
	fn parse_approval_reads_real_permission_and_plan_cards_from_gs_core() {
		let mut perm = approval_card(&json!({ "kind": "tool", "name": "Bash", "input": { "command": "ls notes" } }), "Claude");
		perm.as_obj_mut().unwrap().insert("id", "ap_1");
		let parsed_perm = parse_approval(&perm).expect("permission approval");
		assert!(!parsed_perm.from_job);
		perm.as_obj_mut().unwrap().insert("job", true);
		assert!(parse_approval(&perm).expect("a job's approval").from_job);
		assert_eq!(parsed_perm.id.as_ref(), "ap_1");
		assert_eq!(parsed_perm.text.as_ref(), "Claude wants to run this command.");
		assert_eq!(
			parsed_perm.kind,
			ApprovalKind::Permission {
				subject: Some(ApprovalSubject { kind: ApprovalSubjectKind::Command, text: SharedString::from("ls notes") }),
			}
		);

		let mut plan = approval_card(
			&json!({
				"kind": "plan",
				"title": "Update CSE 21",
				"summary": "Check the syllabus and add new homework deadlines.",
				"weight": "heavy",
				"scope": "3 files, ~28k tokens",
				"items": [
					{ "id": "hw7", "label": "Add HW 7", "detail": "Due Friday" },
					{ "id": "syl", "label": "Link Syllabus.pdf" }
				]
			}),
			"Claude",
		);
		plan.as_obj_mut().unwrap().insert("id", "plan_1");
		let parsed_plan = parse_approval(&plan).expect("plan approval");
		assert_eq!(parsed_plan.id.as_ref(), "plan_1");
		assert_eq!(
			parsed_plan.kind,
			ApprovalKind::Plan {
				title: SharedString::from("Update CSE 21"),
				summary: Some(SharedString::from("Check the syllabus and add new homework deadlines.")),
				weight_tier: WeightTier::Heavy,
				weight_label: Some(SharedString::from("3 files, ~28k tokens")),
				items: vec![
					PlanApprovalItem { id: SharedString::from("hw7"), label: SharedString::from("Add HW 7"), detail: Some(SharedString::from("Due Friday")) },
					PlanApprovalItem { id: SharedString::from("syl"), label: SharedString::from("Link Syllabus.pdf"), detail: None },
				],
			}
		);
	}
}
