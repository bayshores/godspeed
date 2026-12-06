//! Settings -> Appearance: all 6 Background presets (Graphite, Night, Black, Midnight, Forest,
//! Paper light) + Custom hex color, anchored Reading font picker, interactive `2 px`-track +
//! `14×14 px` square-thumb Text size slider (`75%..=200%`), macOS App icon pictures with `18 px`
//! icon rings, and a live lesson Preview card.

use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Hsla, Image, ImageFormat, ImageSource, SharedString, TestSupportExt as _, Window, div, img, px, relative};

use super::{PAGE, filter_fonts, settings_group};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup::{self, HostSpec};
use crate::kit::slider::{self, DiscreteSliderSpec};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::{BACKGROUND_PRESETS, DEFAULT_READING_FONT, GRAPHITE_HEX, ICON_CHOICES, preset_swatch};
use crate::motion::fill;
use crate::pages::settings::SettingsPage;
use crate::records::settings_page::{AppearanceSettingsRecord, SettingsSnapshot};
use crate::view_state::{TEXT_SIZES, snap_text_size};

/// App icon selection ring border radius (`18 px`).
const ICON_RING_RADIUS: f32 = 18.;

/// Nearest index in `TEXT_SIZES` for `text_size`.
pub(crate) fn text_size_index(text_size: f32) -> usize {
	let snapped = snap_text_size(text_size);
	TEXT_SIZES.iter().position(|&s| (s - snapped).abs() < 0.01).unwrap_or(2)
}

/// Renders Settings -> Appearance (controls + live lesson preview side-by-side on wide rooms).
pub(crate) fn appearance_section(page: &Entity<SettingsPage>, snap: &SettingsSnapshot, text_size: f32, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let bg_card = background_card(page, &snap.appearance, window, cx);
	let reading_card = reading_card(page, &snap.appearance, text_size, window, cx);
	let icon_card = cfg!(target_os = "macos").then(|| app_icon_card(page, &snap.appearance, cx));
	let preview_card = live_preview_card(page, cx);

	// Two even columns (`grid-cols-2`); the reading and icon cards keep 340 px of the left one.
	if wide {
		h_flex()
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(v_flex().flex_1().min_w_0().gap(px(24.)).child(bg_card).child(div().w(px(340.)).child(reading_card)).children(icon_card.map(|card| div().w(px(340.)).child(card))))
			.child(div().flex_1().min_w_0().child(preview_card))
			.into_any_element()
	} else {
		v_flex().w_full().gap(px(24.)).child(bg_card).child(reading_card).children(icon_card).child(preview_card).into_any_element()
	}
}

fn background_card(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, window: &mut Window, cx: &mut App) -> AnyElement {
	let (custom_open, custom_input, custom_err) = {
		let s = page.read(cx);
		(s.custom_hex_open, s.custom_hex_input.clone(), s.custom_hex_error.clone())
	};
	let shown_bg = appearance.background.as_deref().unwrap_or(GRAPHITE_HEX);
	let is_preset = BACKGROUND_PRESETS.iter().any(|(_, hex)| hex.unwrap_or(GRAPHITE_HEX).eq_ignore_ascii_case(shown_bg));

	let mut tiles: Vec<AnyElement> = BACKGROUND_PRESETS
		.iter()
		.map(|(name, color)| {
			let tile_hex = color.unwrap_or(GRAPHITE_HEX);
			let active = tile_hex.eq_ignore_ascii_case(shown_bg);
			let (p, next_bg) = (page.clone(), color.map(str::to_owned));
			let base = appearance.clone();
			theme_tile(name, tile_hex, active, move |cx| {
				let mut next = base.clone();
				next.background = next_bg.clone();
				p.update(cx, |p, cx| p.save_appearance(next, cx));
			}, cx)
		})
		.collect();

	let p_custom = page.clone();
	tiles.push(custom_theme_tile(shown_bg, !is_preset, move |window, cx| p_custom.update(cx, |p, cx| p.toggle_custom_hex(window, cx)), cx));

	let grid = h_flex().w_full().items_start().gap(px(10.)).children(tiles).into_any_element();
	let mut rows = vec![grid];

	if custom_open {
		let p_apply = page.clone();
		let input_el = field(PAGE, "custom-hex", &custom_input, custom_err, window, cx);
		let apply_btn = keys::main(PAGE, "custom-hex-apply", "Apply", cx).on_click(move |_, _, cx| p_apply.update(cx, SettingsPage::apply_custom_hex));
		rows.push(
			h_flex()
				.id(reg("settings:custom-hex"))
				.w_full()
				.items_start()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(input_el))
				.child(apply_btn)
				.test_support()
				.into_any_element(),
		);
	}

	settings_group("background", "Background", rows, cx)
}

/// A palette as a notched page of its own with three lines of its ink, framed in
/// ink when it is the one shown.
fn theme_tile(name: &str, hex: &str, active: bool, on_pick: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let (fill, _, ink) = preset_swatch(hex);
	// Fractions of a 70 px box, so a narrow tile shrinks its lines instead of pushing the row
	// past the card: a fixed width is a floor in a flex row.
	let swatch = v_flex()
		.w_full()
		.max_w(px(70.))
		.gap(px(6.))
		.child(div().h(px(5.)).w(relative(40. / 70.)).bg(ink))
		.child(div().h(px(3.)).w_full().bg(ink))
		.child(div().h(px(3.)).w(relative(54. / 70.)).bg(ink));
	tile(&format!("theme-{}", name.to_lowercase()), name, (fill, active), swatch, cx).on_click(move |_, _, cx| on_pick(cx)).into_any_element()
}

/// One of the Background card's seven tiles: a 64 px notched swatch over its 13 px name.
fn tile(thing: &str, name: &str, (fill, active): (Hsla, bool), inside: impl IntoElement, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let ring = if active { tokens.text.one } else { tokens.surface.border };
	let words = Words::new(name.to_owned(), Role::Small, tokens.text.one).upright().named(PAGE, &format!("{thing}-lbl"));
	// No narrower than its name, as a grid column (`grid-cols-7`) keeps its content's width.
	Key::new(ctl(PAGE, thing), KeyKind::Flat)
		.flex_1()
		.h_auto()
		.p(px(0.))
		.child(
			v_flex()
				.w_full()
				.items_center()
				.gap(px(6.))
				.child(
					div()
						.relative()
						.w_full()
						.h(px(64.))
						.p(px(2.))
						.child(pixel::notched_backdrop(ring, None))
						.child(div().relative().size_full().p(px(8.)).child(pixel::notched_backdrop(fill, None)).child(div().relative().size_full().child(inside))),
				)
				.child(if active { words.medium() } else { words }),
		)
}

fn custom_theme_tile(shown_bg: &str, active: bool, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fill = if active { preset_swatch(shown_bg).0 } else { tokens.surface.page };
	// A plus on a square of the page, on the color it would set (`theme-custom`).
	let plus = div().size_full().flex().items_center().justify_center().child(
		div().size(px(26.)).flex().items_center().justify_center().bg(tokens.surface.page).child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.one)),
	);
	tile("theme-custom", "Custom", (fill, active), plus, cx).on_click(move |_, window, cx| on_click(window, cx)).into_any_element()
}

fn reading_card(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, text_size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let font_el = reading_font_block(page, appearance, window, cx);
	let size_el = text_size_block(page, text_size, window, cx);
	// A card with no head, its two controls 24 px apart.
	crate::kit::sheet::sheet(None, cx)
		.id(reg("settings:card-reading"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(24.))
		.child(font_el)
		.child(size_el)
		.test_support()
		.into_any_element()
}

fn reading_font_block(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, window: &mut Window, cx: &mut App) -> AnyElement {
	let current = appearance.font_family.as_deref().unwrap_or(DEFAULT_READING_FONT);
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl(PAGE, "font-trigger"), KeyKind::OnRaised)
		.w_full()
		.h(px(40.))
		.px(px(12.))
		.justify_between()
		.child(Words::new(current.to_owned(), Role::Ui, tokens.text.one).named(PAGE, "font-current").cut())
		.child(PixelIcon::new(PixelGlyph::Chevron).size(px(10.)).rotate(90).color(tokens.text.two));

	let p_open = page.clone();
	let p_body = page.clone();
	let active_family = appearance.font_family.clone();
	let picker = popup::host(
		HostSpec {
			id: "settings-font".into(),
			anchor: Anchor::TopLeft,
			hang: false,
			on_open: Some(Rc::new(move |window, cx| {
				p_open.update(cx, |p, cx| {
					p.font_menu_open = false;
					p.toggle_font_menu(window, cx);
				});
			})),
			on_key: None,
		},
		trigger,
		move |control, _phase, window, cx| font_popup_body(&p_body, active_family.as_deref(), control, window, cx),
		window,
		cx,
	);

	let text_one = cx.look().tokens.text.one;
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new("Reading font", Role::Section, text_one).named(PAGE, "font-lbl"))
		.child(picker)
		.into_any_element()
}

fn font_popup_body(page: &Entity<SettingsPage>, active_family: Option<&str>, control: popup::PopupControl, window: &mut Window, cx: &mut App) -> AnyElement {
	let (query, search_input) = {
		let s = page.read(cx);
		(s.font_query.clone(), s.font_search_input.clone())
	};
	let matches = filter_fonts(&query);
	let search_el = field(PAGE, "font-search", &search_input, None, window, cx);
	let mut rows: Vec<AnyElement> = matches
		.iter()
		.enumerate()
		.map(|(i, fam)| {
			let label = fam.unwrap_or(DEFAULT_READING_FONT);
			let picked = active_family == *fam;
			let (p, chosen, ctrl) = (page.clone(), fam.map(str::to_owned), control.clone());
			let tokens = &cx.look().tokens;
			let suffix = if fam.is_none() {
				Some(Words::new("default", Role::Ui, tokens.bar.muted).named(PAGE, "font-def-tag").into_any_element())
			} else if picked {
				Some(PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(tokens.bar.ink).into_any_element())
			} else {
				None
			};
			Key::new(ctl(PAGE, &format!("font-opt-{i}")), KeyKind::Bar)
				.fill_share(0.)
				.w_full()
				.h(tokens.menu.row)
				.px(tokens.menu.side)
				.justify_between()
				.child(Words::new(label.to_owned(), Role::Ui, tokens.bar.ink).named(PAGE, &format!("font-opt-lbl-{i}")).cut())
				.children(suffix)
				.on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					p.update(cx, |p, cx| p.pick_font(chosen.clone(), cx));
				})
				.into_any_element()
		})
		.collect();
	let trimmed = query.trim();
	if matches.is_empty() && !trimmed.is_empty() {
		let (p, custom, ctrl) = (page.clone(), trimmed.to_owned(), control);
		let tokens = &cx.look().tokens;
		rows.push(
			Key::new(ctl(PAGE, "font-opt-custom"), KeyKind::Bar)
				.fill_share(0.)
				.w_full()
				.h(tokens.menu.row)
				.px(tokens.menu.side)
				.justify_between()
				.child(Words::new(format!("Use \"{trimmed}\""), Role::Ui, tokens.bar.ink).named(PAGE, "font-custom-lbl").cut())
				.child(Words::new("custom", Role::Ui, tokens.bar.muted).named(PAGE, "font-custom-tag"))
				.on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					p.update(cx, |p, cx| p.pick_font(Some(custom.clone()), cx));
				})
				.into_any_element(),
		);
	}
	let list = fill::hover_list("settings-font", rows, cx.look().tokens.menu.row_hover, window, cx);
	let tokens = &cx.look().tokens.menu;
	let look = popup::Surface { fill: tokens.fill, rim: tokens.rim, size: popup::Size::even(px(FONT_MENU_W), tokens.padding) };
	let body = v_flex().w_full().gap(px(6.)).child(search_el).child(v_flex().id(reg("scroll:settings:font-list")).w_full().max_h(px(FONT_LIST_H)).overflow_y_scroll().child(list).test_support());
	popup::surface("settings:font-menu", look, None, body.into_any_element(), window, cx)
}

/// The font list's width, as Tauri's `w-[18rem]`.
const FONT_MENU_W: f32 = 288.;
/// How tall the fonts under the search field grow before they scroll (`max-h-72`).
const FONT_LIST_H: f32 = 288.;

fn text_size_block(page: &Entity<SettingsPage>, text_size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let active_idx = text_size_index(text_size);
	let pct = format!("{}%", (TEXT_SIZES[active_idx] * 100.0).round() as u32);
	let (filled, empty, text_one) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.surface.edge, tokens.text.one)
	};
	let p_pick = page.clone();
	let track = div().flex_1().min_w(px(140.)).child(slider::discrete_slider(
		DiscreteSliderSpec {
			id: "settings:text-size".into(),
			region: "settings:text-size-slider".into(),
			cell_page: PAGE,
			cell_prefix: "size".into(),
			label: "Text size".into(),
			value_text: pct.clone().into(),
			count: TEXT_SIZES.len(),
			active_idx,
			filled,
			empty,
			show_ticks: false,
			focusable: true,
			reset_gen: 0,
			on_pick: Rc::new(move |idx, _, cx| {
				if let Some(&stop) = TEXT_SIZES.get(idx) {
					p_pick.update(cx, |p, cx| p.set_text_size(stop, cx));
				}
			}),
		},
		window,
		cx,
	));
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new("Text size", Role::Section, text_one).named(PAGE, "size-lbl"))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.gap(px(14.))
				.child(track)
				.child(div().w(px(56.)).flex_none().flex().justify_end().child(Words::new(pct, Role::Count, text_one).named(PAGE, "size-val"))),
		)
		.into_any_element()
}

fn app_icon_card(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, cx: &App) -> AnyElement {
	let tiles: Vec<AnyElement> = ICON_CHOICES
		.iter()
		.zip(ICON_PICTURES.iter())
		.map(|((name, icon, _), picture)| {
			let active = appearance.app_icon.as_deref() == *icon;
			let (p, next_icon) = (page.clone(), icon.map(str::to_owned));
			let base = appearance.clone();
			icon_tile(name, icon.unwrap_or("graphite"), picture, active, move |cx| {
				let mut next = base.clone();
				next.app_icon = next_icon.clone();
				p.update(cx, |p, cx| p.save_appearance(next, cx));
			}, cx)
		})
		.collect();
	settings_group("app-icon", "App icon", vec![h_flex().w_full().flex_wrap().gap(px(12.)).children(tiles).into_any_element()], cx)
}

/// The icon pictures, decoded once: Settings draws every frame while it is open.
static ICON_PICTURES: LazyLock<[Arc<Image>; 3]> = LazyLock::new(|| ICON_CHOICES.map(|(_, _, svg)| Arc::new(Image::from_bytes(ImageFormat::Svg, svg.to_vec()))));

fn icon_tile(name: &str, slug: &str, picture: &Arc<Image>, active: bool, on_pick: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let picture = img(ImageSource::Image(picture.clone())).size(px(56.));
	let ring = if active { tokens.text.one } else { tokens.surface.track.opacity(0.) };
	Key::new(ctl(PAGE, &format!("app-icon-{slug}")), KeyKind::Flat)
		.h_auto()
		.w(px(84.))
		.p(px(4.))
		.child(
			v_flex()
				.w_full()
				.items_center()
				.gap(px(6.))
				.child(div().p(px(4.)).rounded(px(ICON_RING_RADIUS)).border_2().border_color(ring).child(picture))
				.child(Words::new(SharedString::from(name.to_owned()), Role::Ui, if active { tokens.text.one } else { tokens.text.two }).upright().named(PAGE, &format!("icon-lbl-{slug}"))),
		)
		.on_click(move |_, _, cx| on_pick(cx))
		.into_any_element()
}

fn live_preview_card(page: &Entity<SettingsPage>, cx: &App) -> AnyElement {
	let body = in_role(Role::Reading, cx.look().tokens.text.body, cx)
		.id(reg("settings:preview-prose"))
		.w_full()
		.child(page.read(cx).preview.clone())
		.test_support()
		.into_any_element();
	settings_group("preview", "Preview", vec![body], cx)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn text_size_slider_maps_pointer_positions_and_ratios_across_the_75_to_200_ladder() {
		let count = TEXT_SIZES.len();
		assert_eq!(slider::stop_for_x(0., 220., count), 0);
		assert_eq!(slider::stop_for_x(7., 220., count), 0);
		assert_eq!(slider::stop_for_x(213., 220., count), count - 1);
		assert_eq!(slider::stop_for_x(999., 220., count), count - 1);
		assert!((slider::thumb_ratio(0, count) - 0.).abs() < 1e-4);
		assert!((slider::thumb_ratio(count - 1, count) - 1.).abs() < 1e-4);
		assert_eq!(text_size_index(0.75), 0);
		assert_eq!(text_size_index(1.0), 2);
		assert_eq!(text_size_index(1.25), 4);
		assert_eq!(text_size_index(2.0), count - 1);
		for i in 0..count {
			let track_w = 220.;
			let x = slider::THUMB_SIZE * 0.5 + (track_w - slider::THUMB_SIZE) * slider::thumb_ratio(i, count);
			assert_eq!(slider::stop_for_x(x, track_w, count), i, "stop {i} should round-trip cleanly");
		}
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn appearance_graphite_slider_and_anchored_font_popup_work_in_headless_window() {
		use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
		use gpui_kit::{AppContext as _, size};

		use crate::frame::Frame;
		use crate::headless;
		use crate::pages::Place;
		use crate::pages::settings::SettingsSection;
		use crate::records::feed::Snapshot;
		use crate::records::settings_page::{AppearanceSettingsRecord, GeneralSettingsRecord, SettingsSnapshot};

		let mut cx = headless::context();
		let now = cx.background_executor.now();
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(900.)), |window, cx| {
			cx.new(|cx| {
				let mut frame = Frame::fixed(Snapshot::waiting(now), window, cx);
				frame.open_at(Place::Settings, cx);
				frame
			})
		});
		let snap = SettingsSnapshot {
			general: GeneralSettingsRecord::default(),
			appearance: AppearanceSettingsRecord::default(),
			vault: None,
			vault_read_failed: false,
			data_dir: "/tmp/godspeed".into(),
			data_dir_short: "~/godspeed-data".into(),
			godspeed_dir: "/tmp/godspeed".into(),
			godspeed_dir_short: "~/godspeed".into(),
			version: gs_base::config::VERSION.into(),
		};
		cx.update_window(window, |_, _, cx| {
			let page = frame.read(cx).settings().clone();
			page.update(cx, |p, cx| p.set_fixture(snap, SettingsSection::Appearance, cx));
		})
		.unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		if std::env::var_os("GS_LAYOUT_PICTURES").is_some() {
			headless::picture(&mut cx, window, "p4-settings-appearance-graphite-1500");
		}

		// Click the 125% stop on the Text Size slider and verify live state update.
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "size-4"), cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert!((cx.update(|cx| frame.read(cx).view_state().text_size) - 1.25).abs() < 0.01);

		// Click the anchored Reading font trigger and verify the .lh-pop menu mounts.
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "font-trigger"), cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let menu_id = reg("settings:font-menu");
		let has_menu = cx.update_window(window, |_, window, _| window.elements().into_iter().any(|el| el.path().last() == Some(&menu_id))).unwrap();
		assert!(has_menu, "Reading font trigger should mount anchored .lh-pop menu");
	}
}
