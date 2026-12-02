//! What the teacher can be asked on the Ask page: up to four contextual "Try asking" starter chips
//! and the full four-group idea list, from `starter-model.ts` without "Teach me a new topic" (Home's
//! study box starts a new topic). Pure.

use gpui_kit::SharedString;
use gs_base::locale;
use gs_core::spaces::space_gaps::Gap;

use crate::derive::gap_card::update_line;
use crate::derive::progress::PATH_LINE;
use crate::records::deadlines::Deadline;
use crate::records::spaces::Space;

const STUDY: &str = "What should I study?";
const DUE: &str = "What's due?";
const FIND: &str = "Find something in my files";
const SET_UP: &str = "Set up a space from my files";
const UPDATE_ALL: &str = "Update my spaces";
const ADD_DEADLINE: &str = "Add a deadline";
const NOTE: &str = "Note this";

/// Summary of the active space needed by the starter rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveSpaceFact {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) files: usize,
}

/// What the starter lists are derived from, all already loaded in `Feed`.
#[derive(Clone, Debug, Default)]
pub(crate) struct IdeaFacts {
	pub(crate) space: Option<ActiveSpaceFact>,
	pub(crate) spaces: usize,
	pub(crate) gaps: Vec<(SharedString, SharedString)>,
	pub(crate) deadlines: Vec<Deadline>,
	pub(crate) notes_folder: bool,
}

impl IdeaFacts {
	/// Builds `IdeaFacts` from open spaces, active space id/file count, deadlines, gaps, and notes setting.
	pub(crate) fn from_feed(spaces: &[Space], active_space: Option<&SharedString>, active_files: usize, deadlines: &[Deadline], gaps: &[Gap], notes_folder: bool) -> IdeaFacts {
		let open: Vec<&Space> = spaces.iter().filter(|space| !space.closed).collect();
		let space = active_space
			.and_then(|id| open.iter().find(|space| &space.id == id))
			.map(|space| ActiveSpaceFact { id: space.id.clone(), name: space.name.clone(), files: active_files });
		let gap_spaces: Vec<(SharedString, SharedString)> = gaps
			.iter()
			.filter_map(|gap| {
				let matched = open.iter().find(|s| s.id == gap.space_id)?;
				Some((matched.id.clone(), matched.name.clone()))
			})
			.collect();
		IdeaFacts {
			space,
			spaces: open.len(),
			gaps: gap_spaces,
			deadlines: deadlines.to_vec(),
			notes_folder,
		}
	}
}

/// One idea row. When `needs` is `Some`, the row explains what is missing and cannot be sent yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Idea {
	pub(crate) line: SharedString,
	pub(crate) needs: Option<SharedString>,
}

/// One named section in the full idea list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IdeaGroup {
	pub(crate) name: SharedString,
	pub(crate) ideas: Vec<Idea>,
}

fn knows(space: &str) -> String {
	format!("What do I know in {space}?")
}

fn can(line: impl Into<SharedString>) -> Idea {
	Idea { line: line.into(), needs: None }
}

fn needs(line: &'static str, why: &'static str) -> Idea {
	Idea { line: SharedString::from(line), needs: Some(SharedString::from(why)) }
}

fn with_named(name: Option<&str>, make: impl FnOnce(&str) -> String, without: &'static str, why: &'static str) -> Idea {
	match name {
		Some(name) => can(make(name)),
		None => needs(without, why),
	}
}

/// Active space's open deadlines (or all spaces' when none is active), soonest first.
fn near(facts: &IdeaFacts) -> Vec<&Deadline> {
	let mut list: Vec<&Deadline> = facts
		.deadlines
		.iter()
		.filter(|deadline| facts.space.as_ref().is_none_or(|space| deadline.space_id == space.id))
		.collect();
	list.sort_by(|a, b| a.due_ms.unwrap_or(i64::MAX).cmp(&b.due_ms.unwrap_or(i64::MAX)).then_with(|| locale::compare(&a.name, &b.name)));
	list
}

/// One "Try asking" line and the id of the space it is about; None for one about every space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Starter {
	pub(crate) line: SharedString,
	pub(crate) space: Option<SharedString>,
}

fn starter(line: impl Into<SharedString>, space: Option<&SharedString>) -> Starter {
	Starter { line: line.into(), space: space.cloned() }
}

fn update_starter(facts: &IdeaFacts) -> Option<Starter> {
	match facts.gaps.as_slice() {
		[] => None,
		[(id, name)] => Some(starter(update_line(name), Some(id))),
		_ => Some(starter(UPDATE_ALL, None)),
	}
}

fn space_starters(facts: &IdeaFacts) -> Vec<Starter> {
	if facts.spaces == 0 {
		return vec![starter(SET_UP, None), starter(PATH_LINE, None)];
	}
	let Some(space) = &facts.space else {
		return vec![starter(STUDY, None), starter(ADD_DEADLINE, None)];
	};
	let id = Some(&space.id);
	let mut out = vec![starter(format!("What should I study in {}?", space.name), id), starter(knows(&space.name), id)];
	if space.files > 0 {
		out.push(starter(FIND, id));
	}
	out
}

/// At most four contextual starter lines that work immediately on the Ask page.
pub(crate) fn starters_for(facts: &IdeaFacts) -> Vec<Starter> {
	let mut out = Vec::new();
	if let Some(first) = update_starter(facts) {
		out.push(first);
	}
	out.extend(space_starters(facts));
	out.truncate(4);
	out
}

/// Every idea the teacher handles, grouped into four sections with the learner's own names.
pub(crate) fn everything(facts: &IdeaFacts) -> Vec<IdeaGroup> {
	let deadlines = near(facts);
	let first_deadline = deadlines.first().map(|d| d.name.as_ref());
	let homework = deadlines.iter().find(|d| matches!(d.kind.as_ref(), "homework" | "project")).map(|d| d.name.as_ref());
	let sheet = deadlines.iter().find(|d| d.kind.as_ref() != "interview").map(|d| d.name.as_ref());
	let mock = deadlines.iter().find(|d| matches!(d.kind.as_ref(), "exam" | "quiz" | "interview")).map(|d| d.name.as_ref());
	let space = facts.space.as_ref();

	let mut spaces_ideas = Vec::new();
	if facts.spaces > 0 {
		let line = space.map_or_else(|| UPDATE_ALL.to_owned(), |space| update_line(&space.name));
		spaces_ideas.push(can(line));
	}
	spaces_ideas.push(can(SET_UP));
	spaces_ideas.push(if space.is_some_and(|space| space.files > 0) {
		can(FIND)
	} else {
		needs(FIND, "needs files in a space")
	});

	vec![
		IdeaGroup {
			name: "Learn".into(),
			ideas: vec![
				can("Quiz me on what I've learned"),
				can(PATH_LINE),
				if facts.notes_folder { can(NOTE) } else { needs(NOTE, "needs Obsidian or a notes folder") },
				can("Help me prepare for an interview"),
				needs("Draw it, show a demo or look it up", "needs an open lesson"),
			],
		},
		IdeaGroup {
			name: "Deadlines".into(),
			ideas: vec![
				can(DUE),
				if facts.spaces > 0 { can(ADD_DEADLINE) } else { needs(ADD_DEADLINE, "needs a space") },
				with_named(first_deadline, |name| format!("Get me ready for {name}"), "Get me ready for a deadline", "needs a deadline"),
				with_named(homework, |name| format!("Help me with {name}"), "Help me with my homework", "needs a homework deadline"),
				with_named(sheet, |name| format!("Make a cheat sheet for {name}"), "Make a cheat sheet", "needs a deadline"),
				with_named(mock, |name| format!("Write a mock exam for {name}"), "Write a mock exam", "needs an exam or quiz deadline"),
			],
		},
		IdeaGroup { name: "Spaces and files".into(), ideas: spaces_ideas },
		IdeaGroup {
			name: "About you".into(),
			ideas: vec![
				can("Remember how I like to learn"),
				with_named(space.map(|space| space.name.as_ref()), knows, "What do I know?", "needs a space"),
				can("What did we do in my last lesson?"),
			],
		},
	]
}

#[cfg(test)]
mod tests {
	use super::*;

	fn deadline(id: &str, name: &str, kind: &str, space_id: &str, due_ms: i64) -> Deadline {
		Deadline {
			id: id.into(),
			space_id: space_id.into(),
			space_name: "Probability".into(),
			name: name.into(),
			kind: kind.into(),
			date: "2026-12-01".into(),
			time: None,
			due_ms: Some(due_ms),
			done_at: None,
		}
	}

	#[test]
	fn starters_adapt_to_spaces_active_space_files_and_gaps() {
		let empty = IdeaFacts::default();
		let lines = |facts: &IdeaFacts| starters_for(facts).into_iter().map(|s| (s.line.to_string(), s.space.map(|id| id.to_string()))).collect::<Vec<_>>();
		assert_eq!(lines(&empty), [(SET_UP.to_owned(), None), (PATH_LINE.to_owned(), None)]);

		let no_active = IdeaFacts { spaces: 2, ..Default::default() };
		assert_eq!(lines(&no_active), [(STUDY.to_owned(), None), (ADD_DEADLINE.to_owned(), None)]);

		let with_space = IdeaFacts {
			space: Some(ActiveSpaceFact { id: "s1".into(), name: "Probability".into(), files: 3 }),
			spaces: 2,
			gaps: vec![("s1".into(), "Probability".into())],
			..Default::default()
		};
		let s1 = Some("s1".to_owned());
		assert_eq!(
			lines(&with_space),
			[
				("Update Probability".to_owned(), s1.clone()),
				("What should I study in Probability?".to_owned(), s1.clone()),
				("What do I know in Probability?".to_owned(), s1.clone()),
				(FIND.to_owned(), s1),
			]
		);
	}

	#[test]
	fn everything_fills_learner_names_and_marks_unmet_prerequisites() {
		let facts = IdeaFacts {
			space: Some(ActiveSpaceFact { id: "s1".into(), name: "Probability".into(), files: 2 }),
			spaces: 1,
			gaps: Vec::new(),
			deadlines: vec![
				deadline("d1", "Midterm", "exam", "s1", 2_000),
				deadline("d2", "HW 4", "homework", "s1", 3_000),
			],
			notes_folder: false,
		};
		let groups = everything(&facts);
		assert_eq!(groups.len(), 4);
		assert_eq!(groups[0].name.as_ref(), "Learn");
		assert_eq!(groups[0].ideas[2].needs.as_deref(), Some("needs Obsidian or a notes folder"));
		assert_eq!(groups[1].ideas[2], can("Get me ready for Midterm"));
		assert_eq!(groups[1].ideas[3], can("Help me with HW 4"));
		assert_eq!(groups[1].ideas[4], can("Make a cheat sheet for Midterm"));
		assert_eq!(groups[1].ideas[5], can("Write a mock exam for Midterm"));
		assert_eq!(groups[2].ideas[0], can("Update Probability"));
		assert_eq!(groups[2].ideas[2], can(FIND));
		assert_eq!(groups[3].ideas[1], can("What do I know in Probability?"));
	}
}
