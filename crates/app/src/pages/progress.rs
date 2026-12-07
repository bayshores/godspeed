//! One Window Space landing (`SpacePage::Progress`) page state and model, with no look in it.
//! `ProgressPage` keeps what lasts between frames (Files column open/collapsed, inline filter,
//! collapsed file groups, `Earlier` expansion, scroll handles); `ProgressModel` is derived from
//! the feed on each frame.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, point, px};

use super::ask::AskModel;
use super::cheat_sheet::CheatSheetModel;
use super::files::FilesPage;
use super::home::SpaceRef;
use super::progress_parts::{note, now_of};
use super::{EarlierState, Place};
use crate::bridge;
use crate::later::update_later;
use crate::derive::one_window::{
	ContinueHero, EarlierRow, FeaturedDeadline, LaterDeadline, LeftFilesView, MadeItem, SPACE_EARLIER_LIMIT, earlier_rows, made_rows, right_deadlines, space_continue_hero, space_file_groups,
	teacher_headline,
};
use crate::frame::Frame;
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE, clamp_step};
use crate::kit::dialog::{Modal, Open};
use crate::kit::one_window::right_column::RightGapData;
use crate::look::moves::SwapMoves;
use crate::motion::moment::Moment;
use crate::motion::swap::{Drawn, Swap};
use crate::records::Read;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::deadlines_page::{create_space_mock_now, open_space_mock_id};
use crate::records::feed::Feed;
use crate::records::progress::{DeadlineProgress, LessonRow, SpaceProgress};

struct NewMockModal {
	questions: i64,
	limited: bool,
	minutes: i64,
}

pub(crate) struct NewMockDialogView {
	pub(crate) open: Open,
	pub(crate) questions: i64,
	pub(crate) limited: bool,
	pub(crate) minutes: i64,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// What is currently opened inline inside a Space's middle sheet (at most one at a time).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum MiddleInline {
	#[default]
	None,
	File {
		file_id: SharedString,
		name: SharedString,
	},
	CheatSheet {
		deadline_id: SharedString,
		title: SharedString,
	},
}

/// What the Space landing page keeps between frames, for the space it was last opened on.
pub(crate) struct ProgressPage {
	frame: WeakEntity<Frame>,
	app: Option<Arc<gs_services::App>>,
	space: Option<SharedString>,
	scroll: ScrollHandle,
	side_scroll: ScrollHandle,
	/// Active inline item inside the middle sheet (file or cheat sheet) with 110ms/160ms swap.
	inline: Swap<MiddleInline>,
	inline_scroll: ScrollHandle,
	/// One Window left `Files` column open/collapsed (`Files ⌘B`).
	pub(crate) files_col_open: bool,
	/// One Window inline files filter bar (`⌘F`).
	pub(crate) files_filter_open: bool,
	pub(crate) files_filter_input: Entity<InputState>,
	pub(crate) files_filter_query: String,
	/// Collapsed file groups in the One Window left `Files` column.
	pub(crate) files_collapsed: HashSet<SharedString>,
	pub(crate) files_scroll: ScrollHandle,
	/// Whether `Earlier` sessions are expanded past the initial 3 rows.
	pub(crate) earlier: EarlierState,
	mock_modal: Option<Modal<NewMockModal>>,
	_mock_check: Task<()>,
	_files_filter_sub: Subscription,
}

impl ProgressPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> ProgressPage {
		let files_filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter files"));
		let _files_filter_sub = cx.subscribe_in(&files_filter_input, window, |page, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				page.files_filter_query = input.read(cx).value().to_string();
				cx.notify();
			}
		});
		ProgressPage {
			frame,
			app,
			space: None,
			scroll: ScrollHandle::new(),
			side_scroll: ScrollHandle::new(),
			inline: Swap::new(MiddleInline::None),
			inline_scroll: ScrollHandle::new(),
			files_col_open: true,
			files_filter_open: false,
			files_filter_input,
			files_filter_query: String::new(),
			files_collapsed: HashSet::new(),
			files_scroll: ScrollHandle::new(),
			earlier: EarlierState::default(),
			mock_modal: None,
			_mock_check: Task::ready(()),
			_files_filter_sub,
		}
	}

	/// Resets per-space ephemeral UI state when opening a different space.
	pub(crate) fn open(&mut self, space: &SharedString) {
		if self.space.as_ref() != Some(space) {
			self.space = Some(space.clone());
			self.files_filter_open = false;
			self.files_filter_query.clear();
			self.files_collapsed.clear();
			self.earlier.reset();
			self.inline = Swap::new(MiddleInline::None);
			self.inline_scroll.set_offset(point(px(0.), px(0.)));
			self.mock_modal = None;
			self._mock_check = Task::ready(());
		}
	}

	/// Current inline item shown in Space's middle sheet (`None`, `File`, or `CheatSheet`).
	pub(crate) fn inline_shown(&self) -> &MiddleInline {
		self.inline.shown()
	}

	/// True when a file or cheat sheet is currently open inline in Space's middle sheet.
	pub(crate) fn inline_open(&self) -> bool {
		!matches!(self.inline.shown(), MiddleInline::None)
	}

	/// Swaps Space's middle sheet interior to `next` with the 110ms leave / 160ms arrive swap.
	pub(crate) fn open_inline(&mut self, next: MiddleInline, cx: &mut Context<Self>) {
		if self.inline.shown() != &next {
			self.inline.swap_to(next, cx);
			self.inline_scroll.set_offset(point(px(0.), px(0.)));
			cx.notify();
		}
	}

	/// Closes any inline file or cheat sheet, swapping Space's middle sheet back to its teacher view.
	pub(crate) fn close_inline(&mut self, cx: &mut Context<Self>) {
		self.open_inline(MiddleInline::None, cx);
	}

	/// Resets any open inline view immediately without animating when leaving Space for another place.
	pub(crate) fn clear_inline_now(&mut self, cx: &mut Context<Self>) {
		if self.inline_open() {
			self.inline = Swap::new(MiddleInline::None);
			self.inline_scroll.set_offset(point(px(0.), px(0.)));
			cx.notify();
		}
	}

	/// Advances and samples the middle-sheet swap animation for this frame.
	pub(crate) fn draw_inline_swap(&mut self, moves: SwapMoves, window: &mut Window, cx: &App) -> Drawn<MiddleInline> {
		self.inline.drawn(moves, window, cx)
	}

	/// Toggles the Space left `Files` column (`Files ⌘B`).
	pub(crate) fn toggle_files_col(&mut self, cx: &mut Context<Self>) {
		self.files_col_open = !self.files_col_open;
		if !self.files_col_open {
			self.files_filter_open = false;
		}
		cx.notify();
	}

	/// Opens and focuses the inline `Files` filter field (`⌘F` on Space).
	pub(crate) fn open_files_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.files_col_open = true;
		self.files_filter_open = true;
		let reset_value = self.files_filter_query.is_empty();
		self.files_filter_input.update(cx, |input, cx| {
			if reset_value && !input.value().is_empty() {
				input.set_value("", window, cx);
			}
			input.focus(window, cx);
		});
		cx.notify();
	}

	/// Clears the inline `Files` filter query and glides the filter bar shut.
	pub(crate) fn clear_files_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.files_filter_query.clear();
		self.files_filter_open = false;
		self.files_filter_input.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	/// Toggles collapse state of one group in the left `Files` column.
	pub(crate) fn toggle_file_group(&mut self, key: SharedString, cx: &mut Context<Self>) {
		if !self.files_collapsed.remove(&key) {
			self.files_collapsed.insert(key);
		}
		cx.notify();
	}

	pub(crate) fn has_open_modal(&self) -> bool {
		self.mock_modal.as_ref().is_some_and(|m| !m.open.closing())
	}

	pub(crate) fn prune_mock_dialog(&mut self, window: &mut Window, cx: &App) {
		Modal::prune_slot(&mut self.mock_modal, window, cx);
	}

	/// Opens a space-level mock: checks off the UI thread for an unfinished space mock to resume,
	/// otherwise opens the format picker dialog.
	pub(crate) fn open_take_mock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(space_id) = self.space.clone() else { return };
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let Some(app) = self.app.clone() else {
			self.open_new_mock_dialog(back_to, window, cx);
			return;
		};
		let (sp, win) = (space_id.to_string(), window.window_handle());
		self._mock_check = bridge::read(
			cx,
			"progress-check-space-mock",
			move || open_space_mock_id(&app, &sp),
			move |page, result, cx| {
				if page.space.as_ref() != Some(&space_id) {
					return;
				}
				match result {
					Ok(Some(mock_id)) => {
						if let Some(frame) = page.frame.upgrade() {
							let place = Place::Mock { space: space_id.clone(), mock: SharedString::from(mock_id) };
							cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
						}
					}
					Ok(None) => {
						let entity = cx.entity();
						let focus = back_to.clone();
						update_later(win, entity, cx, move |p, window, cx| p.open_new_mock_dialog(focus, window, cx));
					}
					Err(why) => {
						eprintln!("[progress] couldn't check space mocks for {space_id}: {why}");
						let entity = cx.entity();
						let focus = back_to.clone();
						update_later(win, entity, cx, move |p, window, cx| p.open_new_mock_dialog(focus, window, cx));
					}
				}
			},
		);
	}

	fn open_new_mock_dialog(&mut self, back_to: gpui_kit::FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
		let kind = NewMockModal { questions: 5, limited: false, minutes: 30 };
		self.mock_modal = Some(Modal::new(Open::new(back_to, window, cx), kind, Task::ready(())));
		cx.notify();
	}

	pub(crate) fn step_mock_questions(&mut self, delta: i64, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.mock_modal
			&& !modal.busy
		{
			modal.kind.questions = clamp_step(QUESTIONS_RANGE, modal.kind.questions + delta * QUESTIONS_RANGE.step);
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn set_mock_limited(&mut self, limited: bool, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.mock_modal
			&& !modal.busy
		{
			modal.kind.limited = limited;
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn step_mock_minutes(&mut self, delta: i64, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.mock_modal
			&& !modal.busy
		{
			modal.kind.minutes = clamp_step(MINUTES_RANGE, modal.kind.minutes + delta * MINUTES_RANGE.step);
			modal.error = None;
			cx.notify();
		}
	}

	pub(crate) fn close_mock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if Modal::close_slot(&mut self.mock_modal, window, cx) {
			cx.notify();
		}
	}

	pub(crate) fn confirm_mock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(space_id) = self.space.clone() else { return };
		let Some(modal) = &mut self.mock_modal else { return };
		if modal.busy || modal.open.closing() {
			return;
		}
		let questions = modal.kind.questions;
		let minutes = modal.kind.limited.then_some(modal.kind.minutes);
		let Some(app) = self.app.clone() else {
			modal.open.close(window, cx);
			if let Some(frame) = self.frame.upgrade() {
				let place = Place::Mock { space: space_id, mock: SharedString::from("mock_space") };
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
			}
			cx.notify();
			return;
		};
		modal.busy = true;
		modal.error = None;
		let (sp, win) = (space_id.to_string(), window.window_handle());
		let task = bridge::read(
			cx,
			"progress-create-space-mock",
			move || create_space_mock_now(&app, &sp, questions, minutes),
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(mock_id) => {
					let entity = cx.entity();
					update_later(win, entity, cx, move |p, window, cx| {
						if let Some(modal) = &mut p.mock_modal {
							modal.busy = false;
							modal.open.close(window, cx);
						}
						if let Some(frame) = p.frame.upgrade() {
							let place = Place::Mock { space: space_id.clone(), mock: SharedString::from(mock_id.clone()) };
							cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
						}
						cx.notify();
					});
				}
				Err(why) => {
					if let Some(modal) = &mut page.mock_modal {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.mock_modal {
			modal._task = task;
		}
		cx.notify();
	}
}

/// Which composition a Space landing page takes (covered exhaustively by `layout_check::screens`).
#[cfg(all(test, target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProgressForm {
	WithData,
	NewSpace,
	NoDeadlineNoPath,
}

pub(crate) struct ProgressModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<ProgressPage>,
	pub(crate) space: SpaceRef,
	pub(crate) teacher: SharedString,
	pub(crate) scroll: ScrollHandle,
	pub(crate) side_scroll: ScrollHandle,
	pub(crate) shown: Read<Shown>,
	/// True when this space has a linked folder or study files (renders 3-column workspace instead of centered Path).
	pub(crate) has_folder_or_files: bool,
	/// Shared composer model reused inside the middle sheet.
	pub(crate) ask_model: Rc<AskModel>,
	/// Shared `FilesPage` entity powering inline file previews inside the middle sheet.
	pub(crate) files_page: Entity<FilesPage>,
	/// Snapshot of `CheatSheetModel` when a cheat sheet is open (or swapping out) inline.
	pub(crate) cheat_sheet_model: Option<Rc<CheatSheetModel>>,
	/// Active inline item inside the middle sheet (used for left/right column highlights).
	pub(crate) inline_shown: MiddleInline,
	pub(crate) inline_scroll: ScrollHandle,
	/// Teacher question card at the top of the right column when a gap exists for this space.
	pub(crate) right_gap: Option<RightGapData>,
	pub(crate) files_col_open: bool,
	pub(crate) files_filter_open: bool,
	pub(crate) files_filter_query: String,
	pub(crate) files_filter_input: Entity<InputState>,
	pub(crate) files_collapsed: HashSet<SharedString>,
	pub(crate) files_scroll: ScrollHandle,
	pub(crate) earlier_expanded: bool,
	pub(crate) earlier_expanded_at: Option<Moment>,
	pub(crate) mock_dialog: Option<NewMockDialogView>,
}

pub(crate) struct Shown {
	/// Number of spaced-repetition questions currently due for this space.
	pub(crate) due_reviews: usize,
	pub(crate) now: Now,
	pub(crate) note: Option<TeacherNote>,
	/// One Window teacher headline for the middle sheet.
	pub(crate) headline: SharedString,
	/// One Window featured Continue hero for this space.
	pub(crate) continue_hero: Option<ContinueHero>,
	/// One Window Earlier sessions (3 at rest, or all when expanded) + total count.
	pub(crate) earlier: Vec<EarlierRow>,
	pub(crate) total_sessions: usize,
	/// One Window right-column featured next deadline + later deadlines.
	pub(crate) featured_deadline: Option<FeaturedDeadline>,
	pub(crate) later_deadlines: Vec<LaterDeadline>,
	/// One Window right-column Made items (cheat sheets, mocks, Obsidian/Notes).
	pub(crate) made: Vec<MadeItem>,
	/// One Window left-column grouped + filtered files.
	pub(crate) left_files: LeftFilesView,
}

pub(crate) enum Now {
	Deadline,
	Path(PathNow),
	AllPast,
	Topic,
	NoTopic,
}

#[derive(Clone, Copy)]
pub(crate) enum PathMark {
	Done,
	Here,
	Ahead,
}

pub(crate) struct PathNow {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	/// "4 of 7".
	pub(crate) count: String,
	pub(crate) covers: SharedString,
	pub(crate) marks: Vec<PathMark>,
}

pub(crate) struct TeacherNote {
	pub(crate) text: SharedString,
}

impl ProgressModel {
	pub(crate) fn new(
		feed: &Feed,
		id: &SharedString,
		now_ms: i64,
		(frame, page, files_page): (Entity<Frame>, Entity<ProgressPage>, Entity<FilesPage>),
		(ask_model, cheat_sheet_model): (Rc<AskModel>, Option<Rc<CheatSheetModel>>),
		right_gap: Option<RightGapData>,
		cx: &App,
	) -> ProgressModel {
		let data = feed.data();
		let space_rec = data.spaces.ready().and_then(|spaces| spaces.iter().find(|space| &space.id == id));
		let space = space_rec.map_or_else(|| SpaceRef { id: id.clone(), name: SharedString::default(), color_index: 0 }, SpaceRef::of);
		let known_refs: Vec<SpaceRef> = data.spaces.ready().into_iter().flatten().map(SpaceRef::of).collect();
		let teacher = data.teacher_name();
		let state = page.read(cx);
		let sessions = data.lessons.ready().map(Vec::as_slice).unwrap_or(&[]);
		let filter_q = state.files_filter_query.clone();
		let earlier_exp = state.earlier.expanded;
		let has_folder_or_files = data.space_has_folder_or_files(id);
		let shown = match (&data.spaces, data.progress.get(id), &data.deadlines) {
			(Read::Failed(why), _, _) | (_, Some(Read::Failed(why)), _) | (_, _, Read::Failed(why)) => Read::Failed(why.clone()),
			(_, Some(Read::Ready(progress)), Read::Ready(deadlines)) => Read::Ready(shown_space(
				progress,
				deadlines,
				(&space, &known_refs),
				sessions,
				(&filter_q, earlier_exp),
				now_ms,
			)),
			(_, Some(Read::Waiting { since }), _) | (Read::Waiting { since }, _, _) | (_, _, Read::Waiting { since }) => Read::Waiting { since: *since },
			// The spaces are read and this one is not among them: the frame goes Home.
			(Read::Ready(_), None, Read::Ready(_)) => Read::Failed("the space is gone".to_owned()),
		};
		let mock_dialog = state.mock_modal.as_ref().map(|m| NewMockDialogView {
			open: m.open.clone(),
			questions: m.kind.questions,
			limited: m.kind.limited,
			minutes: m.kind.minutes,
			busy: m.busy,
			error: m.error.clone(),
		});
		let (scroll, side_scroll) = (state.scroll.clone(), state.side_scroll.clone());
		let inline_shown = state.inline.shown().clone();
		let inline_scroll = state.inline_scroll.clone();
		ProgressModel {
			frame,
			page,
			space,
			teacher,
			scroll,
			side_scroll,
			shown,
			has_folder_or_files,
			ask_model,
			files_page,
			cheat_sheet_model,
			inline_shown,
			inline_scroll,
			right_gap,
			files_col_open: state.files_col_open,
			files_filter_open: state.files_filter_open,
			files_filter_query: filter_q,
			files_filter_input: state.files_filter_input.clone(),
			files_collapsed: state.files_collapsed.clone(),
			files_scroll: state.files_scroll.clone(),
			earlier_expanded: earlier_exp,
			earlier_expanded_at: state.earlier.expanded_at,
			mock_dialog,
		}
	}
}

/// Every part of a space's One Window landing page, derived from the space's progress and deadlines.
fn shown_space(
	progress: &SpaceProgress,
	deadlines: &Deadlines,
	(space, known_refs): (&SpaceRef, &[SpaceRef]),
	sessions: &[crate::derive::search::LessonSummary],
	(filter_query, earlier_expanded): (&str, bool),
	now_ms: i64,
) -> Shown {
	let id = &space.id;
	let open: Vec<&Deadline> = deadlines.open.iter().filter(|deadline| &deadline.space_id == id).collect();
	let done: Vec<&Deadline> = deadlines.done_on(now_ms).into_iter().filter(|deadline| &deadline.space_id == id).collect();
	let any_deadline = !open.is_empty() || !done.is_empty() || !progress.deadlines.is_empty();
	let now = now_of(progress, (&open, &done), any_deadline, now_ms);

	let headline = teacher_headline(progress, &open);
	let continue_hero = space_continue_hero(space, progress, &open);
	let lesson_refs: Vec<&LessonRow> = progress.lessons.iter().collect();
	let limit = (!earlier_expanded).then_some(SPACE_EARLIER_LIMIT);
	let (earlier, total_sessions) = earlier_rows(
		sessions,
		&lesson_refs,
		known_refs,
		Some(id.as_ref()),
		continue_hero.as_ref().and_then(ContinueHero::chat_id),
		limit,
		now_ms,
	);
	let dl_prog: HashMap<&str, &DeadlineProgress> = progress.deadlines.iter().map(|d| (d.id.as_ref(), d)).collect();
	let space_slice = [space.clone()];
	let (featured_deadline, later_deadlines) = right_deadlines(&open, &space_slice, &dl_prog, now_ms);
	let mut prog_map = HashMap::new();
	prog_map.insert(id.clone(), progress);
	let made = made_rows(&space_slice, &prog_map, Some(id.as_ref()));
	let new_ids: HashSet<&str> = progress
		.space_files
		.iter()
		.filter(|f| crate::kit::files_tab::model::is_new_folder_file(f, now_ms))
		.map(|f| f.id.as_ref())
		.collect();
	let left_files = space_file_groups(&progress.space_files, filter_query, &new_ids);

	Shown {
		due_reviews: progress.due_reviews,
		now,
		note: note(progress),
		headline,
		continue_hero,
		earlier,
		total_sessions,
		featured_deadline,
		later_deadlines,
		made,
		left_files,
	}
}
