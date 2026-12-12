//! Every screen under every look (`looks.rs`). Words keep their floor as painted, on the pixels of
//! the drawn frame: 4.5 on a glass panel, 2.8 elsewhere, 1.5 on a key that cannot be pressed now
//! (`docs/ui-rules.md`), however faint they are. Only words the frame does not draw, fades or
//! covers on purpose are left out (`rules::judged_words`). A mark or a meter that carries meaning
//! keeps 3 in its own color against what is under it. On the Progress screen, six keys hovered and
//! pressed keep 2.8 and visibly change. A magnified frame, whose parts are drawn away from their
//! boxes, is not judged for words or marks. In the first look only, since layout does not change
//! with color, nothing clips or overlaps (`check_frame_rules`). One test per look, so CI runs them
//! side by side and a builder runs one look alone, for example
//! `cargo test -p gs-app looks_sweep::look_fog_lightest_least_darkest`. Two more tests lay every screen
//! out 720 wide: at the smallest text size, and at the largest in the reading font and the widest.
//!
//! The screens are the gate's own list (`screens::all`) and `more_screens`, which stand for the
//! parts the tests in `screens::NAMED` open. A test there is swept or listed with why in
//! `tests/repo/exceptions/looks-sweep.json`. The faults let through are listed apart, written from
//! a run by `scripts/looks-sweep-list.mjs` (`docs/checks.md`).

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Entity, HeadlessAppContext, Pixels, Point, Size, TextRun, font, point, px, size};
use gs_core::records::settings_look::FOG_LIGHTEST_GRAY;
use image::Rgba;

use super::hover_contrast::{DISABLED_WORDS_FLOOR, MARKS_FLOOR, PANEL_WORDS_FLOOR, WORDS_FLOOR};
use super::looks::{self, Behind, Look};
use super::looks_screens::{more_screens, press, swept};
use super::pixels::{max_channel_diff, middle_tone, painted_over, pixel_contrast, pixels_in};
use super::rules::{self, Found};
use super::screens::{NAMED, Screen};
use super::screens_files::check_drawer_rules;
use super::{GS_LAYOUT_PICTURES, HEIGHT, check_frame_rules, check_sheet, open_in, overlay_breaches, settle, window_breaches};
use crate::frame::Frame;
use crate::headless::{self, Picture};
use crate::kit::glass::{pushed, take_painted};
use crate::kit::marks::{Noted, take_noted};
use crate::kit::settings::CURATED_FONTS;
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::look::derive_theme::DEFAULT_READING_FONT;
use crate::look::glass::Glass;
use crate::view_state::TEXT_SIZES;

/// The window the looks are judged in, as the owner's pictures show it.
pub(super) const WIDE: f32 = 1440.;
/// The narrowest window, where a large text size runs out of room first.
const NARROW: f32 = 720.;
/// How tall, in points, the rows just above and below a mark are that tell what it lies on.
const MARK_BAND: f32 = 2.;
/// How far, in 0 to 255 levels, a pixel may stray from a mark's color laid over its ground and
/// still show that color: the rounding of the blend.
const SAME_TONE: u8 = 3;
/// The least change of tone, in 0 to 255 levels, that shows a key is under the pointer or pressed.
const LEAST_LIFT: u8 = 4;
/// The screens the owner's pictures show for each look; with `GS_LAYOUT_PICTURES` set, also every
/// screen with a fault.
const PICTURED: [&str; 4] = ["progress", "c-lesson-arrival", "graph-fact", "settings-appearance"];
/// The one screen whose keys each look hovers and presses, and how many of its keys, spread along it.
const PROBED: &str = "progress";
const PROBES: usize = 6;

/// The tests in `screens::NAMED` the sweep does not open, each with why. Written by hand.
const NOT_SWEPT: (&str, &str) = ("looks-sweep.json", include_str!("../../../../tests/repo/exceptions/looks-sweep.json"));
/// The faults the sweep lets through, each named `<pass> <screen> <fault>`: the test's pass (a look
/// or a text size), the swept screen, and how the fault begins, which names its part and its place,
/// with any date in it written as `DATE`.
/// A fault begins `words`, `key`, `mark`, `rule <n>` or `hollow box`. The reason begins with the
/// finding it belongs to (`docs/checks.md`) and, for words or a mark, its contrast. Written from a
/// run by `scripts/looks-sweep-list.mjs`, never by hand. The list only shrinks.
const LISTED: (&str, &str) = ("looks-sweep-faults.json", include_str!("../../../../tests/repo/exceptions/looks-sweep-faults.json"));

fn read_list((file, text): (&str, &str)) -> Vec<(String, String)> {
	let list = gs_json::parse(text).unwrap_or_else(|err| panic!("tests/repo/exceptions/{file} does not parse: {err:?}"));
	let list = list.as_obj().unwrap_or_else(|| panic!("tests/repo/exceptions/{file} is not an object"));
	list.iter().map(|(name, why)| (name.clone(), why.as_str().unwrap_or_default().to_owned())).collect()
}

/// With this set to a folder, each pass writes every fault it finds, let through or not, to
/// `<folder>/<pass>.txt`, one `<screen>: <fault>` a line, for `scripts/looks-sweep-list.mjs`.
const GS_LOOKS_FAULTS: &str = "GS_LOOKS_FAULTS";

fn write_found(pass: &str, found: &[String]) {
	let Some(folder) = std::env::var_os(GS_LOOKS_FAULTS) else { return };
	let file = std::path::Path::new(&folder).join(format!("{pass}.txt"));
	let text: String = found.iter().map(|fault| format!("{}\n", dateless(fault))).collect();
	gs_base::fsx::write_text_atomic(&file, &text).unwrap_or_else(|err| panic!("could not write {}: {err}", file.display()));
}

/// What a date in a fault is written as. The screens' sample data dates things from the clock, so a
/// part named by its date has another name each day, and an entry with the date would hold one day.
const DATE: &str = "<date>";

/// `fault` with each date in it, such as `2026-12-10`, written as `DATE`.
fn dateless(fault: &str) -> String {
	let is_date = |text: &str| text.bytes().enumerate().all(|(at, byte)| if at == 4 || at == 7 { byte == b'-' } else { byte.is_ascii_digit() });
	let (mut out, mut rest) = (String::with_capacity(fault.len()), fault);
	while let Some(next) = rest.chars().next() {
		match rest.get(..10).filter(|head| is_date(head)) {
			Some(date) => {
				out.push_str(DATE);
				rest = &rest[date.len()..];
			}
			None => {
				out.push(next);
				rest = &rest[next.len_utf8()..];
			}
		}
	}
	out
}

/// The pass, the screen and the fault's beginning an entry names, if it names a fault.
fn fault_entry(name: &str) -> Option<(&str, &str, &str)> {
	let (pass, rest) = name.split_once(' ')?;
	let (screen, what) = rest.split_once(' ')?;
	Some((pass, screen, what))
}

/// How far a contrast may drop below its listed number and still pass: the most two runs of the
/// same code differ by (`docs/checks.md`, Exceptions).
pub(super) const SAME_MEASURE: f64 = 0.01;

/// The contrast a fault measures, if it measures one: the number just before ` under`.
fn measured(fault: &str) -> Option<f64> {
	fault.split_once(" under ")?.0.rsplit(' ').next()?.parse().ok()
}

/// The contrast an entry's reason lists, as `Finding <n>, <contrast>: ...` does.
fn listed(why: &str) -> Option<f64> {
	let (head, _) = why.strip_prefix("Finding ")?.split_once(':')?;
	head.split_once(", ")?.1.parse().ok()
}

/// Whether `fault`, found on `screen` in the sweep `pass` (a look or a text size), is let through:
/// an entry names it, with any date written as `DATE`, and it measures no worse than the entry
/// lists. Both numbers are written to two decimals, so they are compared in hundredths, where 2.85
/// less `SAME_MEASURE` is exactly 2.84.
fn is_excused(excused: &[(String, String)], pass: &str, screen: &str, fault: &str) -> bool {
	let hundredths = |value: f64| (value * 100.).round();
	let named = dateless(fault);
	excused.iter().any(|(name, why)| {
		fault_entry(name).is_some_and(|(on, at, what)| on == pass && at == screen && named.starts_with(what))
			&& match (listed(why), measured(fault)) {
				(Some(listed), Some(measured)) => hundredths(measured) >= hundredths(listed - SAME_MEASURE),
				_ => true,
			}
	})
}

macro_rules! look_tests {
	($($test:ident => $look:literal),* $(,)?) => {
		$(
			#[test]
			fn $test() {
				sweep($look);
			}
		)*
		/// The look each test above sweeps, in order.
		const LOOK_TESTS: &[&str] = &[$($look),*];
	};
}

look_tests! {
	look_fog_start_blue => "fog-start-blue",
	look_fog_lightest_least_darkest => "fog-lightest-least-darkest",
	look_fog_lightest_least_lightest => "fog-lightest-least-lightest",
	look_fog_darkest_top_darkest => "fog-darkest-top-darkest",
	look_see_through_least_gray => "see-through-least-gray",
	look_see_through_start_pink => "see-through-start-pink",
	look_picture_bright_least_green => "picture-bright-least-green",
	look_picture_bright_top_coral => "picture-bright-top-coral",
	look_picture_dark_top_gold => "picture-dark-top-gold",
	look_plain_lightest_least_teal => "plain-lightest-least-teal",
	look_plain_mid_start_olive => "plain-mid-start-olive",
	look_plain_black_top_orange => "plain-black-top-orange",
}

/// The text size and reading font a sweep draws in.
#[derive(Clone, Copy)]
struct Reading {
	size: f32,
	font: Option<&'static str>,
}

const AS_SET: Reading = Reading { size: 1., font: None };

/// The passes of the text-size sweeps. The largest size is laid out in the reading font and the
/// widest one in one pass, as the font only widens the same faults.
const SMALLEST: &str = "smallest-text";
const LARGEST: &str = "largest-text";

/// `screen` opened in a window of `room`, in `look` and `reading`, prepared and settled.
fn open_as(screen: &Screen, look: &Look, room: Size<Pixels>, reading: Reading) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let data = screen.data;
	let (mut cx, window, frame) = open_in(room, |now| look.recolor(data(now)), screen.place.clone());
	// The floors assume the desktop behind a see-through window is never lighter than the fog's lightest gray.
	let desktop = gpui_kit::rgb(u32::from_be_bytes([0, FOG_LIGHTEST_GRAY, FOG_LIGHTEST_GRAY, FOG_LIGHTEST_GRAY]));
	crate::kit::backdrop::DESKTOP.set((look.behind == Behind::SeeThrough).then(|| desktop.into()));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(reading.size, cx)));
	look.apply(&mut cx, window, &frame, reading.font);
	(screen.prepare)(&mut cx, window, &frame);
	if !screen.lesson {
		settle(&mut cx, window);
	}
	(cx, window, frame)
}

/// Where glass lies on a drawn frame: the panels, and the lit glass (the lit tile, or a tile under
/// the pointer or pressed), whose words keep the page's floor even on a panel.
struct GlassDrawn {
	panels: Vec<Bounds<Pixels>>,
	lit: Vec<Bounds<Pixels>>,
}

impl GlassDrawn {
	/// The floor of words at `at`, and where that floor holds, as a fault says it.
	fn floor_at(&self, at: Point<Pixels>) -> (f64, &'static str) {
		let on_panel = self.panels.iter().any(|panel| panel.contains(&at)) && !self.lit.iter().any(|lit| lit.contains(&at));
		if on_panel { (PANEL_WORDS_FLOOR, " on a panel") } else { (WORDS_FLOOR, "") }
	}
}

/// Whether two glass parts are the same named part, whatever corners and shadow each is drawn with.
fn same_part(a: &Glass, b: &Glass) -> bool {
	let plain = |glass: &Glass| Glass { radius: px(0.), shadow: false, ..*glass };
	plain(a) == plain(b)
}

/// The window's frame drawn afresh.
struct Drawn {
	found: Vec<Found>,
	glass: GlassDrawn,
	marks: Vec<Noted>,
	picture: Picture,
}

fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Drawn {
	take_painted();
	take_noted();
	let (found, painted, marks, (panel, lit), width) = cx
		.update_window(window, |_, window, cx| {
			window.refresh();
			window.render_frame(cx);
			let parts = &cx.look().tokens.glass;
			let lit: Vec<Glass> = [parts.lit, parts.tile].into_iter().flat_map(|part| [1., 2.].map(|tone| pushed(part, &parts.push, tone))).chain([parts.lit]).collect();
			(Found::all(&window.elements()), take_painted(), take_noted(), (parts.panel, lit), window.viewport_size().width)
		})
		.unwrap();
	let laid = |kinds: &[Glass]| painted.iter().filter(|(_, part)| kinds.iter().any(|kind| same_part(part, kind))).map(|(bounds, _)| *bounds).collect();
	let glass = GlassDrawn { panels: laid(&[panel]), lit: laid(&lit) };
	let image = cx.capture_screenshot(window).unwrap();
	let scale = image.width() as f32 / f32::from(width);
	Drawn { found, glass, marks, picture: Picture { image, scale } }
}

/// The layout rules on the drawn frame, as each screen's own test reads them: an overlay's alone,
/// a sheet hanging from the top bar by its own, a window with no page by the window's rules, the
/// file drawer by its own, else every rule.
fn layout_breaches(cx: &mut HeadlessAppContext, window: AnyWindowHandle, found: Vec<Found>, class: Width) -> Vec<String> {
	let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	let sheet = rules::sheet(&found);
	if let Some(region) = rules::overlay(&found) {
		overlay_breaches(found, viewport, &region)
	} else if let Some(sheet) = sheet {
		check_sheet(cx, window, &sheet)
	} else if !rules::has_region(&found, "reg:page") {
		window_breaches(&found, viewport)
	} else if rules::has_region(&found, "reg:file-drawer") {
		check_drawer_rules(cx, window)
	} else {
		check_frame_rules(cx, window, class)
	}
}

/// The words' contrast on their own ground in `bounds`: the ground is the box's middle tone, the
/// words the pixel that stands out from it most. None for a box too small to hold words.
fn words_contrast(picture: &Picture, bounds: Bounds<Pixels>) -> Option<(f64, Rgba<u8>, Rgba<u8>)> {
	if bounds.size.width < px(2.) || bounds.size.height < px(2.) {
		return None;
	}
	let pixels = pixels_in(picture, bounds);
	let ground = middle_tone(pixels.clone())?;
	let (ratio, ink) = pixels.into_iter().map(|pixel| (pixel_contrast(pixel, ground), pixel)).max_by(|a, b| a.0.total_cmp(&b.0))?;
	Some((ratio, ink, ground))
}

/// Whether the frame is magnified: its parts are drawn away from the boxes the layout gives them.
fn magnified(found: &[Found]) -> bool {
	found.iter().any(|element| element.name == "ctl:head:zoom")
}

/// The words on the drawn frame that miss their floor. A magnified frame is skipped.
fn words_missing_floor(drawn: &Drawn) -> Vec<String> {
	let Drawn { found, glass, picture, .. } = drawn;
	let mut misses = Vec::new();
	if magnified(found) {
		return misses;
	}
	for (name, shown, disabled) in rules::judged_words(found) {
		let Some((ratio, ink, ground)) = words_contrast(picture, shown) else { continue };
		let (floor, on) = if disabled { (DISABLED_WORDS_FLOOR, " on a key that cannot be pressed now") } else { glass.floor_at(shown.center()) };
		if ratio < floor {
			let place = format!("x {:.0}, y {:.0}", f32::from(shown.left()), f32::from(shown.top()));
			misses.push(format!("words {name} at {place}: {ratio:.2} under {floor}{on} (words {:?} on {:?})", &ink.0[..3], &ground.0[..3]));
		}
	}
	misses
}

/// The middle tone of the rows just above and just below `bounds`: what a mark there lies on.
fn ground_around(picture: &Picture, bounds: Bounds<Pixels>) -> Option<Rgba<u8>> {
	let band = |top: Pixels| Bounds::new(point(bounds.left(), top), size(bounds.size.width, px(MARK_BAND)));
	middle_tone([band(bounds.top() - px(MARK_BAND + 1.)), band(bounds.bottom() + px(1.))].into_iter().flat_map(|band| pixels_in(picture, band)).collect())
}

/// The marks on the drawn frame whose own color, laid over what they lie on (`ground_around`),
/// misses `MARKS_FLOOR`, each named by its kind and place so one can be listed alone. Left out: a
/// mark partly hidden, in a scroll edge's fade, behind an open overlay or sheet, or on a magnified
/// frame, and a mark whose color shows nowhere inside it, as a part lies over it there.
fn marks_missing_floor(drawn: &Drawn) -> Vec<String> {
	let Drawn { found, marks, picture, .. } = drawn;
	if magnified(found) {
		return Vec::new();
	}
	let over = rules::front_shown(found);
	let mut misses = Vec::new();
	for mark in marks {
		let whole = mark.shown.size.width >= mark.bounds.size.width - px(0.5) && mark.shown.size.height >= mark.bounds.size.height - px(0.5);
		if !whole || over.is_some_and(|over| over.intersect(&mark.bounds) != mark.bounds) || rules::in_a_fade(found, mark.bounds) {
			continue;
		}
		let Some(ground) = ground_around(picture, mark.bounds) else { continue };
		let own = painted_over(mark.ink, ground);
		if !pixels_in(picture, mark.bounds).into_iter().any(|pixel| max_channel_diff(pixel, own) <= SAME_TONE) {
			continue;
		}
		let ratio = pixel_contrast(own, ground);
		if ratio < MARKS_FLOOR {
			let place = format!("x {:.0}, y {:.0}", f32::from(mark.bounds.left()), f32::from(mark.bounds.top()));
			misses.push(format!("mark {} at {place}: {ratio:.2} under {MARKS_FLOOR} (mark {:?} on {:?})", mark.name, &own.0[..3], &ground.0[..3]));
		}
	}
	misses
}

/// Hovers and presses keys of the open screen, spread along it, off any panel: each keeps the
/// words floor and changes tone under the pointer and again pressed.
fn keys_missing_floor(cx: &mut HeadlessAppContext, window: AnyWindowHandle, look: &str) -> Vec<String> {
	use super::hover_contrast::{hover_at, press_at, release_at};

	let Drawn { found, glass, picture: rest, .. } = drawn(cx, window);
	let keys: Vec<(String, Bounds<Pixels>, Vec<Bounds<Pixels>>)> = rules::keys_with_words(&found)
		.into_iter()
		.filter(|(_, key, _)| !glass.panels.iter().any(|panel| panel.contains(&key.center())))
		.map(|(name, key, words)| (name.to_owned(), key, words))
		.collect();
	let step = (keys.len() / PROBES).max(1);
	let away = point(px(2.), px(HEIGHT - 4.));
	let mut misses = Vec::new();
	for (name, key, words) in keys.into_iter().step_by(step).take(PROBES) {
		let tone = |picture: &Picture| middle_tone(pixels_in(picture, key)).unwrap_or(Rgba([0, 0, 0, 0]));
		let at_rest = tone(&rest);
		hover_at(cx, window, key.center());
		let hovered = drawn(cx, window).picture;
		press_at(cx, window, key.center());
		let pressed = drawn(cx, window).picture;
		release_at(cx, window, away);
		press(cx, window, "escape");
		for (state, picture) in [("hovered", &hovered), ("pressed", &pressed)] {
			let before = misses.len();
			let lift = max_channel_diff(at_rest, tone(picture));
			if lift < LEAST_LIFT {
				misses.push(format!("key {name} {state}: its tone moved {lift} levels, under {LEAST_LIFT}"));
			}
			for shown in &words {
				if let Some((ratio, ink, ground)) = words_contrast(picture, *shown)
					&& ratio < WORDS_FLOOR
				{
					misses.push(format!("key {name} {state}: words {ratio:.2} under {WORDS_FLOOR} (words {:?} on {:?})", &ink.0[..3], &ground.0[..3]));
				}
			}
			if misses.len() > before && std::env::var_os(GS_LAYOUT_PICTURES).is_some() {
				headless::keep(&picture.image, &format!("look-{look}-{PROBED}-{}-{state}-{WIDE}", name.replace(':', "-")));
			}
		}
	}
	misses
}

/// Every swept screen at `WIDE` in the look `name`: words, marks and keys, and in the first look
/// the layout.
fn sweep(name: &str) {
	let all = looks::all();
	let look = all.iter().find(|look| look.name == name).unwrap_or_else(|| panic!("no look is named {name}"));
	let first = look.name == all[0].name;
	let room = size(px(WIDE), px(HEIGHT));
	let excused = read_list(LISTED);
	let (mut found, mut faults) = (Vec::new(), Vec::new());
	for screen in swept() {
		let (mut cx, window, _frame) = open_as(&screen, look, room, AS_SET);
		let drawn = drawn(&mut cx, window);
		let mut misses = words_missing_floor(&drawn);
		misses.extend(marks_missing_floor(&drawn));
		if first {
			misses.extend(layout_breaches(&mut cx, window, drawn.found, Width::of(px(WIDE))));
		}
		if screen.name == PROBED {
			misses.extend(keys_missing_floor(&mut cx, window, name));
		}
		found.extend(misses.iter().map(|miss| format!("{}: {miss}", screen.name)));
		let faulty = !misses.is_empty();
		misses.retain(|miss| !is_excused(&excused, name, screen.name, miss));
		if PICTURED.contains(&screen.name) || (faulty && std::env::var_os(GS_LAYOUT_PICTURES).is_some()) {
			headless::picture(&mut cx, window, &format!("look-{name}-{}-{WIDE}", screen.name));
		}
		faults.extend(misses.into_iter().map(|miss| format!("{}: {miss}", screen.name)));
	}
	crate::kit::backdrop::DESKTOP.set(None);
	write_found(name, &found);
	assert!(faults.is_empty(), "{} faults in the look {name}:\n{}", faults.len(), faults.join("\n"));
}

/// Every swept screen laid out `NARROW` wide in each of `readings`, the pass `name`.
fn lay_out(name: &str, readings: &[Reading]) {
	let all = looks::all();
	let look = &all[0];
	let room = size(px(NARROW), px(HEIGHT));
	let excused = read_list(LISTED);
	let (mut found, mut faults) = (Vec::new(), Vec::new());
	for &reading in readings {
		let font = reading.font.unwrap_or(DEFAULT_READING_FONT);
		for screen in swept() {
			let (mut cx, window, _frame) = open_as(&screen, look, room, reading);
			let parts = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
			let mut misses = layout_breaches(&mut cx, window, parts, Width::Narrow);
			found.extend(misses.iter().map(|miss| format!("{}: {miss}", screen.name)));
			let faulty = !misses.is_empty();
			misses.retain(|miss| !is_excused(&excused, name, screen.name, miss));
			if faulty && std::env::var_os(GS_LAYOUT_PICTURES).is_some() {
				headless::picture(&mut cx, window, &format!("text-{}-{font}-{}-{NARROW}", reading.size, screen.name));
			}
			faults.extend(misses.into_iter().map(|miss| format!("{}: {miss} (in {font})", screen.name)));
		}
	}
	write_found(name, &found);
	assert!(faults.is_empty(), "{} faults at text size {}:\n{}", faults.len(), readings[0].size, faults.join("\n"));
}

#[test]
fn smallest_text_lays_out_narrow() {
	lay_out(SMALLEST, &[Reading { size: TEXT_SIZES[0], font: None }]);
}

#[test]
fn largest_text_lays_out_narrow_in_the_reading_and_the_widest_font() {
	let largest = TEXT_SIZES[TEXT_SIZES.len() - 1];
	lay_out(LARGEST, &[Reading { size: largest, font: None }, Reading { size: largest, font: Some(widest_font()) }]);
}

/// The reading font Settings offers whose words run widest, measured on this Mac.
fn widest_font() -> &'static str {
	const SAMPLE: &str = "The quick brown fox jumps over the lazy dog 0123456789";
	let mut cx = headless::context();
	let (window, _view) = headless::open(&mut cx, size(px(NARROW), px(HEIGHT)), |_, cx| cx.new(|_| gpui_kit::Empty));
	cx.update_window(window, |_, window, _| {
		let width = |name: &str| {
			let run = TextRun { len: SAMPLE.len(), font: font(name.to_owned()), color: gpui_kit::black(), background_color: None, underline: None, strikethrough: None };
			window.text_system().layout_line(SAMPLE, px(16.), &[run], None).width
		};
		CURATED_FONTS.into_iter().max_by(|a, b| f32::from(width(a)).total_cmp(&f32::from(width(b)))).unwrap_or(DEFAULT_READING_FONT)
	})
	.unwrap()
}

/// A fault one hundredth under its listed number passes and two hundredths fail, though in floating
/// point 2.85 less 0.01 is a hair over 2.84.
#[test]
fn a_fault_one_hundredth_under_its_listed_number_passes() {
	let excused = [("look home words txt:nav:days at".to_owned(), "Finding 1, 2.85: under 2.8".to_owned())];
	let fault = |ratio: &str| format!("words txt:nav:days at x 1, y 2: {ratio} under 2.8 (words [1, 2, 3] on [4, 5, 6])");
	assert!(is_excused(&excused, "look", "home", &fault("2.84")), "2.84 against a listed 2.85 failed");
	assert!(!is_excused(&excused, "look", "home", &fault("2.83")), "2.83 against a listed 2.85 passed");
}

/// A part named by a date the sample data takes from the clock is let through by the same entry on
/// any day.
#[test]
fn a_part_named_by_a_date_keeps_its_entry_from_day_to_day() {
	let excused = [("largest-text deadline rule 3, cut off: txt:deadline:add-day-<date> at".to_owned(), "Finding 3: rule 3".to_owned())];
	for day in ["2026-12-09", "2026-12-10"] {
		let fault = format!("rule 3, cut off: txt:deadline:add-day-{day} at x 451.0 to 506.0, y 1.0 to 43.0 in ctl:deadline:add-day-{day} at x 439.0 to 518.0, y 2.0 to 42.0");
		assert!(is_excused(&excused, "largest-text", "deadline", &fault), "the day key of {day} is not let through");
	}
}

/// The sweep covers every look, every kind of background and every screen the gate registers.
#[test]
fn every_look_and_screen_of_the_gate_is_swept_or_says_why_not() {
	let names: Vec<&str> = looks::all().iter().map(|look| look.name).collect();
	assert_eq!(LOOK_TESTS, names, "each look needs its own test in look_tests!");
	assert!(looks::kinds_not_judged().is_empty(), "no look draws {:?}", looks::kinds_not_judged());
	let more: Vec<&str> = more_screens().iter().map(|(test, _)| *test).collect();
	let not_swept = read_list(NOT_SWEPT);
	let named: Vec<&str> = NAMED.iter().map(|(test, _)| *test).collect();
	for test in &named {
		let listed = not_swept.iter().any(|(name, _)| name == test);
		assert!(more.contains(test) != listed, "{test} in screens::NAMED must be swept by a screen in more_screens or listed in looks-sweep.json, not both");
	}
	for (name, why) in &not_swept {
		assert!(named.contains(&name.as_str()) && !why.is_empty(), "looks-sweep.json lists {name}, which is no test in screens::NAMED with a reason");
	}
	let mut seen = std::collections::HashSet::new();
	for screen in swept() {
		assert!(seen.insert(screen.name), "two swept screens are named {}", screen.name);
	}
	for (name, why) in &read_list(LISTED) {
		let known = fault_entry(name).is_some_and(|(pass, screen, what)| {
			let judged = what.starts_with("words") || what.starts_with("mark") || what.ends_with(": words");
			([SMALLEST, LARGEST].contains(&pass) || names.contains(&pass)) && seen.contains(screen) && !name.contains('*') && why.starts_with("Finding ") && (!judged || listed(why).is_some())
		});
		assert!(known, "looks-sweep-faults.json lists {name}, which is no one fault in a look or text size on a swept screen, whose reason begins with its finding and, for words or a mark, its contrast");
	}
	for pictured in PICTURED.into_iter().chain([PROBED]) {
		assert!(seen.contains(pictured), "{pictured} is not a swept screen");
	}
}

/// A made-up look, the start one with every words color and the step blocks' colors made
/// see-through, so words and marks are painted in their own ground's color: the sweep reports
/// them, even as faint as under 1.25, where a box looks empty.
#[test]
fn words_and_marks_painted_in_their_ground_color_fail() {
	let all = looks::all();
	for (screen, kind) in [(PROBED, "words"), ("deadline", "mark")] {
		let screen = swept().into_iter().find(|swept| swept.name == screen).unwrap_or_else(|| panic!("{screen} is not a swept screen"));
		let (mut cx, window, _frame) = open_as(&screen, &all[0], size(px(WIDE), px(HEIGHT)), AS_SET);
		cx.update(|cx| {
			let tokens = &mut cx.global_mut::<crate::look::Look>().tokens;
			let text = &mut tokens.text;
			for ink in [&mut text.one, &mut text.body, &mut text.two, &mut text.three, &mut text.four, &mut text.max, &mut tokens.surface.border] {
				*ink = ink.opacity(0.);
			}
		});
		let drawn = drawn(&mut cx, window);
		let misses = if kind == "words" { words_missing_floor(&drawn) } else { marks_missing_floor(&drawn) };
		let faint = misses.iter().filter(|miss| miss.starts_with(kind) && measured(miss).is_some_and(|ratio| ratio < 1.25)).count();
		assert!(faint > 0, "{kind} painted in their ground's color on {} were not reported:\n{}", screen.name, misses.join("\n"));
	}
}
