//! Settings, Appearance, Background: the four backgrounds as glass tiles with the lit tile on the
//! one picked, what the picked one needs under them (the picture's keys, or the plain color's
//! strips), the dark layer's slider, and the one line saying the look does not follow the
//! computer's light or dark mode.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, Window, div, px};
use gs_core::records::settings_look::{DARK_LAYER_LEAST, DARK_LAYER_MAX, DARK_LAYER_START};

use super::{PAGE, settings_group, tab_key};
use crate::frame::Frame;
use crate::kit::color_part::{ColorPartSpec, color_part, strip_reach};
use crate::kit::keys;
use crate::kit::slider::{self, DiscreteSliderSpec, Ticks};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::ground::plain_pick;
use crate::motion::{self, glide::glide};
use crate::pages::settings::SettingsPage;
use crate::records::settings_page::{AppearanceSettingsRecord, Background, BackgroundKind};

/// A tile's width: two side by side fill the 340 wide controls column inside its card.
const TILE_W: f32 = 143.;
/// The dark layer's slider marks its least and its start, as stops from the least.
const DARK_MARKS: [usize; 2] = [0, percent(DARK_LAYER_START) - percent(DARK_LAYER_LEAST)];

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
	let picked = appearance.background.kind();
	let tiles: Vec<AnyElement> = kinds()
		.map(|kind| {
			let p = page.clone();
			tab_key(PAGE, slug(kind), kind.label(), kind == picked, cx).w(px(TILE_W)).on_click(move |_, window, cx| p.update(cx, |p, cx| p.pick_background(kind, window, cx))).into_any_element()
		})
		.collect();
	let at = kinds().position(|kind| kind == picked);
	let lit = cx.look().tokens.glass.lit;
	let list = h_flex().relative().w_full().flex_wrap().gap(px(6.)).children(tiles);
	let row = motion::fill::sliding_glass("settings-background", list, at, lit, window, cx);
	let (choosing, refused, dark_draft, plain_draft) = {
		let look = &page.read(cx).look;
		(look.choosing, look.picture_error.clone(), look.dark_draft, look.plain_draft)
	};
	let tokens = &cx.look().tokens;
	let refused = refused.map(|why| Words::new(why, Role::Ui, tokens.status.wrong).named(PAGE, "bg-refused").wraps().into_any_element());
	let detail = match &appearance.background {
		Background::Picture(_) => Some(picture_keys(page, frame.read(cx).picture_problem(), choosing, cx)),
		Background::Color(rgb) => Some(plain_strips(page, plain_draft.unwrap_or_else(|| plain_pick(*rgb)), window, cx)),
		Background::Fog | Background::SeeThrough => None,
	};
	// The plain color's last strip is pressed a little below its own room. The detail's glide clips,
	// so it holds that room under the detail and gives it back to the row under it: the page keeps
	// its layout, and the strip answers across a key's height.
	let reach = strip_reach(cx);
	let detail = glide("settings:background-detail", v_flex().w_full().pb(px(reach)).children(detail.map(|el| div().w_full().pt(px(16.)).child(el))), window, cx);
	let detail = div().w_full().mb(px(-reach)).child(detail).into_any_element();
	let line = Words::new("The look stays dark whatever your computer's light or dark mode.", Role::Ui, cx.look().tokens.text.two).named(PAGE, "bg-mode").wraps();
	let rows = vec![
		v_flex().w_full().gap(px(12.)).child(row).children(refused).into_any_element(),
		detail,
		dark_layer(page, dark_draft.unwrap_or(appearance.dark_layer), window, cx),
		div().w_full().pt(px(16.)).child(line).into_any_element(),
	];
	settings_group("background", "Background", rows, cx)
}

/// Under Your picture: the services' sentence when the picture cannot be drawn, and its two keys.
fn picture_keys(page: &Entity<SettingsPage>, problem: Option<SharedString>, choosing: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let problem = problem.map(|why| Words::new(why, Role::Ui, tokens.status.wrong).named(PAGE, "bg-missing").wraps());
	let (choose, remove) = (page.clone(), page.clone());
	let keys = h_flex()
		.w_full()
		.flex_wrap()
		.gap(px(8.))
		.child(keys::plain(PAGE, "bg-choose", "Choose another", cx).flex_1().justify_center().disabled(choosing).on_click(move |_, window, cx| choose.update(cx, |p, cx| p.choose_picture(window, cx))))
		.child(keys::plain(PAGE, "bg-remove", "Remove picture", cx).flex_1().justify_center().disabled(choosing).on_click(move |_, _, cx| remove.update(cx, SettingsPage::remove_picture)));
	v_flex().w_full().gap(px(12.)).children(problem).child(keys).into_any_element()
}

/// Under Plain color: the color part, its strips held dark enough to read.
fn plain_strips(page: &Entity<SettingsPage>, pick: gs_core::contracts::oklch::Oklch, window: &mut Window, cx: &mut App) -> AnyElement {
	let (slide, end) = (page.clone(), page.clone());
	color_part(
		ColorPartSpec {
			page: PAGE,
			name: "plain",
			pick,
			quick: None,
			on_slide: Rc::new(move |pick, _, cx| slide.update(cx, |p, cx| p.slide_plain(pick, cx))),
			on_pick: Rc::new(move |pick, _, cx| end.update(cx, |p, cx| p.pick_plain(pick, cx))),
		},
		window,
		cx,
	)
}

/// The dark layer: a slider from its least to its most in steps of 1%, marked at the least and the
/// start. The
/// window follows while it is dragged, and one field is saved when it is let go.
fn dark_layer(page: &Entity<SettingsPage>, dark: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let least = percent(DARK_LAYER_LEAST);
	let stops = percent(DARK_LAYER_MAX) - least + 1;
	let shown = ((dark * 100.).round() as usize).clamp(least, least + stops - 1);
	let at = shown - least;
	let pct = format!("{shown}%");
	let (text_one, empty) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.surface.edge)
	};
	let (slide, pick) = (page.clone(), page.clone());
	let track = div().flex_1().min_w(px(140.)).child(slider::discrete_slider(
		DiscreteSliderSpec {
			id: "settings:dark-layer".into(),
			region: "settings:dark-layer-slider".into(),
			cell_page: PAGE,
			cell_prefix: "dark".into(),
			label: "Dark layer".into(),
			value_text: pct.clone().into(),
			count: stops,
			active_idx: at,
			filled: text_one,
			empty,
			ticks: Ticks::At(&DARK_MARKS),
			focusable: true,
			reset_gen: 0,
			on_pick: Rc::new(move |idx, _, cx| pick.update(cx, |p, cx| p.pick_dark_layer(least + idx, cx))),
			on_slide: Some(Rc::new(move |idx, _, cx| slide.update(cx, |p, cx| p.slide_dark_layer((least + idx) as f32 / 100., cx)))),
		},
		window,
		cx,
	));
	v_flex()
		.w_full()
		.pt(px(16.))
		.gap(px(8.))
		.child(Words::new("Dark layer", Role::Section, text_one).named(PAGE, "dark-lbl"))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.gap(px(14.))
				.child(track)
				.child(div().w(px(56.)).flex_none().flex().justify_end().child(Words::new(pct, Role::Count, text_one).named(PAGE, "dark-val"))),
		)
		.into_any_element()
}
