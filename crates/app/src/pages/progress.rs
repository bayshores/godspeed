//! One Window Space landing (`SpacePage::Progress`) page state and model, with no look in it.
//! `ProgressPage` keeps ephemeral per-space UI state (`Find chats`, files filter, collapsed file
//! groups, `Chats` expansion, scroll handles, inline cheat sheet swap, mock dialog, enlarged
//! document view) while reading persistent column and right-tab state from `ViewState`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, point, px};

use super::EarlierState;
use super::ask::AskModel;
use super::cheat_sheet::CheatSheetModel;
use super::files::FilesPage;
use super::home::SpaceRef;
use super::progress_parts::{EnlargedRightFile, NewMockModal, note, now_of};
pub(crate) use super::progress_parts::NewMockDialogView;
use crate::derive::one_window::{
	ContinueHero, EarlierRow, FeaturedDeadline, LaterDeadline, LeftChatRow, LeftFilesView, MadeItem, SPACE_EARLIER_LIMIT,
	SPACE_LEFT_CHATS_LIMIT, earlier_rows, made_rows, right_deadlines, space_continue_hero, space_file_groups,
	space_left_chats, teacher_headline, urgent_deadline_badge,
};
use crate::frame::Frame;
use crate::kit::dialog::Modal;
use crate::kit::one_window::right_column::RightGapData;
use crate::look::moves::SwapMoves;
use crate::motion::moment::Moment;
use crate::motion::swap::{Drawn, Swap};
use crate::records::Read;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::feed::Feed;
use crate::records::progress::{DeadlineProgress, LessonRow, SpaceProgress};
use crate::view_state::{OpenRightFile, RightTab, ViewState};

/// What is currently opened inline inside a Space's middle sheet (cheat sheet only; files open in
/// the right column `File` tab).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum MiddleInline {
	#[default]
	None,
	CheatSheet {
		deadline_id: SharedString,
		title: SharedString,
	},
}

/// What the Space landing page keeps between frames, for the space it was last opened on.
pub(crate) struct ProgressPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) space: Option<SharedString>,
	scroll: ScrollHandle,
	side_scroll: ScrollHandle,
	file_body_scroll: ScrollHandle,
	/// Active inline cheat sheet inside the middle sheet with `110 ms` leave / `160 ms` arrive swap.
	inline: Swap<MiddleInline>,
	inline_scroll: ScrollHandle,
	/// Rail-aligned `Find chats` filter input in the Space left column.
	pub(crate) chat_filter: Entity<InputState>,
	pub(crate) chat_filter_query: String,
	/// Collapsible inline files filter bar in the Space left column.
	pub(crate) files_filter_open: bool,
	pub(crate) files_filter_input: Entity<InputState>,
	pub(crate) files_filter_query: String,
	/// Set when `open()` switches to a different space so stale `InputState` values clear on the
	/// next render that has a `Window`.
	pending_clear_filters: Cell<bool>,
	/// Collapsed file groups in the Space left `Files` section.
	pub(crate) files_collapsed: HashSet<SharedString>,
	pub(crate) files_scroll: ScrollHandle,
	/// Whether `Chats` / narrow `Earlier` rows are expanded past the initial cap.
	pub(crate) earlier: EarlierState,
	pub(super) mock_modal: Option<Modal<NewMockModal>>,
	pub(super) enlarged_file: Option<EnlargedRightFile>,
	pub(super) _mock_check: Task<()>,
	_chat_filter_sub: Subscription,
	_files_filter_sub: Subscription,
}

impl ProgressPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> ProgressPage {
		let chat_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find chats"));
		let _chat_filter_sub = cx.subscribe_in(&chat_filter, window, |page, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				page.chat_filter_query = input.read(cx).value().to_string();
				cx.notify();
			}
		});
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
			file_body_scroll: ScrollHandle::new(),
			inline: Swap::new(MiddleInline::None),
			inline_scroll: ScrollHandle::new(),
			chat_filter,
			chat_filter_query: String::new(),
			files_filter_open: false,
			files_filter_input,
			files_filter_query: String::new(),
			pending_clear_filters: Cell::new(false),
			files_collapsed: HashSet::new(),
			files_scroll: ScrollHandle::new(),
			earlier: EarlierState::default(),
			mock_modal: None,
			enlarged_file: None,
			_mock_check: Task::ready(()),
			_chat_filter_sub,
			_files_filter_sub,
		}
	}

	/// Resets per-space ephemeral UI state when opening a different space.
	pub(crate) fn open(&mut self, space: &SharedString) {
		if self.space.as_ref() != Some(space) {
			self.space = Some(space.clone());
			self.chat_filter_query.clear();
			self.files_filter_open = false;
			self.files_filter_query.clear();
			self.pending_clear_filters.set(true);
			self.files_collapsed.clear();
			self.earlier.reset();
			self.inline = Swap::new(MiddleInline::None);
			self.inline_scroll.set_offset(point(px(0.), px(0.)));
			self.file_body_scroll.set_offset(point(px(0.), px(0.)));
			self.mock_modal = None;
			self.enlarged_file = None;
			self._mock_check = Task::ready(());
		}
	}

	/// Flushes deferred `InputState` clears after switching spaces so stale filter text never
	/// stays visible in `Find chats` or `Filter files`.
	pub(crate) fn flush_pending_filter_clears(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.pending_clear_filters.replace(false) {
			self.chat_filter.update(cx, |input, cx| {
				if !input.value().is_empty() {
					input.set_value("", window, cx);
				}
			});
			self.files_filter_input.update(cx, |input, cx| {
				if !input.value().is_empty() {
					input.set_value("", window, cx);
				}
			});
		}
	}

	pub(crate) fn inline_shown(&self) -> &MiddleInline {
		self.inline.shown()
	}

	pub(crate) fn inline_open(&self) -> bool {
		!matches!(self.inline.shown(), MiddleInline::None)
	}

	pub(crate) fn open_inline(&mut self, next: MiddleInline, cx: &mut Context<Self>) {
		if self.inline.shown() != &next {
			self.inline.swap_to(next, cx);
			self.inline_scroll.set_offset(point(px(0.), px(0.)));
			cx.notify();
		}
	}

	pub(crate) fn close_inline(&mut self, cx: &mut Context<Self>) {
		self.open_inline(MiddleInline::None, cx);
	}

	pub(crate) fn clear_inline_now(&mut self, cx: &mut Context<Self>) {
		if self.inline_open() {
			self.inline = Swap::new(MiddleInline::None);
			self.inline_scroll.set_offset(point(px(0.), px(0.)));
			cx.notify();
		}
	}

	pub(crate) fn draw_inline_swap(&mut self, moves: SwapMoves, window: &mut Window, cx: &App) -> Drawn<MiddleInline> {
		self.inline.drawn(moves, window, cx)
	}

	/// Focuses the rail-aligned `Find chats` input in the Space left column.
	pub(crate) fn focus_chat_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.flush_pending_filter_clears(window, cx);
		self.chat_filter.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	/// Opens and focuses the inline `Files` filter field.
	pub(crate) fn open_files_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

	/// Toggles collapse state of one group in the left `Files` section.
	pub(crate) fn toggle_file_group(&mut self, key: SharedString, cx: &mut Context<Self>) {
		if !self.files_collapsed.remove(&key) {
			self.files_collapsed.insert(key);
		}
		cx.notify();
	}

	/// Opens `file_id` at `page` in the right column `File` tab via `ViewState` (auto-opening the
	/// right column and switching to `RightTab::File` without replacing the middle sheet).
	pub(crate) fn open_right_file(
		&mut self,
		space_id: SharedString,
		file_id: SharedString,
		page: usize,
		opened_from_chat: bool,
		cx: &mut Context<Self>,
	) {
		self.file_body_scroll.set_offset(point(px(0.), px(0.)));
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.open_right_file(space_id, file_id, page, opened_from_chat, cx)));
		}
	}

	/// Closes the right-column `File` tab via `ViewState`, returning to `Plan` if active else `Deadlines`.
	pub(crate) fn close_right_file(&mut self, space_id: SharedString, has_active_plan: bool, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.close_right_file(space_id, has_active_plan, cx)));
		}
	}

	/// Switches the active right-column mode (`Plan` / `File` / `Deadlines`) via `ViewState`.
	pub(crate) fn select_right_tab(&mut self, space_id: SharedString, tab: RightTab, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.select_right_tab(space_id, tab, cx)));
		}
	}

	/// Updates the open right-column PDF page via `ViewState` and `FilesPage`.
	pub(crate) fn set_right_file_page(&mut self, space_id: SharedString, page: usize, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.set_right_file_page(space_id, page, cx)));
		}
	}

	pub(crate) fn has_open_modal(&self) -> bool {
		self.mock_modal.as_ref().is_some_and(|m| !m.open.closing())
			|| self.enlarged_file.as_ref().is_some_and(|e| !e.open.closing())
	}

	pub(crate) fn prune_mock_dialog(&mut self, window: &mut Window, cx: &App) {
		Modal::prune_slot(&mut self.mock_modal, window, cx);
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
	pub(crate) file_body_scroll: ScrollHandle,
	pub(crate) shown: Read<Shown>,
	/// True when this space has a linked folder or study files.
	pub(crate) has_folder_or_files: bool,
	/// Shared composer model reused inside the middle sheet.
	pub(crate) ask_model: Rc<AskModel>,
	/// Shared `FilesPage` entity powering the right-column `File` viewer.
	pub(crate) files_page: Entity<FilesPage>,
	/// Snapshot of `CheatSheetModel` when a cheat sheet is open (or swapping out) inline.
	pub(crate) cheat_sheet_model: Option<Rc<CheatSheetModel>>,
	/// Active inline cheat sheet inside the middle sheet.
	pub(crate) inline_shown: MiddleInline,
	pub(crate) inline_scroll: ScrollHandle,
	/// Teacher question card at the top of the right column when a gap exists for this space.
	pub(crate) right_gap: Option<RightGapData>,
	/// Persistent left/right column open flags, active right tab, and open right file from `ViewState`.
	pub(crate) left_open: bool,
	pub(crate) right_open: bool,
	pub(crate) right_tab: RightTab,
	pub(crate) open_right_file: Option<OpenRightFile>,
	pub(crate) chat_filter_input: Entity<InputState>,
	pub(crate) chat_filter_query: String,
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
	pub(crate) due_reviews: usize,
	pub(crate) now: Now,
	pub(crate) note: Option<TeacherNote>,
	pub(crate) headline: SharedString,
	pub(crate) continue_hero: Option<ContinueHero>,
	/// Space left-column `Chats` rail rows (5 at rest, or all when expanded/filtering).
	pub(crate) left_chats: Vec<LeftChatRow>,
	pub(crate) total_space_chats: usize,
	/// Narrow (`< 960 px`) fallback `Earlier` sessions + total count.
	pub(crate) earlier: Vec<EarlierRow>,
	pub(crate) total_sessions: usize,
	pub(crate) featured_deadline: Option<FeaturedDeadline>,
	pub(crate) later_deadlines: Vec<LaterDeadline>,
	/// Urgent deadline badge (`"3d"`, `"today"`, `"late"`) when a deadline is due within 7 days.
	pub(crate) urgent_deadline_badge: Option<SharedString>,
	pub(crate) made: Vec<MadeItem>,
	pub(crate) left_files: LeftFilesView,
	/// Resolved `(name, optional path)` for `open_right_file`, when one is open.
	pub(crate) open_file_meta: Option<(SharedString, Option<SharedString>)>,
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
	pub(crate) count: String,
	pub(crate) covers: SharedString,
	pub(crate) marks: Vec<PathMark>,
}

pub(crate) struct TeacherNote {
	pub(crate) text: SharedString,
}

impl ProgressModel {
	pub(crate) fn new(
		(feed, view): (&Feed, &ViewState),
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
		let left_open = view.left_open(id);
		let right_open = view.right_open(id);
		let right_tab = view.right_tab(id);
		let open_right_file = view.open_right_file(id).cloned();

		let state = page.read(cx);
		let sessions = data.lessons.ready().map(Vec::as_slice).unwrap_or(&[]);
		let chat_q = state.chat_filter_query.clone();
		let filter_q = state.files_filter_query.clone();
		let earlier_exp = state.earlier.expanded;
		let has_folder_or_files = data.space_has_folder_or_files(id);
		let open_file_id = open_right_file.as_ref().map(|f| f.file_id.as_ref());
		let shown = match (&data.spaces, data.progress.get(id), &data.deadlines) {
			(Read::Failed(why), _, _) | (_, Some(Read::Failed(why)), _) | (_, _, Read::Failed(why)) => Read::Failed(why.clone()),
			(_, Some(Read::Ready(progress)), Read::Ready(deadlines)) => Read::Ready(shown_space(
				progress,
				deadlines,
				(&space, &known_refs),
				sessions,
				(&chat_q, &filter_q, earlier_exp, open_file_id),
				now_ms,
			)),
			(_, Some(Read::Waiting { since }), _) | (Read::Waiting { since }, _, _) | (_, _, Read::Waiting { since }) => Read::Waiting { since: *since },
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
		ProgressModel {
			frame,
			page,
			space,
			teacher,
			scroll: state.scroll.clone(),
			side_scroll: state.side_scroll.clone(),
			file_body_scroll: state.file_body_scroll.clone(),
			shown,
			has_folder_or_files,
			ask_model,
			files_page,
			cheat_sheet_model,
			inline_shown: state.inline.shown().clone(),
			inline_scroll: state.inline_scroll.clone(),
			right_gap,
			left_open,
			right_open,
			right_tab,
			open_right_file,
			chat_filter_input: state.chat_filter.clone(),
			chat_filter_query: chat_q,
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

fn shown_space(
	progress: &SpaceProgress,
	deadlines: &Deadlines,
	(space, known_refs): (&SpaceRef, &[SpaceRef]),
	sessions: &[crate::derive::search::LessonSummary],
	(chat_query, filter_query, earlier_expanded, open_file_id): (&str, &str, bool, Option<&str>),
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
	let left_limit = (!earlier_expanded).then_some(SPACE_LEFT_CHATS_LIMIT);
	let (left_chats, total_space_chats) = space_left_chats(sessions, &lesson_refs, id.as_ref(), chat_query, left_limit);
	let narrow_limit = (!earlier_expanded).then_some(SPACE_EARLIER_LIMIT);
	let (earlier, total_sessions) = earlier_rows(
		sessions,
		&lesson_refs,
		known_refs,
		Some(id.as_ref()),
		continue_hero.as_ref().and_then(ContinueHero::chat_id),
		narrow_limit,
		now_ms,
	);
	let dl_prog: HashMap<&str, &DeadlineProgress> = progress.deadlines.iter().map(|d| (d.id.as_ref(), d)).collect();
	let space_slice = [space.clone()];
	let (featured_deadline, later_deadlines) = right_deadlines(&open, &space_slice, &dl_prog, now_ms);
	let urgent_deadline_badge = urgent_deadline_badge(&open, now_ms);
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
	let open_file_meta = open_file_id.map(|fid| {
		progress
			.space_files
			.iter()
			.find(|f| f.id.as_ref() == fid)
			.map(|f| (f.name.clone(), (!f.path.is_empty()).then(|| f.path.clone())))
			.unwrap_or_else(|| (SharedString::from(fid.to_owned()), None))
	});

	Shown {
		due_reviews: progress.due_reviews,
		now,
		note: note(progress),
		headline,
		continue_hero,
		left_chats,
		total_space_chats,
		earlier,
		total_sessions,
		featured_deadline,
		later_deadlines,
		urgent_deadline_badge,
		made,
		left_files,
		open_file_meta,
	}
}
