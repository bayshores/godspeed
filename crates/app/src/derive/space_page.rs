//! The space page worked out from its records, with no look in it: the large words at its left and
//! where those words and the panel sit in a window of any size.

use gpui_kit::SharedString;

use crate::derive::one_window::{ContinueHero, left_chats};
use crate::derive::progress::last_worked_words;
use crate::derive::search::LessonSummary;
use crate::derive::time_left;
use crate::pages::{Place, SpacePage};
use crate::records::deadlines::Deadline;
use crate::records::progress::{DeadlineProgress, LessonRow, SpaceProgress};

/// At most this many deadlines show as rows under the nearest one.
pub(crate) const MORE_ROWS: usize = 3;

/// One deadline as the page names it: its name and its day ("in 3 days", "3 days late").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineLine {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	/// None for a deadline with no day.
	pub(crate) day: Option<SharedString>,
}

/// The large words at the page's left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Large {
	/// The nearest deadline, how ready the learner is for it when that is known, the teacher's note
	/// on the space, and the other deadlines in the order they are due.
	Deadline { nearest: DeadlineLine, ready: Option<SharedString>, note: Option<SharedString>, more: Vec<DeadlineLine> },
	/// No deadline: the space's name, and the teacher's note on it or else when it was last worked
	/// in ("Last worked yesterday").
	Space { name: SharedString, last: Option<SharedString>, note: Option<SharedString> },
	/// Nothing in the space yet: one question, with starts under it.
	Empty,
}

/// The question an empty space asks.
pub(crate) const EMPTY_QUESTION: &str = "What are you working toward?";

/// What a space holds, besides its deadlines, that its large words depend on.
pub(crate) struct Held<'a> {
	/// When its newest chat was last worked in, as the record writes it.
	pub(crate) last: Option<&'a str>,
	/// Its sidebar lists nothing (`Listed`): no chat, file or made thing.
	pub(crate) nothing: bool,
	/// What the teacher last wrote about the space.
	pub(crate) note: Option<&'a SharedString>,
}

impl<'a> Held<'a> {
	/// What the space `space_id` holds, from its progress and every chat's summary.
	pub(crate) fn of(space_id: &str, progress: &'a SpaceProgress, chats: &'a [LessonSummary]) -> Held<'a> {
		let in_space = chats.iter().filter(|chat| chat.space_id.as_deref() == Some(space_id));
		Held {
			// A plain chat counts as working in the space, as a lesson does.
			last: progress.lessons.iter().map(|lesson| lesson.updated_at.as_str()).chain(in_space.map(|chat| chat.updated_at.as_ref())).max(),
			nothing: Listed::of(space_id, progress, chats).count() == 0,
			note: progress.note.as_ref().map(|note| &note.text),
		}
	}
}

/// What a space's sidebar lists, counted without Find: its chats, the rows `left_chats` gives it,
/// newest first, and its other rows (its files, the teacher's among them under Made, so they need
/// no count of their own, its mocks and its notes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
	pub(crate) chats: Vec<SharedString>,
	pub(crate) others: usize,
}

impl Listed {
	/// What the space `space_id` lists, from its progress and every chat's summary.
	pub(crate) fn of(space_id: &str, progress: &SpaceProgress, chats: &[LessonSummary]) -> Listed {
		let lessons: Vec<&LessonRow> = progress.lessons.iter().collect();
		let ids = left_chats(chats, &lessons, space_id, "", None).0.into_iter().map(|row| row.id).collect();
		Listed { chats: ids, others: progress.space_files.len() + progress.made_mocks.len() + progress.notes.len() }
	}

	/// How many things it lists.
	pub(crate) fn count(&self) -> usize {
		self.chats.len() + self.others
	}

	/// Whether the sidebar opens by itself before the learner picks open or shut for the space: once
	/// it lists two things, so a space with one chat shows only that chat.
	pub(crate) fn opens_sidebar(&self) -> bool {
		self.count() >= 2
	}
}

/// Where opening the space `space_id` lands: its one chat when that chat is all its sidebar lists
/// (`Listed`), else its page. `read` is its progress and every chat's summary; until both are read
/// what it holds is unknown, and it lands on its page. `removed` is a chat or mock just removed,
/// which `read` may still hold, so it is left out.
pub(crate) fn landing(space_id: &SharedString, read: Option<(&SpaceProgress, &[LessonSummary])>, removed: Option<&str>) -> Place {
	let only_chat = read.and_then(|(progress, chats)| {
		let listed = Listed::of(space_id, progress, chats);
		let removed_mocks = progress.made_mocks.iter().filter(|mock| Some(mock.id.as_ref()) == removed).count();
		let mut left = listed.chats.into_iter().filter(|chat| Some(chat.as_ref()) != removed);
		match (left.next(), left.next(), listed.others - removed_mocks) {
			(Some(chat), None, 0) => Some(chat),
			_ => None,
		}
	});
	only_chat.map_or_else(|| Place::Space { id: space_id.clone(), page: SpacePage::Progress }, Place::SavedLesson)
}

/// Whether the space holds nothing at all: no open deadline, chat, file, made thing or note. Its
/// page then asks one question over the Ask box, and its sidebar stays shut.
pub(crate) fn empty_page(open: &[&Deadline], held: &Held<'_>) -> bool {
	open.is_empty() && held.nothing && held.note.is_none()
}

/// The page's words, which a tab switch slides: the large words and the lesson tile's name and
/// how far along it is ("2 of 5").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceWords {
	pub(crate) large: Large,
	pub(crate) lesson: Option<(SharedString, Option<SharedString>)>,
	/// The reviews due, which the panel's Quick check row counts.
	pub(crate) due: usize,
}

impl SpaceWords {
	pub(crate) fn of(large: Large, hero: Option<&ContinueHero>, due: usize) -> SpaceWords {
		let lesson = hero.map(|hero| (hero.title.clone(), hero.blocks.map(|count| format!("{} of {}", count.done, count.total).into())));
		SpaceWords { large, lesson, due }
	}
}

/// The large words for a space whose open deadlines are `open`, in the order they are due.
pub(crate) fn large(name: &SharedString, open: &[&Deadline], progress: &[DeadlineProgress], held: &Held<'_>, now_ms: i64) -> Large {
	if empty_page(open, held) {
		return Large::Empty;
	}
	let note = held.note.cloned();
	let Some(at) = time_left::nearest_at(open, now_ms) else {
		// The note takes the place of when the space was last worked in.
		let last = if note.is_some() { None } else { held.last.and_then(|at| last_worked_words(at, now_ms)).map(SharedString::from) };
		return Large::Space { name: name.clone(), last, note };
	};
	let line = |deadline: &Deadline| DeadlineLine {
		id: deadline.id.clone(),
		title: deadline.name.clone(),
		day: deadline.due_ms.map(|due| time_left::day_words(due, now_ms).into()),
	};
	let nearest = open[at];
	let ready = progress.iter().find(|p| p.id == nearest.id).and_then(ready_words);
	let more = open.iter().enumerate().filter(|(index, _)| *index != at).map(|(_, deadline)| line(deadline)).collect();
	Large::Deadline { nearest: line(nearest), ready, note, more }
}

/// "You are 65% ready", or for homework "2 of 7 done"; None while neither is known.
fn ready_words(progress: &DeadlineProgress) -> Option<SharedString> {
	match (progress.problems, progress.ready) {
		(Some(problems), _) if problems.total > 0 => Some(format!("{} of {} done", problems.done, problems.total).into()),
		(_, Some(ready)) => Some(format!("You are {}% ready", (ready * 100.).round()).into()),
		_ => None,
	}
}

/// Under this width the words and the panel stand in one column.
pub(crate) const NARROW: f32 = 1200.;
/// The panel's width.
pub(crate) const PANEL_W: f32 = 558.;
/// From the window's left to the words, and from the panel to the window's right, in a window
/// 1440 wide; a wider one centers the page.
const SIDE: (f32, f32) = (120., 121.);
/// The widest the words and panel stand apart, from the words' left to the panel's right.
const WIDEST: f32 = 1199.;
/// The narrowest the words get beside the panel, and the room between them.
const WORDS_LEAST: f32 = 360.;
const BETWEEN: f32 = 40.;
/// One column: the room under the words, and the least room at each side.
const STACK_GAP: f32 = 40.;
const COLUMN_SIDE: f32 = 25.;
/// The least room above and below the page; a page taller than its window scrolls.
const END_ROOM: f32 = 24.;

/// A box, in pixels from the top left of the room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
}

/// Where the words and the panel sit, and how tall the page is (its window's height, or more when
/// it scrolls).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
	pub(crate) words: Rect,
	pub(crate) panel: Rect,
	pub(crate) height: f32,
}

/// The page in a room `w` by `h`, with words `words_h` and a panel `panel_h` tall, `stacked` of
/// the way from side by side (0) to one column (1). On the way the parts move down early and
/// sideways late, so they never cross. `hang` of the words' height is the teacher's note unfolded
/// below its line: the page is centered without it, so the words above it never move as it
/// unfolds, and only what is under it travels down.
fn layout(w: f32, h: f32, (words_h, panel_h, hang, words_to): (f32, f32, f32, f32), stacked: f32) -> Layout {
	let middle = |part: f32| ((h - part) / 2.).max(END_ROOM);
	let folded = words_h - hang;
	// Side by side. A window too narrow for it (only ever on the way to one column) narrows the
	// sides and then the panel, never the words.
	let side = ((w - PANEL_W - WORDS_LEAST - BETWEEN) / 2.).clamp(COLUMN_SIDE, SIDE.0);
	let room = (w - side - side * SIDE.1 / SIDE.0).max(0.);
	let span = room.min(WIDEST);
	let left = side + (room - span) / 2.;
	let panel_w = PANEL_W.min(span - WORDS_LEAST - BETWEEN).max(0.);
	let beside_panel = Rect { x: left + span - panel_w, y: middle(panel_h), w: panel_w, h: panel_h };
	let beside_words = Rect { x: left, y: middle(folded), w: (beside_panel.x - BETWEEN - left).max(0.), h: words_h };
	// One column, under the words' height they glide to: while a tab switch carries the layout to
	// one column, the words it replaces are still shrinking away.
	let column_w = PANEL_W.min(w - 2. * COLUMN_SIDE).max(0.);
	let column_left = (w - column_w) / 2.;
	let top = middle(words_to - hang + STACK_GAP + panel_h);
	let column_words = Rect { x: column_left, y: top, w: column_w, h: words_h };
	let column_panel = Rect { x: column_left, y: top + words_to + STACK_GAP, w: column_w, h: panel_h };

	// Sideways waits until the parts are nearly clear of each other up and down: the room between
	// them side by side is under a tenth of the way they travel across, so the curves are quartic.
	let (sideways, down) = (stacked.powi(4), down_of(f64::from(stacked)) as f32);
	let at = |a: Rect, b: Rect| Rect { x: a.x + (b.x - a.x) * sideways, y: a.y + (b.y - a.y) * down, w: a.w + (b.w - a.w) * sideways, h: a.h };
	let (words, panel) = (at(beside_words, column_words), at(beside_panel, column_panel));
	let height = h.max(words.y + words.h + END_ROOM).max(panel.y + panel.h + END_ROOM);
	Layout { words, panel, height }
}

/// The file pane's room from the window's right and foot while it stands beside the page, and from
/// the top bar.
const PANE_SIDE: f32 = 16.;
const PANE_TOP: f32 = 8.;

/// Whether a page `room` wide keeps the panel's room beside a file pane `pane_w` wide at its right,
/// the panel `grow` times wider at a larger text size; with less, the open file covers the page.
pub(crate) fn fits_beside(room: f32, pane_w: f32, grow: f32) -> bool {
	room - pane_w - PANE_SIDE >= (PANEL_W + 2. * COLUMN_SIDE) * grow
}

/// Where the file pane stands in a room `w` by `h` under the top bar, and how wide the page beside
/// it is. `open` goes from gone (0) to open (1): it comes in from the window's right edge. `cover`
/// goes from beside the page (0), `pane_w` wide at the right, to over the whole page (1), with the
/// page's own margins. Either way it keeps the room at its foot above `corner`, the corner card's
/// room, as it keeps it above the window's foot. A spring's overshoot of `cover` is held, so the page
/// never grows past the window.
pub(crate) fn file_pane((w, h): (f32, f32), pane_w: f32, (open, cover): (f32, f32), corner: f32) -> (Rect, f32) {
	let cover = cover.clamp(0., 1.);
	let mix = |beside: f32, over: f32| beside + (over - beside) * cover;
	let (width, right) = (mix(pane_w, (w - 2. * COLUMN_SIDE).max(0.)), mix(PANE_SIDE, COLUMN_SIDE));
	let (top, bottom) = (mix(PANE_TOP, END_ROOM), mix(PANE_SIDE, END_ROOM) + corner);
	let pane = Rect { x: w - (width + right) * open, y: top, w: width, h: (h - top - bottom).max(0.) };
	(pane, w - (pane_w + PANE_SIDE) * open * (1. - cover))
}

/// Where the page comes to rest at width `w`: side by side (0) or one column (1), at a larger text
/// size (`grow`) as a window that much narrower would. An `empty` space is one column at every
/// width, so its one question stands over the Ask box.
pub(crate) fn stacked_at(w: f32, empty: bool, grow: f32) -> f32 {
	if empty || w / grow < NARROW { 1. } else { 0. }
}

/// How far down the parts are on the way to one column, at `stacked`.
pub(crate) fn down_of(stacked: f64) -> f64 {
	1. - up_of(stacked)
}

/// How far up the parts are, what `down_of` leaves: near side by side it is small, where a float
/// keeps every step a switch begins with.
pub(crate) fn up_of(stacked: f64) -> f64 {
	(1. - stacked).powi(4)
}

/// The `stacked` at which the parts are `up` of the way up: a tab switch carries them down at the
/// pace of the panel's parts that come and go with it, so what is under those moves one way.
pub(crate) fn stacked_for_up(up: f32) -> f32 {
	1. - up.clamp(0., 1.).powf(0.25)
}

/// The parts' heights `drawn` takes before a page's first layout: about those of a usual page.
pub(crate) const STARTING_HEIGHTS: (f32, f32, f32, f32) = (172., 210., 0., 172.);

/// The page in a room `w` by `h` as drawn: where its parts sit at one size, and how much larger a
/// very wide window draws them about the page's top left corner. A larger text size (`grow`, 1 at the usual one) lays the page out as a window `grow` times
/// narrower would at the usual size, then `grow` times larger, so each part holds as many words.
pub(crate) fn drawn(w: f32, h: f32, (words_h, panel_h, hang, words_to): (f32, f32, f32, f32), stacked: f32, grow: f32) -> (Layout, f32) {
	let (w, h) = (w / grow, h / grow);
	let (words_h, panel_h, hang, words_to) = (words_h / grow, panel_h / grow, hang / grow, words_to / grow);
	// An unfolding note grows the page no size, so nothing above it moves.
	let up = size_up(w, h, (words_h - hang).max(panel_h));
	(layout(w / up, h / up, (words_h, panel_h, hang, words_to), stacked).scaled(grow), up)
}

impl Layout {
	fn scaled(self, by: f32) -> Layout {
		Layout { words: self.words.scaled(by), panel: self.panel.scaled(by), height: self.height * by }
	}
}

impl Rect {
	/// The box drawn `up` times larger about the room's top left corner.
	pub(crate) fn scaled(self, up: f32) -> Rect {
		Rect { x: self.x * up, y: self.y * up, w: self.w * up, h: self.h * up }
	}
}

/// How much larger a very wide window draws the page: from 1 at 1600 wide to about 1.17 at 2000,
/// and only as far as the window's height leaves room for the taller of the page's two parts
/// (`tallest`, at 1).
fn size_up(w: f32, h: f32, tallest: f32) -> f32 {
	const FROM: f32 = 1600.;
	const TO: f32 = 2000.;
	const MOST: f32 = 1.17;
	let by_width = 1. + (MOST - 1.) * ((w - FROM) / (TO - FROM)).clamp(0., 1.);
	let by_height = if tallest > 0. { (h - 2. * END_ROOM) / tallest } else { MOST };
	by_width.min(by_height).max(1.)
}

/// Whether the words and the panel are clear of each other and inside the page.
#[cfg(test)]
fn parts_clear(layout: &Layout, w: f32) -> bool {
	let (a, b) = (layout.words, layout.panel);
	let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
	let inside = |r: Rect| r.x >= 0. && r.y >= 0. && r.x + r.w <= w + 0.5 && r.y + r.h <= layout.height + 0.5;
	apart && inside(a) && inside(b)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::progress::Count;

	#[test]
	fn a_larger_text_size_lays_the_page_out_as_a_narrower_window_drawn_larger() {
		let heights = (180., 220., 0., 180.);
		let (usual, _) = drawn(720., 450., heights, 1., 1.);
		let (twice, _) = drawn(1440., 900., (360., 440., 0., 360.), 1., 2.);
		assert_eq!(twice.words, usual.words.scaled(2.));
		assert_eq!(twice.panel, usual.panel.scaled(2.));
	}

	#[test]
	fn the_file_pane_stands_beside_the_page_where_the_panel_fits_and_covers_it_elsewhere() {
		assert!(fits_beside(992., 368., 1.) && !fits_beside(991., 368., 1.) && !fits_beside(992., 368., 2.), "992 is the narrowest a page keeps the panel beside the pane");
		let (beside, page_w) = file_pane((1440., 800.), 368., (1., 0.), 0.);
		assert_eq!((beside, page_w), (Rect { x: 1056., y: 8., w: 368., h: 776. }, 1056.));
		let (over, page_w) = file_pane((720., 800.), 368., (1., 1.), 0.);
		assert_eq!((over, page_w), (Rect { x: 25., y: 24., w: 670., h: 752. }, 720.), "over the page it takes the page's room and margins");
	}

	#[test]
	fn the_file_pane_comes_in_from_the_right_edge_and_ends_above_the_corner_cards() {
		for cover in [0., 1.] {
			let (gone, page_w) = file_pane((720., 800.), 368., (0., cover), 0.);
			assert_eq!((gone.x, page_w), (720., 720.), "a closed pane stands past the window's right edge");
			let (half, _) = file_pane((720., 800.), 368., (0.5, cover), 0.);
			assert!(half.x > file_pane((720., 800.), 368., (1., cover), 0.).0.x && half.x < 720., "half open, the pane is on its way: {half:?}");
		}
		let (above, _) = file_pane((720., 800.), 368., (1., 1.), 200.);
		assert_eq!(above.y + above.h, 576., "over the page, the pane ends its 24 of room above 200 of corner card");
		let (beside, _) = file_pane((1440., 800.), 368., (1., 0.), 200.);
		assert_eq!(beside.y + beside.h, 584., "beside the page, the pane ends its 16 of room above 200 of corner card");
	}

	#[test]
	fn crossing_992_the_pane_and_the_page_glide_between_beside_and_over() {
		let at = |cover: f32| file_pane((992., 800.), 368., (1., cover), 0.);
		let ((beside, beside_w), (half, half_w), (over, over_w)) = (at(0.), at(0.5), at(1.));
		assert!(beside.x > half.x && half.x > over.x && beside.w < half.w && half.w < over.w, "the pane widens over the page on the way: {beside:?} {half:?} {over:?}");
		assert!(beside_w < half_w && half_w < over_w && over_w == 992., "the page widens under it: {beside_w} {half_w} {over_w}");
	}

	fn deadline(id: &str, due_ms: Option<i64>) -> Deadline {
		Deadline {
			id: id.into(),
			space_id: "spc".into(),
			space_name: "Math".into(),
			name: format!("Name {id}").into(),
			kind: "exam".into(),
			date: String::new(),
			time: None,
			due_ms,
			done_at: None,
		}
	}

	fn progress(id: &str, ready: Option<f64>, problems: Option<Count>) -> DeadlineProgress {
		DeadlineProgress {
			id: id.into(),
			date: String::new(),
			days_until: 0,
			done: false,
			has_files: false,
			file_facts: 0,
			can_take_mock: false,
			topics: Vec::new(),
			ready,
			problems,
			continue_study: None,
			continue_study_chat_id: None,
			continue_homework: None,
			continue_next: None,
			continue_in: None,
			study_ended_today: false,
			work_on_next: Vec::new(),
		}
	}

	const DAY: i64 = 86_400_000;
	const NOW: i64 = 1_765_000_000_000;

	const HOLDS: Held<'static> = Held { last: None, nothing: false, note: None };

	#[test]
	fn a_space_with_no_deadline_shows_its_name_and_when_it_was_last_worked_in() {
		let yesterday = gs_base::time::iso(NOW - DAY);
		let held = Held { last: Some(&yesterday), nothing: false, note: None };
		let last = Some("Last worked yesterday".into());
		assert_eq!(large(&"Spanish".into(), &[], &[], &held, NOW), Large::Space { name: "Spanish".into(), last, note: None });
		assert_eq!(large(&"Spanish".into(), &[], &[], &HOLDS, NOW), Large::Space { name: "Spanish".into(), last: None, note: None });
	}

	#[test]
	fn the_teachers_note_takes_the_place_of_last_worked_and_sits_under_how_ready() {
		let (yesterday, note) = (gs_base::time::iso(NOW - DAY), SharedString::from("Irregular stems are next."));
		let held = Held { last: Some(&yesterday), nothing: false, note: Some(&note) };
		assert_eq!(large(&"Spanish".into(), &[], &[], &held, NOW), Large::Space { name: "Spanish".into(), last: None, note: Some(note.clone()) });
		let soon = deadline("soon", Some(NOW + DAY));
		let Large::Deadline { ready, note: shown, .. } = large(&"Spanish".into(), &[&soon], &[progress("soon", Some(0.4), None)], &held, NOW) else { panic!() };
		assert_eq!((ready.as_deref(), shown), (Some("You are 40% ready"), Some(note.clone())));
		let only_note = Held { last: None, nothing: true, note: Some(&note) };
		assert!(matches!(large(&"Spanish".into(), &[], &[], &only_note, NOW), Large::Space { .. }), "a space with a note is not empty");
	}

	#[test]
	fn a_space_holds_nothing_until_a_chat_of_its_own_comes() {
		let chat = |space: &str| LessonSummary { id: "chat_a".into(), title: "Limits".into(), space_id: Some(space.into()), updated_at: "2026-12-16T10:00:00Z".into(), folder: None };
		let (bare, others) = (SpaceProgress::default(), [chat("spc_other")]);
		let held = Held::of("spc_new", &bare, &others);
		assert!(held.nothing && empty_page(&[], &held), "another space's chat counts in this one");
		let own = [chat("spc_new")];
		let held = Held::of("spc_new", &bare, &own);
		assert!(!held.nothing && !empty_page(&[], &held), "a chat of its own does not count");
		assert_eq!(held.last, Some("2026-12-16T10:00:00Z"));
		let soon = deadline("soon", Some(NOW + DAY));
		assert!(!empty_page(&[&soon], &Held::of("spc_new", &bare, &others)), "a space with a deadline is empty");
	}

	#[test]
	fn the_sidebar_opens_by_itself_once_the_space_lists_two_things() {
		let chat = |id: &str, space: &str| LessonSummary { id: id.to_owned().into(), title: "Limits".into(), space_id: Some(space.into()), updated_at: "2026-12-16T10:00:00Z".into(), folder: None };
		let bare = SpaceProgress::default();
		assert_eq!(Listed::of("spc_new", &bare, &[]), Listed { chats: Vec::new(), others: 0 });
		let one = [chat("chat_a", "spc_new"), chat("chat_b", "spc_other")];
		let listed = Listed::of("spc_new", &bare, &one);
		assert_eq!(listed, Listed { chats: vec!["chat_a".into()], others: 0 }, "another space's chat is listed in this one");
		assert!(!listed.opens_sidebar(), "a space with one chat opened its sidebar");
		// A lesson of the space and its chat summary are one row.
		let lessons = SpaceProgress::from_payload(&gs_json::json!({ "lessons": [{ "chatId": "chat_a", "title": "Limits" }, { "chatId": "chat_c", "title": "Series" }] }));
		let listed = Listed::of("spc_new", &lessons, &one);
		assert_eq!(listed.chats, [SharedString::from("chat_a"), "chat_c".into()]);
		assert!(listed.opens_sidebar(), "two chats kept the sidebar shut");
		let file = crate::records::files::parse_space_file(&gs_json::json!({ "id": "f1", "name": "Notes.pdf", "relPath": "Notes.pdf", "kind": "study", "origin": "folder", "status": "ready" }));
		let with_file = SpaceProgress { space_files: vec![file], ..SpaceProgress::default() };
		let listed = Listed::of("spc_new", &with_file, &one);
		assert_eq!(listed, Listed { chats: vec!["chat_a".into()], others: 1 });
		assert!(listed.opens_sidebar(), "a chat and a file kept the sidebar shut");
	}

	#[test]
	fn a_space_that_lists_only_one_chat_opens_into_it() {
		let chat = |id: &str| LessonSummary { id: id.to_owned().into(), title: "Limits".into(), space_id: Some("spc_new".into()), updated_at: "2026-12-16T10:00:00Z".into(), folder: None };
		let space: SharedString = "spc_new".into();
		let page = Place::Space { id: space.clone(), page: SpacePage::Progress };
		let bare = SpaceProgress::default();
		assert_eq!(landing(&space, Some((&bare, &[])), None), page, "an empty space opened somewhere but its page");
		assert_eq!(landing(&space, Some((&bare, &[chat("chat_a")])), None), Place::SavedLesson("chat_a".into()));
		assert_eq!(landing(&space, None, None), page, "a space not read yet opened into a chat");
		assert_eq!(landing(&space, Some((&bare, &[chat("chat_a"), chat("chat_b")])), None), page, "a space with two chats opened into one");
		// A lesson of the space and its chat summary are one chat.
		let lesson = SpaceProgress::from_payload(&gs_json::json!({ "lessons": [{ "chatId": "chat_a", "title": "Limits" }] }));
		assert_eq!(landing(&space, Some((&lesson, &[chat("chat_a")])), None), Place::SavedLesson("chat_a".into()));
		assert_eq!(landing(&space, Some((&lesson, &[])), None), Place::SavedLesson("chat_a".into()), "a lesson with no summary yet is still the space's one chat");
		let file = crate::records::files::parse_space_file(&gs_json::json!({ "id": "f1", "name": "Notes.pdf", "relPath": "Notes.pdf", "kind": "study", "origin": "folder", "status": "ready" }));
		let with_file = SpaceProgress { space_files: vec![file.clone()], ..SpaceProgress::default() };
		assert_eq!(landing(&space, Some((&with_file, &[chat("chat_a")])), None), page, "a space with a chat and a file opened into the chat");
		let only_file = SpaceProgress { space_files: vec![file], ..SpaceProgress::default() };
		assert_eq!(landing(&space, Some((&only_file, &[])), None), page, "a space with one file opened somewhere but its page");
		// A chat or mock just removed, which what is read may still hold, is left out.
		assert_eq!(landing(&space, Some((&lesson, &[chat("chat_a")])), Some("chat_a")), page, "a space opened into the chat just removed");
		assert_eq!(landing(&space, Some((&bare, &[chat("chat_a"), chat("chat_b")])), Some("chat_a")), Place::SavedLesson("chat_b".into()));
		let mock = crate::records::progress::MadeMock::from_summaries(&[gs_json::json!({ "id": "m1", "n": 1, "state": "running", "format": { "questions": 5 } })], &std::collections::HashMap::new(), "Probability");
		let with_mock = SpaceProgress { made_mocks: mock, ..SpaceProgress::default() };
		assert_eq!(landing(&space, Some((&with_mock, &[chat("chat_a")])), None), page, "a space with a chat and a mock opened into the chat");
		assert_eq!(landing(&space, Some((&with_mock, &[chat("chat_a")])), Some("m1")), Place::SavedLesson("chat_a".into()), "the mock just removed still kept the space on its page");
	}

	#[test]
	fn an_empty_space_stands_in_one_column_at_every_width() {
		assert_eq!((stacked_at(1440., false, 1.), stacked_at(1100., false, 1.), stacked_at(1440., false, 1.25)), (0., 1., 1.));
		assert_eq!((stacked_at(1440., true, 1.), stacked_at(2200., true, 1.)), (1., 1.));
	}

	#[test]
	fn a_space_with_nothing_in_it_asks_one_question_until_it_has_a_deadline() {
		let nothing = Held { last: None, nothing: true, note: None };
		assert_eq!(large(&"Spanish".into(), &[], &[], &nothing, NOW), Large::Empty);
		let soon = deadline("soon", Some(NOW + DAY));
		assert!(matches!(large(&"Spanish".into(), &[&soon], &[], &nothing, NOW), Large::Deadline { .. }));
	}

	#[test]
	fn the_nearest_deadline_still_to_come_leads_and_the_rest_follow_in_order() {
		let (late, soon, later) = (deadline("late", Some(NOW - 3 * DAY)), deadline("soon", Some(NOW + 3 * DAY)), deadline("later", Some(NOW + 9 * DAY)));
		let Large::Deadline { nearest, ready, more, .. } = large(&"Math".into(), &[&late, &soon, &later], &[progress("soon", Some(0.654), None)], &HOLDS, NOW) else {
			panic!("a deadline leads");
		};
		assert_eq!(nearest.id.as_ref(), "soon");
		assert_eq!(ready.as_deref(), Some("You are 65% ready"));
		assert_eq!(more.iter().map(|line| line.id.as_ref()).collect::<Vec<_>>(), ["late", "later"]);
		assert!(more[0].day.as_deref().is_some_and(|day| day.ends_with("late")), "{:?}", more[0].day);
	}

	#[test]
	fn homework_counts_its_problems_and_an_unknown_readiness_shows_nothing() {
		let homework = deadline("hw", Some(NOW + DAY));
		let done = Some(Count { done: 2, total: 7 });
		let Large::Deadline { ready, .. } = large(&"Math".into(), &[&homework], &[progress("hw", Some(0.5), done)], &HOLDS, NOW) else { panic!() };
		assert_eq!(ready.as_deref(), Some("2 of 7 done"));
		let Large::Deadline { ready, .. } = large(&"Math".into(), &[&homework], &[progress("hw", None, None)], &HOLDS, NOW) else { panic!() };
		assert_eq!(ready, None);
	}

	#[test]
	fn with_every_deadline_missed_the_first_leads() {
		let (a, b) = (deadline("a", Some(NOW - 5 * DAY)), deadline("b", Some(NOW - DAY)));
		let Large::Deadline { nearest, more, .. } = large(&"Math".into(), &[&a, &b], &[], &HOLDS, NOW) else { panic!() };
		assert_eq!((nearest.id.as_ref(), more.len()), ("a", 1));
	}

	#[test]
	fn at_1440_the_page_sits_as_approved() {
		let at = layout(1440., 900., (172., 210., 0., 172.), 0.);
		assert_eq!(at.panel, Rect { x: 761., y: 345., w: 558., h: 210. });
		assert_eq!((at.words.x, at.words.y), (120., 364.));
	}

	#[test]
	fn a_very_wide_window_centers_the_page() {
		let at = layout(2200., 900., (172., 210., 0., 172.), 0.);
		let (left, right) = (at.words.x, 2200. - at.panel.x - at.panel.w);
		assert!((left - right).abs() < 1.5, "{left} {right}");
	}

	#[test]
	fn a_narrow_page_is_one_column_in_the_middle() {
		let at = layout(841., 700., (172., 210., 0., 172.), 1.);
		assert_eq!(at.panel, Rect { x: 141.5, y: 351., w: 558., h: 210. });
		assert_eq!(layout(500., 700., (172., 210., 0., 172.), 1.).panel.w, 450.);
	}

	#[test]
	fn a_note_unfolding_moves_nothing_above_it() {
		for stacked in [0., 1.] {
			let (folded, unfolded) = (layout(1100., 900., (172., 210., 0., 172.), stacked), layout(1100., 900., (226., 210., 54., 226.), stacked));
			assert_eq!(unfolded.words.y, folded.words.y, "the words moved as the note unfolded at {stacked}");
			let below = if stacked > 0. { 54. } else { 0. };
			assert_eq!(unfolded.panel.y, folded.panel.y + below, "the panel did not stay or travel down with the note at {stacked}");
		}
	}

	#[test]
	fn a_page_taller_than_its_window_scrolls() {
		let at = layout(800., 500., (400., 300., 0., 400.), 1.);
		assert_eq!(at.words.y, END_ROOM);
		assert_eq!(at.height, END_ROOM + 400. + STACK_GAP + 300. + END_ROOM);
	}

	/// The width sweep: from 720 to 2200 wide, at two heights, at rest and on every step of the
	/// way between the two layouts, the words and the panel never overlap and stay in the page. The
	/// parts' heights include words with the teacher's note and deadline rows, and a panel that is
	/// only its Ask box.
	#[test]
	fn a_switch_carries_the_parts_down_at_the_pace_it_is_given() {
		for step in 0..=20 {
			let up = step as f32 / 20.;
			assert!((up_of(f64::from(stacked_for_up(up))) as f32 - up).abs() < 1e-4, "{up}");
		}
		// A switch out of one column begins with its parts a sliver of the way up; they move from it.
		assert!((stacked_for_up(0.005f32.powi(4)) - 0.995).abs() < 1e-4, "the first step of a switch is lost");
	}

	#[test]
	fn at_every_width_and_on_the_way_between_layouts_the_parts_never_cross() {
		for w in (720..=2200).step_by(20) {
			for h in [600., 900.] {
				for parts in [(172., 210., 0., 172.), (330., 262., 0., 330.), (110., 330., 0., 110.), (370., 262., 54., 370.), (172., 128., 0., 172.)] {
					for step in 0..=50 {
						let stacked = step as f32 / 50.;
						let at = layout(w as f32, h, parts, stacked);
						assert!(parts_clear(&at, w as f32), "{w}x{h} {parts:?} at {stacked}: {at:?}");
					}
				}
			}
		}
	}

	#[test]
	fn the_page_grows_one_size_between_1600_and_2000_as_far_as_the_height_allows() {
		assert_eq!(size_up(1440., 900., 300.), 1.);
		assert!((size_up(2000., 1100., 300.) - 1.17).abs() < 1e-4);
		let mid = size_up(1800., 1100., 300.);
		assert!(mid > 1. && mid < 1.17, "{mid}");
		assert!((size_up(2200., 400., 320.) - 1.1).abs() < 1e-4, "a short window grows it only as far as it fits");
		assert_eq!(size_up(2200., 400., 360.), 1., "nor shrinks it");
	}
}
