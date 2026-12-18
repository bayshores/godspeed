//! Pure rules for the corner cards that wait for the learner: which one card shows of those that
//! want the corner, whether it rests whole or as its title, where the notices stand beside it, which
//! missing-deadline gap shows on which page, and which overdue deadlines ask "Done?" / "Not yet".

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_base::time::DAY_MS;
use gs_core::spaces::space_gaps::Gap;

use super::space_page::Rect;
use crate::pages::{Place, SpacePage};
use crate::records::deadlines::Deadline;

/// How the corner card rests: whole, or as its title alone, which opens the whole card when pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardForm {
	Title,
	Whole,
}

/// How much room the whole card must leave between itself and the page before it takes the place
/// of its title, so a page that grows or shrinks by a few points, or a window resized back and
/// forth a little, never flips the card between its two forms.
pub(crate) const WHOLE_HOLD: f32 = 24.;

/// How far the whole corner card at `card` stands clear of the page's `parts`, as laid out at the
/// page's scroll top: the least room between it and any part, along the way the two stand apart.
/// Under nothing where a part meets it; endless with no part.
pub(crate) fn room_beside(card: Rect, parts: &[Rect]) -> f32 {
	let apart = |part: &Rect| [card.x - (part.x + part.w), part.x - (card.x + card.w), card.y - (part.y + part.h), part.y - (card.y + card.h)].into_iter().fold(f32::MIN, f32::max);
	parts.iter().map(apart).fold(f32::INFINITY, f32::min)
}

/// How the corner card rests, given how it rested (`was`) and `room`, how far the whole card would
/// stand clear of the page (`room_beside`), or None where no page tells where its parts are. A whole
/// card goes back to its title as soon as it would meet the page; a title grows to the whole card
/// only with `WHOLE_HOLD` to spare.
pub(crate) fn form_at_rest(was: CardForm, room: Option<f32>) -> CardForm {
	let needs = if was == CardForm::Whole { 0. } else { WHOLE_HOLD };
	match room {
		Some(room) if room >= needs => CardForm::Whole,
		_ => CardForm::Title,
	}
}

/// The narrowest a collapsed title row gets when yielding sideways to a page's controls, at the
/// usual text size.
const TITLE_MIN_W: f32 = 172.;
/// Breathing room between a page's rightmost active control and the collapsed title row.
const TITLE_CLEAR_GAP: f32 = 6.;

/// The widest a corner card's collapsed title row may be in a window `(vw, vh)`, `title_h` tall
/// and `margin` in from the right and bottom edges, capped at `card_w`. Where one of the page's
/// drawn `obstacles` (its words or the panel's active-controls box) crosses the title row's
/// vertical band, the row yields so it clears them instead of covering them, never shrinking
/// below `TITLE_MIN_W` grown as the text size grows its words (or `card_w` when the card itself is
/// narrower).
pub(crate) fn title_max_width((vw, vh): (f32, f32), title_h: f32, margin: f32, card_w: f32, grow: f32, obstacles: &[Rect]) -> f32 {
	let title_top = vh - margin - title_h;
	let title_bottom = vh - margin;
	let right = vw - margin;
	let min_w = (TITLE_MIN_W * grow).min(card_w);
	let mut max_w = card_w;
	for part in obstacles {
		if part.y + part.h > title_top && part.y < title_bottom {
			let clear = (right - (part.x + part.w) - TITLE_CLEAR_GAP).clamp(min_w, card_w);
			max_w = max_w.min(clear);
		}
	}
	max_w
}

/// An overdue deadline is asked about for this many days after its due moment.
pub(crate) const OVERDUE_ASK_DAYS: i64 = 7;

/// The corner cards, the most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CornerCard {
	/// What a space check changed, while it can still be undone.
	CheckResult,
	/// A space check the services propose to run.
	CheckOffer,
	/// The teacher's question about a space that looks to be missing a deadline, on its pages.
	Gap,
	/// Deadlines past their day, asking whether they are done.
	Overdue,
	/// A new version on its way, or ready.
	Update,
	/// An old setup still on the computer.
	OldSetup,
}

impl CornerCard {
	/// Whether the card is about the learner's spaces and deadlines, not the app.
	fn upkeep(self) -> bool {
		matches!(self, Self::CheckResult | Self::CheckOffer | Self::Gap | Self::Overdue)
	}
}

/// Whether `place` holds the upkeep cards back: a focused page whose pinned bottom controls would
/// sit behind a corner card (lessons, mocks, and Graph).
fn upkeep_held(place: &Place) -> bool {
	matches!(
		place,
		Place::SavedLesson(_)
			| Place::Mock { .. }
			| Place::Space { page: SpacePage::Graph, .. }
			| Place::Graph
	)
}

/// The one corner card that shows, so the page is never covered by more than one: the most urgent
/// of `wanting` that `place` lets through, upkeep cards held back on a focused page and the app's own
/// cards while onboarding is open. When it is answered it no longer wants the corner, and the next
/// takes its place.
pub(crate) fn card_to_show(wanting: impl IntoIterator<Item = CornerCard>, place: &Place, onboarding: bool) -> Option<CornerCard> {
	let held = upkeep_held(place);
	wanting.into_iter().filter(|card| if card.upkeep() { !held } else { !onboarding }).min()
}

/// Whether the notices that leave by themselves stack over the corner card in the corner rather than
/// stand centered at the window's foot: when a notice at its widest, `notice` wide and centered in a
/// window `window` wide, would come nearer than `gap` to the card, `card` wide and `margin` in from
/// the window's right edge.
pub(crate) fn notices_over_the_card(window: f32, notice: f32, card: f32, margin: f32, gap: f32) -> bool {
	(window + notice) / 2. + gap > window - margin - card
}

/// The line sent to the teacher when the learner asks to update `space_name`.
pub(crate) fn update_line(space_name: &str) -> String {
	format!("Update {space_name}")
}

/// The one missing-deadline gap whose floating corner card shows on `place`: the first of `gaps`
/// whose space is in `open_spaces`, not already handed to the teacher (`updated`), and at home on
/// `place`: that space's page or one of its plugin tabs.
pub(crate) fn gap_to_show<'a>(
	gaps: &'a [Gap],
	place: &Place,
	open_spaces: &HashSet<&str>,
	updated: &HashSet<SharedString>,
) -> Option<&'a Gap> {
	let at_home = |gap: &Gap| match place {
		Place::Plugin { space: id, .. } | Place::Space { id, page: SpacePage::Progress } => id.as_ref() == gap.space_id.as_str(),
		_ => false,
	};
	gaps.iter()
		.find(|gap| open_spaces.contains(gap.space_id.as_str()) && !updated.contains(gap.key.as_str()) && at_home(gap))
}

/// The overdue deadlines to ask about: open, past due by at most a week, and not answered "Not
/// yet", oldest first.
pub(crate) fn overdue_to_ask<'a>(open: &'a [Deadline], asked: &[SharedString], now_ms: i64) -> Vec<&'a Deadline> {
	let mut due: Vec<&Deadline> = open
		.iter()
		.filter(|deadline| {
			let Some(due_ms) = deadline.due_ms else { return false };
			let late = now_ms - due_ms;
			deadline.done_at.is_none() && late > 0 && late <= OVERDUE_ASK_DAYS * DAY_MS && !asked.iter().any(|id| id == &deadline.id)
		})
		.collect();
	due.sort_by_key(|deadline| deadline.due_ms.unwrap_or(i64::MAX));
	due
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;

	fn rhythm(space_id: &str, key: &str) -> Gap {
		Gap {
			space_id: space_id.to_owned(),
			key: key.to_owned(),
			title: "Homework in CSE 21 this week?".to_owned(),
			line: "It came every week. None is on record after HW6.".to_owned(),
			kind: Some("homework".to_owned()),
			day: Some("2026-11-23".to_owned()),
			name: Some("HW7".to_owned()),
			label: Some("HW7?".to_owned()),
			answer: "None this week".to_owned(),
			close: false,
			agent_line: String::new(),
		}
	}

	fn quiet_space(space_id: &str, key: &str, close: bool) -> Gap {
		Gap {
			space_id: space_id.to_owned(),
			key: key.to_owned(),
			title: if close { "Is CSE 29 over?" } else { "Nothing coming up in CSE 29" }.to_owned(),
			line: "Test 2 was the last, 2 days ago.".to_owned(),
			kind: None,
			day: None,
			name: None,
			label: None,
			answer: if close { "Still going" } else { "Nothing new" }.to_owned(),
			close,
			agent_line: String::new(),
		}
	}

	fn deadline(id: &str, due: &str, done_at: Option<i64>) -> Deadline {
		Deadline {
			id: id.into(),
			space_id: "spc_21".into(),
			space_name: "CSE 21".into(),
			name: id.into(),
			kind: "homework".into(),
			date: due[..10].to_owned(),
			time: None,
			due_ms: parse_date(due),
			done_at,
		}
	}

	#[test]
	fn a_gap_shows_on_its_spaces_page_and_plugin_tabs_only() {
		let open: HashSet<&str> = ["spc_21", "spc_29"].into_iter().collect();
		let none = HashSet::new();
		let gaps = [rhythm("spc_21", "spc_21:hw6:1"), quiet_space("spc_29", "spc_29:t2:recent", false)];
		// The "+" page is in no space, so no gap shows there.
		assert_eq!(gap_to_show(&gaps, &Place::NewSpace, &open, &none), None);
		// A space's page shows its own space's gap in the corner.
		assert_eq!(gap_to_show(&gaps, &Place::Space { id: "spc_21".into(), page: SpacePage::Progress }, &open, &none).map(|g| g.key.as_str()), Some("spc_21:hw6:1"));
		assert_eq!(gap_to_show(&gaps, &Place::Space { id: "spc_29".into(), page: SpacePage::Progress }, &open, &none).map(|g| g.key.as_str()), Some("spc_29:t2:recent"));
		// A space's plugin tab still surfaces that space's floating corner gap card.
		let plugin = Place::Plugin { space: "spc_29".into(), plugin: "p".into() };
		assert_eq!(gap_to_show(&gaps, &plugin, &open, &none).map(|g| g.key.as_str()), Some("spc_29:t2:recent"));
		let own_plugin = Place::Plugin { space: "spc_21".into(), plugin: "p".into() };
		assert_eq!(gap_to_show(&gaps, &own_plugin, &open, &none).map(|g| g.key.as_str()), Some("spc_21:hw6:1"));
		// Pages of no space show none.
		assert_eq!(gap_to_show(&gaps, &Place::Settings, &open, &none), None);
		// Nor do a space's other pages, or the focused pages of lessons, mocks and Graph.
		assert_eq!(gap_to_show(&gaps, &Place::SavedLesson("chat_1".into()), &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::Mock { space: "spc_21".into(), mock: "m1".into() }, &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::Space { id: "spc_21".into(), page: SpacePage::Graph }, &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::Graph, &open, &none), None);
		// Gaps already handed to the teacher stay hidden for this run.
		let updated: HashSet<SharedString> = ["spc_21:hw6:1".into()].into_iter().collect();
		assert_eq!(gap_to_show(&gaps, &own_plugin, &open, &updated), None);
		assert_eq!(update_line("CSE 29"), "Update CSE 29");
	}

	#[test]
	fn one_corner_card_shows_the_most_urgent_and_the_next_takes_its_place_when_it_is_answered() {
		use CornerCard::{CheckOffer, CheckResult, Gap, OldSetup, Overdue, Update};
		let page = Place::Space { id: "spc_21".into(), page: SpacePage::Progress };
		assert_eq!(card_to_show([], &page, false), None);
		assert_eq!(card_to_show([OldSetup, Update, Overdue, Gap, CheckOffer, CheckResult], &page, false), Some(CheckResult));
		// Answering the card that shows takes it out of those wanting the corner; the next shows, then the one after.
		let mut wanting = vec![OldSetup, Overdue, Update, Gap];
		let mut shown = Vec::new();
		while let Some(card) = card_to_show(wanting.iter().copied(), &page, false) {
			shown.push(card);
			wanting.retain(|wants| *wants != card);
		}
		assert_eq!(shown, [Gap, Overdue, Update, OldSetup]);
		// A focused page holds the upkeep cards back, so the app's own card shows.
		for focused in [
			Place::SavedLesson("chat_1".into()),
			Place::Mock { space: "spc_21".into(), mock: "m1".into() },
			Place::Space { id: "spc_21".into(), page: SpacePage::Graph },
			Place::Graph,
		] {
			assert_eq!(card_to_show([CheckResult, Gap, Overdue, Update], &focused, false), Some(Update), "{focused:?}");
		}
		// Onboarding holds the app's own cards back, not the upkeep cards.
		assert_eq!(card_to_show([Update, OldSetup], &page, true), None);
		assert_eq!(card_to_show([Update, Overdue], &page, true), Some(Overdue));
	}

	#[test]
	fn the_card_rests_whole_only_clear_of_the_page_and_holds_its_form_against_small_changes() {
		let card = Rect { x: 1104., y: 605., w: 320., h: 180. };
		let words = Rect { x: 106., y: 200., w: 560., h: 310. };
		// The panel ends 450 down at the card's x: 155 points above the card's top.
		let panel = Rect { x: 760., y: 150., w: 560., h: 300. };
		assert_eq!(room_beside(card, &[words, panel]), 155.);
		assert_eq!(room_beside(card, &[Rect { x: 1200., y: 590., w: 100., h: 40. }]), -25., "a part that meets the card");
		assert_eq!(room_beside(card, &[]), f32::INFINITY);
		assert_eq!(form_at_rest(CardForm::Title, None), CardForm::Title, "no page told where its parts are");
		assert_eq!(form_at_rest(CardForm::Whole, None), CardForm::Title);
		assert_eq!(form_at_rest(CardForm::Whole, Some(-0.5)), CardForm::Title, "a whole card that would meet the page");
		assert_eq!(form_at_rest(CardForm::Whole, Some(0.)), CardForm::Whole);
		assert_eq!(form_at_rest(CardForm::Title, Some(WHOLE_HOLD - 1.)), CardForm::Title, "a title grows only with room to spare");
		assert_eq!(form_at_rest(CardForm::Title, Some(WHOLE_HOLD)), CardForm::Whole);
		// A room that wavers by a few points either side of the line flips the form at most once.
		let mut form = CardForm::Title;
		let mut flips = 0;
		for room in [30., 20., 26., 2., 10., -3., 4., 12., -1., 8.] {
			let next = form_at_rest(form, Some(room));
			flips += usize::from(next != form);
			form = next;
		}
		assert_eq!((form, flips), (CardForm::Title, 2), "whole at 30, then back to the title only once it met the page at -3");
	}

	#[test]
	fn the_title_row_yields_to_a_panel_in_its_band_and_stays_full_width_otherwise() {
		// No obstacles overlapping the bottom band keeps the full card width.
		let above = Rect { x: 231., y: 200., w: 535., h: 400. };
		assert_eq!(title_max_width((1020., 800.), 52., 16., 320., 1., &[above]), 320.);
		assert_eq!(title_max_width((1500., 900.), 52., 16., 320., 1., &[]), 320.);
		// At 1020x800 a stacked panel whose controls end at x=766 leaves 232 px clear (1004 - 766 - 6).
		let panel_1020 = Rect { x: 231., y: 450., w: 535., h: 380. };
		assert_eq!(title_max_width((1020., 800.), 52., 16., 320., 1., &[panel_1020]), 232.);
		// Words obstacles are never inset: an obstacle ending at x=740 yields directly to 740 + 6.
		let words_1020 = Rect { x: 200., y: 730., w: 540., h: 40. };
		assert_eq!(title_max_width((1020., 800.), 52., 16., 320., 1., &[words_1020]), 258.);
		// At 900x600 it narrows to TITLE_MIN_W (172 px), leaving Send (ending ~706) clear at x >= 712.
		let panel_900 = Rect { x: 171., y: 350., w: 535., h: 360. };
		assert_eq!(title_max_width((900., 600.), 52., 16., 320., 1., &[panel_900]), TITLE_MIN_W);
		// A card narrower than TITLE_MIN_W never panics and stays capped at card_w.
		assert_eq!(title_max_width((900., 600.), 52., 16., 120., 1., &[panel_900]), 120.);
		// At twice the text size it narrows no further than twice TITLE_MIN_W, so its words still show.
		let panel_twice = Rect { x: 342., y: 700., w: 1200., h: 720. };
		assert_eq!(title_max_width((1800., 1200.), 73., 16., 640., 2., &[panel_twice]), TITLE_MIN_W * 2.);
	}

	#[test]
	fn notices_stack_over_the_corner_card_only_where_one_at_its_widest_would_reach_it() {
		// A notice at its widest is 560 wide, the card 320, both 16 in from the window's edges, 8 apart.
		let over = |window: f32| notices_over_the_card(window, 560f32.min(window - 32.), 320., 16., 8.);
		assert!(over(720.), "in the narrowest window a centered notice reaches the card");
		assert!(over(1247.), "a centered notice still comes nearer than 8 to the card");
		assert!(!over(1248.), "a centered notice keeps 8 from the card");
		assert!(!over(1440.) && !over(2200.), "wide windows keep the notices centered at the foot");
	}

	#[test]
	fn overdue_to_ask_keeps_open_deadlines_within_a_week_oldest_first_and_skips_asked() {
		let now = parse_date("2026-11-11T14:00").unwrap();
		let list = [
			deadline("newer", "2026-11-10T23:59", None),
			deadline("older", "2026-11-08T23:59", None),
			deadline("too_old", "2026-11-02T23:59", None),
			deadline("ahead", "2026-11-12T23:59", None),
			deadline("done", "2026-11-10T12:00", Some(now)),
			deadline("asked", "2026-11-09T23:59", None),
		];
		let asked = [SharedString::from("asked")];
		let ids: Vec<&str> = overdue_to_ask(&list, &asked, now).into_iter().map(|d| d.id.as_ref()).collect();
		assert_eq!(ids, ["older", "newer"]);
	}
}
