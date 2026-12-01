//! Quiet's side column on a space's Progress: the teacher's note, the facts, the most needed topic,
//! the path, the confidence bars and the notes pages, 32 pt apart with no box or line around them,
//! each only when it has something, and a label only where the content does not name itself.

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::progress_now::ask_path;
use super::progress::PAGE;
use crate::derive::progress::{ALL_STRONG, CHANGE_PATH_LINE};
use crate::frame::go_to;
use crate::kit::confidence::confidence_bars;
use crate::kit::fact_grid::{fact_grid, overflows};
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

/// The space between the side column's cards (`--lh-gap`).
pub(super) const SECTIONS: f32 = 24.;
/// Gap between `.lh-note-page` cards (`globals.css:658`).
const NOTE_GAP: f32 = 12.;
/// What the info mark beside the confidence label explains, in today's words.
const CONFIDENCE_EXPLAINED: [&str; 2] = ["How sure you were, from 1 (guessing) to 5 (certain).", "The fill is how often you were right. The line is where it would be if your confidence matched."];

/// The teacher's note, then the other sections in their order; on a narrow page the note goes
/// under Now and the rest under the lessons.
pub(super) fn sections(model: &ProgressModel, shown: &Shown, width: Pixels, window: &mut Window, cx: &mut App) -> (Option<AnyElement>, Vec<AnyElement>) {
	let pad_x = if width < px(320.) { px(16.) } else { px(24.) };
	let inner_w = (width - pad_x * 2.).max(px(160.));
	let color_index = model.has_space.then_some(model.space.color_index);
	let note = shown.note.as_ref().map(|note| teacher_note(note, color_index, pad_x, cx));
	let mut rest = Vec::new();
	if model.has_space {
		rest.push(facts(model, &shown.facts, color_index, pad_x, inner_w, window, cx));
		rest.extend(shown.needed.as_ref().map(|needed| most_needed(model, needed, color_index, pad_x, cx)));
		rest.extend(shown.path.as_ref().map(|path| path_section(model, path, color_index, pad_x, cx)));
	}
	rest.extend(shown.confidence.as_ref().map(|confidence| confidence_section(model, confidence, color_index, pad_x, window, cx)));
	let (pages, whole) = &shown.notes;
	if model.has_space && !pages.is_empty() {
		rest.push(notes(model, pages, *whole, color_index, pad_x, inner_w, cx));
	}
	(note, rest)
}

fn teacher_note(note: &TeacherNote, color_index: Option<usize>, pad_x: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let by = note.by.clone().map(|by| Words::new(by, Role::Ui, tokens.text.three).named(PAGE, "note-by"));
	section("note", color_index, pad_x, cx)
		.gap(px(6.))
		.child(Words::new(note.text.clone(), Role::Note, tokens.text.one).named(PAGE, "note").wraps())
		.children(by)
		.test_support()
		.into_any_element()
}

/// A card's `.lh-card-title` heading (`28 px` Literata Light).
fn label(thing: &str, words: impl Into<SharedString>, cx: &App) -> Words {
	Words::new(words, Role::Display, cx.look().tokens.text.one).named(PAGE, thing).wraps()
}

fn section(name: &str, color_index: Option<usize>, pad_x: Pixels, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
	sheet(color_index, cx)
		.id(reg(&format!("progress:{name}")))
		.flex()
		.flex_col()
		.w_full()
		.px(pad_x)
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
}

/// "Facts" with how many are studied, the grid and its key; or what to add first.
fn facts(model: &ProgressModel, facts: &Facts, color_index: Option<usize>, pad_x: Pixels, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let place = |page| Place::Space { id: model.space.id.clone(), page };
	let body: Vec<AnyElement> = match facts {
		Facts::NoFiles => vec![
			Words::new("No study files yet.", Role::Body, tokens.text.two).named(PAGE, "facts-no-files").into_any_element(),
			h_flex().child(keys::plain(PAGE, "facts-add-files", "Add files", cx).on_click(go_to(&model.frame, place(SpacePage::Files), window))).into_any_element(),
		],
		Facts::NotRead => vec![Words::new("No facts yet. They show up once your agent reads the files.", Role::Body, tokens.text.two).named(PAGE, "facts-none").wraps().into_any_element()],
		Facts::Grid { cells, studied } => {
			let count = Words::new(format!("{studied} of {} studied", cells.len()), Role::Count, tokens.text.two).named(PAGE, "facts-count");
			let all = overflows(cells.len(), width).then(|| h_flex().child(keys::quiet(PAGE, "facts-all", format!("All {} on the Graph", cells.len()), cx).h(tokens.size.bar_key).on_click(go_to(&model.frame, place(SpacePage::Graph), window))));
			let grid = fact_grid(PAGE, cells, width, go_to(&model.frame, place(SpacePage::Graph), window), window, cx);
			return section("facts", color_index, pad_x, cx)
				.child(v_flex().w_full().gap(px(4.)).child(label("facts", "Facts", cx)).child(count))
				.child(grid)
				.children(all)
				.test_support()
				.into_any_element();
		}
	};
	section("facts", color_index, pad_x, cx).child(label("facts", "Facts", cx)).children(body).test_support().into_any_element()
}

/// The topic most needed on the deadlines ahead and the line naming them; "Study" shows under the
/// pointer, and the whole row studies it.
fn most_needed(model: &ProgressModel, needed: &Needed, color_index: Option<usize>, pad_x: Pixels, cx: &App) -> AnyElement {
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
	section("needed", color_index, pad_x, cx).child(label("needed-head", "Most needed", cx)).child(key).test_support().into_any_element()
}

/// "Path, 3 of 7", the next topic with "Study", the three after it, "Show all" and asking the
/// teacher to change it.
fn path_section(model: &ProgressModel, path: &PathSide, color_index: Option<usize>, pad_x: Pixels, cx: &App) -> AnyElement {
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
	section("path", color_index, pad_x, cx).child(label("path-head", path.head.clone(), cx)).child(next).child(v_flex().w_full().gap(px(6.)).children(rows)).child(keys).test_support().into_any_element()
}

/// "Can you trust your confidence?", its explaining mark and the takeaway; the five bars; the
/// questions answered sure and wrong, each opening its lesson.
fn confidence_section(model: &ProgressModel, confidence: &Confidence, color_index: Option<usize>, pad_x: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let info = div()
		.id(ctl(PAGE, "confidence-info"))
		.size(px(20.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(Icon::new(IconName::Info).size(px(14.)).text_color(tokens.text.three))
		.tooltip(|window, cx| {
			Tooltip::element(|_, cx| {
				let two = cx.look().tokens.text.two;
				v_flex().max_w(px(280.)).gap(px(4.)).children(CONFIDENCE_EXPLAINED.map(|said| Words::new(said, Role::Ui, two).wraps()))
			})
			.build(window, cx)
		})
		.test_support();
	let head = h_flex().w_full().items_start().gap(px(6.)).child(div().flex_1().min_w_0().child(label("confidence", "Can you trust your confidence?", cx))).child(div().pt(px(6.)).child(info));
	let takeaway = confidence.takeaway.clone().map(|said| Words::new(said, Role::Body, tokens.text.two).named(PAGE, "confidence-takeaway").wraps());
	let wrong: Vec<AnyElement> = confidence
		.sure_but_wrong
		.iter()
		.enumerate()
		.map(|(at, (chat_id, question, answer))| {
			let thing = format!("sure-wrong-{at}");
			let line = in_role(Role::Body, cx.look().tokens.text.two, cx).flex_1().min_w_0().child(math_line(SharedString::from(thing.clone()), question.clone()).max_lines(1));
			let (chat_id, answer) = (chat_id.clone(), answer.clone());
			let open = window.listener_for(&model.frame, move |frame, _: &ClickEvent, _, cx| frame.open_lesson_at(chat_id.clone(), answer.clone(), cx));
			let spot = cx.look().tokens.spot(color_index);
			Key::new(ctl(PAGE, &thing), KeyKind::Flat).row_accent(spot).w_full().h(cx.look().tokens.size.bar_key).px(px(6.)).child(line).on_click(open).into_any_element()
		})
		.collect();
	let bars = confidence_bars(PAGE, &confidence.bars, window, cx);
	section("confidence", color_index, pad_x, cx).child(head).children(takeaway).child(bars).children((!wrong.is_empty()).then(|| v_flex().w_full().children(wrong))).test_support().into_any_element()
}

/// "Notes" with "All", and `168×212 px` `.lh-note-page` folded cards with a `22 px` dog-ear
/// corner (or `2 px` dashed outline while saving); "All" grows the row into a grid.
fn notes(model: &ProgressModel, pages: &[NotePage], whole: bool, color_index: Option<usize>, pad_x: Pixels, width: Pixels, cx: &App) -> AnyElement {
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
	let head = h_flex().w_full().min_h(px(48.)).items_center().child(div().flex_1().min_w_0().child(label("notes", "Notes", cx))).children(all);
	section("notes", color_index, pad_x, cx).child(head).child(h_flex().w_full().flex_wrap().gap(px(NOTE_GAP)).children(shown_pages)).test_support().into_any_element()
}
