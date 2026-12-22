//! Ideas: the things the teacher can be asked to do, aimed at one named target and called by the
//! learner's own names. Pure.

use gpui_kit::SharedString;
use gs_base::text::capitalized;
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_core::study::homework::has_problems;

use crate::derive::deadline_keys::{can_study, can_work_on};
use crate::derive::corner_card::update_line;
use crate::derive::lesson::open_problem_name;
use crate::derive::progress::{due_passed, upcoming};
use crate::derive::time_left;
use crate::records::deadlines::Deadline;
use crate::records::feed::Snapshot;

/// The most deadlines the targets list; the space's page lists them all.
const DEADLINES: usize = 4;

/// The space a page is about, as Ideas needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceFact {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) color_index: usize,
	/// It has a linked folder or files the teacher can read.
	pub(crate) files: bool,
}

/// One open deadline of the space, and whether a new mock can be written for it.
#[derive(Clone, Debug)]
pub(crate) struct DeadlineFact {
	pub(crate) deadline: Deadline,
	pub(crate) mock: bool,
}

/// The file open beside the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileFact {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
}

/// The open chat: its title, the problem open in it, the running plan's current step, and the
/// picks its teacher can carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChatFact {
	pub(crate) title: SharedString,
	pub(crate) problem: Option<ChatProblem>,
	pub(crate) step: Option<SharedString>,
	/// The deadline the chat works toward.
	pub(crate) deadline: Option<SharedString>,
	/// The picks whose tools its teacher has, as the service read them.
	pub(crate) ideas: Vec<IdeaPick>,
}

impl ChatFact {
	/// Whether a pick kept for Try again still has its thing in the chat: the step while the plan
	/// runs it, the problem while it is open. The chat and the things beside it are not held here.
	pub(crate) fn holds(&self, on: &IdeaOn) -> bool {
		match on {
			IdeaOn::Step(name) => self.step.as_deref() == Some(name.as_str()),
			IdeaOn::Problem { .. } => self.problem.as_ref().is_some_and(|problem| problem.on() == *on),
			IdeaOn::Chat(_) | IdeaOn::Deadline(_) | IdeaOn::File(_) | IdeaOn::Space(_) => true,
		}
	}
}

/// What a page's targets and their rows are worked out from, all already loaded by the page. The
/// open chat comes separately, since it changes every frame and the rest does not.
#[derive(Clone, Debug, Default)]
pub(crate) struct IdeaFacts {
	/// None off a space, as in an unsorted chat.
	pub(crate) space: Option<SpaceFact>,
	/// The space's open deadlines.
	pub(crate) deadlines: Vec<DeadlineFact>,
	pub(crate) file: Option<FileFact>,
}

impl IdeaFacts {
	/// The facts of the open space `space_id` (None: no space) from the feed.
	pub(crate) fn of_space(data: &Snapshot, space_id: Option<&SharedString>, file: Option<FileFact>) -> IdeaFacts {
		let space = space_id.and_then(|id| data.spaces.ready()?.iter().find(|space| &space.id == id && !space.closed));
		let progress = space.and_then(|space| data.progress.get(&space.id)?.ready());
		let mock = |deadline: &Deadline| progress.and_then(|p| p.deadlines.iter().find(|d| d.id == deadline.id)).is_some_and(|row| row.can_take_mock);
		let deadlines = space
			.and_then(|space| Some(data.deadlines.ready()?.open.iter().filter(|d| d.space_id == space.id).map(|d| DeadlineFact { deadline: d.clone(), mock: mock(d) }).collect()))
			.unwrap_or_default();
		let space = space.map(|space| SpaceFact { id: space.id.clone(), name: space.name.clone(), color_index: space.color_index, files: data.space_has_folder_or_files(&space.id) });
		IdeaFacts { space, deadlines, file }
	}
}

/// The problem open in a chat, by its parts: core words it for the teacher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChatProblem {
	/// Its number as the assignment writes it.
	pub(crate) number: Option<SharedString>,
	pub(crate) warm_up: bool,
}

impl ChatProblem {
	fn on(&self) -> IdeaOn {
		IdeaOn::Problem { number: self.number.as_ref().map(ToString::to_string), warm_up: self.warm_up }
	}
}

/// What a target is, with what its rows need to act.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Aim {
	Chat,
	Step,
	Problem(ChatProblem),
	Deadline { space: SharedString, id: SharedString, homework: bool, past: bool, mock: bool },
	File { id: SharedString },
	Space { id: SharedString, files: bool },
}

/// One named thing the rows act on; a space's row carries its color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
	pub(crate) name: SharedString,
	pub(crate) aim: Aim,
	pub(crate) square: Option<usize>,
}

impl Target {
	/// Which thing it is, whatever its place in the list. A chat's own things go by their names.
	pub(crate) fn id(&self) -> SharedString {
		let (kind, id) = match &self.aim {
			Aim::Chat => ("chat", &self.name),
			Aim::Step => ("step", &self.name),
			Aim::Problem(_) => ("problem", &self.name),
			Aim::Deadline { id, .. } => ("deadline", id),
			Aim::File { id } => ("file", id),
			Aim::Space { id, .. } => ("space", id),
		};
		format!("{kind}:{id}").into()
	}

	/// The thing as the teacher is told it.
	fn on(&self) -> IdeaOn {
		let name = self.name.to_string();
		match &self.aim {
			Aim::Chat => IdeaOn::Chat(name),
			Aim::Step => IdeaOn::Step(name),
			Aim::Problem(problem) => problem.on(),
			Aim::Deadline { .. } => IdeaOn::Deadline(name),
			Aim::File { .. } => IdeaOn::File(name),
			Aim::Space { .. } => IdeaOn::Space(name),
		}
	}
}

/// How a row is carried out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Run {
	/// The teacher is told what was picked and on what, never as the learner's own words; `title`
	/// names the new chat when the page has none open.
	Ask { pick: IdeaPick, on: IdeaOn, title: SharedString },
	/// The Ask box takes these words with the caret at their end; nothing is sent.
	Fill(&'static str),
	Start(Start),
}

/// A row that starts something the page's own keys start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Start {
	/// The deadline's lesson starts or goes on.
	Study { space: SharedString, deadline: SharedString, homework: bool },
	/// A lesson on the file starts.
	StudyFile { space: Option<SharedString>, file: SharedString },
	/// The unfinished mock opens, else a new one's choices: the deadline's, or the whole space's.
	Mock { space: SharedString, deadline: Option<SharedString> },
}

/// One row: its words and what a press does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Action {
	pub(crate) words: SharedString,
	pub(crate) run: Run,
}

/// The rows the open chat's own targets list, each when its teacher has what it needs.
const CHAT_PICKS: [IdeaPick; 6] = [IdeaPick::TeachMe, IdeaPick::QuizMe, IdeaPick::DrawIt, IdeaPick::ShowDemo, IdeaPick::LookItUp, IdeaPick::NoteThis];
const PATH: &str = "Plan a path…";
const PATH_START: &str = "Plan a path to ";
/// Opens the mock's own dialog, where its questions and time are picked.
const MOCK: &str = "Take a mock…";
/// Until search finds words inside files, the teacher looks.
const FIND: &str = "Find in my files…";
const FIND_START: &str = "Find in my files ";

/// Every target of the page, the first one first: in a chat the open problem, else the running
/// step, else the chat; on a space's page the deadline its large words name (with every one
/// missed, the first of them), else the open file, else the space. Other past deadlines come after
/// the space. With no space and no chat there are none.
pub(crate) fn targets(facts: &IdeaFacts, chat: Option<&ChatFact>, now_ms: i64) -> Vec<Target> {
	let target = |name: SharedString, aim: Aim| Target { name, aim, square: None };
	let mut list = Vec::new();
	if let Some(chat) = chat {
		list.extend(chat.problem.clone().map(|problem| target(capitalized(&open_problem_name(problem.number.as_deref(), problem.warm_up)).into(), Aim::Problem(problem))));
		list.extend(chat.step.clone().map(|name| target(name, Aim::Step)));
		list.push(target(chat.title.clone(), Aim::Chat));
	}
	let open: Vec<&Deadline> = facts.deadlines.iter().map(|fact| &fact.deadline).collect();
	// The same rule as the space page's large words.
	let named = time_left::nearest_at(&open, now_ms).map(|at| open[at]);
	let other = |d: &&Deadline| named.is_none_or(|named| named.id != d.id);
	let ahead = upcoming(&open, now_ms);
	let mut past: Vec<&Deadline> = open.iter().copied().filter(|d| due_passed(d.due_ms, now_ms)).collect();
	past.sort_by_key(|d| std::cmp::Reverse(d.due_ms));
	let deadline = |deadline: &Deadline| {
		let fact = facts.deadlines.iter().find(|fact| fact.deadline.id == deadline.id)?;
		let aim = Aim::Deadline { space: deadline.space_id.clone(), id: deadline.id.clone(), homework: has_problems(&deadline.kind), past: due_passed(deadline.due_ms, now_ms), mock: fact.mock };
		Some(target(deadline.name.clone(), aim))
	};
	match chat {
		// A chat names its own deadline, else the one the space's large words name.
		Some(chat) => match &chat.deadline {
			Some(id) => list.extend(ahead.iter().chain(past.iter().copied()).filter(|d| &d.id == id).take(1).filter_map(deadline)),
			None => list.extend(named.and_then(deadline)),
		},
		None => list.extend(named.into_iter().chain(ahead.iter().filter(other)).take(DEADLINES).filter_map(deadline)),
	}
	let listed = list.iter().filter(|target| matches!(target.aim, Aim::Deadline { .. })).count();
	list.extend(facts.file.as_ref().map(|file| target(file.name.clone(), Aim::File { id: file.id.clone() })));
	list.extend(facts.space.as_ref().map(|space| Target { name: space.name.clone(), aim: Aim::Space { id: space.id.clone(), files: space.files }, square: Some(space.color_index) }));
	if chat.is_none() {
		list.extend(past.into_iter().filter(other).take(DEADLINES.saturating_sub(listed)).filter_map(deadline));
	}
	list
}

/// Whether `targets` lists anything, read without building the list.
pub(crate) fn has_targets(facts: &IdeaFacts, chat: bool) -> bool {
	chat || facts.space.is_some() || facts.file.is_some() || !facts.deadlines.is_empty()
}

/// The rows of `target`, each one that can act now: at most six by how the lists are made.
pub(crate) fn actions(target: &Target, facts: &IdeaFacts, chat: Option<&ChatFact>) -> Vec<Action> {
	let name = &target.name;
	// In a chat, only the picks its teacher can carry out.
	let can = |pick: &IdeaPick| chat.is_none_or(|chat| chat.ideas.contains(pick));
	let ask = |pick: IdeaPick, title: String| can(&pick).then(|| Action { words: pick.words().into(), run: Run::Ask { pick, on: target.on(), title: title.into() } });
	let fill = |words: &str, start: &'static str| Some(Action { words: words.to_owned().into(), run: Run::Fill(start) });
	let start = |words: &str, start: Start| Some(Action { words: words.to_owned().into(), run: Run::Start(start) });
	let quiz = || ask(IdeaPick::QuizMe, format!("Quiz me on {name}"));
	let rows: Vec<Option<Action>> = match &target.aim {
		Aim::Chat | Aim::Step | Aim::Problem(_) => CHAT_PICKS.iter().map(|pick| ask(*pick, name.to_string())).collect(),
		Aim::Deadline { space, id, homework, past, mock } => {
			let study = |homework: bool| Start::Study { space: space.clone(), deadline: id.clone(), homework };
			vec![
				can_work_on(*homework, false).then(|| start(IdeaPick::WorkOnIt.words(), study(true))).flatten(),
				(!*homework && can_study(false, *past)).then(|| start(IdeaPick::Study.words(), study(false))).flatten(),
				mock.then(|| start(MOCK, Start::Mock { space: space.clone(), deadline: Some(id.clone()) })).flatten(),
				quiz(),
			]
		}
		Aim::File { id } => vec![start("Study it", Start::StudyFile { space: facts.space.as_ref().map(|space| space.id.clone()), file: id.clone() }), quiz()],
		// The space's page always offers its mock; its dialog says what a new one is written from.
		Aim::Space { id, files } => vec![
			quiz(),
			ask(IdeaPick::WhatDoIKnow, format!("What I know about {name}")),
			fill(PATH, PATH_START),
			files.then(|| ask(IdeaPick::UpdateFromFiles, update_line(name))).flatten(),
			start(MOCK, Start::Mock { space: id.clone(), deadline: None }),
			files.then(|| fill(FIND, FIND_START)).flatten(),
		],
	};
	rows.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	const NOW: i64 = 10_000;

	fn deadline(id: &str, name: &str, kind: &str, due_ms: i64, mock: bool) -> DeadlineFact {
		let deadline = Deadline {
			id: id.into(),
			space_id: "s1".into(),
			space_name: "Probability".into(),
			name: name.into(),
			kind: kind.into(),
			date: "2026-12-01".into(),
			time: None,
			due_ms: Some(due_ms),
			done_at: None,
		};
		DeadlineFact { deadline, mock }
	}

	fn space(files: bool) -> Option<SpaceFact> {
		Some(SpaceFact { id: "s1".into(), name: "Probability".into(), color_index: 3, files })
	}

	fn chat(problem: Option<&str>, step: Option<&str>, deadline: Option<&str>, picks: &[IdeaPick]) -> ChatFact {
		let problem = problem.map(|number| ChatProblem { number: Some(number.into()), warm_up: false });
		ChatFact { title: "Bayes' rule with a medical test".into(), problem, step: step.map(Into::into), deadline: deadline.map(Into::into), ideas: picks.to_vec() }
	}

	fn names(list: &[Target]) -> Vec<&str> {
		list.iter().map(|target| target.name.as_ref()).collect()
	}

	fn words(rows: &[Action]) -> Vec<&str> {
		rows.iter().map(|row| row.words.as_ref()).collect()
	}

	#[test]
	fn a_space_aims_at_the_deadline_its_large_words_name_then_the_others_then_the_space() {
		let facts = IdeaFacts {
			space: space(true),
			deadlines: vec![deadline("d0", "Quiz 1", "quiz", NOW - 1, true), deadline("d1", "Midterm 2", "exam", NOW + 5, true), deadline("d2", "HW 4", "homework", NOW + 9, false)],
			..IdeaFacts::default()
		};
		let list = targets(&facts, None, NOW);
		assert_eq!(names(&list), ["Midterm 2", "HW 4", "Probability", "Quiz 1"], "a past deadline comes after the space");
		assert_eq!(list[2].square, Some(3), "the space's row carries its color");
		assert_eq!(words(&actions(&list[0], &facts, None)), ["Study", "Take a mock…", "Quiz me"]);
		let homework = actions(&list[1], &facts, None);
		assert_eq!(words(&homework), ["Work on it", "Quiz me"], "homework is worked on and takes no mock");
		assert_eq!(homework[0].run, Run::Start(Start::Study { space: "s1".into(), deadline: "d2".into(), homework: true }));
		assert_eq!(words(&actions(&list[3], &facts, None)), ["Take a mock…", "Quiz me"], "a past quiz is no longer studied");
		let space_rows = actions(&list[2], &facts, None);
		assert_eq!(words(&space_rows), ["Quiz me", "What do I know?", "Plan a path…", "Update from files", "Take a mock…", "Find in my files…"]);
		assert_eq!(space_rows[0].run, Run::Ask { pick: IdeaPick::QuizMe, on: IdeaOn::Space("Probability".into()), title: "Quiz me on Probability".into() });
		assert_eq!(space_rows[3].run, Run::Ask { pick: IdeaPick::UpdateFromFiles, on: IdeaOn::Space("Probability".into()), title: "Update Probability".into() }, "the gap card's line names the new chat");
		assert_eq!(space_rows[4].run, Run::Start(Start::Mock { space: "s1".into(), deadline: None }));
		assert_eq!(space_rows[5].run, Run::Fill("Find in my files "), "until search finds words in files");
	}

	#[test]
	fn a_target_keeps_its_id_when_its_facts_change_and_shares_it_with_no_other() {
		let ids = |files: bool, mock: bool, now: i64| -> Vec<SharedString> {
			let file = Some(FileFact { id: "s1".into(), name: "Probability".into() });
			let facts = IdeaFacts { space: space(files), deadlines: vec![deadline("s1", "Probability", "exam", NOW + 5, mock)], file };
			let mut chat = chat(None, Some("Probability"), None, &[]);
			chat.title = "Probability".into();
			targets(&facts, Some(&chat), now).iter().map(Target::id).collect()
		};
		let before = ids(false, false, NOW);
		assert_eq!(before, ["step:Probability", "chat:Probability", "deadline:s1", "file:s1", "space:s1"]);
		assert_eq!(ids(true, true, NOW + 9), before, "a file, a mock or a passed date made a target another thing");
	}

	#[test]
	fn a_space_lists_its_nearest_four_deadlines() {
		// In the order the services give them, soonest first.
		let deadlines = (0..10).rev().map(|at| deadline(&format!("d{at}"), &format!("HW {at}"), "homework", NOW + 10 - at, false)).collect();
		let facts = IdeaFacts { space: space(false), deadlines, ..IdeaFacts::default() };
		assert_eq!(names(&targets(&facts, None, NOW)), ["HW 9", "HW 8", "HW 7", "HW 6", "Probability"]);
	}

	#[test]
	fn a_space_with_every_deadline_past_aims_at_the_one_its_large_words_name_with_no_study() {
		let deadlines = vec![deadline("d1", "Midterm 1", "exam", NOW - 5, false), deadline("d2", "Quiz 2", "quiz", NOW - 2, false)];
		let facts = IdeaFacts { space: space(false), deadlines, ..IdeaFacts::default() };
		let list = targets(&facts, None, NOW);
		assert_eq!(names(&list), ["Midterm 1", "Probability", "Quiz 2"], "the page's large words name the first missed one");
		assert_eq!(words(&actions(&list[0], &facts, None)), ["Quiz me"], "no Study for a past exam, and no mock with nothing to ask");
	}

	#[test]
	fn a_space_without_deadlines_or_files_lists_only_rows_that_can_act() {
		let facts = IdeaFacts { space: space(false), ..IdeaFacts::default() };
		let list = targets(&facts, None, NOW);
		assert_eq!(names(&list), ["Probability"]);
		let rows = actions(&list[0], &facts, None);
		assert_eq!(words(&rows), ["Quiz me", "What do I know?", "Plan a path…", "Take a mock…"], "nothing to update from or find in");
		assert_eq!(rows[2].run, Run::Fill("Plan a path to "));
	}

	#[test]
	fn no_space_and_no_chat_have_no_target() {
		assert!(targets(&IdeaFacts::default(), None, NOW).is_empty());
		assert!(!has_targets(&IdeaFacts::default(), false));
	}

	#[test]
	fn whether_there_are_targets_is_read_as_the_list_would_say() {
		let file = Some(FileFact { id: "f1".into(), name: "Notes".into() });
		let chat = chat(None, None, None, &[]);
		let cases = [
			(IdeaFacts::default(), None),
			(IdeaFacts::default(), Some(&chat)),
			(IdeaFacts { file, ..IdeaFacts::default() }, None),
			(IdeaFacts { space: space(false), ..IdeaFacts::default() }, None),
			(IdeaFacts { deadlines: vec![deadline("d1", "Quiz 1", "quiz", NOW - 1, false)], ..IdeaFacts::default() }, None),
		];
		for (facts, chat) in cases {
			assert_eq!(has_targets(&facts, chat.is_some()), !targets(&facts, chat, NOW).is_empty(), "{facts:?}");
		}
	}

	#[test]
	fn a_chat_aims_at_its_open_problem_then_its_step_then_itself_and_names_its_own_deadline() {
		let facts = IdeaFacts {
			space: space(true),
			deadlines: vec![deadline("d1", "Midterm 2", "exam", NOW + 5, true), deadline("d2", "Final", "exam", NOW + 9, true)],
			file: Some(FileFact { id: "f1".into(), name: "Lecture 04 notes".into() }),
		};
		let chat = chat(Some("3"), Some("Bayes' rule"), Some("d2"), &IdeaPick::ALL);
		let list = targets(&facts, Some(&chat), NOW);
		assert_eq!(names(&list), ["Problem 3", "Bayes' rule", "Bayes' rule with a medical test", "Final", "Lecture 04 notes", "Probability"]);
		let rows = actions(&list[0], &facts, Some(&chat));
		assert_eq!(words(&rows), ["Teach me", "Quiz me", "Draw it", "Show a demo", "Look it up", "Note this"]);
		assert_eq!(rows[1].run, Run::Ask { pick: IdeaPick::QuizMe, on: IdeaOn::Problem { number: Some("3".into()), warm_up: false }, title: "Problem 3".into() });
		assert_eq!(actions(&list[1], &facts, Some(&chat))[2].run, Run::Ask { pick: IdeaPick::DrawIt, on: IdeaOn::Step("Bayes' rule".into()), title: "Bayes' rule".into() });
		let file = actions(&list[4], &facts, Some(&chat));
		assert_eq!(words(&file), ["Study it", "Quiz me"]);
		assert_eq!(file[0].run, Run::Start(Start::StudyFile { space: Some("s1".into()), file: "f1".into() }));
		assert_eq!(file[1].run, Run::Ask { pick: IdeaPick::QuizMe, on: IdeaOn::File("Lecture 04 notes".into()), title: "Quiz me on Lecture 04 notes".into() });
	}

	#[test]
	fn a_chat_lists_only_the_picks_its_teacher_has_tools_for() {
		let facts = IdeaFacts { space: space(false), ..IdeaFacts::default() };
		// A chat begun in a folder has no figure and no demo; Settings switched off Web research.
		let picks = [IdeaPick::TeachMe, IdeaPick::QuizMe, IdeaPick::WhatDoIKnow, IdeaPick::UpdateFromFiles];
		let chat = chat(Some("2"), None, None, &picks);
		let list = targets(&facts, Some(&chat), NOW);
		for target in &list[..2] {
			assert_eq!(words(&actions(target, &facts, Some(&chat))), ["Teach me", "Quiz me"], "only what the teacher can do, on {}", target.name);
		}
	}

	#[test]
	fn a_chat_with_no_deadline_of_its_own_names_the_one_still_to_come() {
		let facts = IdeaFacts {
			space: space(false),
			deadlines: vec![deadline("d0", "Quiz 1", "quiz", NOW - 1, true), deadline("d1", "Midterm 2", "exam", NOW + 5, true), deadline("d2", "Final", "exam", NOW + 9, true)],
			..IdeaFacts::default()
		};
		let chat = ChatFact { title: "Sets".into(), problem: None, step: None, deadline: None, ideas: IdeaPick::ALL.to_vec() };
		let list = targets(&facts, Some(&chat), NOW);
		assert_eq!(names(&list), ["Sets", "Midterm 2", "Probability"]);
		let counts: Vec<usize> = list.iter().map(|target| actions(target, &facts, Some(&chat)).len()).collect();
		assert_eq!(counts, [6, 3, 4], "each target's rows, never more than six");
	}

	#[test]
	fn a_kept_pick_holds_only_while_its_step_runs_or_its_problem_is_open() {
		let running = chat(Some("3"), Some("Bayes' rule"), None, &[]);
		let step = IdeaOn::Step("Bayes' rule".into());
		let problem = IdeaOn::Problem { number: Some("3".into()), warm_up: false };
		assert!(running.holds(&step) && running.holds(&problem));
		let ended = chat(None, None, None, &[]);
		assert!(!ended.holds(&step), "a step pick outlived its plan");
		assert!(!ended.holds(&problem), "a problem pick outlived its problem");
		let next = chat(Some("4"), Some("Priors"), None, &[]);
		assert!(!next.holds(&step) && !next.holds(&problem), "a pick moved to another step or problem");
		assert!(ended.holds(&IdeaOn::Chat("Sets".into())) && ended.holds(&IdeaOn::Deadline("Midterm 2".into())));
	}
}
