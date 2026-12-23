//! Headless Mac layout checks for Settings, Appearance with each background (and the picture
//! missing), the darkness slider, and the color part both in the Plain color card and opened from
//! the space tab's menu, at the four widths, every 20 points from 720 to 1500, and 600 high.

use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, RenderImage, px, size};
use gs_base::clock;
use gs_core::records::settings_look::FOG_COLOR_START;
use image::{Frame as ImageFrame, RgbaImage};

use super::screens_settings::{prepare_settings, sample_settings};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, max_channel_diff, open_in, resize, rules, sample_pixel, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::glass::take_painted;
use crate::kit::settings::PAGE;
use crate::kit::{ctl, reg};
use crate::layout_check::Found;
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::look::ground::Backdrop;
use crate::pages::settings::SettingsSection;
use crate::pages::{Place, SpacePage};
use crate::records::settings_page::{AppearanceSettingsRecord, Background};

const PICTURE: &str = "bg-0a1b2c3d.jpg";
const MISSING: &str = "Your picture is missing.";
/// A plain color dark enough to be drawn as saved.
const PLAIN: u32 = 0x1d2a3f;

/// The backgrounds a learner can pick here, with the name each check reports.
fn backgrounds() -> Vec<(&'static str, Background)> {
	let mut all = vec![("fog", Background::Fog(FOG_COLOR_START)), ("picture", Background::Picture(PICTURE.into())), ("color", Background::Color(PLAIN))];
	if cfg!(target_os = "macos") {
		all.insert(1, ("see-through", Background::SeeThrough));
	}
	all
}

/// A bright gradient, as a softened photo of the learner's would be, decoded to draw.
fn sample_picture() -> Arc<RenderImage> {
	let bgra = RgbaImage::from_fn(320, 200, |x, y| image::Rgba([(x * 255 / 320) as u8, 160, (y * 255 / 200) as u8, 255]));
	Arc::new(RenderImage::new([ImageFrame::new(bgra)]))
}

/// Draws `background` in the window and saves it in the Settings page the test shows.
pub(super) fn show(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, background: &Background, missing: bool) {
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).settings().clone();
		let mut snap = sample_settings();
		snap.appearance = snap.appearance.showing(background.clone());
		page.update(cx, |p, cx| p.set_fixture(snap.clone(), SettingsSection::Appearance, cx));
		frame.update(cx, |f, cx| match background {
			Background::Picture(name) if missing => f.show_read_picture(name, None, Some(MISSING), cx),
			Background::Picture(name) => f.show_read_picture(name, Some(sample_picture()), None, cx),
			_ => f.apply_appearance(snap.appearance, cx),
		});
	})
	.unwrap();
	settle(cx, window);
}

fn appearance_breaches(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, class: Width) -> Vec<String> {
	let mut breaches = check_frame_rules(cx, window, class);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("asked for {asked} frames at rest"));
	}
	breaches.extend(tab_order::check_reach(cx, window, frame));
	breaches
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

/// Each background, and the picture missing, at the four widths: every rule holds, nothing moves
/// at rest, Tab reaches every control, and the card shows what the picked background needs.
#[test]
fn appearance_holds_each_background_at_all_four_widths() {
	let now = clock::now_ms();
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
		prepare_settings(&mut cx, window, &frame);
		let mut cases: Vec<(&str, Background, bool)> = backgrounds().into_iter().map(|(name, bg)| (name, bg, false)).collect();
		cases.push(("picture-missing", Background::Picture(PICTURE.into()), true));
		for (name, background, missing) in cases {
			show(&mut cx, window, &frame, &background, missing);
			let breaches = appearance_breaches(&mut cx, window, &frame, class);
			assert!(breaches.is_empty(), "appearance {name} at {width}:\n{}", breaches.join("\n"));
			let picture = matches!(background, Background::Picture(_));
			assert_eq!(shows(&mut cx, window, ctl(PAGE, "bg-choose")), picture, "{name}: the key that chooses a picture shows only for a picture");
			if picture {
				let label = cx.update_window(window, |_, window, _| window.find(ctl(PAGE, "bg-choose")).label().map(str::to_owned)).unwrap();
				assert_eq!(label.as_deref(), Some(if missing { "Choose a picture" } else { "Choose another" }), "{name}: the key's words");
			}
			assert_eq!(shows(&mut cx, window, ctl(PAGE, "bg-remove")), picture, "{name}: Remove shows only for a picture");
			assert_eq!(shows(&mut cx, window, ctl(PAGE, "plain-hue")), matches!(background, Background::Color(_)), "{name}: the plain color's strips show only for a plain color");
			assert_eq!(shows(&mut cx, window, ctl(PAGE, "fog-hue")), matches!(background, Background::Fog(_)), "{name}: the fog's strips show only for the fog");
			assert_eq!(shows(&mut cx, window, "txt:settings:bg-missing".into()), missing, "{name}: the missing sentence");
			let fog = cx.update(|cx| matches!(cx.look().backdrop, Backdrop::Fog(_)));
			assert_eq!(fog, matches!(background, Background::Fog(_)) || missing, "{name}: the window draws the fog: {fog}");
		}
	}
}

/// With no plain color kept, its tile shows the color a click on it starts from: the middle of its
/// picture is as even as the rest of it, with no plus drawn there.
#[test]
fn the_plain_color_tile_shows_a_color_before_one_is_picked() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	show(&mut cx, window, &frame, &Background::Fog(FOG_COLOR_START), false);
	let tile = cx.update_window(window, |_, window, _| window.find(ctl(PAGE, "bg-color")).bounds()).unwrap();
	let picture = headless::picture(&mut cx, window, "appearance-plain-color-unpicked");
	// The picture part starts 8 points inside the tile and is 56 high; the plus was 16 wide.
	let middle = (tile.center().x, tile.top() + px(8. + 28.));
	let beside = sample_pixel(&picture, middle.0 - px(24.), middle.1);
	for x in -8..=8 {
		for y in -8..=8 {
			let here = sample_pixel(&picture, middle.0 + px(x as f32), middle.1 + px(y as f32));
			assert!(max_channel_diff(here, beside) <= 4, "a mark is drawn {x}, {y} from the middle of the plain color's picture: {here:?} beside {beside:?}");
		}
	}
}

/// With no picture chosen, the well that holds the picture tile's plus has the corner of the other
/// tiles' pictures.
#[test]
fn the_empty_picture_tile_has_the_corner_of_the_other_tiles() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	take_painted();
	show(&mut cx, window, &frame, &Background::Fog(FOG_COLOR_START), false);
	let painted = take_painted();
	let tile = cx.update_window(window, |_, window, _| window.find(ctl(PAGE, "bg-picture")).bounds()).unwrap();
	// The picture part is 56 high, inside a tile of at least 96.
	let well = painted.iter().find(|(bounds, _)| tile.contains(&bounds.center()) && (bounds.size.height - px(56.)).abs() < px(0.5));
	let (_, well) = well.expect("the empty picture tile draws its well");
	assert_eq!(well.radius, cx.update(|cx| cx.look().tokens.radius.mark_key), "the well's corner is not the pictures' corner");
}

/// Appearance every 20 points from 720 to 1500 wide and 600 high, with the plain color's strips
/// open: nothing leaves the window, overlaps or is cut off.
#[test]
fn appearance_holds_every_20_points_and_600_high() {
	let now = clock::now_ms();
	for (name, background) in backgrounds() {
		let (mut cx, window, frame) = open_in(size(px(720.), px(600.)), move |_| views::with_data(now), Place::Settings);
		prepare_settings(&mut cx, window, &frame);
		show(&mut cx, window, &frame, &background, false);
		for width in (720..=1500).step_by(20) {
			resize(&mut cx, window, size(px(width as f32), px(600.)));
			settle(&mut cx, window);
			let class = Width::of(px(width as f32));
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "appearance {name} at {width}x600:\n{}", breaches.join("\n"));
		}
	}
}

/// The color part opens from the Color row of the space tab's menu, holds its rules at each width,
/// Tab enters and leaves it, and a quick pick takes the space's color.
#[test]
fn the_space_color_part_opens_from_the_tab_menu() {
	let now = clock::now_ms();
	let place = Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
	for (width, _) in WIDTHS {
		let (mut cx, window, _frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), place.clone());
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("nav", "space-more-spc_prob"));
		click_and_settle(&mut cx, window, ctl("menu", "space-color"));
		assert!(shows(&mut cx, window, reg("dialog:space-color")), "the color part did not open at {width}");
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let card = rules::within(found, "reg:dialog:space-color");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the color part asked for frames at rest at {width}");
		let mut breaches = [rules::inside_the_window(&card, viewport), rules::not_covered(&card), rules::no_text_cut_off(&card), rules::hollow_boxes(&card)].concat();
		breaches.extend(tab_order::check_dialog_reach(&mut cx, window, "reg:dialog:space-color"));
		assert!(breaches.is_empty(), "the color part at {width}:\n{}", breaches.join("\n"));
		if width == 1500. {
			let before = cx.update(|cx| cx.look().tokens.tint);
			click_and_settle(&mut cx, window, ctl("space-color", "color-pick-5"));
			let after = cx.update(|cx| cx.look().tokens.tint);
			assert_ne!(before, after, "a quick pick did not color the window");
			cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
			settle(&mut cx, window);
			assert!(!shows(&mut cx, window, reg("dialog:space-color")), "Escape did not close the color part");
		}
	}
}

/// Pictures to look at: Appearance with each background and the color part open, and a space's
/// page on a picture, on a plain color and on the fog at the least darkness, at 1440 by 900 and
/// 720 by 600.
#[test]
fn appearance_pictures() {
	let now = clock::now_ms();
	for (w, h) in [(1440., 900.), (720., 600.)] {
		let (mut cx, window, frame) = open_in(size(px(w), px(h)), move |_| views::with_data(now), Place::Settings);
		prepare_settings(&mut cx, window, &frame);
		for (name, background) in backgrounds() {
			show(&mut cx, window, &frame, &background, false);
			headless::save_picture(&mut cx, window, &format!("appearance-{name}-{w}x{h}"));
		}
		show(&mut cx, window, &frame, &Background::Picture(PICTURE.into()), true);
		headless::save_picture(&mut cx, window, &format!("appearance-picture-missing-{w}x{h}"));
		for (name, background) in [("picture", Background::Picture(PICTURE.into())), ("color", Background::Color(PLAIN))] {
			show(&mut cx, window, &frame, &background, false);
			cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, cx)));
			settle(&mut cx, window);
			headless::save_picture(&mut cx, window, &format!("space-{name}-{w}x{h}"));
			cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Settings, cx)));
			settle(&mut cx, window);
		}
		cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, cx)));
		let least = AppearanceSettingsRecord { darkness: gs_core::records::settings_look::DARKNESS_LEAST as f32, ..AppearanceSettingsRecord::default() };
		cx.update(|cx| frame.update(cx, |f, cx| f.apply_appearance(least, cx)));
		settle(&mut cx, window);
		headless::save_picture(&mut cx, window, &format!("space-fog-least-{w}x{h}"));
		click_and_settle(&mut cx, window, ctl("nav", "space-more-spc_prob"));
		click_and_settle(&mut cx, window, ctl("menu", "space-color"));
		headless::save_picture(&mut cx, window, &format!("space-color-part-{w}x{h}"));
	}
}

/// The backgrounds the floors are judged on, with the name each check reports.
fn judged_backdrops() -> Vec<(&'static str, Backdrop)> {
	use crate::look::ground::plain;

	// The fog in every color its strips can give it: the words' color is the open space's, so each
	// is judged on each.
	let mut all: Vec<(&'static str, Backdrop)> = judged_colors().into_iter().map(|color| ("fog", Backdrop::Fog(color))).collect();
	all.extend([
		("see-through", Backdrop::SeeThrough),
		("picture", Backdrop::Picture(sample_picture())),
		("plain white", Backdrop::Color(plain(0xffffff))),
		("plain green", Backdrop::Color(plain(0x00ff00))),
		("plain yellow", Backdrop::Color(plain(0xffee00))),
	]);
	all
}

/// The eight space colors and a spread of free ones.
fn judged_colors() -> Vec<gpui_kit::Hsla> {
	use crate::look::tint::{free_color, held_lightness, space_color};
	use gs_core::contracts::oklch::{Oklch, most_chroma};

	let mut colors: Vec<gpui_kit::Hsla> = (0..8).map(|index| space_color(Some(index))).collect();
	for hue in (0..360).step_by(30).map(f64::from) {
		for share in [0.2, 0.6, 1.] {
			colors.push(free_color(Oklch { lightness: held_lightness(), chroma: share * most_chroma(held_lightness(), hue), hue }));
		}
	}
	colors
}

/// The words, as the window gives them (quiet ones lifted where needed), that miss a floor at the
/// darkness `dark` on the page as seen, for every judged background and color. The strips' ends,
/// which a sample of hues misses, are judged too: the fog whose page is the lightest at `dark`, and
/// the darkest and the lightest space color.
///
/// On the fog, the marks drawn in the words' tiers (the on and off mark, a done step) keep the
/// marks' floor wherever they can. Where they cannot, which is the owner's call on their colors,
/// no pair measures under what the sweep's own fog looks measure for that mark, so the sweep's
/// list of faults holds every pair a learner can set. The quiet tier on the page is not judged as a
/// mark: the quiet words' floor in the same loop holds it at `WORDS_FLOOR` for every pair, where
/// `words_on` keeps it by lifting it or leaving it, so its spread at that floor is only rounding.
fn floor_misses(dark: f32) -> Vec<String> {
	use crate::look::derive_theme::contrast_ratio;
	use crate::look::ground::{Ground, panel};
	use crate::look::tint::{free_color, seen};

	use super::hover_contrast::{MARKS_FLOOR, PANEL_WORDS_FLOOR, WORDS_FLOOR};
	use super::looks::{self, Behind, fog_page_end, strongest};
	use super::looks_sweep::SAME_MEASURE;

	let rgb = |color: gpui_kit::Hsla| {
		let c = color.to_rgb();
		[f64::from(c.r), f64::from(c.g), f64::from(c.b)]
	};
	// The marks of the space colored `color` on `page`, by tier and surface, and how each measures.
	let marks = |color, page| {
		let words = crate::look::quiet::words_on(color, page);
		let ratio = |ink, under| contrast_ratio(rgb(seen(ink, under)), rgb(under));
		let on_panel = panel(page);
		[
			("full", ratio(words.one, page)),
			("faint", ratio(words.four, page)),
			("full on a panel", ratio(words.one, on_panel)),
			("quiet on a panel", ratio(words.two, on_panel)),
			("faint on a panel", ratio(words.four, on_panel)),
		]
	};
	// Each mark's least on the fog looks the sweep checks, as the model works them out.
	let mut swept_least = [f64::INFINITY; 5];
	for look in looks::all() {
		if let Behind::Fog(fog) = look.behind {
			let page = Ground::of(&Backdrop::fog(fog), look.darkness).page();
			for (least, (_, ratio)) in swept_least.iter_mut().zip(marks(look.space_color(), page)) {
				*least = least.min(ratio);
			}
		}
	}
	let mut colors = judged_colors();
	colors.extend([true, false].map(|lightest| free_color(strongest(lightest))));
	let mut backdrops = judged_backdrops();
	backdrops.push(("the lightest fog", Backdrop::fog(fog_page_end(true, dark))));
	let mut misses = Vec::new();
	for (name, backdrop) in &backdrops {
		let ground = Ground::of(backdrop, dark);
		for color in &colors {
			let page = ground.page();
			let words = crate::look::quiet::words_on(*color, page);
			for (tier, ink, floor, under) in [("full", words.one, WORDS_FLOOR, page), ("quiet", words.two, WORDS_FLOOR, page), ("full on a panel", words.one, PANEL_WORDS_FLOOR, panel(page))] {
				let ratio = contrast_ratio(rgb(seen(ink, under)), rgb(under));
				if ratio < floor {
					misses.push(format!("{name} at dark {dark}, color {:?}: {tier} words {ratio:.2} under {floor}", color.to_rgb()));
				}
			}
			if matches!(backdrop, Backdrop::Fog(_)) {
				for ((tier, ratio), least) in marks(*color, page).into_iter().zip(swept_least) {
					if ratio < MARKS_FLOOR && ratio < least - SAME_MEASURE {
						misses.push(format!("{name} at dark {dark}, color {:?}: {tier} mark {ratio:.2} under {MARKS_FLOOR} and under the sweep's fog looks' {least:.2}", color.to_rgb()));
					}
				}
			}
			// Quiet words stay quieter than full words, however far they are lifted.
			let ratio = |ink| contrast_ratio(rgb(seen(ink, page)), rgb(page));
			for (tier, quiet) in [("quiet", words.two), ("quietest", words.three)] {
				if ratio(quiet) > ratio(words.one) {
					misses.push(format!("{name} at dark {dark}, color {:?}: {tier} words {:.3} over full words {:.3}", color.to_rgb(), ratio(quiet), ratio(words.one)));
				}
			}
		}
	}
	misses
}

/// Full and quiet words keep their floors at every stop of the darkness slider, and the
/// slider's least is the lowest whole percent where full words do: one percent less breaks one.
#[test]
fn words_hold_their_floors_from_the_least_darkness_up() {
	use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_MAX};

	let percent = |share: f64| (share * 100.).round() as usize;
	for stop in percent(DARKNESS_LEAST)..=percent(DARKNESS_MAX) {
		let misses = floor_misses(stop as f32 / 100.);
		assert!(misses.is_empty(), "{} misses at {stop}%:\n{}", misses.len(), misses.join("\n"));
	}
	let below = floor_misses((percent(DARKNESS_LEAST) - 1) as f32 / 100.);
	assert!(below.iter().any(|miss| miss.contains(": full words")), "the least darkness could be lower");
}

/// An error notice's words, through the floor guard a menu's danger row takes, keep the panel's
/// floor on the notice's glass over the fog's lightest gray in every judged color and over
/// see-through's, under the least and the start darkness, for every space color and a fine sweep of
/// free hues.
#[test]
fn an_error_notices_words_keep_the_panels_floor_on_every_fog_and_darkness() {
	use crate::kit::notice::words_color;
	use crate::look::derive_theme::contrast_ratio;
	use crate::look::ground::Ground;
	use crate::look::tint::{free_color, held_lightness, seen, space_color};
	use gs_core::contracts::oklch::Oklch;
	use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_START};

	use super::hover_contrast::PANEL_WORDS_FLOOR;

	let rgb = |color: gpui_kit::Hsla| {
		let c = color.to_rgb();
		[f64::from(c.r), f64::from(c.g), f64::from(c.b)]
	};
	let mut colors: Vec<gpui_kit::Hsla> = (0..8).map(|index| space_color(Some(index))).collect();
	for hue in (0..360).step_by(3) {
		for chroma in [0.1, 0.2, 0.37] {
			colors.push(free_color(Oklch { lightness: held_lightness(), chroma, hue: f64::from(hue) }));
		}
	}
	let mut tokens = crate::look::quiet::tokens();
	let mut misses = Vec::new();
	for dark in [DARKNESS_LEAST, DARKNESS_START] {
		for (name, backdrop) in judged_colors().into_iter().map(|fog| ("fog", Backdrop::Fog(fog))).chain([("see-through", Backdrop::SeeThrough)]) {
			tokens.ground = Ground::of(&backdrop, dark as f32);
			for color in &colors {
				tokens.follow_tint(*color);
				let under = seen(tokens.notice.fill, tokens.page());
				let ratio = contrast_ratio(rgb(seen(words_color(true, &tokens), under)), rgb(under));
				if ratio < PANEL_WORDS_FLOOR {
					misses.push(format!("{name} at dark {dark}, color {:?}: {ratio:.2}", color.to_rgb()));
				}
			}
		}
	}
	assert!(misses.is_empty(), "an error notice's words miss the panel's floor {} times:\n{}", misses.len(), misses.join("\n"));
}

/// The overdue card's empty check box keeps the marks' floor, 3 to 1, with its ring on the card's
/// glass, at rest and with its row under the pointer, over the fog's lightest gray in every judged
/// color and over see-through's, under the least and the start darkness, for every space color and
/// a fine sweep of free hues.
#[test]
fn the_overdue_cards_empty_check_box_keeps_the_marks_floor_on_every_fog_and_darkness() {
	use crate::kit::marks::empty_box_ring;
	use crate::look::derive_theme::contrast_ratio;
	use crate::look::ground::Ground;
	use crate::look::tint::{free_color, held_lightness, seen, space_color};
	use gs_core::contracts::oklch::Oklch;
	use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_START};

	use super::hover_contrast::MARKS_FLOOR;

	let rgb = |color: gpui_kit::Hsla| {
		let c = color.to_rgb();
		[f64::from(c.r), f64::from(c.g), f64::from(c.b)]
	};
	let mut colors: Vec<gpui_kit::Hsla> = (0..8).map(|index| space_color(Some(index))).collect();
	for hue in (0..360).step_by(3) {
		for chroma in [0.1, 0.2, 0.37] {
			colors.push(free_color(Oklch { lightness: held_lightness(), chroma, hue: f64::from(hue) }));
		}
	}
	let mut tokens = crate::look::quiet::tokens();
	let (mut least, mut misses) = (f64::MAX, Vec::new());
	for dark in [DARKNESS_LEAST, DARKNESS_START] {
		for (name, backdrop) in judged_colors().into_iter().map(|fog| ("fog", Backdrop::Fog(fog))).chain([("see-through", Backdrop::SeeThrough)]) {
			tokens.ground = Ground::of(&backdrop, dark as f32);
			for color in &colors {
				tokens.follow_tint(*color);
				let glass = seen(tokens.menu.fill, tokens.page());
				for (state, under) in [("at rest", glass), ("under the pointer", seen(tokens.menu.row_hover, glass))] {
					let ratio = contrast_ratio(rgb(seen(empty_box_ring(&tokens), under)), rgb(under));
					least = least.min(ratio);
					if ratio < MARKS_FLOOR {
						misses.push(format!("{name} at dark {dark}, color {:?}, {state}: {ratio:.2}", color.to_rgb()));
					}
				}
			}
		}
	}
	assert!(misses.is_empty(), "the overdue card's empty check box misses the marks' floor {} times (least {least:.2}):\n{}", misses.len(), misses.join("\n"));
}

/// From the start darkness up, the quiet words are not lifted: every tier is exactly `words`.
#[test]
fn from_the_start_darkness_up_the_words_are_unchanged() {
	use crate::look::ground::Ground;
	use crate::look::quiet::{words, words_on};
	use gs_core::records::settings_look::{DARKNESS_MAX, DARKNESS_START};

	let tiers = |t: crate::look::tokens::TextTiers| [t.one, t.body, t.two, t.three, t.four, t.max, t.on_main, t.on_space];
	for stop in (DARKNESS_START * 100.).round() as usize..=(DARKNESS_MAX * 100.).round() as usize {
		for (name, backdrop) in &judged_backdrops() {
			let ground = Ground::of(backdrop, stop as f32 / 100.);
			for color in judged_colors() {
				assert_eq!(tiers(words_on(color, ground.page())), tiers(words(color)), "{name} at {stop}%, color {:?}", color.to_rgb());
			}
		}
	}
}

/// A quick click on a strip, pressed and let go before the next frame, picks the color there and
/// ends the drag: moving the pointer afterwards with no button held moves nothing.
#[test]
fn a_quick_click_on_a_strip_picks_and_ends_the_drag() {
	use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point};

	let now = clock::now_ms();
	let place = Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
	let (mut cx, window, _frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), place);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "space-more-spc_prob"));
	click_and_settle(&mut cx, window, ctl("menu", "space-color"));
	let strip = cx.update_window(window, |_, window, _| window.find(ctl("space-color", "color-hue")).bounds()).unwrap();
	let before = cx.update(|cx| cx.look().tokens.tint);
	let at = point(strip.left() + strip.size.width * 0.2, strip.center().y);
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	let picked = cx.update(|cx| cx.look().tokens.tint);
	assert_ne!(before, picked, "the click did not pick a color");
	let away = point(strip.right() - px(4.), strip.center().y);
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: away, ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(picked, cx.update(|cx| cx.look().tokens.tint), "the strip kept dragging with no button held");
}

/// On See-through with no darkness, a dialog and a menu that open over the page's words draw an
/// even plate inside, so no word of the page shows through them: a blank band of each stays even.
#[test]
fn a_dialog_and_a_menu_cover_the_page_on_see_through() {
	let now = clock::now_ms();
	let place = Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), place);
	cx.update(|cx| frame.update(cx, |f, cx| f.apply_appearance(AppearanceSettingsRecord { darkness: 0., ..AppearanceSettingsRecord::default() }.showing(Background::SeeThrough), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "space-more-spc_prob"));
	// Each band, as shares of the part's width and height, holds none of the part's own words.
	for (what, region, (x0, x1, y0, y1)) in [("menu", "reg:menu:space-more:spc_prob", (0.75, 0.95, 0.05, 0.95)), ("dialog", "reg:dialog:space-color", (0.35, 0.8, 0.1, 0.27))] {
		if what == "dialog" {
			click_and_settle(&mut cx, window, ctl("menu", "space-color"));
		}
		let card = cx.update_window(window, |_, window, _| window.find(gpui_kit::ElementId::Name(region.into())).bounds()).unwrap();
		let picture = headless::picture(&mut cx, window, &format!("see-through-{what}-over-words"));
		let light = |x: f32, y: f32| {
			let pixel = super::sample_pixel(&picture, card.left() + card.size.width * x, card.top() + card.size.height * y).0;
			(u16::from(pixel[0]) + u16::from(pixel[1]) + u16::from(pixel[2])) / 3
		};
		let steps = 60;
		let samples: Vec<u16> = (0..steps).flat_map(|i| (0..steps).map(move |j| (i, j))).map(|(i, j)| light(x0 + (x1 - x0) * i as f32 / steps as f32, y0 + (y1 - y0) * j as f32 / steps as f32)).collect();
		// The panel's own light at its top spreads a band by up to about 25; words showing through
		// spread it by 45 and more.
		let spread = samples.iter().max().unwrap() - samples.iter().min().unwrap();
		assert!(spread < 32, "page words show through the {what} on See-through: its blank band spreads by {spread}");
	}
}

/// A picture that cannot be read is read once: later changes of the look (each step of a darkness
/// drag, a text size change) draw the fog without going to the disk again.
#[test]
fn a_missing_picture_is_read_once() {
	let (_scratch, _app, mut cx, window, frame) = with_services();
	let missing = AppearanceSettingsRecord::default().showing(Background::Picture(PICTURE.into()));
	cx.update(|cx| frame.update(cx, |f, cx| f.apply_appearance(missing.clone(), cx)));
	settle_until(&mut cx, window, |cx| cx.update(|cx| frame.read(cx).picture_problem().is_some()));
	assert!(cx.update(|cx| frame.read(cx).picture_problem().is_some()), "the missing picture was never reported");
	for dark in [0.3, 0.4, 0.5] {
		cx.update(|cx| frame.update(cx, |f, cx| f.apply_appearance(AppearanceSettingsRecord { darkness: dark, ..missing.clone() }, cx)));
		assert!(!cx.update(|cx| frame.read(cx).reading_picture()), "the missing picture was read again at darkness {dark}");
	}
}

/// A darkness drag whose release is lost (let go outside the window) picks the stop it shows
/// when the pointer next moves with no button held, as the color strips do.
#[test]
fn a_darkness_drag_that_loses_its_release_picks_its_stop() {
	use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput, point};

	use crate::records::Read;

	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	show(&mut cx, window, &frame, &Background::Fog(FOG_COLOR_START), false);
	let track = cx.update_window(window, |_, window, _| window.find(reg("settings:darkness-slider")).bounds()).unwrap();
	let along = |share: f32| point(track.left() + track.size.width * share, track.center().y);
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: along(0.2), click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: along(0.8), pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	let shown = cx.update(|cx| page.read(cx).look.dark_draft).expect("the drag shows a darkness");
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: along(0.9), ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	let (draft, saved) = cx.update(|cx| {
		let page = page.read(cx);
		(page.look.dark_draft, match &page.record {
			Read::Ready(snap) => Some(snap.appearance.darkness),
			_ => None,
		})
	});
	assert_eq!((draft, saved), (None, Some(shown)), "the drag ended without picking the {shown} it showed");
}

/// A drag goes on when the pointer leaves the control: the darkness slider and a color strip
/// both follow a pointer far under them, and pick where it is let go.
#[test]
fn a_drag_follows_the_pointer_off_the_control() {
	use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point};

	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	show(&mut cx, window, &frame, &Background::Color(PLAIN), false);
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	let drafts = |cx: &mut HeadlessAppContext| cx.update(|cx| (page.read(cx).look.dark_draft, page.read(cx).look.color_draft));
	for (what, id) in [("the darkness slider", reg("settings:darkness-slider")), ("the Hue strip", ctl(PAGE, "plain-hue"))] {
		let track = cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
		let on = point(track.left() + track.size.width * 0.3, track.center().y);
		let off = |share: f32| point(track.left() + track.size.width * share, track.bottom() + px(160.));
		cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: on, click_count: 1, ..Default::default() }), cx)).unwrap();
		settle(&mut cx, window);
		let mut seen = Vec::new();
		for share in [0.6, 0.9] {
			cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: off(share), pressed_button: Some(MouseButton::Left), ..Default::default() }), cx)).unwrap();
			settle(&mut cx, window);
			seen.push(drafts(&mut cx));
		}
		assert!(seen[0] != (None, None) && seen[0] != seen[1], "{what} did not follow the pointer under it: {seen:?}");
		cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: off(0.9), click_count: 1, ..Default::default() }), cx)).unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: off(0.1), ..Default::default() }), cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(drafts(&mut cx), (None, None), "{what} kept dragging after the button was let go");
	}
}

/// Text size resizes the whole app, so a drag only moves the knob and its number: the app takes
/// the size when the knob is let go.
#[test]
fn text_size_takes_the_app_when_the_knob_is_let_go() {
	use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point};

	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(1400.)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	show(&mut cx, window, &frame, &Background::Fog(FOG_COLOR_START), false);
	let size_now = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).view_state().text_size);
	let before = size_now(&mut cx);
	let track = cx.update_window(window, |_, window, _| window.find(reg("settings:text-size-slider")).bounds()).unwrap();
	let along = |share: f32| point(track.left() + track.size.width * share, track.center().y);
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: along(0.5), click_count: 1, ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: along(0.9), pressed_button: Some(MouseButton::Left), ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	assert_eq!(size_now(&mut cx), before, "the app was resized in the middle of the drag");
	assert!(cx.update(|cx| page.read(cx).size_draft).is_some(), "the knob did not follow the pointer");
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: along(0.9), click_count: 1, ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	assert!(size_now(&mut cx) > before, "the app did not take the size when the knob was let go");
}

/// Settings left with Esc in the middle of a drag drops the drag: the window shows the saved look
/// again, and letting go afterwards changes nothing.
#[test]
fn leaving_settings_in_the_middle_of_a_drag_drops_it() {
	use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point};

	use super::screens_moves::go;

	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(1400.)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	let drafts = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| {
			let page = page.read(cx);
			(page.size_draft, page.look.dark_draft, page.look.color_draft)
		})
	};
	let drawn = |cx: &mut HeadlessAppContext| cx.update(|cx| (cx.look().tokens.ground, cx.look().backdrop.clone()));
	let saved = |cx: &mut HeadlessAppContext| cx.update(|cx| (page.read(cx).record.ready().map(|snap| snap.appearance.clone()), frame.read(cx).view_state().text_size));
	for (what, id, follows) in [("darkness", reg("settings:darkness-slider"), true), ("the fog's hue", ctl(PAGE, "fog-hue"), true), ("text size", reg("settings:text-size-slider"), false)] {
		go(&mut cx, window, &frame, Place::Settings);
		show(&mut cx, window, &frame, &Background::Fog(FOG_COLOR_START), false);
		let ((ground, backdrop), kept) = (drawn(&mut cx), saved(&mut cx));
		let track = cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
		let along = |share: f32| point(track.left() + track.size.width * share, track.center().y);
		let drag_to = |share: f32| PlatformInput::MouseMove(MouseMoveEvent { position: along(share), pressed_button: Some(MouseButton::Left), ..Default::default() });
		cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: along(0.2), click_count: 1, ..Default::default() }), cx)).unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.dispatch_event(drag_to(0.8), cx)).unwrap();
		settle(&mut cx, window);
		assert_ne!(drafts(&mut cx), (None, None, None), "{what}: the drag did not start");
		assert_eq!(drawn(&mut cx).0 != ground, follows, "{what}: whether the window follows the drag");

		cx.update_window(window, |_, window, cx| {
			window.press("escape", cx);
			// The pointer can move once more before the next frame takes the control away.
			window.dispatch_event(drag_to(0.6), cx);
		})
		.unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: along(0.6), click_count: 1, ..Default::default() }), cx)).unwrap();
		settle(&mut cx, window);
		assert_ne!(cx.update(|cx| frame.read(cx).place()), Place::Settings, "{what}: Esc did not leave Settings");
		assert_eq!(drafts(&mut cx), (None, None, None), "{what}: the drag outlived Settings");
		let (ground_after, backdrop_after) = drawn(&mut cx);
		assert!(ground_after == ground && backdrop_after.same(&backdrop), "{what}: the window kept the look of the drag: {ground_after:?} instead of {ground:?}");
		assert_eq!(saved(&mut cx), kept, "{what}: letting go after leaving saved the drag");
	}
}

/// The window on real services over a scratch data folder, kept until the `Scratch` goes.
pub(super) fn with_services() -> (crate::records::feed::tests::Scratch, Arc<gs_services::App>, HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	use gpui_kit::AppContext as _;

	let (scratch, app) = crate::records::feed::tests::scratch_app();
	let mut cx = headless::context();
	let (window, frame) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app.clone(), window, cx)));
	// The launch reads the saved look, which would take the place of one a test shows before it.
	settle_until(&mut cx, window, |cx| cx.update(|cx| frame.read(cx).booted));
	(scratch, app, cx, window, frame)
}

/// Settles the window until `done` holds on the services.
pub(super) fn settle_until(cx: &mut HeadlessAppContext, window: AnyWindowHandle, done: impl Fn(&mut HeadlessAppContext) -> bool) {
	// The work waited for runs on another thread, so this ends when it does. The count only stops a
	// hang, and is long enough for a Mac busy with other builds.
	for _ in 0..3000 {
		if done(cx) {
			return;
		}
		std::thread::sleep(std::time::Duration::from_millis(10));
		settle(cx, window);
	}
}

/// Settles the window until its list holds every space in `ids`. A count of the spaces would not do:
/// a window with no space open makes one itself, which may be listed before a test's own.
pub(super) fn settle_until_listed(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, ids: &[impl AsRef<str>]) {
	settle_until(cx, window, |cx| {
		cx.update(|cx| {
			let listed = frame.read(cx).feed().read(cx).data().spaces.ready();
			listed.is_some_and(|spaces| ids.iter().all(|id| spaces.iter().any(|space| *space.id == *id.as_ref())))
		})
	});
}

/// Two plain colors and then a darkness, picked faster than the first save lands: the file ends
/// with the second color and the darkness, each field's newest value.
#[test]
fn quick_picks_of_different_fields_are_all_saved() {
	use gs_core::contracts::oklch::oklch_of;

	let (_scratch, app, mut cx, window, frame) = with_services();
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.pick_color(Background::Color, oklch_of(0x101820), cx);
			page.pick_color(Background::Color, oklch_of(PLAIN), cx);
			page.pick_darkness(40, cx);
		})
	});
	let saved = || app.stores.settings.read_settings().ok().flatten().map(|s| gs_json::stringify(&s["look"]));
	let want = format!(r##"{{"backdrop":{{"kind":"color","color":"#{PLAIN:06x}"}},"darkLayer":0.4}}"##);
	settle_until(&mut cx, window, |_| saved().as_deref() == Some(want.as_str()));
	assert_eq!(saved().as_deref(), Some(want.as_str()));
}

/// The fog's color is saved, and kept when another background is picked after it.
#[test]
fn the_fogs_color_is_saved_and_kept_under_another_background() {
	use gs_core::contracts::oklch::{oklch_of, rgb_of};

	let (_scratch, app, mut cx, window, frame) = with_services();
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	let fog = rgb_of(oklch_of(0x4fae6b));
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.pick_color(Background::Fog, oklch_of(fog), cx);
			page.pick_color(Background::Color, oklch_of(PLAIN), cx);
		})
	});
	let saved = || crate::records::settings_page::read_settings_snapshot(&app).ok().map(|snap| (snap.appearance.background(), snap.appearance.fog));
	let want = Some((Background::Color(PLAIN), fog));
	settle_until(&mut cx, window, |_| saved() == want);
	assert_eq!(saved(), want);
}

/// Another space opening changes the words' color and leaves the window's background as it was.
#[test]
fn the_background_stays_when_another_space_opens() {
	let (_scratch, app, mut cx, window, frame) = with_services();
	let ids: Vec<String> = [("Calculus", 2), ("Spanish", 6)].map(|(name, color)| app.stores.spaces.create_space(&gs_json::json!({ "name": name, "color": color })).unwrap()["id"].as_str().unwrap().to_owned()).into();
	settle_until_listed(&mut cx, window, &frame, &ids);
	let seen = |cx: &mut HeadlessAppContext| cx.update(|cx| (cx.look().tokens.tint, cx.look().backdrop.clone(), cx.look().tokens.ground.page()));
	let at_rest = |id: &str, cx: &mut HeadlessAppContext| {
		cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Space { id: id.to_owned().into(), page: SpacePage::Progress }, cx)));
		settle_until(cx, window, |cx| {
			let before = seen(cx).0;
			std::thread::sleep(std::time::Duration::from_millis(50));
			settle(cx, window);
			seen(cx).0 == before
		});
		seen(cx)
	};
	let (first_words, first_backdrop, first_page) = at_rest(&ids[0], &mut cx);
	let (second_words, second_backdrop, second_page) = at_rest(&ids[1], &mut cx);
	assert_ne!(first_words, second_words, "the words take the open space's color");
	assert!(first_backdrop.same(&second_backdrop) && first_page == second_page, "the background changed with the space");
}

/// Three spaces' colors picked one after another, faster than the first save lands: all are saved,
/// though two wait at once.
#[test]
fn quick_picks_for_different_spaces_are_all_saved() {
	use crate::records::spaces::SpaceColorPick;

	let (_scratch, app, mut cx, window, frame) = with_services();
	let ids: Vec<String> = ["Calculus", "Spanish", "Physics"].map(|name| app.stores.spaces.create_space(&gs_json::json!({ "name": name })).unwrap()["id"].as_str().unwrap().to_owned()).into();
	settle_until_listed(&mut cx, window, &frame, &ids);
	cx.update_window(window, |_, window, cx| {
		frame.update(cx, |frame, cx| {
			for (id, quick) in ids.iter().zip([3, 5, 7]) {
				frame.open_space_color(id.clone().into(), window, cx);
				frame.pick_space_color(SpaceColorPick::Quick(quick), cx);
			}
		})
	})
	.unwrap();
	let colors = || ids.iter().map(|id| app.stores.spaces.get_space(id).and_then(|s| s["color"].as_i64())).collect::<Vec<_>>();
	settle_until(&mut cx, window, |_| colors() == [Some(4), Some(6), Some(8)]);
	assert_eq!(colors(), [Some(4), Some(6), Some(8)], "stored colors are 1 to 8");
}

/// Whether the page and the window show what the file holds, and the file's background and darkness.
fn shown_and_saved(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, app: &Arc<gs_services::App>) -> (bool, bool, Background, f32) {
	use crate::look::ground::plain;
	use crate::records::Read;

	let file = crate::records::settings_page::read_settings_snapshot(app).unwrap().appearance;
	cx.update(|cx| {
		let page = match &frame.read(cx).settings().read(cx).record {
			Read::Ready(snap) => snap.appearance.background() == file.background() && snap.appearance.darkness == file.darkness,
			_ => false,
		};
		let drawn = match file.background() {
			Background::Color(rgb) => Backdrop::Color(plain(rgb)),
			_ => Backdrop::fog_start(),
		};
		let window = cx.look().backdrop.same(&drawn) && cx.look().tokens.ground.darkness == file.darkness;
		(page, window, file.background(), file.darkness)
	})
}

/// The window on real services with Settings open and read.
fn settings_with_services() -> (crate::records::feed::tests::Scratch, Arc<gs_services::App>, HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (scratch, app, mut cx, window, frame) = with_services();
	cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Settings, cx)));
	settle_until(&mut cx, window, |cx| cx.update(|cx| frame.read(cx).settings().read(cx).record.ready().is_some()));
	(scratch, app, cx, window, frame)
}

/// A refused field followed by a good one: once the line settles, the page and the window show
/// what the file holds.
#[test]
fn a_refused_look_save_is_put_right_after_a_later_one_lands() {
	let (_scratch, app, mut cx, window, frame) = settings_with_services();
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			// Under the least, so the services refuse it.
			page.pick_darkness(2, cx);
			page.pick_color(Background::Color, gs_core::contracts::oklch::oklch_of(PLAIN), cx);
		})
	});
	let agree = |cx: &mut HeadlessAppContext| {
		let (page, window, background, _) = shown_and_saved(cx, &frame, &app);
		page && window && background == Background::Color(PLAIN)
	};
	settle_until(&mut cx, window, agree);
	assert!(agree(&mut cx), "page shown, window shown, file: {:?}", shown_and_saved(&mut cx, &frame, &app));
	assert!(cx.update(|cx| page.read(cx).error.is_some()), "the refusal is still shown");
}

/// A read of all the settings that overlaps a pick of the look, as a space changing starts one,
/// does not put the older look back on the page, whether it began just before the pick or just
/// after, before the pick's save reached the file.
#[test]
fn a_settings_read_that_overlaps_a_pick_keeps_the_pick() {
	for read_first in [true, false] {
		let (_scratch, app, mut cx, window, frame) = settings_with_services();
		let page = cx.update(|cx| frame.read(cx).settings().clone());
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				if read_first {
					page.reload(cx);
				}
				page.pick_color(Background::Color, gs_core::contracts::oklch::oklch_of(PLAIN), cx);
				if !read_first {
					page.reload(cx);
				}
			})
		});
		let agree = |cx: &mut HeadlessAppContext| {
			let (page, window, background, _) = shown_and_saved(cx, &frame, &app);
			page && window && background == Background::Color(PLAIN)
		};
		settle_until(&mut cx, window, agree);
		assert!(agree(&mut cx), "read first {read_first}: page shown, window shown, file: {:?}", shown_and_saved(&mut cx, &frame, &app));
	}
}

/// A pick made right after a refusal, while the saved look is being read back, is not undone.
#[test]
fn a_pick_during_a_read_back_is_kept() {
	let (_scratch, app, mut cx, window, frame) = settings_with_services();
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.pick_darkness(2, cx)));
	settle_until(&mut cx, window, |cx| cx.update(|cx| page.read(cx).error.is_some()));
	cx.update(|cx| page.update(cx, |page, cx| page.pick_darkness(40, cx)));
	let agree = |cx: &mut HeadlessAppContext| {
		let (page, window, _, dark) = shown_and_saved(cx, &frame, &app);
		page && window && (dark - 0.4).abs() < 1e-6
	};
	settle_until(&mut cx, window, agree);
	for _ in 0..20 {
		std::thread::sleep(std::time::Duration::from_millis(5));
		settle(&mut cx, window);
	}
	assert!(agree(&mut cx), "page shown, window shown, file: {:?}", shown_and_saved(&mut cx, &frame, &app));
}

/// A background picked while a chosen picture is still being prepared stays when the picture lands,
/// which is then only kept, also when the pick was the background already lit. Another darkness
/// picks no background, and the picture's tile asks for the picture again.
#[test]
fn a_background_picked_while_a_picture_is_prepared_stays() {
	use gs_core::contracts::oklch::oklch_of;

	use crate::records::settings_page::BackgroundKind::{self, Color, Fog, Picture};

	enum Meanwhile {
		Tiles(&'static [BackgroundKind]),
		Strip,
		Darkness,
	}
	for (meanwhile, want) in [
		(Meanwhile::Tiles(&[Color]), Color),
		(Meanwhile::Tiles(&[Fog]), Fog),
		(Meanwhile::Tiles(&[Color, Picture]), Picture),
		(Meanwhile::Strip, Color),
		(Meanwhile::Darkness, Picture),
	] {
		let (_scratch, app, mut cx, window, frame) = settings_with_services();
		let page = cx.update(|cx| frame.read(cx).settings().clone());
		let file = app.paths.tmp.join("mine.png");
		RgbaImage::from_pixel(40, 30, image::Rgba([40, 20, 30, 255])).save(&file).unwrap();
		cx.update_window(window, |_, window, cx| {
			page.update(cx, |page, cx| {
				// Nothing lands before this update ends, so each pick is made while the picture waits.
				page.use_picture(file, cx);
				match meanwhile {
					Meanwhile::Tiles(kinds) => kinds.iter().for_each(|kind| page.pick_background(*kind, window, cx)),
					Meanwhile::Strip => page.pick_color(Background::Color, oklch_of(PLAIN), cx),
					Meanwhile::Darkness => page.pick_darkness(40, cx),
				}
			})
		})
		.unwrap();
		settle_until(&mut cx, window, |cx| cx.update(|cx| !page.read(cx).look.mark().1));
		let saved = crate::records::settings_page::read_settings_snapshot(&app).unwrap().appearance;
		assert_eq!(saved.kind, want, "the saved background");
		assert!(saved.picture.is_some(), "the new picture is not kept under {want:?}");
		let shown = cx.update(|cx| page.read(cx).record.ready().map(|snap| (snap.appearance.kind, snap.appearance.picture.clone())));
		assert_eq!(shown, Some((want, saved.picture)), "the page shows what is saved");
	}
}

/// The notes folder's picker and the picture's leave the window free, so both can be open at once,
/// and each answer is used whichever picker was opened last.
#[test]
fn the_notes_folder_and_the_picture_can_be_picked_at_once() {
	use crate::kit::files_in::tests::answer_picker;

	for picture_last in [true, false] {
		let (_scratch, app, mut cx, window, frame) = settings_with_services();
		let page = cx.update(|cx| frame.read(cx).settings().clone());
		let (notes, file) = (app.paths.tmp.join("notes"), app.paths.tmp.join("mine.png"));
		std::fs::create_dir_all(&notes).unwrap();
		RgbaImage::from_pixel(40, 30, image::Rgba([40, 20, 30, 255])).save(&file).unwrap();
		for picture in [!picture_last, picture_last] {
			cx.update_window(window, |_, window, cx| {
				page.update(cx, |page, cx| if picture { page.choose_picture(window, cx) } else { page.pick_vault_folder(window, cx) })
			})
			.unwrap();
			settle(&mut cx, window);
		}
		cx.update(|cx| {
			answer_picker("Pick a notes folder", Ok(Some(vec![notes.clone()])), cx);
			answer_picker("Use as background", Ok(Some(vec![file])), cx);
		});
		let saved = || {
			let snap = crate::records::settings_page::read_settings_snapshot(&app).unwrap();
			(snap.vault.and_then(|vault| vault.folder).map(|folder| folder.path), snap.appearance.picture.is_some())
		};
		let want = (Some(notes.to_string_lossy().into_owned()), true);
		settle_until(&mut cx, window, |cx| saved() == want && cx.update(|cx| !page.read(cx).look.mark().1 && !page.read(cx).vault_busy));
		assert_eq!(saved(), want, "picture picker opened last: {picture_last}");
	}
}

/// A refused color for one space, coming back while another space's color part is open, shows as
/// a notice that names the space, never as an error in the other space's part.
#[test]
fn a_refused_space_color_names_its_space() {
	use crate::records::spaces::SpaceColorPick;

	let (_scratch, app, mut cx, window, frame) = with_services();
	let ids: Vec<String> = ["Calculus", "Spanish"].map(|name| app.stores.spaces.create_space(&gs_json::json!({ "name": name })).unwrap()["id"].as_str().unwrap().to_owned()).into();
	settle_until_listed(&mut cx, window, &frame, &ids);
	// Gone from the services, so its save is refused, while the window still lists it.
	app.stores.spaces.delete_space(&ids[0]).unwrap();
	cx.update_window(window, |_, window, cx| {
		frame.update(cx, |frame, cx| {
			frame.open_space_color(ids[0].clone().into(), window, cx);
			frame.pick_space_color(SpaceColorPick::Quick(3), cx);
			frame.open_space_color(ids[1].clone().into(), window, cx);
		})
	})
	.unwrap();
	let errors = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).space_color_errors());
	settle_until(&mut cx, window, |cx| !errors(cx).0.is_empty() || errors(cx).1.is_some());
	let (notices, in_part) = errors(&mut cx);
	assert_eq!(in_part, None, "Spanish's part shows Calculus's error");
	assert!(notices.iter().any(|words| words.contains("Calculus")), "no notice names Calculus: {notices:?}");
}

/// Color opened from the menu of a space tab that is not open: the window previews the color as
/// the strip is dragged, saves it to that space, and goes back to the open space's color when the
/// part closes.
#[test]
fn color_for_an_unopened_space_previews_and_saves_to_that_space() {
	use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point};

	let (_scratch, app, mut cx, window, frame) = with_services();
	let ids: Vec<String> = ["Calculus", "Spanish"].map(|name| app.stores.spaces.create_space(&gs_json::json!({ "name": name })).unwrap()["id"].as_str().unwrap().to_owned()).into();
	settle_until_listed(&mut cx, window, &frame, &ids);
	cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Space { id: ids[0].clone().into(), page: SpacePage::Progress }, cx)));
	let tint = |cx: &mut HeadlessAppContext| cx.update(|cx| cx.look().tokens.tint);
	let calm = |cx: &mut HeadlessAppContext| {
		let before = tint(cx);
		std::thread::sleep(std::time::Duration::from_millis(50));
		settle(cx, window);
		tint(cx) == before
	};
	settle_until(&mut cx, window, calm);
	let own = tint(&mut cx);
	cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_space_color(ids[1].clone().into(), window, cx))).unwrap();
	settle(&mut cx, window);
	let strip = cx.update_window(window, |_, window, _| window.find(ctl("space-color", "color-hue")).bounds()).unwrap();
	let along = |share: f32| point(strip.left() + strip.size.width * share, strip.center().y);
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: along(0.6), click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: along(0.8), pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	let dragged = tint(&mut cx);
	assert_ne!(dragged, own, "the window shows nothing while Spanish's strip is dragged");
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: along(0.8), click_count: 1, ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	let saved = |id: &str| app.stores.spaces.get_space(id).map(|space| space["tint"].is_null());
	settle_until(&mut cx, window, |_| saved(&ids[1]) == Some(false));
	assert_eq!((saved(&ids[0]), saved(&ids[1])), (Some(true), Some(false)), "the color was saved to Spanish alone");
	click_and_settle(&mut cx, window, ctl("space-color", "close"));
	settle_until(&mut cx, window, |cx| tint(cx) == own);
	assert_eq!(tint(&mut cx), own, "the window did not go back to Calculus's color");
}
