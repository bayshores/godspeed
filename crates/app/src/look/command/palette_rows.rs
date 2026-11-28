//! What Command's palette lists, with no drawing in it. With the field empty: "Suggested" (the
//! page's main action, then unfinished lessons), "Places" and "Actions". With words typed: the
//! Study row first, unless the words are exactly a lesson's title, then the matches in their
//! sections, best match first, and last "Open Ask with" the words.

use gpui_kit::SharedString;

use crate::pages::home::SpaceRef;
use crate::pages::{Place, SpacePage};

/// "Suggested" holds at most this many rows.
const SUGGESTED: usize = 3;

/// What running a row does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Run {
	/// Goes to a place. The Study row and every lesson go to the lesson, which in the trial is the
	/// recorded one whatever was typed.
	Go(Place),
	/// Goes Home with this deadline or topic picked.
	Pick(SharedString),
}

/// What a row is, which names its glyph and the palette's foot line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
	Study,
	Home,
	Ask,
	/// A space, or one of its pages, in its colour.
	Space(usize),
	Lesson,
	/// A deadline, in its space's colour.
	Deadline(usize),
	Topic,
	Action,
}

impl Kind {
	/// What the palette's foot says the selected row is.
	pub(super) fn what(self) -> &'static str {
		match self {
			Kind::Study => "A new lesson",
			Kind::Home | Kind::Ask => "Place",
			Kind::Space(_) => "Space",
			Kind::Lesson => "Lesson",
			Kind::Deadline(_) => "Deadline",
			Kind::Topic => "Topic",
			Kind::Action => "Action",
		}
	}
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
	/// Its test name, `ctl:palette:<thing>`.
	pub(super) thing: String,
	pub(super) words: SharedString,
	pub(super) kind: Kind,
	pub(super) run: Run,
	/// A space whose four page words show at the row's end under the pointer.
	pub(super) pages: Option<SharedString>,
}

impl Row {
	fn new(thing: impl Into<String>, words: impl Into<SharedString>, kind: Kind, run: Run) -> Row {
		Row { thing: thing.into(), words: words.into(), kind, run, pages: None }
	}
}

#[derive(Debug, PartialEq)]
pub(super) struct Section {
	/// None for the rows typed words always give: the Study row and "Open Ask with".
	pub(super) name: Option<&'static str>,
	pub(super) rows: Vec<Row>,
}

/// A lesson, deadline or topic the palette can find.
#[derive(Clone)]
pub(super) struct Named {
	pub(super) id: SharedString,
	pub(super) name: SharedString,
	pub(super) colour: Option<usize>,
}

/// Everything the palette lists from.
pub(super) struct Sources {
	pub(super) spaces: Vec<SpaceRef>,
	/// The space on screen, which "Add a deadline" and "Add files" act in.
	pub(super) on: Option<SharedString>,
	/// The page's main action as a row: "Study Midterm 2".
	pub(super) main: Option<SharedString>,
	pub(super) lessons: Vec<Named>,
	pub(super) deadlines: Vec<Named>,
	pub(super) topics: Vec<Named>,
}

/// How well `text` matches `typed`, already in lower case: 0 when it starts with it, 1 when a word
/// does, 2 when it holds it anywhere.
fn rank(text: &str, typed: &str) -> Option<u8> {
	let text = text.to_lowercase();
	if text.starts_with(typed) {
		Some(0)
	} else if text.split_whitespace().any(|word| word.starts_with(typed)) {
		Some(1)
	} else {
		text.contains(typed).then_some(2)
	}
}

/// `rows` that match `typed`, best first, each kept in its own order among equals.
fn matching(rows: Vec<Row>, typed: &str) -> Vec<Row> {
	let mut found: Vec<(u8, Row)> = rows.into_iter().filter_map(|row| Some((rank(&row.words, typed)?, row))).collect();
	found.sort_by_key(|(rank, _)| *rank);
	found.into_iter().map(|(_, row)| row).collect()
}

fn space_row(space: &SpaceRef) -> Row {
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	Row { pages: Some(space.id.clone()), ..Row::new(format!("space-{}", space.id), space.name.clone(), Kind::Space(space.colour), Run::Go(progress)) }
}

fn places(from: &Sources) -> Vec<Row> {
	let fixed = [Row::new("place-home", "Home", Kind::Home, Run::Go(Place::Home)), Row::new("place-ask", "Ask", Kind::Ask, Run::Go(Place::Ask))];
	fixed.into_iter().chain(from.spaces.iter().map(space_row)).collect()
}

/// A space's pages as rows of their own, "Spanish Files", for typed words.
fn space_pages(from: &Sources) -> Vec<Row> {
	let page = |space: &SpaceRef, page: SpacePage| {
		let place = Place::Space { id: space.id.clone(), page };
		Row::new(format!("space-{}-{}", space.id, page.name().to_lowercase()), format!("{} {}", space.name, page.name()), Kind::Space(space.colour), Run::Go(place))
	};
	from.spaces.iter().flat_map(|space| SpacePage::ALL.map(|name| page(space, name))).collect()
}

fn actions(from: &Sources) -> Vec<Row> {
	let acting = from.on.as_ref().and_then(|id| from.spaces.iter().find(|space| &space.id == id)).or(from.spaces.first());
	let in_space = |thing: &str, words: &str, page| acting.map(|space| Row::new(thing, words, Kind::Action, Run::Go(Place::Space { id: space.id.clone(), page })));
	let outside = |thing: &str, words: &'static str| Some(Row::new(thing, words, Kind::Action, Run::Go(Place::Outside(words))));
	[
		in_space("action-add-deadline", "Add a deadline", SpacePage::Deadlines),
		Some(Row::new("action-add-space", "Add a space", Kind::Action, Run::Go(Place::Outside("New space")))),
		in_space("action-add-files", "Add files", SpacePage::Files),
		Some(Row::new("action-open-ask", "Open Ask", Kind::Action, Run::Go(Place::Ask))),
		outside("action-keyboard-shortcuts", "Keyboard shortcuts"),
		outside("action-settings", "Settings"),
	]
	.into_iter()
	.flatten()
	.collect()
}

fn lesson_rows(from: &Sources) -> Vec<Row> {
	from.lessons.iter().enumerate().map(|(at, lesson)| Row::new(format!("lesson-{at}"), lesson.name.clone(), Kind::Lesson, Run::Go(Place::Lesson))).collect()
}

fn picked_rows(named: &[Named], thing: &str, kind: fn(usize) -> Kind) -> Vec<Row> {
	named.iter().map(|item| Row::new(format!("{thing}-{}", item.id), item.name.clone(), kind(item.colour.unwrap_or(0)), Run::Pick(item.id.clone()))).collect()
}

/// The sections the palette lists for `typed`, in order; a section with no rows is left out.
pub(super) fn sections(typed: &str, from: &Sources) -> Vec<Section> {
	let typed = typed.trim();
	let section = |name: Option<&'static str>, rows: Vec<Row>| Section { name, rows };
	let sections = if typed.is_empty() {
		let main = from.main.iter().map(|main| Row::new("suggested-main", main.clone(), Kind::Study, Run::Go(Place::Lesson)));
		let suggested = main.chain(lesson_rows(from)).take(SUGGESTED).collect();
		vec![section(Some("Suggested"), suggested), section(Some("Places"), places(from)), section(Some("Actions"), actions(from))]
	} else {
		let lower = typed.to_lowercase();
		let study = Row::new("study", format!("Study “{typed}”"), Kind::Study, Run::Go(Place::Lesson));
		let mut lessons = matching(lesson_rows(from), &lower);
		let exact = lessons.iter().position(|row| row.words.trim().to_lowercase() == lower).map(|at| lessons.remove(at));
		let first: Vec<Row> = exact.into_iter().chain([study]).collect();
		// A space's page is its own row only for words that ask for more than the space's name.
		let pages: Vec<Row> = space_pages(from).into_iter().filter(|row| from.spaces.iter().all(|space| rank(&space.name, &lower).is_none() || !row.words.starts_with(&*space.name))).collect();
		let places = matching(places(from).into_iter().chain(pages).collect(), &lower);
		let ask = Row::new("open-ask-with", format!("Open Ask with “{typed}”"), Kind::Ask, Run::Go(Place::Ask));
		vec![
			section(None, first),
			section(Some("Places"), places),
			section(Some("Lessons"), lessons),
			section(Some("Deadlines"), matching(picked_rows(&from.deadlines, "deadline", Kind::Deadline), &lower)),
			section(Some("Topics"), matching(picked_rows(&from.topics, "topic", |_| Kind::Topic), &lower)),
			section(Some("Actions"), matching(actions(from), &lower)),
			section(None, vec![ask]),
		]
	};
	sections.into_iter().filter(|section| !section.rows.is_empty()).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn named(id: &str, name: &str) -> Named {
		Named { id: id.into(), name: name.into(), colour: Some(1) }
	}

	fn sources() -> Sources {
		let space = |id: &str, name: &str, colour| SpaceRef { id: id.into(), name: name.into(), colour };
		Sources {
			spaces: vec![space("calc", "Calculus", 0), space("span", "Spanish", 3)],
			on: Some("span".into()),
			main: Some("Study Midterm 2".into()),
			lessons: vec![named("l0", "Limits at infinity"), named("l1", "Preterite verbs"), named("l2", "Chain rule")],
			deadlines: vec![named("mid", "Midterm 2")],
			topics: vec![named("t_lim", "Limits"), named("t_rates", "Related rates")],
		}
	}

	fn things(sections: &[Section]) -> Vec<(Option<&str>, Vec<&str>)> {
		sections.iter().map(|section| (section.name, section.rows.iter().map(|row| row.thing.as_str()).collect())).collect()
	}

	#[test]
	fn an_empty_field_suggests_the_main_action_then_lessons_and_lists_places_and_actions() {
		let listed = sections("  ", &sources());
		assert_eq!(things(&listed), [
			(Some("Suggested"), vec!["suggested-main", "lesson-0", "lesson-1"]),
			(Some("Places"), vec!["place-home", "place-ask", "space-calc", "space-span"]),
			(Some("Actions"), vec!["action-add-deadline", "action-add-space", "action-add-files", "action-open-ask", "action-keyboard-shortcuts", "action-settings"]),
		]);
		let add = &listed[2].rows[0].run;
		assert_eq!(add, &Run::Go(Place::Space { id: "span".into(), page: SpacePage::Deadlines }), "Add a deadline acts in the space on screen");
	}

	#[test]
	fn typed_words_put_the_study_row_first_and_open_ask_last() {
		let listed = sections("lim", &sources());
		assert_eq!(things(&listed), [(None, vec!["study"]), (Some("Lessons"), vec!["lesson-0"]), (Some("Topics"), vec!["topic-t_lim"]), (None, vec!["open-ask-with"])]);
		assert_eq!((listed[0].rows[0].words.as_ref(), listed[3].rows[0].words.as_ref()), ("Study “lim”", "Open Ask with “lim”"));
	}

	#[test]
	fn a_lessons_exact_title_comes_before_the_study_row() {
		let listed = sections("chain RULE ", &sources());
		assert_eq!(things(&listed)[0], (None, vec!["lesson-2", "study"]));
	}

	#[test]
	fn a_word_start_ranks_after_a_start_and_before_a_match_inside() {
		let listed = sections("rat", &sources());
		assert_eq!(things(&listed)[1], (Some("Topics"), vec!["topic-t_rates"]));
		assert_eq!((rank("related rates", "rel"), rank("related rates", "rat"), rank("separate", "rat")), (Some(0), Some(1), Some(2)));
	}

	#[test]
	fn a_spaces_pages_are_rows_only_for_words_past_its_name() {
		let pages = |typed: &str| sections(typed, &sources()).into_iter().find(|section| section.name == Some("Places")).map(|section| section.rows.into_iter().map(|row| row.thing).collect::<Vec<_>>());
		assert_eq!(pages("spanish"), Some(vec!["space-span".to_owned()]));
		assert_eq!(pages("files"), Some(vec!["space-calc-files".to_owned(), "space-span-files".to_owned()]));
	}
}
