//! A space's page (`SpacePage::Progress`) state and model, with no look in it. `ProgressPage` keeps
//! what lasts only while the window is open (the sidebar's Find field, collapsed file groups, the
//! chats list's expansion, scroll handles, the page's motion, the mock dialog, the enlarged
//! document view) and reads the right column's state from `ViewState`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, ElementId, Entity, FocusHandle, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, px};

use super::EarlierState;
use super::ask::AskModel;
use super::files::FilesPage;
use crate::records::spaces::{Space, SpaceRef};
use super::progress_parts::{EnlargedRightFile, NewMockModal};
pub(crate) use super::progress_parts::NewMockDialogView;
use super::space_page::SpaceMotion;
use crate::derive::one_window::{
	ContinueHero, FeaturedDeadline, LaterDeadline, LeftChatRow, LeftFilesView, MadeItem, SPACE_LEFT_CHATS_LIMIT, left_chats, made_rows,
	is_new_folder_file, right_deadlines, space_continue_hero, space_file_groups, urgent_deadline_badge,
};
use crate::derive::space_page::{Held, Large, SpaceWords, large};
use crate::frame::Frame;
use crate::kit::bar_sheet;
use crate::kit::dialog::{self, Modal, Open};
use crate::kit::one_window::file_place::FilePlace;
use crate::kit::one_window::right_column::RightGapData;
use crate::motion::scroll::{self, Glide};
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
	/// The page's glide back to its top as a switch of spaces slides its words.
	scroll_glide: Glide,
	/// Another space was opened, so the page goes back to its top on its next draw.
	back_to_top: bool,
	pub(crate) side_scroll: ScrollHandle,
	/// The chat and the tab whose list `side_scroll` holds the place of.
	side_shows: Option<(ElementId, RightTab)>,
	pub(crate) file_place: Rc<FilePlace>,
	/// The open file covers the page as last drawn.
	file_over: bool,
	/// While the open file has taken the keys of the page it covers: its own, and the focus it gives
	/// back on close.
	file_cover: Option<Open>,
	/// The open file stood beside the page and has not taken the keys since.
	file_stood_beside: bool,
	/// The keys are in the sidebar, or wait for its Find field. The frame says so before the page
	/// is drawn.
	pub(crate) sidebar_has_keys: bool,
	/// Every deadline shows under the large words, not only the first three after the nearest.
	all_deadlines: bool,
	/// The teacher's note shows whole, not cut on its one line. Not kept: a page arrives folded.
	whole_note: bool,
	pub(crate) motion: SpaceMotion,
	/// The sidebar's Find field, which finds the space's chats and files.
	pub(crate) find: Entity<InputState>,
	pub(crate) find_query: String,
	/// Set when `open()` switches to a different space so the stale `InputState` value clears on
	/// the next render that has a `Window`.
	pending_find_clear: Cell<bool>,
	/// Collapsed file groups in the sidebar's `Files` list.
	pub(crate) files_collapsed: HashSet<SharedString>,
	pub(crate) files_scroll: ScrollHandle,
	/// Whether the sidebar's `Chats` rows are expanded past the initial cap.
	pub(crate) earlier: EarlierState,
	pub(super) mock_modal: Option<Modal<NewMockModal>>,
	pub(super) enlarged_file: Option<EnlargedRightFile>,
	pub(super) _mock_check: Task<()>,
	_find_sub: Subscription,
}

impl ProgressPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> ProgressPage {
		let find = cx.new(|cx| InputState::new(window, cx));
		let _find_sub = cx.subscribe_in(&find, window, |page, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				let next = input.read(cx).value().to_string();
				if next != page.find_query {
					page.find_query = next;
					scroll::place(&page.files_scroll, px(0.));
					cx.notify();
				}
			}
		});
		ProgressPage {
			frame,
			app,
			space: None,
			scroll: ScrollHandle::new(),
			scroll_glide: Glide::default(),
			back_to_top: false,
			side_scroll: ScrollHandle::new(),
			side_shows: None,
			file_place: Rc::default(),
			file_over: false,
			file_cover: None,
			file_stood_beside: false,
			sidebar_has_keys: false,
			all_deadlines: false,
			whole_note: false,
			motion: SpaceMotion::new(cx),
			find,
			find_query: String::new(),
			pending_find_clear: Cell::new(false),
			files_collapsed: HashSet::new(),
			files_scroll: ScrollHandle::new(),
			earlier: EarlierState::default(),
			mock_modal: None,
			enlarged_file: None,
			_mock_check: Task::ready(()),
			_find_sub,
		}
	}

	/// Resets per-space ephemeral UI state when opening a different space.
	pub(crate) fn open(&mut self, space: &SharedString) {
		if self.space.as_ref() != Some(space) {
			self.space = Some(space.clone());
			self.find_query.clear();
			self.pending_find_clear.set(true);
			self.files_collapsed.clear();
			self.earlier.reset();
			self.all_deadlines = false;
			self.back_to_top = true;
			// Another space's file opens on its page.
			self.file_place.ask(false);
			self.mock_modal = None;
			self.enlarged_file = None;
			self._mock_check = Task::ready(());
		}
	}

	/// Takes the page back to its top after another space was opened: with the words while a switch
	/// slides them (`sliding`), so the words leaving never jump, else at once, as a page opens at
	/// rest. Then moves the page on its way, in the page's draw.
	pub(crate) fn drive_scroll(&mut self, sliding: bool, window: &mut Window, cx: &App) {
		if std::mem::take(&mut self.back_to_top) {
			if sliding {
				self.scroll_glide.to(px(0.));
			} else {
				scroll::place(&self.scroll, px(0.));
			}
		}
		self.scroll_glide.drive(&self.scroll, window, cx);
	}

	/// The right column of `chat` shows `tab`. Another tab, or another chat's, opens at its top. An
	/// open file scrolls by itself, so the list it covers keeps its place.
	pub(crate) fn side_shown(&mut self, chat: &ElementId, tab: RightTab) {
		let shows = Some((chat.clone(), tab));
		if tab != RightTab::File && self.side_shows != shows {
			scroll::place(&self.side_scroll, px(0.));
			self.side_shows = shows;
		}
	}

	/// Empties the Find field after a switch of spaces, so a query typed in one space never shows in
	/// another.
	pub(crate) fn flush_pending_find_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.pending_find_clear.replace(false) {
			self.find.update(cx, |input, cx| {
				if !input.value().is_empty() {
					input.set_value("", window, cx);
				}
			});
		}
	}

	/// Focuses the sidebar's Find field.
	pub(crate) fn focus_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.flush_pending_find_clear(window, cx);
		self.find.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	/// The page arrives: its motion starts at rest, an open file that covers it takes the focus
	/// again, and the teacher's note is folded.
	pub(crate) fn arrive(&mut self, slide: bool) {
		self.motion.arrive(slide);
		self.file_over = false;
		self.file_cover = None;
		self.file_stood_beside = false;
		self.whole_note = false;
	}

	/// Keeps the open file's focus while it covers the page, which it does with no room `beside` it:
	/// it takes the focus once it covers, and gives it back when it stops. The keys it takes them on.
	/// It leaves them with whatever lies over the page, a sheet or a dialog, until that closes. It
	/// leaves them in the sidebar too when only the page's width changed, as the sidebar opening for
	/// Find makes the page narrower.
	pub(crate) fn keep_file_cover(&mut self, file_open: bool, beside: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<FocusHandle> {
		self.file_over = file_open && !beside;
		if !self.file_over {
			self.file_stood_beside = file_open;
			if let Some(mut open) = self.file_cover.take()
				&& open.keys().contains_focused(window, cx)
			{
				open.close(window, cx);
			}
		} else if self.file_cover.is_none() {
			let in_sidebar = self.file_stood_beside && self.sidebar_has_keys;
			if !in_sidebar && !bar_sheet::any_open(cx) && !dialog::has_keys(window, cx) {
				let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
				self.file_cover = Some(Open::new(back_to, window, cx));
				self.file_stood_beside = false;
			}
		}
		self.file_cover.as_ref().map(Open::keys)
	}

	/// Whether the open file covers the page and is not leaving.
	pub(crate) fn file_covering(&self) -> bool {
		self.file_over && !self.motion.pane_closing()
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

	/// Leaving the page gives the space whose file pane was leaving, so its file closes at once.
	pub(crate) fn leave_page(&mut self) -> Option<SharedString> {
		self.motion.take_closing_pane()
	}

	/// Toggles collapse state of one group in the left `Files` section.
	pub(crate) fn toggle_file_group(&mut self, key: SharedString, cx: &mut Context<Self>) {
		if !self.files_collapsed.remove(&key) {
			self.files_collapsed.insert(key);
		}
		cx.notify();
	}

	/// A file is opened: it takes the keys where it covers the page, and it stays when the pane was
	/// leaving with the last one.
	pub(crate) fn file_opened(&mut self) {
		self.file_stood_beside = false;
		self.motion.take_closing_pane();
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
	pub(crate) file_place: Rc<FilePlace>,
	pub(crate) shown: Read<Shown>,
	/// Its tab's place among the open spaces, so a tab switch slides the words from the side the
	/// learner came from.
	pub(crate) tab: usize,
	/// The Ask box's model.
	pub(crate) ask_model: Rc<AskModel>,
	/// Shared `FilesPage` entity powering the right-column `File` viewer.
	pub(crate) files_page: Entity<FilesPage>,
	pub(crate) all_deadlines: bool,
	pub(crate) whole_note: bool,
	/// Teacher question card at the top of the right column when a gap exists for this space.
	pub(crate) right_gap: Option<RightGapData>,
	/// The right column's active tab and its open file from `ViewState`.
	pub(crate) right_tab: RightTab,
	pub(crate) open_right_file: Option<OpenRightFile>,
	pub(crate) find_input: Entity<InputState>,
	pub(crate) find_query: String,
	pub(crate) files_collapsed: HashSet<SharedString>,
	pub(crate) files_scroll: ScrollHandle,
	pub(crate) earlier_expanded: bool,
	pub(crate) mock_dialog: Option<NewMockDialogView>,
	pub(crate) starts: Starts,
}

/// At most this many closed spaces show under an empty space's Ask box; the Menu lists every one.
const STARTS_REOPEN: usize = 3;

/// What stands under an empty space's Ask box while it is the only open space: closed spaces to
/// reopen, and whether a chat is in no space, so nothing the old "+" page offered is lost.
#[derive(Clone, Default)]
pub(crate) struct Starts {
	pub(crate) reopen: Vec<Space>,
	pub(crate) unsorted: bool,
}

#[derive(Clone)]
pub(crate) struct Shown {
	pub(crate) due_reviews: usize,
	/// The large words and the lesson tile's words.
	pub(crate) words: Rc<SpaceWords>,
	pub(crate) continue_hero: Option<ContinueHero>,
	/// The chats the sidebar lists (5 at rest, or all when expanded or found).
	pub(crate) left_chats: Vec<LeftChatRow>,
	pub(crate) total_space_chats: usize,
	pub(crate) featured_deadline: Option<FeaturedDeadline>,
	pub(crate) later_deadlines: Vec<LaterDeadline>,
	/// The name of an interview the teacher has no date for yet.
	pub(crate) waiting_interview: Option<SharedString>,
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
		let space = space_rec.map_or_else(|| SpaceRef { id: id.clone(), name: SharedString::default(), color_index: 0, unnamed: false }, SpaceRef::of);
		let tab = data.spaces.ready().and_then(|spaces| spaces.iter().filter(|space| !space.closed).position(|space| &space.id == id)).unwrap_or_default();
		let right_tab = view.right_tab(id);
		let open_right_file = view.open_right_file(id).cloned();

		let state = page.read(cx);
		let sessions = data.lessons.ready().map(Vec::as_slice).unwrap_or(&[]);
		let find_q = state.find_query.clone();
		let earlier_exp = state.earlier.expanded;
		let open_file_id = open_right_file.as_ref().map(|f| f.file_id.as_ref());
		let shown = match (&data.spaces, data.progress.get(id), &data.deadlines) {
			(Read::Failed(why), _, _) | (_, Some(Read::Failed(why)), _) | (_, _, Read::Failed(why)) => Read::Failed(why.clone()),
			(_, Some(Read::Ready(progress)), Read::Ready(deadlines)) => Read::Ready(shown_space(
				progress,
				deadlines,
				&space,
				sessions,
				(&find_q, earlier_exp, open_file_id),
				now_ms,
			)),
			(_, Some(Read::Waiting { since }), _) | (Read::Waiting { since }, _, _) | (_, _, Read::Waiting { since }) => Read::Waiting { since: *since },
			(Read::Ready(_), None, Read::Ready(_)) => Read::Failed("the space is gone".to_owned()),
		};
		let empty = matches!(&shown, Read::Ready(shown) if shown.words.large == Large::Empty);
		let all = data.spaces.ready().map(Vec::as_slice).unwrap_or_default();
		let starts = if empty && all.iter().filter(|space| !space.closed).count() == 1 {
			Starts { reopen: all.iter().filter(|space| space.closed).take(STARTS_REOPEN).cloned().collect(), unsorted: data.has_unsorted_chats() }
		} else {
			Starts::default()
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
			file_place: state.file_place.clone(),
			shown,
			tab,
			ask_model,
			files_page,
			all_deadlines: state.all_deadlines,
			whole_note: state.whole_note,
			right_gap,
			right_tab,
			open_right_file,
			find_input: state.find.clone(),
			find_query: find_q,
			files_collapsed: state.files_collapsed.clone(),
			files_scroll: state.files_scroll.clone(),
			earlier_expanded: earlier_exp,
			mock_dialog,
			starts,
		}
	}

	/// Whether the right side's `Deadlines` tab has something of the space's own to show: a deadline,
	/// an interview with no date yet or the teacher's question about a deadline.
	pub(crate) fn deadlines_have_something(&self) -> bool {
		self.right_gap.is_some()
			|| self.shown.ready().is_some_and(|shown| shown.featured_deadline.is_some() || !shown.later_deadlines.is_empty() || shown.waiting_interview.is_some())
	}
}

fn shown_space(
	progress: &SpaceProgress,
	deadlines: &Deadlines,
	space: &SpaceRef,
	sessions: &[crate::derive::search::LessonSummary],
	(find_query, earlier_expanded, open_file_id): (&str, bool, Option<&str>),
	now_ms: i64,
) -> Shown {
	let id = &space.id;
	let open: Vec<&Deadline> = deadlines.open.iter().filter(|deadline| &deadline.space_id == id).collect();
	let continue_hero = space_continue_hero(space, progress, &open, now_ms);
	let lesson_refs: Vec<&LessonRow> = progress.lessons.iter().collect();
	let left_limit = (!earlier_expanded).then_some(SPACE_LEFT_CHATS_LIMIT);
	let (left_chats, total_space_chats) = left_chats(sessions, &lesson_refs, id.as_ref(), find_query, left_limit);
	let dl_prog: HashMap<&str, &DeadlineProgress> = progress.deadlines.iter().map(|d| (d.id.as_ref(), d)).collect();
	let space_slice = [space.clone()];
	let (featured_deadline, later_deadlines) = right_deadlines(&open, &space_slice, &dl_prog, now_ms);
	let urgent_deadline_badge = urgent_deadline_badge(&open, now_ms);
	let mut prog_map = HashMap::new();
	prog_map.insert(id.clone(), progress);
	let made = made_rows(&space_slice, &prog_map);
	// Counted without Find, which only narrows the lists.
	let held = Held::of(id, progress, sessions);
	let words = Rc::new(SpaceWords::of(large(&space.name, &open, &progress.deadlines, &held, now_ms), continue_hero.as_ref(), progress.due_reviews));
	let new_ids: HashSet<&str> = progress
		.space_files
		.iter()
		.filter(|f| is_new_folder_file(f, now_ms))
		.map(|f| f.id.as_ref())
		.collect();
	let left_files = space_file_groups(&progress.space_files, find_query, &new_ids);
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
		waiting_interview: progress.waiting_interview.clone(),
		urgent_deadline_badge,
		made,
		left_files,
		open_file_meta,
	}
}
