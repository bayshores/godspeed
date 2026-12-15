//! A space's page (`Place::Space { id, page: SpacePage::Progress }`): the large words and the panel
//! (`kit::space_page`), the Chats and files sheet over it (`kit::chats_files_sheet`), and the
//! space's dialogs. Also the space's left column and right column for an open chat in the space,
//! which keeps them until the chat is rebuilt.

mod mock_dialog;

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, FocusHandle, KeyDownEvent, SharedString, TestSupportExt as _, Window, div, px, size};

use self::mock_dialog::draw_new_mock_dialog;
use crate::derive::space_page::{Large, Rect, file_pane, fits_beside};
use crate::kit::ask::quick_check::quick_check_card;
use crate::kit::chats_files_sheet::{ChatsFilesSheet, chats_files_sheet, two_columns};
use crate::kit::corner_room::{self, PageParts};
use crate::kit::dialog::Open;
use crate::kit::one_window::chats_rail::{CHAT_ROW, ROW_SIDE, chat_filter_well, clear_chat_filter, open_chat, toggle_all_chats};
use crate::kit::one_window::files_column::{KeyCallback, SpaceLeftColumnSpec, below_chats, sheet_lists, space_left_column};
use crate::kit::one_window::middle_sheet::{one_window_composer, run_continue_target};
use crate::kit::one_window::right_column::{RightColumnSpec, made_row, right_deadlines_body};
use crate::kit::one_window::RIGHT_COL_W;
use crate::kit::one_window::right_file::{RightFileData, right_file_view};
use crate::kit::one_window::right_switcher::shows_right_file;
use crate::kit::placeholder::{block, part};
use crate::kit::{glass, keys, reg, reg_fills};
use crate::kit::space_page::{OnDeadline, PAGE, Panel, SpacePage, WordKeys, space_page, with_the_words};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::{self, Travel, inert};
use crate::pages::progress::{ProgressModel, Shown};
use crate::pages::{Place, SpacePage as SpacePlace};
use crate::records::Read;
use crate::records::files::FilePreviewData;


pub(crate) fn progress(model: &ProgressModel, room: Room, outgoing: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	if !outgoing {
		model.page.update(cx, |p, cx| p.flush_pending_filter_clears(window, cx));
	}
	if !matches!(model.shown, Read::Ready(_)) {
		if !outgoing {
			corner_room::tell(PageParts { space: model.space.id.clone(), window: window.viewport_size(), whole: corner_room::whole(cx), room: room.size, parts: None, file: None, title_obstacles: Vec::new() }, window, cx);
		}
		let body = part(
			(PAGE, "page"),
			&model.shown,
			|cx| {
				v_flex()
					.w_full()
					.p(px(24.))
					.gap(px(20.))
					.child(block(px(460.), px(40.), cx))
					.child(block(px(640.), px(140.), cx))
			},
			|_, _, _| None,
			("Couldn't load this space's progress.", &model.frame),
			window,
			cx,
		);
		return div()
			.id(reg(&format!("{PAGE}:{}", room.width.name())))
			.w_full()
			.relative()
			.children(body)
			.test_support()
			.into_any_element();
	}

	if !outgoing {
		model.page.update(cx, |p, cx| p.prune_sheet(window, cx));
	}
	// The model holds its own copy of the sheet, built before the prune, so a sheet that has
	// finished leaving is left out here too: no later draw may come to drop it.
	let open = (!outgoing).then(|| model.sheet.as_ref().filter(|open| !open.gone(window, cx))).flatten();
	let body = model.shown.ready().map(|shown| page_of(model, shown, room, outgoing, window, cx));
	let sheet = model.shown.ready().zip(open).map(|(shown, open)| sheet_of(model, shown, open, room, window, cx));
	let overlays = (!outgoing).then(|| progress_overlays(model, room.size.height, window, cx));

	div().size_full().relative().children(body).children(sheet).children(overlays.into_iter().flatten()).into_any_element()
}

/// The large words and the panel, their motion read from the page, and the file pane while a file
/// is open. Where the panel fits beside the pane, the pane stands at the window's right and the
/// page lays out in the room it leaves; elsewhere the open file covers the page, which then takes
/// no press, and is hidden while it is covered whole, so Tab reaches none of its keys.
fn page_of(model: &ProgressModel, shown: &Shown, room: Room, outgoing: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	// The page shows the file by the rule the column beside a chat shows it by, with no plan here: the
	// right side open, on its File tab (or a Plan tab, which falls back to File).
	let file = shows_right_file(model.right_open, model.right_tab, model.open_right_file.is_some())
		.then(|| space_right_file_data(model, shown, false, None))
		.flatten();
	let (width, height) = (f32::from(room.size.width), f32::from(room.size.height));
	let beside = fits_beside(width, RIGHT_COL_W);
	let cards = f32::from(corner_room::height(cx));
	let ((words, sliding), (pane, opening, closed), (cover, crossing), cover_keys, (stacked, traveling), measured, closing) = model.page.update(cx, |p, cx| {
		let pane = p.motion.pane(file.is_some(), cx);
		let cover = p.motion.cover(beside, cx);
		let closing = p.motion.pane_closing();
		let cover_keys = (!outgoing).then(|| p.keep_file_cover(file.is_some() && !beside && !closing, window, cx)).flatten();
		let (_, page_w) = file_pane((width, height), RIGHT_COL_W, (pane.0, cover.0), cards);
		let words = p.motion.words(&model.space.id, model.tab, shown.words.clone(), cx);
		(words, pane, cover, cover_keys, p.motion.stacked(page_w, cx), p.motion.measured.clone(), closing)
	});
	if !outgoing {
		if sliding || opening || crossing || traveling {
			window.request_animation_frame();
		}
		if let Some(space) = closed {
			let frame = model.frame.clone();
			cx.defer(move |cx| frame.update(cx, |f, cx| f.close_right_file(space, false, cx)));
		}
	}
	// The room above the lasting corner card glides on a resting page and moves with a tab switch's
	// words, as the panel's parts do.
	let corner = with_the_words("corner", cards, &words, window, cx);
	let (at, page_w) = file_pane((width, height), RIGHT_COL_W, (pane, cover), corner);
	// How the page shows under the open file: whole, under part of it (it takes no press), or under
	// all of it at rest (laid out but not painted: no press, no Tab).
	let covered = if file.is_some() { (pane * cover).clamp(0., 1.) } else { 0. };
	let under = if covered <= 0. {
		Under::Clear
	} else if covered >= 1. && !opening && !crossing {
		Under::Hidden
	} else {
		Under::Covered
	};
	let file_open = file.is_some();
	let open_file = file.map(|file| file_pane_box(model, file, at, (pane, cover, closing), cover_keys, window, cx));
	// The page lays out in the room above the corner card as it rests, so a page that fits there has
	// no key under it, and its parts travel with the room as a card comes or goes. A taller page runs
	// on under the card to the window's foot, never cut at its edge.
	let whole = corner_room::whole(cx);
	let (rest_open, rest_cover) = (if file_open { 1. } else { 0. }, if beside { 0. } else { 1. });
	// Measure an open file pane at its full natural height (without shrinking for a whole card), so
	// opening a file never squashes the preview into a tall void under a 3-row card.
	let (rest_pane, rest_page_w) = file_pane((width, height), RIGHT_COL_W, (rest_open, rest_cover), 0.);
	let (page, parts) = space_page(
		SpacePage {
			room: size(px(page_w), room.size.height - px(corner)),
			foot: px(corner),
			whole,
			rest_width: px(rest_page_w),
			words,
			stacked,
			measured: &measured,
			scroll: &model.scroll,
			keys: word_keys(model),
			panel: panel_of(model, shown, window, cx),
		},
		window,
		cx,
	);
	// The corner rests its card whole only where it would lie over none of this: the page's parts as
	// they would lie at rest with the whole card under them, unless the open file hides them, and the
	// open file pane at its natural height.
	if !outgoing {
		let (shows, title_obstacles) = if file_open && !beside { (&[][..], Vec::new()) } else { (&parts.under_whole[..], parts.title_obstacles.to_vec()) };
		let told = PageParts {
			space: model.space.id.clone(),
			window: window.viewport_size(),
			whole,
			room: room.size,
			parts: Some(shows.to_vec()),
			file: file_open.then_some(rest_pane),
			title_obstacles,
		};
		corner_room::tell(told, window, cx);
	}
	// The page's box has no id of its own, so hiding it keeps every key's path, and with it the focus
	// a closing file gives back.
	let room_box = div().absolute().left_0().top_0().bottom_0().w(px(page_w)).child(page);
	let page = match under {
		Under::Clear => room_box,
		Under::Covered => inert(room_box),
		Under::Hidden => room_box.invisible(),
	};
	div()
		.id(reg_fills(&format!("{PAGE}:{}", room.width.name()), "The space page and the file open beside it fill the window under the top bar"))
		.size_full()
		.relative()
		.child(page)
		.children(open_file)
		.test_support()
		.into_any_element()
}

/// The open file's pane at `at`, `pane` of the way in and `cover` of the way over the page. Over the
/// page it holds the keys (`cover_keys`), and Esc closes it.
fn file_pane_box(model: &ProgressModel, mut file: RightFileData, at: Rect, (pane, cover, closing): (f32, f32, bool), cover_keys: Option<FocusHandle>, window: &mut Window, cx: &mut App) -> AnyElement {
	// The pane leaves before its file closes, so it never vanishes.
	let page = model.page.clone();
	file.on_close = Rc::new(move |window: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.close_file(window, cx)));
	let panel = cx.look().tokens.glass.panel;
	let pane_box = div()
		.absolute()
		.left(px(at.x))
		.top(px(at.y))
		.w(px(at.w))
		.h(px(at.h))
		.opacity(pane)
		.flex()
		.flex_col()
		.p(px(7.))
		.child(if cover > 0. { glass::over_words(panel) } else { glass::backdrop(panel) })
		.child(right_file_view(&file, Some(model.space.color_index), true, window, cx));
	let pane_box = if closing { inert(pane_box) } else { pane_box };
	// One id beside the page and over it, so the file keeps its place when the window crosses 992.
	let page = model.page.clone();
	pane_box
		.id(reg_fills(&format!("{PAGE}:file-pane"), "The open file's pane is as tall as the page's room, however short the file"))
		.occlude()
		.test_support()
		.when_some(cover_keys, |pane_box, keys| {
			pane_box.track_focus(&keys).on_key_down(move |event: &KeyDownEvent, window, cx| {
				if event.keystroke.key == "escape" {
					cx.stop_propagation();
					page.update(cx, |p, cx| p.close_file(window, cx));
				}
			})
		})
		.into_any_element()
}

/// What the keys among the large words do.
fn word_keys(model: &ProgressModel) -> WordKeys {
	let frame = model.frame.clone();
	let on_deadline: OnDeadline = Rc::new(move |id: SharedString, _: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.go(Place::Deadline(id), cx)));
	let (frame, space) = (model.frame.clone(), model.space.id.clone());
	let on_add_deadline: OnPress = Rc::new(move |window: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.open_add_deadline(space.clone(), None, window, cx)));
	let (frame, space) = (model.frame.clone(), model.space.id.clone());
	let on_add_files: OnPress = Rc::new(move |_: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.add_files_to_space(space.clone(), cx)));
	let page = model.page.clone();
	let on_all_deadlines: OnPress = Rc::new(move |_: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.toggle_all_deadlines(cx)));
	let page = model.page.clone();
	let on_whole_note: OnPress = Rc::new(move |_: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.toggle_whole_note(cx)));
	WordKeys { on_deadline, on_add_deadline, on_add_files, all_deadlines: (model.all_deadlines, on_all_deadlines), whole_note: (model.whole_note, on_whole_note) }
}

/// The panel: the lesson tile, Quick check, Chats and files, and the Ask box.
fn panel_of(model: &ProgressModel, shown: &Shown, window: &mut Window, cx: &mut App) -> Panel {
	let on_lesson = shown.continue_hero.as_ref().map(|hero| {
		let (frame, target) = (model.frame.clone(), hero.target.clone());
		Rc::new(move |_: &mut Window, cx: &mut App| run_continue_target(&frame, &target, cx)) as OnPress
	});
	let quick_open = model.ask_model.quick_check_open;
	let quick_check = (shown.due_reviews > 0 && !quick_open).then(|| {
		let (frame, space) = (model.frame.clone(), model.space.id.clone());
		(shown.due_reviews, Rc::new(move |_: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.open_quick_check(space.clone(), cx))) as OnPress)
	});
	let page = model.page.clone();
	let on_chats = (shown.words.large != Large::Empty).then(|| Rc::new(move |window: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.open_sheet(false, window, cx))) as OnPress);
	// An open Quick check stands over the Ask box it is answered in.
	let quick_card = quick_check_card(&model.ask_model, window, cx);
	// With the Ask box the panel's only part, the panel's glass is the box's frame.
	let alone = on_lesson.is_none() && quick_check.is_none() && on_chats.is_none() && quick_card.is_none();
	let framed = motion::to("progress-ask-framed", if alone { 0. } else { 1. }, cx.look().moves.glide, Travel::Place, window, cx);
	let ask = v_flex().w_full().gap(px(8.)).children(quick_card).child(one_window_composer(PAGE, &model.ask_model, framed, window, cx)).into_any_element();
	Panel { on_lesson, lesson_quiet: quick_open || model.ask_model.can_send, ask, framed, quick_check, on_chats }
}

/// How the page shows under the open file.
#[derive(Clone, Copy)]
enum Under {
	Clear,
	Covered,
	Hidden,
}

/// The Chats and files sheet over the page: the chats, the files and what was made, found by one
/// Find field.
fn sheet_of(model: &ProgressModel, shown: &Shown, open: &Open, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	// Two columns hold the chats and the files side by side; one holds the files below the chats.
	let files_from = if two_columns(room.size) { 0. } else { below_chats(shown.left_chats.len()) };
	let spec = left_spec(model, shown, None, None, files_from);
	let (chats, files) = sheet_lists(&spec, window, cx);
	let tokens = &cx.look().tokens;
	let made = (!shown.made.is_empty()).then(|| {
		let rows: Vec<AnyElement> = shown.made.iter().map(|item| made_row(PAGE, item, &spec.on_open_file, &model.frame, window, cx)).collect();
		v_flex()
			.id(reg(&format!("{PAGE}:made")))
			.w_full()
			.gap(px(2.))
			.child(div().h(px(CHAT_ROW)).pl(px(ROW_SIDE)).flex().items_center().child(Words::new("Made", Role::Body, tokens.text.one).named(PAGE, "made-head")))
			.children(rows)
			.test_support()
	});
	let files = v_flex().w_full().gap(px(18.)).child(files).children(made).into_any_element();
	let page = model.page.clone();
	let on_clear: OnPress = Rc::new(move |window: &mut Window, cx: &mut App| {
		page.update(cx, |p, cx| {
			clear_chat_filter(&mut p.chat_filter_query, &p.chat_filter, window, cx);
			cx.notify();
		});
	});
	let find = chat_filter_well(PAGE, &format!("{PAGE}:find"), &model.chat_filter_input, "Find", !model.chat_filter_query.is_empty(), on_clear, cx);
	let page = model.page.clone();
	let on_close: OnPress = Rc::new(move |window: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.close_sheet(window, cx)));
	chats_files_sheet(ChatsFilesSheet { open, room: room.size, find, chats, files, scroll: &model.files_scroll, on_close }, window, cx)
}

/// Renders Space-owned modal overlays (`Take a mock` dialog and enlarged right-column file viewer)
/// for both Space overview and active Space chats.
pub(crate) fn progress_overlays(model: &ProgressModel, room_h: gpui_kit::Pixels, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	model.page.update(cx, |p, cx| p.prune_mock_dialog(window, cx));
	let mock_dialog = model.mock_dialog.as_ref().filter(|d| !d.open.gone(window, cx)).map(|d| draw_new_mock_dialog(model, d, window, cx));
	let enlarged = model.page.update(cx, |p, cx| p.enlarged_over(room_h, window, cx));
	[mock_dialog, enlarged].into_iter().flatten().collect()
}

/// The space's left column beside an open chat in it: `Space overview`, its chats and its files.
pub(crate) fn space_left_from_progress(
	model: &ProgressModel,
	shown: &Shown,
	active_chat_id: Option<&SharedString>,
	reading_file_id: Option<&SharedString>,
	outgoing: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if !outgoing {
		model.page.update(cx, |p, cx| p.flush_pending_filter_clears(window, cx));
	}
	space_left_column(left_spec(model, shown, active_chat_id, reading_file_id, below_chats(shown.left_chats.len())), window, cx)
}

/// What the space's chats and files lists need, for the chat's left column and for the sheet.
fn left_spec<'a>(
	model: &'a ProgressModel,
	shown: &'a Shown,
	active_chat_id: Option<&'a SharedString>,
	reading_file_id: Option<&'a SharedString>,
	files_from: f32,
) -> SpaceLeftColumnSpec<'a> {
	let sp_id = model.space.id.clone();
	let ov_frame = model.frame.clone();
	let ov_space = sp_id.clone();
	let on_overview = Rc::new(move |_: &mut Window, cx: &mut App| {
		ov_frame.update(cx, |f, cx| f.go(Place::Space { id: ov_space.clone(), page: SpacePlace::Progress }, cx));
	});
	let new_frame = model.frame.clone();
	let new_space = sp_id.clone();
	let on_new_chat = Rc::new(move |window: &mut Window, cx: &mut App| {
		new_frame.update(cx, |f, cx| f.go_new_chat(new_space.clone(), true, window, cx));
	});

	let page_clear_chats = model.page.clone();
	let on_clear_chat_filter = Rc::new(move |window: &mut Window, cx: &mut App| {
		page_clear_chats.update(cx, |p, cx| {
			clear_chat_filter(&mut p.chat_filter_query, &p.chat_filter, window, cx);
			cx.notify();
		});
	});

	let on_open_chat = open_chat(&model.frame);
	let on_toggle_all_chats = toggle_all_chats(&model.page, |p| &mut p.earlier);

	let add_frame = model.frame.clone();
	let add_space = sp_id;
	let on_add_files = Rc::new(move |_: &mut Window, cx: &mut App| {
		add_frame.update(cx, |f, cx| f.add_files_to_space(add_space.clone(), cx));
	});

	let page_group = model.page.clone();
	let on_toggle_group = Rc::new(move |key: SharedString, _: &mut Window, cx: &mut App| {
		page_group.update(cx, |p, cx| p.toggle_file_group(key, cx));
	});

	let on_open_file = file_opener(model, active_chat_id.is_some());

	let selected_file_id = model.open_right_file.as_ref().map(|f| f.file_id.as_ref());

	SpaceLeftColumnSpec {
		space_color: model.space.color_index,
		active_chat_id,
		chats: &shown.left_chats,
		total_chats: shown.total_space_chats,
		chats_expanded: model.earlier_expanded,
		chats_expanded_at: model.earlier_expanded_at,
		chat_filter_input: &model.chat_filter_input,
		chat_filter_query: &model.chat_filter_query,
		files_view: &shown.left_files,
		selected_file_id,
		reading_file_id,
		collapsed: &model.files_collapsed,
		files_query: &model.files_query,
		scroll: &model.files_scroll,
		files_from,
		on_overview,
		on_new_chat,
		on_clear_chat_filter,
		on_open_chat,
		on_toggle_all_chats,
		on_add_files,
		on_toggle_group,
		on_open_file,
	}
}

/// Opens a file of the space in the pane beside the page, or beside the chat when `from_chat`,
/// closing the Chats and files sheet if it is open. The Files rows and the Made rows share it.
fn file_opener(model: &ProgressModel, from_chat: bool) -> KeyCallback {
	let (page, space) = (model.page.clone(), model.space.id.clone());
	Rc::new(move |file_id: SharedString, window: &mut Window, cx: &mut App| {
		page.update(cx, |p, cx| {
			p.close_sheet(window, cx);
			p.open_right_file(space.clone(), file_id, 1, from_chat, cx);
		});
	})
}

/// The space's `Deadlines + Made` body for `right_workspace_column` beside an active chat of the
/// space; a file opened from it opens beside the chat.
pub(crate) fn space_right_deadlines_body(
	model: &ProgressModel,
	shown: &Shown,
	horizontal_featured: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let add_frame = model.frame.clone();
	let add_space = model.space.id.clone();
	let add_btn = keys::plain_plus(PAGE, "add-deadline", "Add a deadline", cx)
		.on_click(move |_, window, cx| add_frame.update(cx, |frame, cx| frame.open_add_deadline(add_space.clone(), None, window, cx)))
		.into_any_element();


	right_deadlines_body(
		RightColumnSpec {
			page: PAGE,
			gap: model.right_gap.as_ref(),
			featured_deadline: shown.featured_deadline.as_ref(),
			later_deadlines: &shown.later_deadlines,
			add_deadline_btn: Some(add_btn),
			made: &shown.made,
			// Drawn only beside a chat of the space, which a file opened here keeps open.
			open_file: file_opener(model, true),
			frame: &model.frame,
			horizontal_featured,
		},
		window,
		cx,
	)
}

/// Builds `RightFileData` for the currently open right-column file in this Space, when one is open.
pub(crate) fn space_right_file_data<'a>(
	model: &'a ProgressModel,
	shown: &'a Shown,
	has_active_plan: bool,
	hovered_citation_page: Option<usize>,
) -> Option<RightFileData<'a>> {
	let open = model.open_right_file.as_ref()?;
	let name = shown
		.open_file_meta
		.as_ref()
		.map(|(n, _)| n.clone())
		.unwrap_or_else(|| open.file_id.clone());
	let sp_id = model.space.id.clone();
	let close_page = model.page.clone();
	let close_sp = sp_id.clone();
	let on_close = Rc::new(move |_: &mut Window, cx: &mut App| {
		close_page.update(cx, |p, cx| p.close_right_file(close_sp.clone(), has_active_plan, cx));
	});

	let page_ctrl = model.page.clone();
	let page_sp = sp_id;
	let on_page = Rc::new(move |next: usize, _: &mut Window, cx: &mut App| {
		page_ctrl.update(cx, |p, cx| p.set_right_file_page(page_sp.clone(), next, cx));
	});

	let enlarge_files = model.files_page.clone();
	let enlarge_page = model.page.clone();
	let enlarge_fid = open.file_id.clone();
	let enlarge_pg = open.page.max(1);
	let on_enlarge = Some(Rc::new(move |window: &mut Window, cx: &mut App| {
		let bytes = {
			let fp = enlarge_files.read(cx);
			match fp.preview.as_ref().and_then(Read::ready) {
				Some(FilePreviewData::Pdf { .. }) => fp.preview_pdf_pages.get(&(enlarge_fid.clone(), enlarge_pg)).cloned(),
				Some(FilePreviewData::Image { bytes, .. }) => Some(bytes.clone()),
				_ => None,
			}
		};
		if let Some(bytes) = bytes {
			enlarge_page.update(cx, |p, cx| p.enlarge_file(bytes, window, cx));
		}
	}) as Rc<dyn Fn(&mut Window, &mut App)>);

	let print_files = model.files_page.clone();
	let print_fid = open.file_id.clone();
	let on_print = Rc::new(move |window: &mut Window, cx: &mut App| {
		print_files.update(cx, |p, cx| p.print_space_file(&print_fid, window, cx));
	});

	let reveal_files = model.files_page.clone();
	let reveal_fid = open.file_id.clone();
	let on_reveal = Rc::new(move |_: &mut Window, cx: &mut App| {
		reveal_files.update(cx, |p, cx| p.reveal_space_file(&reveal_fid, cx));
	});

	Some(RightFileData {
		file_id: open.file_id.clone(),
		name,
		page: open.page.max(1),
		files_page: &model.files_page,
		hovered_citation_page,
		body_scroll: &model.file_body_scroll,
		on_close,
		on_page,
		on_enlarge,
		on_print,
		on_reveal,
	})
}
