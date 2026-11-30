//! Settings -> Appearance: all 6 Background presets (Graphite, Night, Black, Midnight, Forest,
//! Paper light) + Custom hex color, searchable Reading font picker, Text size ladder (synced with
//! `view_state`), App icon grid (Graphite / Paper / Classic), and a live lesson Preview card.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::{PAGE, filter_fonts, settings_group};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::{BACKGROUND_PRESETS, DEFAULT_READING_FONT, GRAPHITE_HEX, ICON_CHOICES, preset_swatch};
use crate::pages::settings::SettingsPage;
use crate::records::settings_page::{AppearanceSettingsRecord, SettingsSnapshot};
use crate::view_state::{TEXT_SIZES, snap_text_size};

/// Renders Settings -> Appearance (controls + live lesson preview side-by-side on wide rooms).
pub(crate) fn appearance_section(page: &Entity<SettingsPage>, snap: &SettingsSnapshot, text_size: f32, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let bg_card = background_card(page, &snap.appearance, window, cx);
	let reading_card = reading_card(page, &snap.appearance, text_size, window, cx);
	let icon_card = cfg!(target_os = "macos").then(|| app_icon_card(page, &snap.appearance, cx));
	let preview_card = live_preview_card(cx);

	if wide {
		h_flex()
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(v_flex().flex_1().min_w_0().gap(px(24.)).child(bg_card).child(reading_card).children(icon_card))
			.child(div().w(px(380.)).flex_none().child(preview_card))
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

	let grid = h_flex().w_full().flex_wrap().gap(px(10.)).children(tiles).into_any_element();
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

fn theme_tile(name: &str, hex: &str, active: bool, on_pick: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let (fill, bar, ink) = preset_swatch(hex);
	let tokens = &cx.look().tokens;
	let ring = if active { tokens.text.one } else { tokens.surface.track };
	let slug = name.to_lowercase();
	Key::new(ctl(PAGE, &format!("theme-{slug}")), KeyKind::Flat)
		.h_auto()
		.w(px(76.))
		.p(px(4.))
		.child(
			v_flex()
				.w_full()
				.items_center()
				.gap(px(6.))
				.child(
					v_flex()
						.w_full()
						.h(px(56.))
						.p(px(8.))
						.gap(px(5.))
						.rounded(tokens.radius.block)
						.bg(fill)
						.border_2()
						.border_color(ring)
						.child(div().h(px(4.)).w(px(28.)).rounded(px(1.)).bg(ink))
						.child(div().h(px(3.)).w_full().rounded(px(1.)).bg(bar))
						.child(div().h(px(3.)).w(px(38.)).rounded(px(1.)).bg(ink).opacity(0.6)),
				)
				.child(Words::new(name.to_owned(), Role::Ui, if active { tokens.text.one } else { tokens.text.two }).upright().named(PAGE, &format!("theme-lbl-{slug}"))),
		)
		.on_click(move |_, _, cx| on_pick(cx))
		.into_any_element()
}

fn custom_theme_tile(shown_bg: &str, active: bool, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fill = if active { preset_swatch(shown_bg).0 } else { tokens.surface.hover };
	let ring = if active { tokens.text.one } else { tokens.surface.track };
	Key::new(ctl(PAGE, "theme-custom"), KeyKind::Flat)
		.h_auto()
		.w(px(76.))
		.p(px(4.))
		.child(
			v_flex()
				.w_full()
				.items_center()
				.gap(px(6.))
				.child(
					div()
						.w_full()
						.h(px(56.))
						.rounded(tokens.radius.block)
						.bg(fill)
						.border_2()
						.border_color(ring)
						.flex()
						.items_center()
						.justify_center()
						.child(Icon::new(IconName::Plus).size(px(14.)).text_color(tokens.text.one)),
				)
				.child(Words::new("Custom", Role::Ui, if active { tokens.text.one } else { tokens.text.two }).upright().named(PAGE, "theme-lbl-custom")),
		)
		.on_click(move |_, window, cx| on_click(window, cx))
		.into_any_element()
}

fn reading_card(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, text_size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let font_el = reading_font_block(page, appearance, window, cx);
	let size_el = text_size_block(page, text_size, cx);
	settings_group("reading", "Reading", vec![font_el, size_el], cx)
}

fn reading_font_block(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, window: &mut Window, cx: &mut App) -> AnyElement {
	let (open, query, search_input) = {
		let s = page.read(cx);
		(s.font_menu_open, s.font_query.clone(), s.font_search_input.clone())
	};
	let current = appearance.font_family.as_deref().unwrap_or(DEFAULT_READING_FONT);
	let p_toggle = page.clone();
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl(PAGE, "font-trigger"), KeyKind::OnRaised)
		.w_full()
		.h(px(34.))
		.px(px(10.))
		.justify_between()
		.child(Words::new(current.to_owned(), Role::Ui, tokens.text.one).named(PAGE, "font-current").cut())
		.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three))
		.on_click(move |_, window, cx| p_toggle.update(cx, |p, cx| p.toggle_font_menu(window, cx)));

	let picker_list = open.then(|| {
		let matches = filter_fonts(&query);
		let search_el = field(PAGE, "font-search", &search_input, None, window, cx);
		let mut rows: Vec<AnyElement> = matches
			.iter()
			.enumerate()
			.map(|(i, fam)| {
				let label = fam.unwrap_or(DEFAULT_READING_FONT);
				let picked = appearance.font_family.as_deref() == *fam;
				let (p, chosen) = (page.clone(), fam.map(str::to_owned));
				let tokens = &cx.look().tokens;
				let suffix = if fam.is_none() {
					Some(Words::new("default", Role::Ui, tokens.bar.muted).named(PAGE, "font-def-tag").into_any_element())
				} else if picked {
					Some(Icon::new(IconName::Check).size(px(12.)).text_color(tokens.bar.ink).into_any_element())
				} else {
					None
				};
				Key::new(ctl(PAGE, &format!("font-opt-{i}")), KeyKind::Bar)
					.w_full()
					.h(px(30.))
					.px(px(8.))
					.justify_between()
					.child(Words::new(label.to_owned(), Role::Ui, tokens.bar.ink).named(PAGE, &format!("font-opt-lbl-{i}")).cut())
					.children(suffix)
					.on_click(move |_, _, cx| p.update(cx, |p, cx| p.pick_font(chosen.clone(), cx)))
					.into_any_element()
			})
			.collect();
		let trimmed = query.trim();
		if matches.is_empty() && !trimmed.is_empty() {
			let (p, custom) = (page.clone(), trimmed.to_owned());
			let tokens = &cx.look().tokens;
			rows.push(
				Key::new(ctl(PAGE, "font-opt-custom"), KeyKind::Bar)
					.w_full()
					.h(px(30.))
					.px(px(8.))
					.justify_between()
					.child(Words::new(format!("Use \"{trimmed}\""), Role::Ui, tokens.bar.ink).named(PAGE, "font-custom-lbl").cut())
					.child(Words::new("custom", Role::Ui, tokens.bar.muted).named(PAGE, "font-custom-tag"))
					.on_click(move |_, _, cx| p.update(cx, |p, cx| p.pick_font(Some(custom.clone()), cx)))
					.into_any_element(),
			);
		}
		let tokens = &cx.look().tokens;
		v_flex()
			.id(reg("settings:font-menu"))
			.w_full()
			.p(px(8.))
			.gap(px(6.))
			.rounded(tokens.radius.raised)
			.border_1()
			.border_color(tokens.bar.rim)
			.bg(tokens.surface.overlay)
			.child(search_el)
			.child(v_flex().id(reg("scroll:settings:font-list")).w_full().max_h(px(190.)).overflow_y_scroll().gap(px(2.)).children(rows).test_support())
			.test_support()
	});

	let text_one = cx.look().tokens.text.one;
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new("Reading font", Role::Body, text_one).named(PAGE, "font-lbl"))
		.child(trigger)
		.children(picker_list)
		.into_any_element()
}

fn text_size_block(page: &Entity<SettingsPage>, text_size: f32, cx: &App) -> AnyElement {
	let snapped = snap_text_size(text_size);
	let pct = format!("{}%", (snapped * 100.0).round() as u32);
	let stops: Vec<AnyElement> = TEXT_SIZES
		.iter()
		.enumerate()
		.map(|(i, &stop)| {
			let active = (stop - snapped).abs() < 0.01;
			let p = page.clone();
			let label = format!("{}%", (stop * 100.0).round() as u32);
			let tokens = &cx.look().tokens;
			let fg = if active { tokens.text.one } else { tokens.text.two };
			Key::new(ctl(PAGE, &format!("size-{i}")), KeyKind::Flat)
				.selected(active)
				.h(px(28.))
				.px(px(8.))
				.child(Words::new(label, Role::Count, fg).named(PAGE, &format!("size-lbl-{i}")))
				.on_click(move |_, _, cx| p.update(cx, |p, cx| p.set_text_size(stop, cx)))
				.into_any_element()
		})
		.collect();
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(
			h_flex()
				.w_full()
				.justify_between()
				.child(Words::new("Text size", Role::Body, tokens.text.one).named(PAGE, "size-lbl"))
				.child(Words::new(pct, Role::Count, tokens.text.two).named(PAGE, "size-val")),
		)
		.child(h_flex().w_full().flex_wrap().gap(px(6.)).children(stops))
		.into_any_element()
}

fn app_icon_card(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, cx: &App) -> AnyElement {
	let tiles: Vec<AnyElement> = ICON_CHOICES
		.iter()
		.map(|(name, icon)| {
			let active = appearance.app_icon.as_deref() == *icon;
			let (p, next_icon) = (page.clone(), icon.map(str::to_owned));
			let base = appearance.clone();
			icon_tile(name, icon.unwrap_or("graphite"), active, move |cx| {
				let mut next = base.clone();
				next.app_icon = next_icon.clone();
				p.update(cx, |p, cx| p.save_appearance(next, cx));
			}, cx)
		})
		.collect();
	settings_group("app-icon", "App icon", vec![h_flex().w_full().flex_wrap().gap(px(12.)).children(tiles).into_any_element()], cx)
}

fn icon_tile(name: &str, slug: &str, active: bool, on_pick: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (bg, mark) = match slug {
		"paper" => (preset_swatch("#c9c7bd").0, preset_swatch("#c9c7bd").2),
		"classic" => (tokens.spaces[0].fill, tokens.text.on_space),
		_ => (preset_swatch(GRAPHITE_HEX).0, preset_swatch(GRAPHITE_HEX).2),
	};
	let ring = if active { tokens.text.one } else { tokens.surface.track };
	Key::new(ctl(PAGE, &format!("app-icon-{slug}")), KeyKind::Flat)
		.h_auto()
		.w(px(80.))
		.p(px(4.))
		.child(
			v_flex()
				.w_full()
				.items_center()
				.gap(px(6.))
				.child(
					div()
						.size(px(52.))
						.rounded(tokens.radius.block)
						.bg(bg)
						.border_2()
						.border_color(ring)
						.flex()
						.items_center()
						.justify_center()
						.child(Words::new("g", Role::Display, mark).named(PAGE, &format!("icon-g-{slug}"))),
				)
				.child(Words::new(SharedString::from(name.to_owned()), Role::Ui, if active { tokens.text.one } else { tokens.text.two }).upright().named(PAGE, &format!("icon-lbl-{slug}"))),
		)
		.on_click(move |_, _, cx| on_pick(cx))
		.into_any_element()
}

fn live_preview_card(cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let body = v_flex()
		.w_full()
		.gap(px(10.))
		.child(Words::new("Why a derivative is a slope", Role::Title, tokens.text.one).named(PAGE, "prev-h1").wraps())
		.child(Words::new("Zoom in on a smooth curve and it looks straight.", Role::Reading, tokens.text.one).named(PAGE, "prev-p1").wraps())
		.child(Words::new("That line's slope is the derivative at the point.", Role::Reading, tokens.text.two).named(PAGE, "prev-p2").wraps())
		.child(Words::new("Picking the line", Role::Section, tokens.text.one).named(PAGE, "prev-h2").wraps())
		.child(Words::new("Take two points and slide one toward the other.", Role::Reading, tokens.text.one).named(PAGE, "prev-p3").wraps())
		.into_any_element();
	settings_group("preview", "Preview", vec![body], cx)
}
