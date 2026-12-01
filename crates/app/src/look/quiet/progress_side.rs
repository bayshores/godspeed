//! Quiet's cards around the lessons on a space's Progress: in the side column the path and the most
//! needed topic; in the wide column the teacher's note and the notes pages over the lessons, and
//! the facts and the confidence bars under them. Each shows only when it has something.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::progress_now::ask_path;
use super::progress::PAGE;
use crate::derive::progress::{ALL_STRONG, CHANGE_PATH_LINE};
use crate::frame::go_to;
use crate::kit::confidence::confidence_bars;
use crate::kit::fact_grid::fact_grid;
use crate::kit::files_tab::cards::{NOTE_PAGE_H, NOTE_PAGE_W, folded_note_backdrop};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::progress::{Confidence, Facts, Needed, PathSide, ProgressModel, ProgressPage, Shown, TeacherNote};
use crate::pages::{Place, SpacePage};
use crate::reading::math_line;
use crate::records::space_study::NotePage;

/// The space between cards (`--lh-gap`).
pub(super) const SECTIONS: f32 = 24.;
/// A card's sides (`--lh-inset`).
const INSET: f32 = 24.;
/// Gap between `.lh-note-page` cards (`globals.css:658`).
const NOTE_GAP: f32 = 12.;
/// What the confidence bars mean, beside them.
const CONFIDENCE_EXPLAINED: [&str; 2] = ["How sure you were, from 1 (guessing) to 5 (certain).", "The fill is how often you were right. The line is where it would be if your confidence matched."];

/// The side column's cards under Continue and the deadline: the path, then the most needed topic.
pub(super) fn side_cards(model: &ProgressModel, shown: &Shown, cx: &App) -> Vec<AnyElement> {
	if !model.has_space {
		return Vec::new();
	}
	let color_index = Some(model.space.color_index);
	let mut cards = Vec::new();
	cards.extend(shown.path.as_ref().map(|path| path_section(model, path, color_index, cx)));
	cards.extend(shown.needed.as_ref().map(|needed| most_needed(model, needed, color_index, cx)));
	cards
}

/// The wide column's cards over the lessons: the teacher's note, then the notes pages.
pub(super) fn record_head(model: &ProgressModel, shown: &Shown, width: Pixels, cx: &App) -> Vec<AnyElement> {
	let color_index = model.has_space.then_some(model.space.color_index);
	let mut cards: Vec<AnyElement> = shown.note.as_ref().map(|note| teacher_note(note, color_index, cx)).into_iter().collect();
	let (pages, whole) = &shown.notes;
	if model.has_space && !pages.is_empty() {
		cards.push(notes(model, pages, *whole, color_index, width - px(INSET * 2.), cx));
	}
	cards
}

/// The wide column's cards under the lessons: the facts, then the confidence bars.
pub(super) fn record_foot(model: &ProgressModel, shown: &Shown, width: Pixels, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let color_index = model.has_space.then_some(model.space.color_index);
	let mut cards = Vec::new();
	if model.has_space {
		cards.push(facts(model, &shown.facts, color_index, width - px(INSET * 2.), window, cx));
	}
	cards.extend(shown.confidence.as_ref().map(|confidence| confidence_section(model, confidence, color_index, window, cx)));
	cards
}

fn teacher_note(note: &TeacherNote, color_index: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let by = note.by.clone().map(|by| Words::new(by, Role::Count, tokens.text.two).named(PAGE, "note-by"));
	section("note", color_index, cx)
		.gap(px(2.))
		.child(Words::new(note.text.clone(), Role::Note, tokens.text.one).named(PAGE, "note").wraps())
		.children(by)
		.test_support()
		.into_any_element()
}

/// A card's `.lh-card-title` heading (`28 px` Literata Light).
fn label(thing: &str, words: impl Into<SharedString>, cx: &App) -> Words {
	Words::new(words, Role::Display, cx.look().tokens.text.one).named(PAGE, thing).wraps()
}

/// A card's 48 pt head line, holding its title and any key.
fn card_head() -> gpui_kit::Div {
	h_flex().w_full().min_h(px(48.)).flex_wrap().items_center().justify_between().gap_x(px(16.)).gap_y(px(8.))
}

fn section(name: &str, color_index: Option<usize>, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
	sheet(color_index, cx)
		.id(reg(&format!("progress:{name}")))
		.flex()
		.flex_col()
		.w_full()
		.px(px(INSET))
		.pt(px(20.))
		.pb(px(INSET))
		.gap(px(12.))
}

/// "Facts" with how many are studied beside it, the grid and what its colors mean; or what to add
/// first.
fn facts(model: &ProgressModel, facts: &Facts, color_index: Option<usize>, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let place = |page| Place::Space { id: model.space.id.clone(), page };
	let body: Vec<AnyElement> = match facts {
		Facts::NoFiles => vec![
			Words::new("No study files yet.", Role::Ui, tokens.text.two).named(PAGE, "facts-no-files").into_any_element(),
			h_flex().child(keys::plain(PAGE, "facts-add-files", "Add files", cx).on_click(go_to(&model.frame, place(SpacePage::Files), window))).into_any_element(),
		],
		Facts::NotRead => vec![Words::new("No facts yet. They show up once your agent reads the files.", Role::Ui, tokens.text.two).named(PAGE, "facts-none").wraps().into_any_element()],
		Facts::Grid { cells, studied } => {
			let count = Words::new(format!("{studied} of {} studied", cells.len()), Role::Count, tokens.text.two).named(PAGE, "facts-count");
			let title = h_flex().flex_wrap().items_baseline().gap_x(px(8.)).child(Words::new("Facts", Role::Display, tokens.text.one).named(PAGE, "facts")).child(count);
			let grid = fact_grid(PAGE, cells, width, go_to(&model.frame, place(SpacePage::Graph), window), window, cx);
			return section("facts", color_index, cx).child(card_head().child(title)).child(grid).test_support().into_any_element();
		}
	};
	section("facts", color_index, cx).child(card_head().child(label("facts", "Facts", cx))).children(body).test_support().into_any_element()
}

/// The topic most needed on the deadlines ahead and the line naming them; "Study" shows under the
/// pointer, and the whole row studies it.
fn most_needed(model: &ProgressModel, needed: &Needed, color_index: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = v_flex().flex_1().min_w_0().gap(px(2.)).child(Words::new(needed.name.clone(), Role::Section, tokens.text.one).named(PAGE, "needed").clamped(2)).child(Words::new(needed.line.clone(), Role::Ui, tokens.text.two).named(PAGE, "needed-line").wraps());
	let study = Words::new("Study", Role::Key, tokens.text.two).named(PAGE, "needed-study");
	let (frame, space_id, topic_id) = (model.frame.clone(), model.space.id.clone(), needed.topic_id.to_string());
	let spot = tokens.spot(color_index);
	let key = Key::new(ctl(PAGE, "needed"), KeyKind::Flat)
		.row_accent(spot)
		.w_full()
		.py(px(8.))
		.px(px(8.))
		.gap(px(12.))
		.child(words)
		.end(div(), div().flex_none().child(study))
		.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_topics_lesson(Some(space_id.clone()), vec![topic_id.clone()], cx)));
	section("needed", color_index, cx).child(card_head().child(label("needed-head", "Most needed", cx))).child(key).test_support().into_any_element()
}

/// "Path, 3 of 7", the next topic with "Study", the three after it, "Show all" and asking the
/// teacher to change it.
fn path_section(model: &ProgressModel, path: &PathSide, color_index: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let next: AnyElement = match &path.next {
		Some((topic_id, name)) => {
			let (frame, space_id, topic_id) = (model.frame.clone(), model.space.id.clone(), topic_id.to_string());
			h_flex()
				.w_full()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(Words::new(name.clone(), Role::Body, tokens.text.one).named(PAGE, "path-next").cut()))
				.child(keys::quiet(PAGE, "path-study", "Study", cx).h(tokens.size.bar_key).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.start_path_lesson(space_id.clone(), topic_id.clone(), cx))))
				.into_any_element()
		}
		None => Words::new(ALL_STRONG, Role::Body, tokens.text.two).named(PAGE, "path-strong").wraps().into_any_element(),
	};
	let rows = path.rows.iter().enumerate().map(|(at, name)| {
		let square = div().size(px(6.)).flex_none().rounded(px(0.)).bg(tokens.surface.track);
		h_flex().w_full().gap(px(8.)).child(square).child(div().flex_1().min_w_0().child(Words::new(name.clone(), Role::Body, tokens.text.two).named(PAGE, &format!("path-row-{at}")).cut()))
	});
	let show_all = path.show_all.map(|all| {
		let page = model.page.clone();
		keys::quiet(PAGE, "path-show-all", format!("Show all {all}"), cx).h(tokens.size.bar_key).on_click(move |_, _, cx| page.update(cx, ProgressPage::show_whole_path))
	});
	let keys = h_flex().gap(px(4.)).children(show_all).child(ask_path(model, CHANGE_PATH_LINE, "path-change", cx).h(tokens.size.bar_key));
	section("path", color_index, cx).child(card_head().child(label("path-head", path.head.clone(), cx))).child(next).child(v_flex().w_full().gap(px(6.)).children(rows)).child(keys).test_support().into_any_element()
}

/// "Can you trust your confidence?"; the five bars beside the takeaway and what the bars mean; the
/// questions answered sure and wrong, each opening its lesson.
fn confidence_section(model: &ProgressModel, confidence: &Confidence, color_index: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let takeaway = confidence.takeaway.clone().map(|said| Words::new(said, Role::Section, tokens.text.one).named(PAGE, "confidence-takeaway").wraps());
	let explained = v_flex().w_full().gap(px(10.)).children(CONFIDENCE_EXPLAINED.iter().enumerate().map(|(at, said)| Words::new(*said, Role::Ui, tokens.text.two).named(PAGE, &format!("confidence-explained-{at}")).wraps()));
	let words = v_flex().flex_1().min_w(px(220.)).gap(px(10.)).children(takeaway).child(explained);
	let bars = confidence_bars(PAGE, &confidence.bars, window, cx);
	let body = h_flex().w_full().flex_wrap().items_center().gap_x(px(32.)).gap_y(px(16.)).py(px(12.)).child(bars).child(words);
	let tokens = &cx.look().tokens;
	let spot = tokens.spot(color_index);
	let wrong: Vec<AnyElement> = confidence
		.sure_but_wrong
		.iter()
		.enumerate()
		.map(|(at, (chat_id, question, answer, level))| {
			let thing = format!("sure-wrong-{at}");
			let line = in_role(Role::Section, tokens.text.one, cx).flex_1().min_w_0().child(math_line(SharedString::from(thing.clone()), question.clone()).max_lines(1));
			let picked = Words::new(format!("Picked {level}"), Role::Ui, tokens.text.two).named(PAGE, &format!("{thing}-picked"));
			let (chat_id, answer) = (chat_id.clone(), answer.clone());
			let open = window.listener_for(&model.frame, move |frame, _: &ClickEvent, _, cx| frame.open_lesson_at(chat_id.clone(), answer.clone(), cx));
			Key::new(ctl(PAGE, &thing), KeyKind::Flat)
				.row_accent(spot)
				.w_full()
				.py(px(9.))
				.px(px(4.))
				.gap(px(14.))
				.child(line)
				.child(picked)
				.child(PixelIcon::new(PixelGlyph::Chevron).color(tokens.text.one))
				.on_click(open)
				.into_any_element()
		})
		.collect();
	let wrong = (!wrong.is_empty()).then(|| v_flex().w_full().pt(px(12.)).child(Words::new("Sure but wrong", Role::Section, tokens.text.one).named(PAGE, "sure-wrong")).child(v_flex().w_full().children(wrong)));
	section("confidence", color_index, cx).child(card_head().child(label("confidence", "Can you trust your confidence?", cx))).child(body).children(wrong).test_support().into_any_element()
}

/// "Notes" with "All", and `168×212 px` `.lh-note-page` folded cards with a `22 px` dog-ear
/// corner (or `2 px` dashed outline while saving); "All" grows the row into a grid.
fn notes(model: &ProgressModel, pages: &[NotePage], whole: bool, color_index: Option<usize>, width: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let page_w = f32::from(width).clamp(120., NOTE_PAGE_W);
	let page_h = (NOTE_PAGE_H * (page_w / NOTE_PAGE_W)).round();
	let fits = ((f32::from(width) + NOTE_GAP) / (page_w + NOTE_GAP)).floor().max(1.) as usize;
	let shown = if whole { pages.len() } else { pages.len().min(fits) };
	let band = color_index.map_or(tokens.surface.edge, |i| tokens.spaces[i % tokens.spaces.len()].fill);
	let page_of = |at: usize, note: &NotePage| {
		let thing = format!("note-page-{at}");
		let saving = note.path.is_none();
		let title_ink = if saving { tokens.text.two } else { tokens.text.one };
		let foot = (!saving).then(|| {
			h_flex()
				.w_full()
				.items_end()
				.justify_between()
				.pb(px(6.))
				.child(Words::new("Open", Role::Ui, tokens.text.two).named(PAGE, &format!("{thing}-open")))
				.child(PixelIcon::new(PixelGlyph::Crystal).size(px(12.)).color(tokens.text.one))
		});
		let body = v_flex()
			.size_full()
			.justify_between()
			.gap(px(8.))
			.child(div().w_full().pr(px(14.)).child(Words::new(note.name.clone(), Role::Section, title_ink).named(PAGE, &thing).clamped(5)))
			.children(foot);
		let backdrop = folded_note_backdrop(tokens.surface.hover, tokens.surface.border, band, saving);
		let mut key = Key::new(ctl(PAGE, &thing), KeyKind::Flat)
			.relative()
			.w(px(page_w))
			.h(px(page_h))
			.p(px(16.))
			.items_stretch()
			.corner(px(0.))
			.child(backdrop)
			.child(body);
		if let Some(path) = &note.path {
			let (page, name, path) = (model.page.clone(), note.name.clone(), path.clone());
			key = key.tip("Open note").on_click(move |_, window, cx| page.update(cx, |p, cx| p.open_note(name.clone(), path.clone(), window, cx)));
		}
		key.into_any_element()
	};
	let shown_pages: Vec<AnyElement> = pages.iter().take(shown).enumerate().map(|(at, note)| page_of(at, note)).collect();
	let page = model.page.clone();
	let all = (pages.len() > fits).then(|| keys::quiet(PAGE, "notes-all", if whole { "Fewer" } else { "All" }, cx).h(tokens.size.bar_key).on_click(move |_, _, cx| page.update(cx, ProgressPage::toggle_notes)));
	let head = card_head().child(div().flex_1().min_w_0().child(label("notes", "Notes", cx))).children(all);
	section("notes", color_index, cx).child(head).child(h_flex().w_full().flex_wrap().gap(px(NOTE_GAP)).children(shown_pages)).test_support().into_any_element()
}
