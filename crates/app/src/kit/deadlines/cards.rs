//! Shared cards for the Space Deadlines tab and Deadline detail page:
//! - `deadline_block`: Quiet countdown / `Done` / `was due` tile in the space's color.
//! - `homework_card`: Problems list with numbered status chips, Mark done, and Assignment file picker.
//! - `about_sheet`: "What it's like" rendered Markdown (`TeacherText`) + Ask teacher to rewrite.
//! - `deadline_lessons_card`: Lessons linked to a deadline (shown once there are 2+).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, RenderImage, SharedString, TestSupportExt as _, Window, div, img, px, rgb};
use image::{Frame as ImageFrame, RgbaImage};
use resvg::{tiny_skia, usvg};

use super::model::{DETAIL_PAGE, count_block_parts, is_overdue};
use crate::frame::{Frame, go_to};
use crate::kit::choice::{ChoiceOption, SelectSpec, select};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::meters::{meter, problem_color};
use crate::kit::pencil::{PRINT_DURATION_MS, print_reveal_share};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::pixel::{self, SheetEdge};
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::reading::TeacherText;
use crate::records::deadlines_page::{DeadlineAboutData, FileProblemRecord, SpaceDeadlineRecord};
use crate::records::files::SpaceFile;
use crate::records::progress::LessonRow;

/// How long a freshly ticked deadline keeps its active Done moment.
pub(crate) const MOMENT_MS: u64 = 840;
/// Logical dimensions of the rotated `8deg` Done rubber stamp.
const STAMP_W: f32 = 84.;
const STAMP_H: f32 = 44.;

/// Bundled Literata font database used to rasterize the crisp rotated `"Done"` rubber stamp.
static STAMP_FONT_DB: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
	let mut db = usvg::fontdb::Database::new();
	db.load_font_data(include_bytes!("../../../fonts/literata/Literata-Regular.ttf").to_vec());
	db.set_serif_family("Literata");
	db.set_sans_serif_family("Literata");
	Arc::new(db)
});

static STAMP_CACHE: LazyLock<Mutex<HashMap<u32, Arc<RenderImage>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn hsla_to_rgb24(color: Hsla) -> u32 {
	let c = color.to_rgb();
	let r = (c.r.clamp(0., 1.) * 255.).round() as u32;
	let g = (c.g.clamp(0., 1.) * 255.).round() as u32;
	let b = (c.b.clamp(0., 1.) * 255.).round() as u32;
	(r << 16) | (g << 8) | b
}

/// Rasterizes the `8deg`-rotated `2 px`-bordered `.lh-notch` `"Done"` rubber stamp at 2× Retina.
fn done_stamp_image(color: Hsla) -> Option<Arc<RenderImage>> {
	let key = hsla_to_rgb24(color);
	if let Ok(cache) = STAMP_CACHE.lock()
		&& let Some(hit) = cache.get(&key)
	{
		return Some(hit.clone());
	}
	let hex = format!("#{key:06x}");
	let svg = format!(
		r##"<svg xmlns="http://www.w3.org/2000/svg" width="84" height="44" viewBox="0 0 84 44">
			<g transform="rotate(8 42 22)">
				<path fill-rule="evenodd" fill="{hex}" d="M12 9H72V11H74V33H72V35H12V33H10V11H12ZM12 11H72V33H12Z"/>
				<text x="42" y="27.5" text-anchor="middle" font-family="Literata" font-size="17" fill="{hex}">Done</text>
			</g>
		</svg>"##
	);
	let opts = usvg::Options { font_family: "Literata".to_owned(), font_size: 17.0, fontdb: STAMP_FONT_DB.clone(), ..usvg::Options::default() };
	let tree = usvg::Tree::from_str(&svg, &opts).ok()?;
	let (px_w, px_h) = ((STAMP_W * 2.) as u32, (STAMP_H * 2.) as u32);
	let mut pixmap = tiny_skia::Pixmap::new(px_w, px_h)?;
	resvg::render(&tree, tiny_skia::Transform::from_scale(2.0, 2.0), &mut pixmap.as_mut());
	let bgra: Vec<u8> = pixmap.data().as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
	let rgba = RgbaImage::from_raw(px_w, px_h, bgra)?;
	let rendered = Arc::new(RenderImage::new([ImageFrame::new(rgba)]));
	if let Ok(mut cache) = STAMP_CACHE.lock() {
		cache.insert(key, rendered.clone());
	}
	Some(rendered)
}

#[derive(Clone, Copy)]
struct DoneStampTrack {
	was_done: bool,
	began: Option<Instant>,
	external_seen: bool,
}

/// Tracks whether a deadline was just ticked done and returns its 9-step print-reveal share (`0..=1`).
/// Already-done deadlines on initial draw open at rest (`1.0`); newly ticked deadlines animate
/// top-to-bottom over `180 ms` within `MOMENT_MS = 840 ms` (instant under `cx.reduce_motion()`).
pub(crate) fn done_print_share(key: &str, done: bool, external_tick: Option<&Moment>, window: &mut Window, cx: &mut App) -> f32 {
	let id = ElementId::Name(format!("done-stamp:{key}").into());
	let state = window.use_keyed_state(id, cx, |_, _| DoneStampTrack { was_done: done, began: None, external_seen: false });
	let now = cx.background_executor().now();
	let reduced = cx.reduce_motion();
	let mut track = *state.read(cx);
	if !done {
		if track.was_done || track.began.is_some() || track.external_seen {
			state.update(cx, |s, _| *s = DoneStampTrack { was_done: false, began: None, external_seen: false });
		}
		return 1.0;
	}
	let has_ext = external_tick.is_some();
	if !track.was_done || (has_ext && !track.external_seen) {
		track.was_done = true;
		track.external_seen = has_ext;
		if !reduced {
			track.began = Some(now);
		}
		state.update(cx, |s, _| *s = track);
	}
	let Some(began) = track.began else {
		return 1.0;
	};
	let elapsed = now.saturating_duration_since(began);
	if reduced || elapsed >= Duration::from_millis(MOMENT_MS) {
		state.update(cx, |s, _| s.began = None);
		return 1.0;
	}
	let share = print_reveal_share(elapsed, reduced);
	if elapsed < Duration::from_millis(PRINT_DURATION_MS) {
		window.request_animation_frame();
	}
	share
}

/// Size variant for `count_block` / `done_block` / `deadline_block`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockSize {
	List,
	Card,
	Band,
	/// Compact horizontal countdown strip across the top of a side-column deadline card.
	TopBand,
	Head,
}

impl BlockSize {
	fn dims(self) -> (Pixels, Pixels, Pixels, Pixels) {
		match self {
			BlockSize::List => (px(96.), px(84.), px(32.), px(36.)),
			BlockSize::Card => (px(112.), px(96.), px(48.), px(52.)),
			BlockSize::Band => (px(116.), px(96.), px(48.), px(52.)),
			BlockSize::TopBand => (px(116.), px(56.), px(32.), px(36.)),
			BlockSize::Head => (px(120.), px(120.), px(64.), px(68.)),
		}
	}

	/// Which edge of its card this block sits flush along.
	pub(crate) fn edge(self) -> SheetEdge {
		if self == BlockSize::TopBand { SheetEdge::Top } else { SheetEdge::Left }
	}
}

/// Grey surface for done / overdue blocks (`color-mix(in srgb, var(--border) 50%, var(--card))`).
fn grey_block_bg(cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	tokens.surface.sheet.blend(tokens.surface.border.opacity(0.50))
}

/// Washed space color for rows due more than a week out (`57%` space color over `--lh-space-wash`).
fn pale_space_bg(color: Hsla, cx: &App) -> Hsla {
	let wash: Hsla = if cx.look().tokens.is_light { rgb(0xffffff).into() } else { rgb(0x000000).into() };
	wash.blend(color.opacity(0.57))
}

/// Solid space-color DotGothic16 count block flush on a sheet's edge.
pub(crate) fn count_block(
	page: &'static str,
	(num_thing, unit_thing): (&str, &str),
	(num, unit): (SharedString, SharedString),
	(bg, fg, edge): (Hsla, Hsla, Option<SheetEdge>),
	size: BlockSize,
	cx: &App,
) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let (w, min_h, num_size, num_line) = size.dims();
	let num_el = div()
		.id(ElementId::Name(format!("txt:{page}:{num_thing}").into()))
		.font_family(tokens.fonts.pixel)
		.text_size(num_size)
		.line_height(num_line)
		.text_color(fg)
		.whitespace_nowrap()
		.child(num)
		.test_support();
	let unit_el = (!unit.is_empty()).then(|| Words::new(unit, Role::Count, fg).named(page, unit_thing));
	if size == BlockSize::TopBand {
		return h_flex()
			.w(w)
			.min_h(min_h)
			.flex_none()
			.items_baseline()
			.justify_center()
			.px(px(12.))
			.py(px(8.))
			.gap(px(8.))
			.relative()
			.child(block_fill(bg, edge))
			.child(num_el)
			.children(unit_el);
	}
	v_flex()
		.w(w)
		.min_h(min_h)
		.flex_none()
		.items_center()
		.justify_center()
		.px(px(6.))
		.py(px(10.))
		.gap(px(2.))
		.relative()
		.child(block_fill(bg, edge))
		.child(num_el)
		.children(unit_el)
}

/// A block's fill: cut to the sheet's corners on the edge it sits on, or square off a sheet.
fn block_fill(color: Hsla, edge: Option<SheetEdge>) -> AnyElement {
	match edge {
		Some(edge) => pixel::sheet_edge_fill(color, edge),
		None => div().absolute().inset_0().bg(color).into_any_element(),
	}
}

/// Red `8deg`-rotated rubber-stamp `Done` block on grey, playing a 9-step (`180 ms`)
/// top-to-bottom clip reveal when freshly ticked (`MOMENT_MS = 840 ms`).
pub(crate) fn done_block(
	page: &'static str,
	thing: &str,
	size: BlockSize,
	(stamp_key, external_tick): (&str, Option<&Moment>),
	window: &mut Window,
	cx: &mut App,
) -> gpui_kit::Div {
	let share = done_print_share(stamp_key, true, external_tick, window, cx);
	let tokens = &cx.look().tokens;
	let (w, min_h, _, _) = size.dims();
	let stamp_color = tokens.surface.stamp;
	let stamp_inner: AnyElement = match done_stamp_image(stamp_color) {
		Some(rendered) => div()
			.w(px(STAMP_W))
			.h(px((STAMP_H * share).max(0.)))
			.overflow_hidden()
			.child(img(rendered).w(px(STAMP_W)).h(px(STAMP_H)))
			.into_any_element(),
		None => div()
			.relative()
			.px(px(10.))
			.py(px(4.))
			.child(pixel::notched_backdrop(stamp_color.opacity(0.), Some(stamp_color)))
			.child(Words::new("Done", Role::Section, stamp_color))
			.into_any_element(),
	};
	let stamp = div()
		.id(ElementId::Name(format!("txt:{page}:{thing}").into()))
		.w(px(STAMP_W))
		.h(px(STAMP_H))
		.flex()
		.items_start()
		.justify_center()
		.overflow_hidden()
		.child(stamp_inner)
		.test_support();
	v_flex()
		.w(w)
		.min_h(min_h)
		.flex_none()
		.items_center()
		.justify_center()
		.relative()
		.child(pixel::sheet_edge_fill(grey_block_bg(cx), size.edge()))
		.child(stamp)
}

/// Countdown block on a deadline row or Deadline detail head: DotGothic16 time left on the
/// space's color (or pale when more than a week out), red `Done` stamp, or `was due` on grey.
pub(crate) fn deadline_block(
	page: &'static str,
	d: &SpaceDeadlineRecord,
	(color_index, now_ms, size, pale): (usize, i64, BlockSize, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let id = d.id.as_ref();
	let stamp_key = format!("{page}:{id}");
	if d.done {
		return done_block(page, &format!("blk-done-{id}"), size, (&stamp_key, None), window, cx).into_any_element();
	}
	// Reset tracking while not done so ticking from false -> true triggers the 9-step print reveal.
	let _ = done_print_share(&stamp_key, false, None, window, cx);
	let tokens = &cx.look().tokens;
	if is_overdue(d, now_ms) {
		let (w, min_h, _, _) = size.dims();
		return v_flex()
			.w(w)
			.min_h(min_h)
			.flex_none()
			.items_center()
			.justify_center()
			.relative()
			.child(pixel::sheet_edge_fill(grey_block_bg(cx), size.edge()))
			.child(Words::new("was due", Role::Count, tokens.text.one).named(page, &format!("blk-due-{id}")))
			.into_any_element();
	}
	let (num, unit) = d.due_ms.map(|due| count_block_parts(due, now_ms)).unwrap_or_else(|| ("—".to_owned(), String::new()));
	let space_fill = tokens.spaces[color_index % tokens.spaces.len()].fill;
	let (bg, fg) = if pale {
		(pale_space_bg(space_fill, cx), tokens.text.one)
	} else {
		(space_fill, tokens.text.on_space)
	};
	count_block(page, (&format!("blk-num-{id}"), &format!("blk-unit-{id}")), (num.into(), unit.into()), (bg, fg, Some(size.edge())), size, cx).into_any_element()
}

/// Homework / project problems card with numbered chips, Mark done, and Assignment file selector.
pub(crate) fn homework_card(
	page: &Entity<DeadlineDetailPage>,
	deadline: &SpaceDeadlineRecord,
	files: &[SpaceFile],
	(color_index, columns): (usize, bool),
	saving: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let p_done = page.clone();
	let next_done = !deadline.done;
	let mut done_btn = keys::quiet(DETAIL_PAGE, "hw-mark-done", if deadline.done { "Mark not done" } else { "Mark done" }, cx);
	if !saving {
		done_btn = done_btn.on_click(move |_, _, cx| p_done.update(cx, |p, cx| p.toggle_done(next_done, cx)));
	}

	let next_num = (!deadline.done).then(|| deadline.problems.iter().find(|p| !p.done).map(|p| p.number.clone())).flatten();
	let problems_el: AnyElement = if deadline.problems.is_empty() {
		let msg = if deadline.assignment_file_id.is_some() {
			"The teacher lists its problems when you start working on it."
		} else {
			"Pick its assignment file, and the teacher lists its problems when you start working on it."
		};
		Words::new(msg, Role::Ui, cx.look().tokens.text.two).named(DETAIL_PAGE, "hw-none").wraps().into_any_element()
	} else {
		let mut rows: Vec<AnyElement> = deadline.problems.iter().map(|p| problem_row(p, next_num.as_ref() == Some(&p.number), cx)).collect();
		let list = h_flex().id(reg("deadline:hw-problems")).w_full().items_start().gap(px(24.));
		let list = if columns && rows.len() > 1 {
			let second = rows.split_off(rows.len().div_ceil(2));
			list.child(v_flex().flex_1().min_w_0().children(rows)).child(v_flex().flex_1().min_w_0().children(second))
		} else {
			list.child(v_flex().flex_1().min_w_0().children(rows))
		};
		list.test_support().into_any_element()
	};

	// Only build all file menu options while the picker popup is open or closing; when closed the
	// trigger only displays the currently picked file name.
	let (placeholder, options, picked) = if popup::is_shown("hw-assignment", cx) {
		let mut options = Vec::with_capacity(files.len() + 1);
		options.push(ChoiceOption { id: "assign-none".into(), label: "None picked".into() });
		options.extend(files.iter().map(|f| ChoiceOption { id: format!("assign-{}", f.id).into(), label: f.name.clone() }));
		let picked = deadline
			.assignment_file_id
			.as_ref()
			.and_then(|id| files.iter().position(|f| &f.id == id).map(|i| i + 1))
			.or(Some(0));
		(SharedString::from("None picked"), options, picked)
	} else {
		let current = deadline
			.assignment_file_id
			.as_ref()
			.and_then(|id| files.iter().find(|f| &f.id == id).map(|f| f.name.clone()))
			.unwrap_or_else(|| SharedString::from("None picked"));
		(current, Vec::new(), None)
	};
	let p_assign = page.clone();
	let picker = select(
		SelectSpec { id: "hw-assignment".into(), page: DETAIL_PAGE, thing: "hw-assignment".into(), placeholder, options, picked },
		Rc::new(move |idx, _, cx| {
			let chosen = idx
				.checked_sub(1)
				.and_then(|i| p_assign.read(cx).detail().and_then(|d| d.files.get(i).map(|f| f.id.clone())));
			p_assign.update(cx, |p, cx| p.set_assignment_file(chosen, cx));
		}),
		window,
		cx,
	);
	let open_btn = deadline.assignment_file_id.is_some().then(|| {
		let p = page.clone();
		keys::quiet(DETAIL_PAGE, "hw-open-assignment", "Open", cx).on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::open_assignment_file))
	});

	let tokens = &cx.look().tokens;
	sheet(Some(color_index), cx)
		.id(reg("deadline:homework"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(
			h_flex()
				.w_full()
				.min_h(px(48.))
				.items_center()
				.justify_between()
				.gap(px(8.))
				.child(Words::new("Problems", Role::Display, tokens.text.one).named(DETAIL_PAGE, "hw-title"))
				.child(done_btn),
		)
		.child(problems_el)
		.child(
			h_flex()
				.w_full()
				.flex_wrap()
				.items_center()
				.gap(px(10.))
				.child(div().flex_1().min_w(px(120.)).child(Words::new("Assignment file", Role::Ui, tokens.text.one).named(DETAIL_PAGE, "hw-assign-lbl")))
				.child(div().w(px(220.)).child(picker))
				.children(open_btn),
		)
		.test_support()
		.into_any_element()
}

fn problem_row(problem: &FileProblemRecord, is_next: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (badge_bg, badge_fg) = if problem.done {
		(tokens.text.one, tokens.text.on_main)
	} else if is_next {
		(tokens.surface.highlight, tokens.text.one)
	} else {
		(tokens.surface.page, tokens.text.one)
	};
	let title_fg = if problem.done { tokens.text.two } else { tokens.text.one };
	let check = problem.done.then(|| PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(tokens.text.one));
	h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(12.))
		.py(px(4.))
		.child(
			div()
				.relative()
				.h(px(32.))
				.w(px(44.))
				.flex_none()
				.flex()
				.items_center()
				.justify_center()
				.child(pixel::notched_backdrop(badge_bg, None))
				.child(Words::new(problem.number.clone(), Role::Count, badge_fg).named(DETAIL_PAGE, &format!("hw-num-{}", problem.number))),
		)
		.child(div().flex_1().min_w_0().child(Words::new(problem.title.clone(), Role::Section, title_fg).named(DETAIL_PAGE, &format!("hw-prob-{}", problem.number)).cut()))
		.children(check)
		.into_any_element()
}

/// "What it's like" card rendering the teacher's Markdown note and "Ask <teacher> to rewrite".
pub(crate) fn about_sheet(
	page: &Entity<DeadlineDetailPage>,
	about: &DeadlineAboutData,
	md_view: Option<Entity<TeacherText>>,
	color_index: usize,
	teacher_name: &str,
	(requesting, request_line): (bool, Option<String>),
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let body: AnyElement = if let Some(view) = md_view {
		in_role(Role::Reading, tokens.text.body, cx).w_full().child(view).into_any_element()
	} else {
		Words::new(about.text.clone(), Role::Body, tokens.text.one).named(DETAIL_PAGE, "about-text").wraps().into_any_element()
	};
	let p_ask = page.clone();
	let mut ask_btn = keys::quiet(DETAIL_PAGE, "about-ask", format!("Ask {teacher_name} to rewrite"), cx);
	if !requesting {
		ask_btn = ask_btn.on_click(move |_, _, cx| p_ask.update(cx, |p, cx| p.request(gs_core::spaces::deadline_requests::RequestKind::About, cx)));
	}
	let line_el = request_line.map(|l| Words::new(l, Role::Ui, tokens.text.two).named(DETAIL_PAGE, "about-req-line").wraps());
	sheet(Some(color_index), cx)
		.id(reg("deadline:about"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(Words::new("What it's like", Role::Display, tokens.text.one).named(DETAIL_PAGE, "about-title"))
		.child(body)
		.child(h_flex().child(ask_btn))
		.children(line_el)
		.test_support()
		.into_any_element()
}

/// Lessons card shown under Path when a deadline has 2 or more lessons tied to it.
pub(crate) fn deadline_lessons_card(frame: &Entity<Frame>, lessons: &[LessonRow], color_index: usize, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if lessons.len() < 2 {
		return None;
	}
	let rows: Vec<AnyElement> = lessons
		.iter()
		.map(|lesson| {
			let step_meter = lesson.step.or(lesson.problems).map(|count| {
				let shares: Vec<_> = (0..count.total).map(|i| (1., problem_color(i < count.done, color_index, cx))).collect();
				div().w(px(72.)).flex_none().child(meter(&format!("dl-lesson:{}", lesson.chat_id), &shares, 1., None, window, cx))
			});
			let tokens = &cx.look().tokens;
			let tag = lesson.unfinished.then(|| Words::new("In progress", Role::Ui, tokens.text.three).named(DETAIL_PAGE, &format!("lsn-st-{}", lesson.chat_id)));
			Key::new(ctl(DETAIL_PAGE, &format!("lesson-{}", lesson.chat_id)), KeyKind::Flat)
				.w_full()
				.h(px(36.))
				.px(px(8.))
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(Words::new(lesson.title.clone(), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("lsn-t-{}", lesson.chat_id)).cut()))
				.children(tag)
				.children(step_meter)
				.on_click(go_to(frame, Place::SavedLesson(lesson.chat_id.clone()), window))
				.into_any_element()
		})
		.collect();
	let tokens = &cx.look().tokens;
	Some(
		sheet(Some(color_index), cx)
			.id(reg("deadline:lessons"))
			.flex()
			.flex_col()
			.w_full()
			.px(px(24.))
			.pt(px(20.))
			.pb(px(24.))
			.gap(px(12.))
			.child(Words::new("Lessons", Role::Display, tokens.text.one).named(DETAIL_PAGE, "lessons-title"))
			.children(rows)
			.test_support()
			.into_any_element(),
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn done_stamp_print_reveal_steps_in_nine_rows_and_rasterizes_cleanly() {
		assert_eq!(print_reveal_share(Duration::ZERO, false), 0.0);
		let mid = print_reveal_share(Duration::from_millis(90), false);
		assert!((mid - (4.0 / 9.0)).abs() < 1e-4, "expected 4/9 at 90 ms, got {mid}");
		assert_eq!(print_reveal_share(Duration::from_millis(PRINT_DURATION_MS), false), 1.0);
		assert_eq!(print_reveal_share(Duration::ZERO, true), 1.0, "reduced motion must reveal immediately");
		let stamp = done_stamp_image(rgb(0xb3665c).into());
		assert!(stamp.is_some(), "rotated red Done stamp should rasterize cleanly");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn done_stamp_moment_stays_still_at_rest_animates_on_tick_and_is_instant_under_reduced_motion() {
		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{AppContext as _, Context, Render, size};

		struct Probe {
			done: bool,
			share: f32,
		}
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				self.share = done_print_share("probe-dl", self.done, None, window, cx);
				div()
			}
		}

		// Already-done deadline opens at rest (share == 1.0).
		let mut cx = crate::headless::context();
		let (window, view) = crate::headless::open(&mut cx, size(px(200.), px(100.)), |_, cx| cx.new(|_| Probe { done: true, share: -1. }));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert_eq!(cx.update(|cx| view.read(cx).share), 1.0);

		// Ticking false -> true starts the 9-step 180 ms reveal and finishes cleanly.
		let mut cx = crate::headless::context();
		let (window, view) = crate::headless::open(&mut cx, size(px(200.), px(100.)), |_, cx| cx.new(|_| Probe { done: false, share: -1. }));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.update(|cx| view.update(cx, |p, _| p.done = true));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert_eq!(cx.update(|cx| view.read(cx).share), 0.0);
		cx.background_executor.advance_clock(Duration::from_millis(100));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mid = cx.update(|cx| view.read(cx).share);
		assert!(mid > 0.4 && mid < 0.7, "expected mid-print step around 5/9, got {mid}");
		cx.background_executor.advance_clock(Duration::from_millis(MOMENT_MS));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert_eq!(cx.update(|cx| view.read(cx).share), 1.0);

		// Under reduced motion, ticking false -> true lands at 1.0 immediately.
		let mut cx = crate::headless::context();
		cx.update(|cx| cx.set_reduce_motion(true));
		let (window, view) = crate::headless::open(&mut cx, size(px(200.), px(100.)), |_, cx| cx.new(|_| Probe { done: false, share: -1. }));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.update(|cx| view.update(cx, |p, _| p.done = true));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert_eq!(cx.update(|cx| view.read(cx).share), 1.0);
	}
}
