//! A space's page (`SpacePage::Progress`) state and model, with no look in it. `ProgressPage` keeps
//! what lasts only while the window is open (the Chats and files sheet and its Find field, the
//! files filter, collapsed file groups, the chats list's expansion, scroll handles, the page's
//! motion, the mock dialog, the enlarged document view) and reads the column and right-tab state
//! the chat's columns keep from `ViewState`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FocusHandle, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, point, px};

use super::EarlierState;
use super::ask::AskModel;
use super::files::FilesPage;
use super::home::SpaceRef;
use super::progress_parts::{EnlargedRightFile, NewMockModal};
pub(crate) use super::progress_parts::NewMockDialogView;
use super::space_page::SpaceMotion;
use crate::derive::one_window::{
	ContinueHero, FeaturedDeadline, LaterDeadline, LeftChatRow, LeftFilesView, MadeItem, SPACE_LEFT_CHATS_LIMIT, left_chats, made_rows,
	right_deadlines, space_continue_hero, space_file_groups, urgent_deadline_badge,
};
use crate::derive::space_page::{Held, SpaceWords, large};
use crate::frame::Frame;
use crate::kit::dialog::{Modal, Open};
use crate::kit::one_window::chats_rail::clear_chat_filter;
use crate::kit::one_window::right_column::RightGapData;
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::feed::Feed;
use crate::records::progress::{DeadlineProgress, LessonRow, SpaceProgress};
use crate::view_state::{OpenRightFile, RightTab, ViewState};

/// What the Space landing page keeps between frames, for the space it was last opened on.
pub(crate) struct ProgressPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) space: Option<SharedString>,
	scroll: ScrollHandle,
	side_scroll: ScrollHandle,
	file_body_scroll: ScrollHandle,
	/// The Chats and files sheet, from its opening to the end of its leave.
	pub(super) sheet: Option<Open>,
	/// While the open file covers the page: its keys, and the focus it gives back on close.
	file_cover: Option<Open>,
	/// Every deadline shows under the large words, not only the first three after the nearest.
	all_deadlines: bool,
	/// The teacher's note shows whole, not cut on its one line. Not kept: a page arrives folded.
	whole_note: bool,
	pub(crate) motion: SpaceMotion,
	/// The one Find field of the space's lists: in the Chats and files sheet it finds chats and files,
	/// in the column beside a chat only chats. Each well says which.
	pub(crate) chat_filter: Entity<InputState>,
	pub(crate) chat_filter_query: String,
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
}

impl ProgressPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> ProgressPage {
		let chat_filter = cx.new(|cx| InputState::new(window, cx));
		let _chat_filter_sub = cx.subscribe_in(&chat_filter, window, |page, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				page.chat_filter_query = input.read(cx).value().to_string();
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
			sheet: None,
			file_cover: None,
			all_deadlines: false,
			whole_note: false,
			motion: SpaceMotion::new(cx),
			chat_filter,
			chat_filter_query: String::new(),
			pending_clear_filters: Cell::new(false),
			files_collapsed: HashSet::new(),
			files_scroll: ScrollHandle::new(),
			earlier: EarlierState::default(),
			mock_modal: None,
			enlarged_file: None,
			_mock_check: Task::ready(()),
			_chat_filter_sub,
		}
	}

	/// Resets per-space ephemeral UI state when opening a different space.
	pub(crate) fn open(&mut self, space: &SharedString) {
		if self.space.as_ref() != Some(space) {
			self.space = Some(space.clone());
			self.chat_filter_query.clear();
			self.pending_clear_filters.set(true);
			self.files_collapsed.clear();
			self.earlier.reset();
			self.sheet = None;
			self.all_deadlines = false;
			self.scroll.set_offset(point(px(0.), px(0.)));
			self.file_body_scroll.set_offset(point(px(0.), px(0.)));
			self.mock_modal = None;
			self.enlarged_file = None;
			self._mock_check = Task::ready(());
		}
	}

	/// Empties the Find field after a switch of spaces, so a query typed in one space never shows in
	/// another.
	pub(crate) fn flush_pending_filter_clears(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.pending_clear_filters.replace(false) {
			self.chat_filter.update(cx, |input, cx| {
				if !input.value().is_empty() {
					input.set_value("", window, cx);
				}
			});
		}
	}

	/// Focuses the rail-aligned `Find chats` input in the Space left column.
	pub(crate) fn focus_chat_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.flush_pending_filter_clears(window, cx);
		self.chat_filter.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	/// Opens the Chats and files sheet, with its Find field focused when `find` is set.
	pub(crate) fn open_sheet(&mut self, find: bool, window: &mut Window, cx: &mut Context<Self>) {
		if !self.sheet.as_ref().is_some_and(|sheet| !sheet.closing()) {
			let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
			self.sheet = Some(Open::new(back_to, window, cx));
			// The lists' scroll is shared with the column beside a chat; the sheet opens at its top.
			self.files_scroll.set_offset(point(px(0.), px(0.)));
		}
		if find {
			self.focus_chat_filter(window, cx);
		}
		cx.notify();
	}

	/// Closes the Chats and files sheet and empties its Find field.
	pub(crate) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(sheet) = self.sheet.as_mut().filter(|sheet| !sheet.closing()) {
			sheet.close(window, cx);
			clear_chat_filter(&mut self.chat_filter_query, &self.chat_filter, window, cx);
			cx.notify();
		}
	}

	/// Whether the Chats and files sheet is open and not leaving.
	pub(crate) fn sheet_open(&self) -> bool {
		self.sheet.as_ref().is_some_and(|sheet| !sheet.closing())
	}

	/// The page arrives: its motion starts at rest, an open file that covers it takes the focus
	/// again, and the teacher's note is folded.
	pub(crate) fn arrive(&mut self, slide: bool) {
		self.motion.arrive(slide);
		self.file_cover = None;
		self.whole_note = false;
	}

	/// Keeps the open file's focus while it `covers` the page: it takes the focus when it starts
	/// covering, and gives it back to what had it when it stops. The keys it takes them on.
	pub(crate) fn keep_file_cover(&mut self, covers: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<FocusHandle> {
		if covers && self.file_cover.is_none() {
			let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
			self.file_cover = Some(Open::new(back_to, window, cx));
		} else if !covers && let Some(mut open) = self.file_cover.take() {
			open.close(window, cx);
		}
		self.file_cover.as_ref().map(Open::keys)
	}

	/// Whether the open file covers the page and is not leaving.
	pub(crate) fn file_covering(&self) -> bool {
		self.file_cover.is_some() && !self.motion.pane_closing()
	}

	/// Closes the open file: its pane leaves first, and the focus goes back to what had it.
	pub(crate) fn close_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(space) = self.space.clone() {
			self.motion.close_pane(space);
		}
		if let Some(mut open) = self.file_cover.take() {
			open.close(window, cx);
		}
		window.refresh();
	}

	/// Shows every deadline under the large words, or again only the first three.
	pub(crate) fn toggle_all_deadlines(&mut self, cx: &mut Context<Self>) {
		self.all_deadlines = !self.all_deadlines;
		cx.notify();
	}

	/// Unfolds the teacher's note to its whole text, or folds it to its one line again.
	pub(crate) fn toggle_whole_note(&mut self, cx: &mut Context<Self>) {
		self.whole_note = !self.whole_note;
		cx.notify();
	}

	/// Leaving the page drops the sheet at once (its Find words empty on the next draw), and gives
	/// the space whose file pane was leaving, so its file closes at once.
	pub(crate) fn leave_page(&mut self) -> Option<SharedString> {
		if self.sheet.take().is_some() {
			self.chat_filter_query.clear();
			self.pending_clear_filters.set(true);
		}
		self.motion.take_closing_pane()
	}

	/// Drops the sheet once its leave has ended.
	pub(crate) fn prune_sheet(&mut self, window: &mut Window, cx: &App) {
		if self.sheet.as_ref().is_some_and(|sheet| sheet.gone(window, cx)) {
			self.sheet = None;
		}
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
		// A file opened while the pane leaves keeps the pane open.
		self.motion.take_closing_pane();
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
	Sparse,
}

pub(crate) struct ProgressModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<ProgressPage>,
	pub(crate) space: SpaceRef,
	pub(crate) scroll: ScrollHandle,
	pub(crate) side_scroll: ScrollHandle,
	pub(crate) file_body_scroll: ScrollHandle,
	pub(crate) shown: Read<Shown>,
	/// Its tab's place among the open spaces, so a tab switch slides the words from the side the
	/// learner came from.
	pub(crate) tab: usize,
	/// The Ask box's model.
	pub(crate) ask_model: Rc<AskModel>,
	/// Shared `FilesPage` entity powering the right-column `File` viewer.
	pub(crate) files_page: Entity<FilesPage>,
	/// The Chats and files sheet while open or leaving.
	pub(crate) sheet: Option<Open>,
	pub(crate) all_deadlines: bool,
	pub(crate) whole_note: bool,
	/// Teacher question card at the top of the right column when a gap exists for this space.
	pub(crate) right_gap: Option<RightGapData>,
	/// Persistent left/right column open flags, active right tab, and open right file from `ViewState`.
	pub(crate) left_open: bool,
	pub(crate) right_open: bool,
	pub(crate) right_tab: RightTab,
	pub(crate) open_right_file: Option<OpenRightFile>,
	pub(crate) chat_filter_input: Entity<InputState>,
	pub(crate) chat_filter_query: String,
	/// The sheet's Find words, which narrow the files while the sheet is open.
	pub(crate) files_query: String,
	pub(crate) files_collapsed: HashSet<SharedString>,
	pub(crate) files_scroll: ScrollHandle,
	pub(crate) earlier_expanded: bool,
	pub(crate) earlier_expanded_at: Option<Moment>,
	pub(crate) mock_dialog: Option<NewMockDialogView>,
}

pub(crate) struct Shown {
	pub(crate) due_reviews: usize,
	/// The large words and the lesson tile's words.
	pub(crate) words: Rc<SpaceWords>,
	pub(crate) continue_hero: Option<ContinueHero>,
	/// The chats the sheet and the chat's left column list (5 at rest, or all when expanded or
	/// found).
	pub(crate) left_chats: Vec<LeftChatRow>,
	pub(crate) total_space_chats: usize,
	pub(crate) featured_deadline: Option<FeaturedDeadline>,
	pub(crate) later_deadlines: Vec<LaterDeadline>,
	/// Urgent deadline badge (`"3d"`, `"today"`, `"late"`) when a deadline is due within 7 days.
	pub(crate) urgent_deadline_badge: Option<SharedString>,
	pub(crate) made: Vec<MadeItem>,
	pub(crate) left_files: LeftFilesView,
	/// Resolved `(name, optional path)` for `open_right_file`, when one is open.
	pub(crate) open_file_meta: Option<(SharedString, Option<SharedString>)>,
}

impl ProgressModel {
	pub(crate) fn new(
		(feed, view): (&Feed, &ViewState),
		id: &SharedString,
		now_ms: i64,
		(frame, page, files_page): (Entity<Frame>, Entity<ProgressPage>, Entity<FilesPage>),
		ask_model: Rc<AskModel>,
		right_gap: Option<RightGapData>,
		cx: &App,
	) -> ProgressModel {
		let data = feed.data();
		let space_rec = data.spaces.ready().and_then(|spaces| spaces.iter().find(|space| &space.id == id));
		let space = space_rec.map_or_else(|| SpaceRef { id: id.clone(), name: SharedString::default(), color_index: 0 }, SpaceRef::of);
		let tab = data.spaces.ready().and_then(|spaces| spaces.iter().filter(|space| !space.closed).position(|space| &space.id == id)).unwrap_or_default();
		let left_open = view.left_open(id);
		let right_open = view.right_open(id);
		let right_tab = view.right_tab(id);
		let open_right_file = view.open_right_file(id).cloned();

		let state = page.read(cx);
		let sessions = data.lessons.ready().map(Vec::as_slice).unwrap_or(&[]);
		let chat_q = state.chat_filter_query.clone();
		// The sheet's one Find field finds its files too.
		let filter_q = if state.sheet_open() { chat_q.clone() } else { String::new() };
		let earlier_exp = state.earlier.expanded;
		let open_file_id = open_right_file.as_ref().map(|f| f.file_id.as_ref());
		let shown = match (&data.spaces, data.progress.get(id), &data.deadlines) {
			(Read::Failed(why), _, _) | (_, Some(Read::Failed(why)), _) | (_, _, Read::Failed(why)) => Read::Failed(why.clone()),
			(_, Some(Read::Ready(progress)), Read::Ready(deadlines)) => Read::Ready(shown_space(
				progress,
				deadlines,
				&space,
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
			scroll: state.scroll.clone(),
			side_scroll: state.side_scroll.clone(),
			file_body_scroll: state.file_body_scroll.clone(),
			shown,
			tab,
			ask_model,
			files_page,
			sheet: state.sheet.clone(),
			all_deadlines: state.all_deadlines,
			whole_note: state.whole_note,
			right_gap,
			left_open,
			right_open,
			right_tab,
			open_right_file,
			chat_filter_input: state.chat_filter.clone(),
			chat_filter_query: chat_q,
			files_query: filter_q,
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
	space: &SpaceRef,
	sessions: &[crate::derive::search::LessonSummary],
	(chat_query, filter_query, earlier_expanded, open_file_id): (&str, &str, bool, Option<&str>),
	now_ms: i64,
) -> Shown {
	let id = &space.id;
	let open: Vec<&Deadline> = deadlines.open.iter().filter(|deadline| &deadline.space_id == id).collect();
	let continue_hero = space_continue_hero(space, progress, &open);
	let lesson_refs: Vec<&LessonRow> = progress.lessons.iter().collect();
	let left_limit = (!earlier_expanded).then_some(SPACE_LEFT_CHATS_LIMIT);
	let (left_chats, total_space_chats) = left_chats(sessions, &lesson_refs, Some(id.as_ref()), chat_query, left_limit);
	let dl_prog: HashMap<&str, &DeadlineProgress> = progress.deadlines.iter().map(|d| (d.id.as_ref(), d)).collect();
	let space_slice = [space.clone()];
	let (featured_deadline, later_deadlines) = right_deadlines(&open, &space_slice, &dl_prog, now_ms);
	let urgent_deadline_badge = urgent_deadline_badge(&open, now_ms);
	let mut prog_map = HashMap::new();
	prog_map.insert(id.clone(), progress);
	let made = made_rows(&space_slice, &prog_map, Some(id.as_ref()));
	let held = Held {
		// A plain chat counts as working in the space, as a lesson does.
		last: progress.lessons.iter().map(|lesson| lesson.updated_at.as_str()).chain(sessions.iter().filter(|chat| chat.space_id.as_ref() == Some(id)).map(|chat| chat.updated_at.as_ref())).max(),
		// Counted without the sheet's Find, which only narrows the lists.
		nothing: !sessions.iter().any(|chat| chat.space_id.as_ref() == Some(id)) && progress.lessons.is_empty() && progress.space_files.is_empty() && made.is_empty(),
		note: progress.note.as_ref().map(|note| &note.text),
	};
	let words = Rc::new(SpaceWords::of(large(&space.name, &open, &progress.deadlines, &held, now_ms), continue_hero.as_ref(), progress.due_reviews));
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
		words,
		continue_hero,
		left_chats,
		total_space_chats,
		featured_deadline,
		later_deadlines,
		urgent_deadline_badge,
		made,
		left_files,
		open_file_meta,
	}
}
