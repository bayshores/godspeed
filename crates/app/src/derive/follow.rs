//! Pure Follow state machine, visit grouping, Follow slip model, and full-border lit target rules.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_base::ids::is_file_id;

use super::activity::{AgentActionRecord, TimelineRow, is_agent_entry};
use crate::pages::Place;
use crate::route;

/// How long Follow waits after the learner stops typing or closes a dialog before catching up.
pub(crate) const RESUME_MS: i64 = 3_000;
/// How long an off-page agent change or held open keeps its "Go to" offer.
pub(crate) const GO_OFFER_MS: i64 = 10 * 60_000;
/// How long an ended round says "Done, N steps" before leaving (unless expanded).
pub(crate) const DONE_MS: i64 = 8_000;
/// More waiting actions than this burst onto the single best destination page together.
pub(crate) const BURST_LIMIT: usize = 5;
/// Interval between consecutive single-action tour visits.
pub(crate) const STEP_MS: i64 = 600;

/// Why Follow is paused while turned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FollowPause {
	Type,
	Dialog,
}

/// Learner's Follow toggle and last busy moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FollowState {
	pub(crate) on: bool,
	pub(crate) busy: Option<(i64, FollowPause)>,
}

impl Default for FollowState {
	fn default() -> Self {
		Self { on: true, busy: None }
	}
}

/// Why Follow pauses now, or `None` when it may navigate automatically.
pub(crate) fn follow_pause(state: FollowState, dialog_now: bool, now_ms: i64) -> Option<FollowPause> {
	if !state.on {
		return None;
	}
	if dialog_now {
		return Some(FollowPause::Dialog);
	}
	state.busy.and_then(|(at, why)| (now_ms - at < RESUME_MS).then_some(why))
}

/// True when the window at `here` already shows `target_page` of `target_space`. Several addresses
/// lead to one page, so the places are compared, never the addresses.
pub(crate) fn same_place(target_page: &str, target_space: Option<&str>, here: &Place) -> bool {
	route::place_of(target_page, target_space) == *here
}

/// Focused workspaces where Follow's slip stays hidden and automatic Follow edits offer "Go to".
pub(crate) fn is_focused_page(path: &str) -> bool {
	path.starts_with("/chat/")
		|| path == "/study"
		|| path.starts_with("/study/")
		|| path == "/ask"
		|| path.starts_with("/ask/")
		|| path.starts_with("/space/mock/")
}

/// Window stays put on a mock or a lesson with unsent text.
pub(crate) fn follow_held(path: &str, lesson_draft: bool) -> bool {
	path.starts_with("/space/mock/") || (lesson_draft && path.starts_with("/chat/"))
}

/// An explicit `open_page` waits as a held offer only while a dialog is open or `follow_held`.
pub(crate) fn open_waits(path: &str, lesson_draft: bool, dialog: bool) -> bool {
	dialog || follow_held(path, lesson_draft)
}

/// An automatic Follow move also waits on focused pages (lessons, mocks, Ask).
pub(crate) fn move_waits(path: &str, lesson_draft: bool, dialog: bool, opened: bool) -> bool {
	open_waits(path, lesson_draft, dialog) || (!opened && is_focused_page(path))
}

/// True when Follow visits `action` automatically (agent entry, not background, not stay).
pub(crate) fn follow_visits(action: &AgentActionRecord) -> bool {
	is_agent_entry(action) && !action.background && !action.stay
}

/// Only the app's own routes are ever navigated to.
pub(crate) fn safe_page(page: &str) -> Option<&str> {
	if matches!(page, "/" | "/space" | "/space/files" | "/space/deadlines" | "/graph") {
		return Some(page);
	}
	if let Some(id) = page.strip_prefix("/chat/") {
		return is_file_id(id).then_some(page);
	}
	if let Some(id) = page.strip_prefix("/space/deadline/") {
		return is_file_id(id).then_some(page);
	}
	None
}

/// True while a held offer has not yet been reached and is younger than `GO_OFFER_MS`.
pub(crate) fn held_still(held: &AgentActionRecord, here: &Place, now_ms: i64) -> bool {
	!same_place(&held.page, held.space_id.as_deref(), here) && now_ms - held.at_ms < GO_OFFER_MS
}

/// Newest fresh non-background agent change on another page to offer "Go to" when Follow is off.
pub(crate) fn go_offer<'a>(recent: &'a [AgentActionRecord], follow: bool, here: &Place, now_ms: i64) -> Option<&'a AgentActionRecord> {
	if follow {
		return None;
	}
	let newest = recent.iter().find(|a| is_agent_entry(a) && !a.background)?;
	let page = safe_page(&newest.page)?;
	if same_place(page, newest.space_id.as_deref(), here) {
		return None;
	}
	(now_ms - newest.at_ms < GO_OFFER_MS).then_some(newest)
}

/// Human page name used on `"Go to <page>"` and Back tooltips.
pub(crate) fn page_name(page: &str) -> &'static str {
	if page.starts_with("/chat/") {
		return "lesson";
	}
	if page == "/study" || page.starts_with("/study/") || page == "/ask" || page.starts_with("/ask/") {
		return "Study";
	}
	if page.starts_with("/space/deadline/") {
		return "deadline";
	}
	if page.starts_with("/space/plugin/") {
		return "plugin";
	}
	match page {
		"/" => "the start page",
		"/space" => "Progress",
		"/space/files" => "Files",
		"/space/deadlines" => "Deadlines",
		"/graph" => "Graph",
		"/settings" => "Settings",
		_ => "page",
	}
}

/// Button text `"Go to <page>"` when an offer is active while Follow is off or held.
pub(crate) fn go_label(following: bool, offer: Option<&AgentActionRecord>, held: bool) -> Option<String> {
	let offer = offer?;
	(held || !following).then(|| format!("Go to {}", page_name(&offer.page)))
}

/// Next step of the queued Follow tour (oldest first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TourStep {
	Visit { action: AgentActionRecord, rest: Vec<AgentActionRecord> },
	Burst { actions: Vec<AgentActionRecord>, page: SharedString, space_id: Option<SharedString>, rest: Vec<AgentActionRecord> },
	Done,
}

fn is_deadline_item(a: &AgentActionRecord) -> bool {
	!a.open
		&& !a.removed
		&& a.space_id.is_some()
		&& a.target.as_ref().is_some_and(|t| t.kind.as_ref() == "deadline")
		&& a.page.starts_with("/space/deadline/")
}

fn burst_destination(actions: &[AgentActionRecord]) -> (SharedString, Option<SharedString>) {
	let fallback = actions.last().map(|a| (a.page.clone(), a.space_id.clone())).unwrap_or_else(|| ("/".into(), None));
	let mut deadline_spaces: HashMap<&str, usize> = HashMap::new();
	let mut counts: HashMap<(&str, &str), (usize, &str, Option<&str>)> = HashMap::new();
	for a in actions {
		if is_deadline_item(a)
			&& let Some(sp) = a.space_id.as_deref()
		{
			*deadline_spaces.entry(sp).or_insert(0) += 1;
		}
		if let Some(page) = safe_page(&a.page) {
			let key = (a.space_id.as_deref().unwrap_or(""), page);
			let entry = counts.entry(key).or_insert((0, page, a.space_id.as_deref()));
			entry.0 += 1;
		}
	}
	let mut best = (0usize, fallback.0, fallback.1);
	for (count, page, sp) in counts.into_values() {
		if count >= best.0 {
			best = (count, SharedString::from(page.to_owned()), sp.map(|s| SharedString::from(s.to_owned())));
		}
	}
	for (sp, count) in deadline_spaces {
		if count >= 2 && count >= best.0 {
			best = (count, "/space/deadlines".into(), Some(SharedString::from(sp.to_owned())));
		}
	}
	(best.1, best.2)
}

/// Groups consecutive multi-deadline edits in one space onto `/space/deadlines`, bursts queues over
/// `BURST_LIMIT`, or yields the next single visit.
pub(crate) fn next_step(queue: &[AgentActionRecord]) -> TourStep {
	if queue.is_empty() {
		return TourStep::Done;
	}
	if queue.len() > BURST_LIMIT {
		let (page, space_id) = burst_destination(queue);
		return TourStep::Burst { actions: queue.to_vec(), page, space_id, rest: Vec::new() };
	}
	let first = &queue[0];
	if is_deadline_item(first) {
		let mut end = 1;
		while end < queue.len() && is_deadline_item(&queue[end]) && queue[end].space_id == first.space_id {
			end += 1;
		}
		if end >= 2 {
			return TourStep::Burst { actions: queue[..end].to_vec(), page: "/space/deadlines".into(), space_id: first.space_id.clone(), rest: queue[end..].to_vec() };
		}
	}
	TourStep::Visit { action: first.clone(), rest: queue[1..].to_vec() }
}

/// Visual indicator on the Follow slip's leading edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlipMark {
	Live,
	/// The teacher waits for the learner's answer.
	Asks,
	Still,
	Done,
}

/// Pure view model for the Quiet Follow slip at the page's foot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlipView {
	pub(crate) line: SharedString,
	pub(crate) mark: SlipMark,
	pub(crate) count: Option<SharedString>,
	pub(crate) waiting: Option<AgentActionRecord>,
	pub(crate) paused: bool,
	pub(crate) past: Vec<TimelineRow>,
}

/// True on pages where the Follow slip may show (every non-focused page).
pub(crate) fn slip_place(path: &str) -> bool {
	!is_focused_page(path)
}

/// Inputs for `slip_view`.
pub(crate) struct SlipInput<'a> {
	pub(crate) path: &'a str,
	pub(crate) panel_shut: bool,
	pub(crate) live: bool,
	/// What the slip says while the round's chat waits for the learner's answer.
	pub(crate) asks: Option<SharedString>,
	pub(crate) writing: bool,
	pub(crate) rows: &'a [TimelineRow],
	pub(crate) ended_at: Option<i64>,
	pub(crate) pause: Option<(FollowPause, Option<AgentActionRecord>)>,
	pub(crate) offer: Option<AgentActionRecord>,
	pub(crate) open: bool,
	pub(crate) now_ms: i64,
}

/// Computes the Follow slip view; renders while the teacher's sheet is shut whether Follow is on or off.
pub(crate) fn slip_view(input: SlipInput<'_>) -> Option<SlipView> {
	if !input.panel_shut || !slip_place(input.path) {
		return None;
	}
	let n = input.rows.len();
	let steps: SharedString = format!("{n} {}", if n == 1 { "step" } else { "steps" }).into();
	if !input.live {
		let ended = input.ended_at.unwrap_or(input.now_ms);
		if n == 0 || (!input.open && input.now_ms - ended >= DONE_MS) {
			return None;
		}
		return Some(SlipView {
			line: format!("Done, {steps}").into(),
			mark: SlipMark::Done,
			count: None,
			waiting: input.offer,
			paused: false,
			past: input.rows.to_vec(),
		});
	}
	let count = (n > 0).then_some(steps);
	if let Some(line) = input.asks {
		return Some(SlipView { line, mark: SlipMark::Asks, count, waiting: None, paused: false, past: input.rows.to_vec() });
	}
	if let Some((why, waiting)) = input.pause {
		let line = match why {
			FollowPause::Type => "Paused while you type",
			FollowPause::Dialog => "Paused while this is open",
		};
		return Some(SlipView { line: line.into(), mark: SlipMark::Still, count, waiting, paused: true, past: input.rows.to_vec() });
	}
	if input.writing {
		return Some(SlipView { line: "Writing reply".into(), mark: SlipMark::Live, count, waiting: input.offer, paused: false, past: input.rows.to_vec() });
	}
	if let Some((newest, earlier)) = input.rows.split_last() {
		return Some(SlipView { line: newest.text().clone(), mark: SlipMark::Live, count, waiting: input.offer, paused: false, past: earlier.to_vec() });
	}
	Some(SlipView { line: "Thinking".into(), mark: SlipMark::Live, count, waiting: input.offer, paused: false, past: Vec::new() })
}

/// Full-border target highlights active on the current page, cleared on click/focus or page change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LitTargets {
	page: SharedString,
	keys: HashSet<SharedString>,
}

impl LitTargets {
	pub(crate) fn light(&mut self, keys: impl IntoIterator<Item = SharedString>, page: SharedString) {
		if self.page != page {
			self.keys.clear();
			self.page = page;
		}
		self.keys.extend(keys);
	}

	pub(crate) fn clear(&mut self) -> bool {
		if self.keys.is_empty() {
			return false;
		}
		self.keys.clear();
		true
	}

	pub(crate) fn leave_page(&mut self, page: &str) -> bool {
		if !self.keys.is_empty() && self.page.as_ref() != page {
			self.keys.clear();
			return true;
		}
		false
	}

	#[cfg(test)]
	pub(crate) fn is_lit(&self, key: &str, page: &str) -> bool {
		self.page.as_ref() == page && self.keys.contains(key)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::derive::activity::ActionTarget;
	use crate::pages::SpacePage;

	fn act(id: &str, page: &str, space: Option<&str>, target: Option<(&str, &str)>, at_ms: i64) -> AgentActionRecord {
		AgentActionRecord {
			id: id.into(),
			at: String::new().into(),
			at_ms,
			agent: "Claude".into(),
			label: format!("Updated {id}").into(),
			space_id: space.map(Into::into),
			target: target.map(|(k, v)| ActionTarget { kind: k.into(), id: v.into() }),
			page: page.into(),
			removed: false,
			open: false,
			background: false,
			stay: false,
		}
	}

	#[test]
	fn pause_holds_for_three_seconds_and_held_pages_wait() {
		let s = FollowState { on: true, busy: Some((1_000, FollowPause::Type)) };
		assert_eq!(follow_pause(s, false, 3_500), Some(FollowPause::Type));
		assert_eq!(follow_pause(s, false, 4_000), None);
		assert_eq!(follow_pause(s, true, 5_000), Some(FollowPause::Dialog));
		assert_eq!(follow_pause(FollowState { on: false, busy: s.busy }, true, 1_500), None);

		assert!(move_waits("/ask", false, false, false));
		assert!(!move_waits("/ask", false, false, true));
		assert!(open_waits("/chat/c1", true, false));
		assert!(!open_waits("/chat/c1", false, false));
		assert!(open_waits("/space/mock/m1", false, false));
	}

	#[test]
	fn next_step_groups_consecutive_deadlines_onto_deadlines_page() {
		let q = vec![
			act("a1", "/space/deadline/d1", Some("s1"), Some(("deadline", "d1")), 100),
			act("a2", "/space/deadline/d2", Some("s1"), Some(("deadline", "d2")), 200),
			act("a3", "/space/files", Some("s1"), None, 300),
		];
		let step = next_step(&q);
		let TourStep::Burst { actions, page, space_id, rest } = step else { panic!("expected burst") };
		assert_eq!(actions.len(), 2);
		assert_eq!(page.as_ref(), "/space/deadlines");
		assert_eq!(space_id.as_deref(), Some("s1"));
		assert_eq!(rest.len(), 1);
	}

	#[test]
	fn go_offer_and_slip_view_work_with_follow_on_or_off() {
		let recent = vec![act("a1", "/space/files", Some("s1"), None, 10_000)];
		assert!(go_offer(&recent, true, &Place::NewSpace, 20_000).is_none());
		let offer = go_offer(&recent, false, &Place::NewSpace, 20_000).cloned();
		assert!(offer.is_some());
		assert_eq!(go_label(false, offer.as_ref(), false).as_deref(), Some("Go to Files"));
		assert_eq!(page_name("/study"), "Study");
		assert_eq!(page_name("/study/talk_1"), "Study");
		assert_eq!(page_name("/ask/talk_1"), "Study");
		let plugin = Place::Plugin { space: "s1".into(), plugin: "flashcards".into() };
		for (place, name) in [(Place::Settings, "Settings"), (plugin, "plugin"), (Place::Gone("/nowhere".into()), "page")] {
			assert_eq!(page_name(&crate::route::path_of(&place).0), name);
		}
		assert!(go_offer(&recent, false, &Place::NewSpace, 10_000 + GO_OFFER_MS).is_none());

		let rows = vec![
			TimelineRow::Step { id: "s1".into(), at_ms: 1_000, text: "Read syllabus".into(), opens: None },
			TimelineRow::Step { id: "s2".into(), at_ms: 2_000, text: "Added HW 5".into(), opens: None },
		];
		let live = slip_view(SlipInput { path: "/", panel_shut: true, live: true, asks: None, writing: false, rows: &rows, ended_at: None, pause: None, offer: offer.clone(), open: false, now_ms: 3_000 }).unwrap();
		assert_eq!(live.line.as_ref(), "Added HW 5");
		assert_eq!(live.count.as_deref(), Some("2 steps"));
		assert_eq!(live.past.len(), 1);
		assert!(live.waiting.is_some());

		// A chat that waits for the learner says so, also while Follow waits.
		let pause = Some((FollowPause::Type, offer.clone()));
		let asks = slip_view(SlipInput { path: "/", panel_shut: true, live: true, asks: Some("Quigley needs you".into()), writing: false, rows: &rows, ended_at: None, pause, offer: offer.clone(), open: false, now_ms: 3_000 }).unwrap();
		assert_eq!((asks.line.as_ref(), asks.mark, asks.past.len()), ("Quigley needs you", SlipMark::Asks, 2));

		// Hidden on focused pages or while the teacher's sheet is open.
		assert!(slip_view(SlipInput { path: "/chat/c1", panel_shut: true, live: true, asks: None, writing: false, rows: &rows, ended_at: None, pause: None, offer: None, open: false, now_ms: 3_000 }).is_none());
		assert!(slip_view(SlipInput { path: "/", panel_shut: false, live: true, asks: None, writing: false, rows: &rows, ended_at: None, pause: None, offer: None, open: false, now_ms: 3_000 }).is_none());

		// Done lingers for DONE_MS, then leaves unless expanded.
		let done = slip_view(SlipInput { path: "/", panel_shut: true, live: false, asks: None, writing: false, rows: &rows, ended_at: Some(5_000), pause: None, offer: None, open: false, now_ms: 10_000 }).unwrap();
		assert_eq!(done.line.as_ref(), "Done, 2 steps");
		assert_eq!(done.mark, SlipMark::Done);
		assert!(slip_view(SlipInput { path: "/", panel_shut: true, live: false, asks: None, writing: false, rows: &rows, ended_at: Some(5_000), pause: None, offer: None, open: false, now_ms: 5_000 + DONE_MS }).is_none());
		assert!(slip_view(SlipInput { path: "/", panel_shut: true, live: false, asks: None, writing: false, rows: &rows, ended_at: Some(5_000), pause: None, offer: None, open: true, now_ms: 5_000 + DONE_MS }).is_some());
	}

	#[test]
	fn no_go_to_is_offered_for_the_page_the_window_already_shows() {
		let space = |id: &str| Place::Space { id: id.to_owned().into(), page: SpacePage::Progress };
		let offered = |page: &str, here: &Place| go_offer(&[act("a1", page, Some("s1"), None, 10_000)], false, here, 20_000).is_some();
		for page in ["/space", "/space/files", "/space/deadlines"] {
			assert!(!offered(page, &space("s1")), "{page} was offered on its own page");
			assert!(offered(page, &space("s2")), "{page} was not offered from another space");
			assert!(!held_still(&act("a1", page, Some("s1"), None, 10_000), &space("s1"), 20_000), "{page} was held on its own page");
		}
		assert!(!offered("/space/deadline/d1", &Place::Deadline("d1".into())));
		assert!(offered("/space/deadline/d1", &Place::Deadline("d2".into())));
		assert!(!offered("/chat/c1", &Place::SavedLesson("c1".into())));
	}

	#[test]
	fn lit_targets_clear_on_click_or_leaving_page() {
		let mut lit = LitTargets::default();
		lit.light(["deadline:d1".into(), "deadline:d2".into()], "/space/deadlines".into());
		assert!(lit.is_lit("deadline:d1", "/space/deadlines"));
		assert!(!lit.is_lit("deadline:d1", "/"));
		assert!(lit.clear());
		assert!(!lit.is_lit("deadline:d1", "/space/deadlines"));
	}
}
