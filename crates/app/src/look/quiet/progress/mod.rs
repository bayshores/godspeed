//! A space's page (`Place::Space { id, page: SpacePage::Progress }`): the large words and the panel
//! (`kit::space_page`), and the space's dialogs. Also the space's right column for an open chat in
//! the space, and the lists of its sidebar.

mod mock_dialog;
mod sidebar;

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, FocusHandle, KeyDownEvent, SharedString, TestSupportExt as _, Window, div, point, px, size};

use self::mock_dialog::draw_new_mock_dialog;
use super::sparse;
use crate::derive::lesson_dock::PageMarks;
use crate::derive::space_dialog::REOPEN;
use crate::derive::space_page::{Large, Rect, STARTING_HEIGHTS, drawn, file_pane, fits_beside, stacked_at, stacked_for_up, up_of};
use crate::kit::ask::quick_check::quick_check_card;
use crate::kit::corner_room::{self, PageParts};
use crate::kit::one_window::middle_sheet::{one_window_composer, run_continue_target};
use crate::kit::one_window::right_column::{RightColumnSpec, right_deadlines_body};
use crate::kit::one_window::right_col_w;
use crate::kit::one_window::right_file::{RightFileData, right_file_view};
use crate::kit::one_window::right_switcher::shows_right_file;
use crate::kit::placeholder::{block, part};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, glass, keys, reg, reg_fills, search};
use crate::kit::changing::with_the_words;
use crate::kit::space_page::{HIDDEN_UNDER_FILE, OnDeadline, PAGE, Panel, SpacePage, WordKeys, space_page};
use crate::kit::writing_row::OnPress;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::{self, Travel, inert};
use crate::pages::progress::{ProgressModel, Shown, Starts};
use crate::pages::Place;
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::view_state::OpenRightFile;


pub(crate) use self::sidebar::sidebar_lists;

pub(crate) fn progress(model: &ProgressModel, room: Room, outgoing: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	if !matches!(model.shown, Read::Ready(_)) {
		if !outgoing {
			model.page.update(cx, |p, _| p.motion.no_words(&model.space.id, model.tab));
			corner_room::tell(PageParts { space: model.space.id.clone(), window: window.viewport_size(), whole: corner_room::whole(cx), room: room.size, parts: None, file: None, title_obstacles: Vec::new() }, window, cx);
		}
		let (width, height) = (f32::from(room.size.width), f32::from(room.size.height - corner_room::height(cx)));
		let body = part(
			(PAGE, "page"),
			&model.shown,
			|cx| {
				// The blocks stand where the page about to land draws its words and its panel.
				let grow = cx.look().tokens.text_grow();
				let (at, up) = drawn(width, height, STARTING_HEIGHTS, stacked_at(width, false, grow), grow);
				let stand = |part: Rect| {
					let part = part.scaled(up);
					block(px(part.w), px(part.h), cx).absolute().left(px(part.x)).top(px(part.y))
				};
				div().relative().size_full().child(stand(at.words)).child(stand(at.panel))
			},
			|_, _, _| None,
			("Couldn't load this space's progress.", &model.frame),
			window,
			cx,
		);
		let page = if matches!(model.shown, Read::Failed(_)) {
			let side = cx.look().tokens.space.page_side.at(room.width);
			sparse(v_flex().size_full().items_center().px(side), v_flex().w_full().items_center().children(body), px(24.), cx)
		} else {
			div().size_full().children(body)
		};
		return page
			.id(reg_fills(&format!("{PAGE}:{}", room.width.name()), "The space page's room, while it is read or could not be"))
			.test_support()
			.into_any_element();
	}

	let body = model.shown.ready().map(|shown| page_of(model, shown, room, outgoing, window, cx));
	let overlays = (!outgoing).then(|| progress_overlays(model, room.size.height, window, cx));

	div().size_full().relative().children(body).children(overlays.into_iter().flatten()).into_any_element()
}

/// The large words and the panel, their motion read from the page, and the file pane while a file
/// is open. Where the panel fits beside the pane, the pane stands at the window's right and the
/// page lays out in the room it leaves; elsewhere the open file covers the page, which then takes
/// no press, and is hidden while it is covered whole, so Tab reaches none of its keys.
fn page_of(model: &ProgressModel, shown: &Shown, room: Room, outgoing: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	// The page shows the file by the rule the column beside a chat shows it by, with no plan here: on
	// its File tab (or a Plan tab, or a Deadlines tab with nothing, which fall back to File).
	let file = shows_right_file(model.right_tab, model.open_right_file.is_some(), model.deadlines_have_something())
		.then(|| open_right_file(model, shown))
		.flatten()
		.map(|(open, name)| space_right_file_data(model, (&open, name), false, (None, None)));
	let (width, height) = (f32::from(room.size.width), f32::from(room.size.height));
	// The page's width once the sidebar beside it rests, which its layout and corner card plan for.
	let rest_w = width - model.page.read(cx).motion.sidebar_to_come;
	let pane_w = right_col_w(cx);
	let beside = fits_beside(width, pane_w, cx.look().tokens.text_grow());
	let cards = f32::from(corner_room::height(cx));
	let ((words, sliding), (pane, opening, closed), (cover, crossing), cover_keys, (stacked, traveling, restacking), measured, closing) = model.page.update(cx, |p, cx| {
		let pane = p.motion.pane(file.is_some(), cx);
		let cover = p.motion.cover(beside, cx);
		let closing = p.motion.pane_closing();
		let cover_keys = (!outgoing).then(|| p.keep_file_cover(file.is_some() && !closing, beside, window, cx)).flatten();
		let (_, page_w) = file_pane((rest_w, height), pane_w, (pane.0, cover.0), cards);
		let stacked = p.motion.stacked(page_w, width, shown.words.large == Large::Empty, cx);
		let words = p.motion.words(&model.space.id, model.tab, shown.words.clone(), cx);
		(words, pane, cover, cover_keys, stacked, p.motion.measured.clone(), closing)
	});
	if !outgoing {
		model.page.update(cx, |p, cx| p.drive_scroll(sliding, window, cx));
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
	let corner = with_the_words(PAGE, "corner", cards, &words, window, cx);
	// So does the layout on a switch between an empty space, in one column, and one side by side.
	// It mixes how far up the parts are, as the page draws them after the switch, so a switch that
	// ends while the layout still travels hands it on where it was drawn.
	let with_words = with_the_words(PAGE, "stacked", up_of(f64::from(stacked)) as f32, &words, window, cx);
	let carrying = restacking && words.len() > 1;
	let stacked = if carrying { stacked_for_up(with_words) } else { stacked };
	// How far a switch has gone: by its parts while it carries the layout across, else by its words.
	let along = words.last().map_or(1., |newest| newest.opacity);
	let (laid_w, column_words_to) = model.page.update(cx, |p, _| {
		let gone = (words.len() > 1).then(|| if carrying { p.motion.crossed(stacked) } else { along });
		(p.motion.laid_width(width, rest_w, gone), carrying.then(|| p.motion.column_words_to()))
	});
	let (at, page_w) = file_pane((width, height), pane_w, (pane, cover), corner);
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
	let (rest_pane, rest_page_w) = file_pane((rest_w, height), pane_w, (rest_open, rest_cover), 0.);
	let (page, parts) = space_page(
		SpacePage {
			room: size(px(page_w - (width - laid_w)), room.size.height - px(corner)),
			shift: width - laid_w,
			column_words_to,
			foot: px(corner),
			whole,
			rest_width: px(rest_page_w),
			words,
			stacked,
			measured: &measured,
			scroll: &model.scroll,
			keys: word_keys(model),
			panel: panel_of(model, shown, window, cx),
			under_panel: starts(model, cx),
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
		// Marks the page as laid out but unpainted, so the layout gate's Tab walk leaves its keys out.
		.when(matches!(under, Under::Hidden), |room| room.child(div().id(reg(&format!("{PAGE}:{HIDDEN_UNDER_FILE}"))).test_support()))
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
	let at = motion::on_pixels(Bounds::new(point(px(at.x), px(at.y)), size(px(at.w), px(at.h))), window.scale_factor());
	let pane_box = div()
		.absolute()
		.left(at.left())
		.top(at.top())
		.w(at.size.width)
		.h(at.size.height)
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

/// Under an empty space's Ask box while it is the only open space: a quiet key for each closed space
/// to reopen, and Unsorted chats while a chat is in no space.
fn starts(model: &ProgressModel, cx: &App) -> Option<AnyElement> {
	let Starts { reopen, unsorted } = &model.starts;
	if reopen.is_empty() && !unsorted {
		return None;
	}
	let tokens = &cx.look().tokens;
	let reopen = reopen.iter().map(|space| {
		let (frame, id) = (model.frame.clone(), space.id.clone());
		let (thing, words) = (format!("reopen-{id}"), SharedString::from(format!("{REOPEN} {}", space.name)));
		// A long name is cut where the row ends; the key still says it whole to VoiceOver.
		Key::new(ctl(PAGE, &thing), KeyKind::Quiet)
			.aria_label(words.clone())
			.h(tokens.size.key)
			.px(px(10.))
			.max_w_full()
			.child(Words::new(words, Role::Key, tokens.text.one).named(PAGE, &thing).cut())
			.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.reopen_and_open_space(id.clone(), cx)))
			.into_any_element()
	});
	let unsorted = unsorted.then(|| keys::quiet(PAGE, "unsorted-chats", search::UNSORTED_CHATS, cx).on_click(|_, window, cx| search::open_unsorted(PAGE, window, cx)).into_any_element());
	Some(h_flex().id(reg(&format!("{PAGE}:starts"))).w_full().flex_wrap().gap(px(8.)).children(reopen).children(unsorted).test_support().into_any_element())
}

/// What the keys among the large words do.
fn word_keys(model: &ProgressModel) -> WordKeys {
	let frame = model.frame.clone();
	let on_deadline: OnDeadline = Rc::new(move |id: SharedString, _: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.go(Place::Deadline(id), cx)));
	let page = model.page.clone();
	let on_all_deadlines: OnPress = Rc::new(move |_: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.toggle_all_deadlines(cx)));
	let page = model.page.clone();
	let on_whole_note: OnPress = Rc::new(move |_: &mut Window, cx: &mut App| page.update(cx, |p, cx| p.toggle_whole_note(cx)));
	WordKeys { on_deadline, all_deadlines: (model.all_deadlines, on_all_deadlines), whole_note: (model.whole_note, on_whole_note) }
}

/// The panel: the lesson tile, Quick check, and the Ask box.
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
	// An open Quick check stands over the Ask box it is answered in.
	let quick_card = quick_check_card(&model.ask_model, window, cx);
	// With the Ask box the panel's only part, the panel's glass is the box's frame.
	let alone = on_lesson.is_none() && quick_check.is_none() && quick_card.is_none();
	let framed = motion::to("progress-ask-framed", if alone { 0. } else { 1. }, cx.look().moves.glide, Travel::Place, window, cx);
	let ask = v_flex().w_full().gap(px(8.)).children(quick_card).child(one_window_composer(PAGE, &model.ask_model, framed, window, cx)).into_any_element();
	Panel { on_lesson, lesson_quiet: quick_open || model.ask_model.can_send, ask, framed, quick_check }
}

/// How the page shows under the open file.
#[derive(Clone, Copy)]
enum Under {
	Clear,
	Covered,
	Hidden,
}

/// Renders Space-owned modal overlays (`Take a mock` dialog and enlarged right-column file viewer)
/// for both Space overview and active Space chats.
pub(crate) fn progress_overlays(model: &ProgressModel, room_h: gpui_kit::Pixels, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	model.page.update(cx, |p, cx| p.prune_mock_dialog(window, cx));
	let mock_dialog = model.mock_dialog.as_ref().filter(|d| !d.open.gone(window, cx)).map(|d| draw_new_mock_dialog(model, d, window, cx));
	let enlarged = model.page.update(cx, |p, cx| p.enlarged_over(room_h, window, cx));
	[mock_dialog, enlarged].into_iter().flatten().collect()
}

/// The space's `Deadlines` body for `right_workspace_column` beside an active chat of the space.
pub(crate) fn space_right_deadlines_body(
	model: &ProgressModel,
	shown: &Shown,
	horizontal_featured: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	right_deadlines_body(
		RightColumnSpec {
			page: PAGE,
			gap: model.right_gap.as_ref(),
			featured_deadline: shown.featured_deadline.as_ref(),
			later_deadlines: &shown.later_deadlines,
			waiting_interview: shown.waiting_interview.as_ref(),
			frame: &model.frame,
			horizontal_featured,
		},
		window,
		cx,
	)
}

/// The file open on the space's right side, and its name.
pub(crate) fn open_right_file(model: &ProgressModel, shown: &Shown) -> Option<(OpenRightFile, SharedString)> {
	let open = model.open_right_file.clone()?;
	let name = shown.open_file_meta.as_ref().map_or_else(|| open.file_id.clone(), |(name, _)| name.clone());
	Some((open, name))
}

/// Builds `RightFileData` for `open`, a file of this space, named `name`. A chat also gives the page
/// of the citation pointed at, and where the words the opened one quotes stand.
pub(crate) fn space_right_file_data<'a>(
	model: &'a ProgressModel,
	(open, name): (&OpenRightFile, SharedString),
	has_active_plan: bool,
	(hovered_citation_page, quoted): (Option<usize>, Option<PageMarks>),
) -> RightFileData<'a> {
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
	let on_enlarge = Some(Rc::new(move |window: &mut Window, cx: &mut App| {
		let bytes = {
			let fp = enlarge_files.read(cx);
			match fp.preview.as_ref().and_then(Read::ready) {
				Some(FilePreviewData::Pdf { .. }) => fp.preview_pdf_pages.get(&(enlarge_fid.clone(), fp.preview_pdf_page)).cloned(),
				Some(FilePreviewData::Image { bytes, .. }) => Some(bytes.clone()),
				_ => None,
			}
		};
		if let Some(bytes) = bytes {
			enlarge_page.update(cx, |p, cx| p.enlarge_file(bytes, window, cx));
		}
	}) as Rc<dyn Fn(&mut Window, &mut App)>);

	let print_files = model.files_page.clone();
	let (print_fid, print_name) = (open.file_id.clone(), name.clone());
	let on_print = Rc::new(move |window: &mut Window, cx: &mut App| {
		print_files.update(cx, |p, cx| p.print_space_file(&print_fid, print_name.clone(), window, cx));
	});

	let reveal_files = model.files_page.clone();
	let reveal_fid = open.file_id.clone();
	let on_reveal = Rc::new(move |_: &mut Window, cx: &mut App| {
		reveal_files.update(cx, |p, cx| p.reveal_space_file(&reveal_fid, cx));
	});

	RightFileData {
		file_id: open.file_id.clone(),
		name,
		files_page: &model.files_page,
		hovered_citation_page,
		quoted,
		place: &model.file_place,
		on_close,
		on_page,
		on_enlarge,
		on_print,
		on_reveal,
	}
}
