//! Quiet's Progress, a space's main page: the Now object over the lessons in the main column, and
//! the side column beside them (under them on a narrow page); or, for a new space, one centred
//! group of ways to start. The page scrolls as one, and the side column stays in sight under the
//! head while it fits in the page's height. Placeholders stand at the parts' sizes while the
//! space's progress is read, and the error line is in their place if it failed.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ClickEvent, ContentMask, Div, ElementId, Font, FontStyle, Pixels, ScrollHandle, SharedString, TestSupportExt as _, TextAlign, TextRun, Window, canvas, div, fill, point, px, size};

use super::home::COLUMN;
use super::progress_continue::continue_card;
use super::progress_dialogs::progress_dialog;
use super::progress_lessons::{detail_view, lessons};
use super::progress_now::{ask_words, now_object};
use super::progress_side::{SECTIONS, sections};
use super::sparse;
use crate::derive::progress::{PATH_LINE, START_LINES};
use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::placeholder::{block, part};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::look::moves::Curve;
use crate::motion::{self, Travel};
use crate::pages::progress::{Facts, ProgressForm, ProgressModel, Shown};
use crate::pages::{Place, SpacePage};

/// Duration of the left-to-right `.lh-ink` Space cover signature reveal (`globals.css:2697`).
pub(crate) const INK_REVEAL_MS: u64 = 900;

/// Eased left-to-right `.lh-ink` reveal progress reaching `target` over `900 ms` ease-out
/// (instant `target` under reduced motion).
pub(crate) fn ink_reveal_share(elapsed: Duration, target: f32, reduced: bool) -> f32 {
	let target = target.clamp(0., 1.);
	if reduced || elapsed >= Duration::from_millis(INK_REVEAL_MS) {
		return target;
	}
	let raw = (elapsed.as_secs_f32() / (INK_REVEAL_MS as f32 / 1000.0)).clamp(0., 1.);
	let eased = motion::easing(Curve::Bezier(0.2, 0., 0., 1.)).sample(raw);
	(target * eased).clamp(0., target)
}

#[derive(Clone)]
struct CoverInkState {
	space_id: SharedString,
	began: Instant,
}

/// Space cover signature strip with a left-to-right `900 ms` ease-out `.lh-ink` fill tracking how
/// far the space's facts have been studied (instant under `cx.reduce_motion()`).
fn cover_signature(model: &ProgressModel, shown: &Shown, width: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if !model.has_space {
		return None;
	}
	let target_share = match &shown.facts {
		Facts::Grid { cells, studied } if !cells.is_empty() => (*studied as f32 / cells.len() as f32).clamp(0., 1.),
		_ => return None,
	};
	let label = shown.description.as_ref().filter(|d| !d.trim().is_empty()).cloned().unwrap_or_else(|| model.space.name.clone());
	if label.trim().is_empty() {
		return None;
	}
	let now = cx.background_executor().now();
	let state = window.use_keyed_state("progress:cover-ink", cx, |_, _| CoverInkState { space_id: model.space.id.clone(), began: now });
	if state.read(cx).space_id != model.space.id {
		state.update(cx, |s, _| *s = CoverInkState { space_id: model.space.id.clone(), began: now });
	}
	let elapsed = now.saturating_duration_since(state.read(cx).began);
	let reduced = cx.reduce_motion();
	let share = ink_reveal_share(elapsed, target_share, reduced);
	if !reduced && elapsed < Duration::from_millis(INK_REVEAL_MS) {
		window.request_animation_frame();
	}
	let tokens = &cx.look().tokens;
	let base_ink = tokens.text.two.opacity(0.55);
	let full_ink = tokens.text.one;
	let spot = tokens.spaces[model.space.color_index % tokens.spaces.len()].spot;
	let track = tokens.surface.border.opacity(0.45);
	let family = tokens.fonts.ui;
	let size_px = tokens.type_.title.size;
	let line_h = tokens.type_.title.line;
	Some(
		div()
			.id(reg("progress:cover-signature"))
			.w(width)
			.h(line_h + px(6.))
			.flex_none()
			.child(
				canvas(
					|_, _, _| {},
					move |bounds, (), window, cx| {
						let font = Font { family: family.into(), style: FontStyle::Italic, ..Font::default() };
						let pale = window.text_system().shape_line(
							label.clone(),
							size_px,
							&[TextRun { len: label.len(), font: font.clone(), color: base_ink, background_color: None, underline: None, strikethrough: None }],
							None,
						);
						let inked = window.text_system().shape_line(
							label.clone(),
							size_px,
							&[TextRun { len: label.len(), font, color: full_ink, background_color: None, underline: None, strikethrough: None }],
							None,
						);
						let avail = f32::from(bounds.size.width).max(1.);
						let text_w = f32::from(pale.width).min(avail);
						let _ = pale.paint(bounds.origin, line_h, TextAlign::Left, None, window, cx);
						let ink_w = (text_w * share).clamp(0., avail);
						if ink_w > 0.5 {
							let mask = Bounds::new(bounds.origin, size(px(ink_w), bounds.size.height));
							window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
								let _ = inked.paint(bounds.origin, line_h, TextAlign::Left, None, window, cx);
							});
						}
						let bar_y = bounds.origin.y + line_h + px(2.);
						window.paint_quad(fill(Bounds::new(point(bounds.origin.x, bar_y), size(px(text_w), px(2.))), track));
						if ink_w > 0.5 {
							window.paint_quad(fill(Bounds::new(point(bounds.origin.x, bar_y), size(px(ink_w), px(2.))), spot));
						}
					},
				)
				.size_full(),
			)
			.test_support()
			.into_any_element(),
	)
}

/// The page part of Progress's ids, which every part of the page names its keys and words with.
pub(super) const PAGE: &str = "progress";
/// The side column beside the lessons at each width.
const SIDE_MEDIUM: f32 = 296.;
const SIDE: f32 = 340.;
const SIDE_VERY_WIDE: f32 = 360.;
/// The main column's most, on a very wide page (`1076 + 24 + 360 = 1460`, matching `--lh-page-w`).
const MAIN_MOST: f32 = 1076.;
/// Between the main column and the side column (`--lh-gap`).
const APART_MEDIUM: f32 = 24.;
const APART: f32 = 24.;
/// Under the space tab bar, before the first card (`--lh-gap`).
const TOP: f32 = 24.;
/// Scroll room at the page's foot so bottom controls clear any floating corner card.
const PAGE_END: f32 = 148.;
/// What a new space's group, as wide as Home's box, keeps off a narrow page's sides.
const START_NARROW_SIDES: f32 = 32.;

/// The columns' widths: Now's, the lessons', the side column's, and the gap between them; and the
/// page's height and scroll, for the side column to stay in sight.
#[derive(Clone)]
struct Layout {
	width: Width,
	now: Pixels,
	lessons: Pixels,
	side: Pixels,
	apart: Pixels,
	height: Pixels,
	scroll: ScrollHandle,
}

/// Where the side column sits in the page's content when the page has not moved it and how tall
/// it is, as measured the last time it was laid out; how far the page moved it then, and the
/// lesson whose detail it held.
#[derive(Clone, Default, PartialEq)]
struct Stick {
	top: Pixels,
	height: Pixels,
	shift: Pixels,
	held: Option<SharedString>,
}

/// How far the page moves the side column down, `scrolled` into a page with `room` for it, and
/// never past `most`, where its foot would leave the page's content. One that fits keeps its top
/// under the head. A taller one moves with the page until its top or its foot meets the page's
/// edge, so all of it can be read; one that has just changed starts with its top in sight.
fn shift_of(kept: &Stick, scrolled: Pixels, room: Pixels, changed: bool, most: Pixels) -> Pixels {
	let pinned = (scrolled - (kept.top - px(TOP))).max(px(0.));
	let shift = if kept.height <= room || changed {
		pinned
	} else {
		let foot = (pinned - (kept.height - room)).max(px(0.));
		kept.shift.clamp(foot, pinned)
	};
	shift.min(most).max(px(0.))
}

impl Layout {
	fn of(width: Width, (inner, height): (Pixels, Pixels), scroll: ScrollHandle) -> Layout {
		let (side, apart) = match width {
			Width::Narrow => (inner, px(0.)),
			Width::Medium => (px(SIDE_MEDIUM), px(APART_MEDIUM)),
			Width::Wide => (px(SIDE), px(APART)),
			Width::VeryWide => (px(SIDE_VERY_WIDE), px(APART)),
		};
		let main = match width {
			Width::Narrow => inner,
			Width::Medium | Width::Wide => inner - side - apart,
			Width::VeryWide => (inner - side - apart).min(px(MAIN_MOST)),
		};
		// At medium Now runs across both columns.
		let now = if width == Width::Medium { inner } else { main };
		Layout { width, now, lessons: main, side, apart, height, scroll }
	}
}

pub(crate) fn progress(model: &ProgressModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (side, page_end) = (tokens.space.page_side.at(room.width), px(PAGE_END));
	let inner = room.size.width - side * 2.;
	let scroll = model.scroll.clone();
	let layout = Layout::of(room.width, (inner, room.size.height), scroll.clone());
	let content = |shown: &Shown, window: &mut Window, cx: &mut App| {
		Some(match shown.form {
			ProgressForm::NewSpace => new_space(model, shown, room, inner, window, cx),
			ProgressForm::NoSpace => no_space_page(model, shown, &layout, window, cx),
			ProgressForm::WithData | ProgressForm::NoDeadlineNoPath => columns(model, shown, &layout, window, cx),
		})
	};
	let page = part((PAGE, "page"), &model.shown, |cx| waiting(&layout, cx), content, ("Couldn't load this space's progress.", &model.frame), window, cx);
	let modal = progress_dialog(model, window, cx);
	let id = ElementId::Name(format!("reg:scroll:progress:{}", room.width.name()).into());
	let scroll_el = v_flex().id(id).size_full().overflow_y_scroll().track_scroll(&scroll).child(v_flex().w_full().px(side).pt(px(TOP)).pb(page_end).children(page)).test_support();
	div().size_full().relative().child(scroll_el).children(modal).into_any_element()
}

/// Blocks where Now, three lessons and two side sections will be.
fn waiting(layout: &Layout, cx: &App) -> Div {
	let (section, row) = (cx.look().tokens.space.section, px(44.));
	let rows = v_flex().gap(px(8.)).children((0..3).map(|_| block(layout.lessons, row, cx)));
	let side = v_flex().gap(px(SECTIONS)).child(block(layout.side, px(120.), cx)).child(block(layout.side, px(90.), cx));
	let now = block(layout.now, px(200.), cx);
	match layout.width {
		Width::Narrow => v_flex().gap(section).child(now).child(rows).child(side),
		Width::Medium => v_flex().gap(section).child(now).child(h_flex().items_start().gap(layout.apart).child(rows).child(side)),
		Width::Wide | Width::VeryWide => h_flex().w_full().justify_center().items_start().gap(layout.apart).child(v_flex().gap(section).child(now).child(rows)).child(side),
	}
}

fn columns(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	let gap = px(SECTIONS);
	if let (Width::Narrow, Some(detail)) = (layout.width, &shown.detail) {
		// On a narrow page a finished lesson's detail takes the whole column, with "Back".
		return detail_view(model, detail, None, window, cx);
	}
	let continue_main = !shown.now.has_bright_key();
	let cover = cover_signature(model, shown, layout.now, window, cx);
	let now = div().w(layout.now).child(now_object(model, &shown.now, window, cx));
	let lessons = div().w(layout.lessons).flex_none().child(lessons(model, &shown.lessons, window, cx));
	if layout.width == Width::Narrow {
		let cont = shown.continue_card.as_ref().map(|data| continue_card(model, data, continue_main, window, cx));
		let (note, rest) = sections(model, shown, layout.side, window, cx);
		return v_flex().w_full().gap(gap).children(cover).child(now).children(cont).children(note).child(lessons).children(rest).into_any_element();
	}
	let side = side_column(model, shown, continue_main, layout, window, cx);
	match layout.width {
		Width::Medium => v_flex().w_full().gap(gap).children(cover).child(now).child(h_flex().w_full().items_start().gap(layout.apart).child(lessons).child(side)).into_any_element(),
		_ => h_flex().w_full().justify_center().items_start().gap(layout.apart).child(v_flex().flex_none().gap(gap).children(cover).child(now).child(lessons)).child(side).into_any_element(),
	}
}

/// "Lessons with no space" Progress view: Continue card (bright key since no Now card) + finished
/// lessons + confidence, or "Pick a space to see how it's going." when no unspaced lessons exist.
fn no_space_page(model: &ProgressModel, shown: &Shown, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	let gap = px(SECTIONS);
	if let (Width::Narrow, Some(detail)) = (layout.width, &shown.detail) {
		return detail_view(model, detail, None, window, cx);
	}
	if shown.lessons.total_count == 0 && shown.continue_card.is_none() {
		let tokens = &cx.look().tokens;
		let chips = model.open_spaces.iter().map(|sp| {
			Key::new(ctl(PAGE, &format!("pick-space-{}", sp.id)), KeyKind::Plain)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.gap(px(8.))
				.child(square(sp.color_index, cx))
				.child(Words::new(sp.name.clone(), Role::Key, tokens.text.one).named(PAGE, &format!("pick-space-{}", sp.id)))
				.on_click(go_to(&model.frame, Place::Space { id: sp.id.clone(), page: SpacePage::Progress }, window))
		});
		return sheet(None, cx)
			.id(reg("progress:pick-space"))
			.flex()
			.flex_col()
			.w_full()
			.max_w(px(COLUMN))
			.mx_auto()
			.px(px(24.))
			.pt(px(20.))
			.pb(px(24.))
			.gap(px(16.))
			.child(Words::new("Pick a space to see how it's going.", Role::Section, tokens.text.one).named(PAGE, "pick-space").wraps())
			.child(h_flex().w_full().flex_wrap().gap(px(8.)).children(chips))
			.test_support()
			.into_any_element();
	}
	let lessons_el = div().w(layout.lessons).flex_none().child(lessons(model, &shown.lessons, window, cx));
	if layout.width == Width::Narrow {
		let cont = shown.continue_card.as_ref().map(|data| continue_card(model, data, true, window, cx));
		let (_, rest) = sections(model, shown, layout.side, window, cx);
		return v_flex().w_full().gap(gap).children(cont).child(lessons_el).children(rest).into_any_element();
	}
	let side = side_column(model, shown, true, layout, window, cx);
	h_flex().w_full().justify_center().items_start().gap(layout.apart).child(lessons_el).child(side).into_any_element()
}

/// The side column beside the lessons: Continue card at top, then its sections, or a picked
/// lesson's detail, which comes in from the right over the sections' place and goes back the same
/// way. While it fits in the page's height it moves down as the page scrolls past its top, so it
/// stays in sight under the head.
fn side_column(model: &ProgressModel, shown: &Shown, continue_main: bool, layout: &Layout, window: &mut Window, cx: &mut App) -> AnyElement {
	let width = layout.side;
	let content = match &shown.detail {
		Some(detail) => detail_view(model, detail, Some(layout.height - px(TOP * 2.)), window, cx),
		None => {
			let cont = shown.continue_card.as_ref().map(|data| continue_card(model, data, continue_main, window, cx));
			let (note, rest) = sections(model, shown, width, window, cx);
			v_flex().w_full().gap(px(SECTIONS)).children(cont).children(note).children(rest).into_any_element()
		}
	};
	let moves = cx.look().moves.next;
	let (opacity, travel) = match model.detail_changed {
		Some(moment) => (moment.at(moves.enter, Duration::ZERO, Travel::Tone, window, cx), moment.at(moves.enter, Duration::ZERO, Travel::Place, window, cx)),
		None => (1., 1.),
	};
	let stick = window.use_keyed_state("progress:stick", cx, |_, _| None::<Stick>);
	let held = shown.detail.as_ref().map(|detail| detail.chat_id.clone());
	let room = layout.height - px(TOP * 2.);
	// The page's content, its bottom padding left out, as tall as the scroll says it is.
	let bottom = layout.scroll.max_offset().y + layout.scroll.bounds().size.height - px(PAGE_END);
	let shift = stick.read(cx).as_ref().map_or(px(0.), |kept| shift_of(kept, -layout.scroll.offset().y, room, kept.held != held, bottom - kept.top - kept.height));
	let scroll = layout.scroll.clone();
	// Measured where the page has not moved it: its place on screen less the shift, back up by the scroll.
	let measure = move |children: Vec<gpui_kit::Bounds<Pixels>>, _: &mut Window, cx: &mut App| {
		let Some(side) = children.first() else { return };
		let found = Stick { top: side.top() - shift - scroll.bounds().top() - scroll.offset().y, height: side.size.height, shift, held: held.clone() };
		let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() <= 0.5;
		let changed = stick.read(cx).as_ref().is_none_or(|kept| !near(kept.top, found.top) || !near(kept.height, found.height) || !near(kept.shift, found.shift) || kept.held != found.held);
		if changed {
			stick.update(cx, |kept, cx| {
				*kept = Some(found);
				cx.notify();
			});
		}
	};
	let inner = div().id(reg("progress:side")).w(width).relative().top(shift).left(moves.from.0 * (1. - travel)).opacity(opacity).child(content).test_support();
	div().w(width).flex_none().on_children_prepainted(measure).child(inner).into_any_element()
}

/// A new space: "Start this space" and its description, "Add files" as the main key with its line
/// beside it, and the other ways to start as rows under it. The group's top sits at the look's
/// share of the height left over.
fn new_space(model: &ProgressModel, shown: &Shown, room: Room, inner: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let width = if room.width == Width::Narrow { (inner - px(START_NARROW_SIDES)).min(px(COLUMN)) } else { px(COLUMN) };
	let files = Place::Space { id: model.space.id.clone(), page: SpacePage::Files };
	let description = shown.description.clone().map(|said| div().pt(px(4.)).child(Words::new(said, Role::Body, tokens.text.two).named(PAGE, "start-description").wraps()));
	let add_files = h_flex()
		.w_full()
		.pt(px(24.))
		.gap(px(12.))
		.child(keys::main(PAGE, "start-files", "Add files", cx).on_click(go_to(&model.frame, files, window)))
		.child(div().flex_1().min_w_0().child(Words::new(START_LINES[0], Role::Body, tokens.text.two).named(PAGE, "start-files-line").wraps()));
	let frame = model.frame.clone();
	let ask = move |_: &ClickEvent, _: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.stay_and_watch(PATH_LINE.into(), cx));
	let space = model.space.id.clone();
	let frame = model.frame.clone();
	let study = move |_: &ClickEvent, _: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.study_in(space.clone(), cx));
	let deadlines = Place::Space { id: model.space.id.clone(), page: SpacePage::Deadlines };
	let rows_width = (width - px(48.)).max(px(220.));
	let rows = v_flex()
		.w_full()
		.pt(px(16.))
		.child(start_row(model, ("start-deadline", IconName::CalendarClock, "Add a deadline".into(), START_LINES[1]), rows_width, cx).on_click(go_to(&model.frame, deadlines, window)))
		.child(start_row(model, ("start-path", IconName::Route, ask_words(PATH_LINE, &model.teacher).into(), START_LINES[2]), rows_width, cx).on_click(ask))
		.child(start_row(model, ("start-study", IconName::Pencil, "Study something new".into(), START_LINES[3]), rows_width, cx).on_click(study));
	let group = sheet(Some(model.space.color_index), cx)
		.id(reg("progress:start"))
		.flex()
		.flex_col()
		.w(width)
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.child(Words::new("Start this space", Role::Display, tokens.text.one).named(PAGE, "start-title").wraps())
		.children(description)
		.child(add_files)
		.child(rows)
		.test_support();
	// The column fills the page's room inside its padding, so the group is placed in that height.
	let column = v_flex().w_full().min_h(room.size.height - px(TOP) - tokens.space.section).items_center();
	sparse(column, group, px(0.), cx).into_any_element()
}

/// A way to start, as Home's starter rows: its icon in the space's color, its name and its line.
fn start_row(model: &ProgressModel, (thing, icon, name, said): (&str, IconName, SharedString, &'static str), width: Pixels, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let line = Words::new(said, Role::Body, tokens.text.three).named(PAGE, &format!("{thing}-line")).into_any_element();
	keys::starter_row(PAGE, thing, (icon, tokens.spaces[model.space.color_index].fill), (name, line), width, cx)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_side_column_keeps_its_top_in_sight_while_it_fits_and_lets_a_tall_one_be_read_to_its_foot() {
		let kept = |height: f32, shift: f32| Stick { top: px(TOP), height: px(height), shift: px(shift), held: None };
		let far = px(5000.);
		// One that fits: its top stays under the head however far the page scrolls.
		assert_eq!(shift_of(&kept(400., 0.), px(300.), px(800.), false, far), px(300.));
		assert_eq!(shift_of(&kept(400., 0.), px(0.), px(800.), false, far), px(0.));
		// A tall one moves with the page until its foot meets the page's foot, then stays.
		assert_eq!(shift_of(&kept(1200., 0.), px(300.), px(800.), false, far), px(0.));
		assert_eq!(shift_of(&kept(1200., 0.), px(600.), px(800.), false, far), px(200.));
		// Scrolled back up, its top comes back into sight and stays there.
		assert_eq!(shift_of(&kept(1200., 200.), px(100.), px(800.), false, far), px(100.));
		// Just changed, it starts with its top in sight, as far as the page's content reaches.
		assert_eq!(shift_of(&kept(1200., 0.), px(600.), px(800.), true, far), px(600.));
		assert_eq!(shift_of(&kept(1200., 0.), px(600.), px(800.), true, px(150.)), px(150.));
	}

	#[test]
	fn space_cover_ink_reveals_over_900_ms_and_is_instant_under_reduced_motion() {
		assert_eq!(ink_reveal_share(Duration::ZERO, 0.75, false), 0.0);
		let mid = ink_reveal_share(Duration::from_millis(450), 0.75, false);
		assert!(mid > 0.45 && mid < 0.75, "expected ease-out progress between 0.45 and 0.75, got {mid}");
		assert!((ink_reveal_share(Duration::from_millis(INK_REVEAL_MS), 0.75, false) - 0.75).abs() < 1e-4);
		assert!((ink_reveal_share(Duration::ZERO, 0.75, true) - 0.75).abs() < 1e-4);
	}
}
