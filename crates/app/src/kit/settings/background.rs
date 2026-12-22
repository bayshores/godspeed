//! Settings, Appearance, Background: the four backgrounds as glass tiles, each holding a small
//! picture of its background with its name under it and the lit glass on the one picked; what the
//! picked one needs under them (the picture's keys, or the plain color's strips); and the
//! darkness slider.

use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Role as A11yRole, SharedString, Toggled, Window, div, px};
use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_MAX, DARKNESS_START};

use super::appearance::slider_row;
use super::{PAGE, settings_group};
use crate::frame::Frame;
use crate::kit::backdrop;
use crate::kit::color_part::{ColorPartSpec, STRIP_REACH, color_part};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::slider::{self, DiscreteSliderSpec, Ticks};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, glass};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::ground::{Backdrop, plain, plain_pick};
use crate::look::tint::{free_color, held_lightness};
use gs_core::contracts::oklch::{Oklch, oklch_of, rgb_of};
use crate::motion::glide::glide;
use crate::pages::settings::{SettingsPage, plain_start};
use crate::records::settings_page::{AppearanceSettingsRecord, Background, BackgroundKind};

/// The least a tile is wide: two side by side fill the 340 wide controls column inside its card,
/// and all four share a wider card's one row.
const TILE_MIN_W: f32 = 120.;
/// A tile's picture, and the room around it and between it and the tile's name.
const PICTURE_H: f32 = 56.;
const TILE_ROOM: f32 = 8.;
/// The least a tile is high: its picture, its name on one line and the room around them.
const TILE_MIN_H: f32 = 96.;
/// The darkness slider's stops, one for each whole percent from its least to its most, and the one
/// its start sits on.
pub(crate) const DARK_STOPS: usize = percent(DARKNESS_MAX) - percent(DARKNESS_LEAST) + 1;
pub(crate) const DARK_START_STOP: usize = percent(DARKNESS_START) - percent(DARKNESS_LEAST);
/// The darkness slider marks its start.
const DARK_MARKS: [usize; 1] = [DARK_START_STOP];

/// A share of 0 to 1 as a whole percent.
const fn percent(share: f64) -> usize {
	(share * 100. + 0.5) as usize
}

/// The kinds this computer can draw: only the Mac blurs the desktop behind a window.
fn kinds() -> impl Iterator<Item = BackgroundKind> {
	BackgroundKind::ALL.into_iter().filter(|kind| cfg!(target_os = "macos") || *kind != BackgroundKind::SeeThrough)
}

fn slug(kind: BackgroundKind) -> &'static str {
	match kind {
		BackgroundKind::Fog => "bg-fog",
		BackgroundKind::SeeThrough => "bg-see-through",
		BackgroundKind::Picture => "bg-picture",
		BackgroundKind::Color => "bg-color",
	}
}

pub(crate) fn background_card(page: &Entity<SettingsPage>, frame: &Entity<Frame>, appearance: &AppearanceSettingsRecord, window: &mut Window, cx: &mut App) -> AnyElement {
	let picked = appearance.kind;
	let (choosing, refused, dark_draft, color_draft) = {
		let look = &page.read(cx).look;
		(look.choosing, look.picture_error.clone(), look.dark_draft, look.color_draft)
	};
	// The picture the learner keeps, shown on its tile whichever background is picked.
	let kept = frame.read(cx).kept_picture();
	// A strip being dragged belongs to the background picked.
	let draft = |kind: BackgroundKind| color_draft.filter(|_| kind == picked);
	let tiles: Vec<AnyElement> = kinds()
		.map(|kind| {
			let shown = match kind {
				BackgroundKind::Fog => Some(draft(kind).map_or_else(|| Backdrop::fog(appearance.fog), |pick| Backdrop::Fog(free_color(pick)))),
				BackgroundKind::SeeThrough => Some(Backdrop::SeeThrough),
				BackgroundKind::Picture => kept.clone().map(Backdrop::Picture),
				// With no color kept, the tile shows the one a click on it starts from.
				BackgroundKind::Color => {
					let rgb = draft(kind).map_or_else(|| appearance.color.unwrap_or_else(plain_start), rgb_of);
					Some(Backdrop::Color(plain(rgb)))
				}
			};
			let p = page.clone();
			tile(kind, shown, kind == picked, cx).pending(kind == BackgroundKind::Picture && choosing).on_click(move |_, window, cx| p.update(cx, |p, cx| p.pick_background(kind, window, cx))).into_any_element()
		})
		.collect();
	let row = h_flex().w_full().flex_wrap().gap(px(6.)).children(tiles);
	let tokens = &cx.look().tokens;
	let refused = refused.map(|why| Words::new(why, Role::Ui, tokens.error_ink()).named(PAGE, "bg-refused").wraps().into_any_element());
	let detail = match picked {
		BackgroundKind::Picture if appearance.picture.is_some() => Some(picture_keys(page, frame.read(cx).picture_problem(), choosing, cx)),
		BackgroundKind::Fog => Some(strips(page, "fog", color_draft.unwrap_or_else(|| fog_pick(appearance.fog)), Background::Fog, window, cx)),
		BackgroundKind::Color => appearance.color.map(|rgb| strips(page, "plain", color_draft.unwrap_or_else(|| plain_pick(rgb)), Background::Color, window, cx)),
		_ => None,
	};
	// The plain color's last strip is pressed a little below its own room. The detail's glide clips,
	// so it holds that room under the detail and gives it back to the row under it: the page keeps
	// its layout, and the strip answers across a key's height.
	let detail = glide("settings:background-detail", v_flex().w_full().pb(px(STRIP_REACH)).children(detail.map(|el| div().w_full().pt(px(16.)).child(el))), window, cx);
	let detail = div().w_full().mb(px(-STRIP_REACH)).child(detail).into_any_element();
	let rows = vec![v_flex().w_full().gap(px(12.)).child(row).children(refused).into_any_element(), detail, darkness(page, dark_draft.unwrap_or(appearance.darkness), window, cx)];
	settings_group("background", "Background", rows, cx)
}

/// One background as a tile: a small picture of it as the window would draw it now, and its name.
/// With no picture chosen yet, the picture's place holds a plus.
fn tile(kind: BackgroundKind, shown: Option<Backdrop>, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let corner = tokens.radius.mark_key;
	let picture = match shown {
		Some(backdrop) => div().w_full().h(px(PICTURE_H)).child(backdrop::small(backdrop, corner)),
		// A well with the pictures' own corner, so the four tiles match.
		None => div()
			.relative()
			.w_full()
			.h(px(PICTURE_H))
			.flex()
			.items_center()
			.justify_center()
			.child(glass::backdrop(Glass { radius: corner, ..tokens.glass.well }))
			.child(PixelIcon::new(PixelGlyph::Plus).size(px(16.)).color(tokens.text.two)),
	};
	let ink = if picked { tokens.text.one } else { tokens.text.two };
	Key::new(ctl(PAGE, slug(kind)), KeyKind::Tile)
		.role(A11yRole::RadioButton)
		.aria_label(kind.label())
		.aria_toggled(if picked { Toggled::True } else { Toggled::False })
		// The tiles sit in a grid, where a lit glass sliding to another row would cross the tiles
		// between, so each tile lights itself.
		.selected(picked)
		.flex_1()
		.min_w(px(TILE_MIN_W))
		.h_auto()
		.min_h(px(TILE_MIN_H))
		.p(px(TILE_ROOM))
		.flex_col()
		.items_start()
		.gap(px(TILE_ROOM))
		.corner(tokens.radius.key)
		.child(picture)
		// At the largest text a name wraps inside its tile instead of running into the next.
		.child(Words::new(kind.label(), Role::Ui, ink).upright().wraps().named(PAGE, slug(kind)))
}

/// Under Your picture: the services' sentence when the picture cannot be drawn, and its two keys at
/// the row's end.
fn picture_keys(page: &Entity<SettingsPage>, problem: Option<SharedString>, choosing: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	// A missing picture has none behind it to pick another in place of.
	let choose_label = if problem.is_some() { "Choose a picture" } else { "Choose another" };
	let problem = problem.map(|why| Words::new(why, Role::Ui, tokens.error_ink()).named(PAGE, "bg-missing").wraps());
	let (choose, remove) = (page.clone(), page.clone());
	let keys = h_flex()
		.w_full()
		.flex_wrap()
		.justify_end()
		.gap(px(8.))
		.child(keys::plain(PAGE, "bg-choose", choose_label, cx).disabled(choosing).on_click(move |_, window, cx| choose.update(cx, |p, cx| p.choose_picture(window, cx))))
		.child(keys::plain(PAGE, "bg-remove", "Remove", cx).disabled(choosing).on_click(move |_, _, cx| remove.update(cx, SettingsPage::remove_picture)));
	v_flex().w_full().gap(px(12.)).children(problem).child(keys).into_any_element()
}

/// The fog's saved color as its strips hold it: its hue and strength at the lightness the space
/// colors are held at.
fn fog_pick(rgb: u32) -> Oklch {
	Oklch { lightness: held_lightness(), ..oklch_of(rgb) }
}

/// Under the Fog and under Plain color: the color part with no quick picks, named `name`.
fn strips(page: &Entity<SettingsPage>, name: &'static str, pick: Oklch, of: fn(u32) -> Background, window: &mut Window, cx: &mut App) -> AnyElement {
	let (sliding, ending) = (page.clone(), page.clone());
	color_part(
		ColorPartSpec {
			page: PAGE,
			name,
			pick,
			quick: None,
			on_slide: Rc::new(move |pick, _, cx| sliding.update(cx, |p, cx| p.slide_color(of, pick, cx))),
			on_pick: Rc::new(move |pick, _, cx| ending.update(cx, |p, cx| p.pick_color(of, pick, cx))),
		},
		window,
		cx,
	)
}

/// The darkness: a slider from its least to its most in steps of 1%, marked at the start. The
/// window follows while it is dragged, and one field is saved when it is let go.
fn darkness(page: &Entity<SettingsPage>, dark: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let least = percent(DARKNESS_LEAST);
	let shown = ((dark * 100.).round() as usize).clamp(least, least + DARK_STOPS - 1);
	let at = shown - least;
	let pct = format!("{shown}%");
	let (text_one, empty) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.surface.edge)
	};
	let (slide, pick) = (page.clone(), page.clone());
	let track = div().flex_1().min_w(px(140.)).child(slider::discrete_slider(
		DiscreteSliderSpec {
			id: "settings:darkness".into(),
			region: "settings:darkness-slider".into(),
			cell_page: PAGE,
			cell_prefix: "dark".into(),
			label: "Darkness".into(),
			value_text: pct.clone().into(),
			count: DARK_STOPS,
			active_idx: at,
			filled: text_one,
			empty,
			ticks: Ticks::At(&DARK_MARKS),
			focusable: true,
			reset_gen: 0,
			on_pick: Rc::new(move |idx, _, cx| pick.update(cx, |p, cx| p.pick_darkness(least + idx, cx))),
			on_slide: Some(Rc::new(move |idx, _, cx| slide.update(cx, |p, cx| p.slide_darkness((least + idx) as f32 / 100., cx)))),
		},
		window,
		cx,
	));
	div().w_full().pt(px(16.)).child(slider_row("Darkness", Role::Ui, "dark", pct, track, text_one)).into_any_element()
}
