//! Home workspace page state and view model, with no look in it. `HomePage` keeps what lasts
//! between frames (chat filter input, `Chats` expansion, and column scroll handles); `HomeModel`
//! derives the cross-space chat list, single-chat resume strip, deadlines, quick-check count, and
//! `Made` rows from the feed on each frame.

mod derive;

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, ScrollHandle, SharedString, Subscription, Window};

use self::derive::{home_chat_rows, home_deadlines, pick_home_resume, pick_quick_check_space};
use super::EarlierState;
use super::ask::AskModel;
use crate::derive::one_window::{MadeItem, made_rows};
use crate::frame::Frame;
use crate::kit::one_window::right_column::RightGapData;
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::feed::{Feed, Snapshot};
use crate::records::progress::{LessonRow, SpaceProgress};
use crate::records::spaces::Space;
use crate::view_state::{HOME_WORKSPACE_KEY, ViewState};

/// Default number of cross-space chats shown in Home's left column before clicking `All N chats`.
pub(crate) const HOME_CHATS_PREVIEW_LIMIT: usize = 8;

/// What Home keeps between frames.
pub(crate) struct HomePage {
	/// Whether the cross-space `Chats` list is expanded past its preview cap.
	pub(crate) earlier: EarlierState,
	pub(crate) chat_filter: Entity<InputState>,
	pub(crate) chat_filter_query: String,
	pub(crate) left_scroll: ScrollHandle,
	pub(crate) middle_scroll: ScrollHandle,
	pub(crate) right_scroll: ScrollHandle,
	_chat_filter_sub: Subscription,
}

impl HomePage {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> HomePage {
		let chat_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find chats"));
		let _chat_filter_sub = cx.subscribe_in(&chat_filter, window, |page, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				let next = input.read(cx).value().to_string();
				if page.chat_filter_query != next {
					page.chat_filter_query = next;
					cx.notify();
				}
			}
		});
		HomePage {
			earlier: EarlierState::default(),
			chat_filter,
			chat_filter_query: String::new(),
			left_scroll: ScrollHandle::new(),
			middle_scroll: ScrollHandle::new(),
			right_scroll: ScrollHandle::new(),
			_chat_filter_sub,
		}
	}

	/// Focuses Home's inline `Find chats` input in the left column.
	pub(crate) fn focus_chat_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.chat_filter.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}
}

/// Which composition Home takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HomeForm {
	WithData,
	/// No space yet.
	NewLearner,
	/// Spaces, and no deadline or outline in any of them.
	NoDeadlines,
}

/// Single unfinished planned chat featured in Home's `Resume Strip` above `Ask anything`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HomeResume {
	pub(crate) chat_id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) next_step: Option<SharedString>,
	pub(crate) space_color: Option<usize>,
}

/// One row in Home's cross-space left `Chats` column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HomeChatRow {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) color_index: Option<usize>,
	pub(crate) steps_done: u32,
	pub(crate) steps_total: u32,
}

/// One cross-space deadline item rendered in Home's right `Deadlines` card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HomeDeadline {
	pub(crate) id: SharedString,
	pub(crate) space_id: SharedString,
	pub(crate) color_index: usize,
	pub(crate) title: SharedString,
	pub(crate) due_label: SharedString,
	pub(crate) late: bool,
	pub(crate) homework: bool,
}

pub(crate) struct HomeModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<HomePage>,
	pub(crate) form: HomeForm,
	/// Combined readiness of spaces and deadlines, for Home's waiting/failed placeholder.
	pub(crate) ready: Read<()>,
	/// The open spaces, for `+ Add` deadline menus and Quick check.
	pub(crate) open: Vec<SpaceRef>,
	pub(crate) left_open: bool,
	pub(crate) right_open: bool,
	pub(crate) has_left: bool,
	pub(crate) has_right: bool,
	/// Shared composer model reused inside Home's middle sheet.
	pub(crate) ask_model: Rc<AskModel>,
	/// Teacher question card at the top of the right column when a gap exists.
	pub(crate) right_gap: Option<RightGapData>,
	/// Newest unfinished planned chat across all spaces and unspaced chats.
	pub(crate) resume: Option<HomeResume>,
	/// Due spaced-repetition review questions across open spaces.
	pub(crate) due_reviews: usize,
	/// Space opened when pressing `Quick check` on Home (prefers composer space if it has due
	/// reviews, otherwise the first open space with due reviews).
	pub(crate) quick_check_space: Option<SharedString>,
	/// Visible cross-space chats (filtered or capped) and total unfiltered count.
	pub(crate) chats: Vec<HomeChatRow>,
	pub(crate) total_chats: usize,
	pub(crate) chat_filter: Entity<InputState>,
	pub(crate) chat_filter_query: String,
	pub(crate) earlier_expanded: bool,
	pub(crate) earlier_expanded_at: Option<Moment>,
	/// Next-due featured deadline, remaining later deadlines, and urgent badge (`"3d"`, `"today"`).
	pub(crate) featured_deadline: Option<HomeDeadline>,
	pub(crate) later_deadlines: Vec<HomeDeadline>,
	pub(crate) urgent_deadline_badge: Option<SharedString>,
	/// Unified `Made` list (cheat sheets, mocks, Obsidian/Notes) across open spaces.
	pub(crate) made: Vec<MadeItem>,
	pub(crate) left_scroll: ScrollHandle,
	pub(crate) middle_scroll: ScrollHandle,
	pub(crate) right_scroll: ScrollHandle,
}

#[derive(Clone)]
pub(crate) struct SpaceRef {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) color_index: usize,
}

impl SpaceRef {
	pub(crate) fn of(space: &Space) -> SpaceRef {
		SpaceRef { id: space.id.clone(), name: space.name.clone(), color_index: space.color_index }
	}
}

impl HomeModel {
	pub(crate) fn new(
		(feed, view_state): (&Feed, &ViewState),
		now_ms: i64,
		(frame, page): (Entity<Frame>, Entity<HomePage>),
		ask_model: Rc<AskModel>,
		right_gap: Option<RightGapData>,
		(has_left, has_right): (bool, bool),
		cx: &App,
	) -> HomeModel {
		let data = feed.data();
		let open: Vec<&Space> = data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).collect();
		let refs = open_refs(data);
		let known_refs: Vec<SpaceRef> = data.spaces.ready().into_iter().flatten().map(SpaceRef::of).collect();
		let form = match (&data.spaces, &data.deadlines) {
			(Read::Ready(_), _) if open.is_empty() => HomeForm::NewLearner,
			(Read::Ready(_), Read::Ready(lists)) if lists.open.is_empty() && lists.done_on(now_ms).is_empty() && lists.outlines.is_empty() => HomeForm::NoDeadlines,
			_ => HomeForm::WithData,
		};
		let ready = match (&data.spaces, &data.deadlines) {
			(Read::Failed(why), _) | (_, Read::Failed(why)) => Read::Failed(why.clone()),
			(Read::Waiting { since }, _) | (_, Read::Waiting { since }) => Read::Waiting { since: *since },
			(Read::Ready(_), Read::Ready(_)) => Read::Ready(()),
		};

		let left_open = view_state.left_open(HOME_WORKSPACE_KEY);
		let right_open = view_state.right_open(HOME_WORKSPACE_KEY);

		let state = page.read(cx);
		let progress_by_space: HashMap<SharedString, &SpaceProgress> = open
			.iter()
			.filter_map(|sp| data.progress.get(&sp.id).and_then(Read::ready).map(|p| (sp.id.clone(), p)))
			.collect();
		let no_space_progress = data.no_space.ready();
		let open_deadlines_slice = data.deadlines.ready().map(|d| d.open.as_slice()).unwrap_or(&[]);

		let resume = pick_home_resume(&refs, &progress_by_space, no_space_progress);
		let due_reviews: usize = progress_by_space.values().map(|p| p.due_reviews).sum();
		let preferred_qc = ask_model.space.as_ref().map(|s| &s.id);
		let quick_check_space = pick_quick_check_space(preferred_qc, &refs, &progress_by_space);

		let mut space_lessons: Vec<(Option<usize>, Option<&str>, &LessonRow)> = Vec::new();
		for space in &refs {
			let Some(prog) = progress_by_space.get(&space.id) else { continue };
			for lesson in &prog.lessons {
				space_lessons.push((Some(space.color_index), Some(space.name.as_ref()), lesson));
			}
		}
		if let Some(prog) = no_space_progress {
			for lesson in &prog.lessons {
				space_lessons.push((None, None, lesson));
			}
		}

		let sessions_slice = data.lessons.ready().map(Vec::as_slice).unwrap_or(&[]);
		let filter_query = state.chat_filter_query.clone();
		let limit = (!state.earlier.expanded).then_some(HOME_CHATS_PREVIEW_LIMIT);
		let (chats, total_chats) = home_chat_rows(sessions_slice, &space_lessons, &known_refs, &filter_query, limit);
		let (featured_deadline, later_deadlines, urgent_deadline_badge) = home_deadlines(open_deadlines_slice, &refs, now_ms);
		let made = made_rows(&refs, &progress_by_space, None);

		HomeModel {
			form,
			ready,
			open: refs,
			left_open,
			right_open,
			has_left,
			has_right,
			ask_model,
			right_gap,
			resume,
			due_reviews,
			quick_check_space,
			chats,
			total_chats,
			chat_filter: state.chat_filter.clone(),
			chat_filter_query: filter_query,
			earlier_expanded: state.earlier.expanded,
			earlier_expanded_at: state.earlier.expanded_at,
			featured_deadline,
			later_deadlines,
			urgent_deadline_badge,
			made,
			left_scroll: state.left_scroll.clone(),
			middle_scroll: state.middle_scroll.clone(),
			right_scroll: state.right_scroll.clone(),
			frame,
			page,
		}
	}
}

/// The open spaces, in the order the learner keeps them.
pub(crate) fn open_refs(data: &Snapshot) -> Vec<SpaceRef> {
	data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).map(SpaceRef::of).collect()
}
