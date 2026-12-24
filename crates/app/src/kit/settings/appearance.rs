//! Settings, Appearance: the window's Background (`background`), the Reading font picker, the Text
//! size slider (75% to 200%) and a lesson Preview card.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ElementId, Entity, ScrollHandle, TestSupportExt as _, Window, div, px};

use super::{PAGE, filter_fonts, settings_group};
use crate::kit::field::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup::{self, HostSpec};
use crate::kit::scroll_edges::under_panel_fades;
use crate::kit::slider::{self, DiscreteSliderSpec, Ticks};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, marks, pixel, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::DEFAULT_READING_FONT;
use crate::look::fonts;
use crate::frame::Frame;
use crate::motion::fill;
use crate::pages::settings::SettingsPage;
use crate::records::settings_page::{AppearanceSettingsRecord, SettingsSnapshot};
use crate::view_state::{TEXT_SIZES, snap_text_size};

/// How wide the controls' column is beside the Preview, and the room at each side of the card in it
/// that holds the reading font.
const CONTROLS_W: f32 = 340.;
const READING_SIDE: f32 = 24.;

/// Nearest index in `TEXT_SIZES` for `text_size`.
pub(crate) fn text_size_index(text_size: f32) -> usize {
	let snapped = snap_text_size(text_size);
	TEXT_SIZES.iter().position(|&s| (s - snapped).abs() < 0.01).unwrap_or(2)
}

/// Renders Settings -> Appearance (controls + live lesson preview side-by-side on wide rooms).
pub(crate) fn appearance_section(page: &Entity<SettingsPage>, frame: &Entity<Frame>, snap: &SettingsSnapshot, text_size: f32, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let background_card = super::background::background_card(page, frame, &snap.appearance, window, cx);
	let reading_card = reading_card(page, &snap.appearance, text_size, window, cx);
	let preview_card = live_preview_card(page, cx);

	// The controls keep their column; the Preview takes the rest of the row.
	if wide {
		h_flex()
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(v_flex().w(px(CONTROLS_W)).flex_none().gap(px(24.)).child(background_card).child(reading_card))
			.child(div().flex_1().min_w_0().child(preview_card))
			.into_any_element()
	} else {
		v_flex().w_full().gap(px(24.)).child(background_card).child(reading_card).child(preview_card).into_any_element()
	}
}

fn reading_card(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, text_size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let font_el = reading_font_block(page, appearance, window, cx);
	let size_el = text_size_block(page, text_size, window, cx);
	// A card with no head, its two controls 24 px apart.
	crate::kit::sheet::sheet(cx)
		.id(reg("settings:card-reading"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(READING_SIDE))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(24.))
		.child(font_el)
		.child(size_el)
		.test_support()
		.into_any_element()
}

fn reading_font_block(page: &Entity<SettingsPage>, appearance: &AppearanceSettingsRecord, window: &mut Window, cx: &mut App) -> AnyElement {
	// A saved font this computer lacks is drawn as the default, so the default is the pick shown.
	let active_family = appearance.font_family.clone().filter(|family| fonts::loads(family, cx));
	let current = active_family.as_deref().unwrap_or(DEFAULT_READING_FONT);
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl(PAGE, "font-trigger"), KeyKind::Tile)
		.w_full()
		.h(tokens.size.key)
		.px(px(12.))
		.justify_between()
		.child(Words::new(current.to_owned(), Role::Ui, tokens.text.one).named(PAGE, "font-current").cut())
		.child(PixelIcon::new(PixelGlyph::Chevron).size(px(10.)).rotate(90).color(tokens.text.two));

	let p_open = page.clone();
	let p_body = page.clone();
	let picker = popup::host(
		HostSpec {
			id: "settings-font".into(),
			anchor: Anchor::TopLeft,
			hang: false,
			on_release: false,
			on_open: Some(Rc::new(move |window, cx| {
				p_open.update(cx, |p, cx| p.open_font_menu(window, cx));
			})),
			on_key: None,
			need: None,
		},
		trigger,
		move |control, phase, window, cx| font_popup_body(&p_body, active_family.as_deref(), control, phase, window, cx),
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

fn font_popup_body(page: &Entity<SettingsPage>, active_family: Option<&str>, control: popup::PopupControl, phase: popup::PopupPhase, window: &mut Window, cx: &mut App) -> AnyElement {
	let (query, search_input) = {
		let s = page.read(cx);
		(s.font_query.clone(), s.font_search_input.clone())
	};
	let matches: Vec<(usize, Option<&str>)> = filter_fonts(&query).into_iter().enumerate().filter(|(_, fam)| fam.is_none_or(|fam| fonts::loads(fam, cx))).collect();
	let search_el = field(PAGE, "font-search", "Search fonts", &search_input, None, window, cx);
	let mut rows: Vec<AnyElement> = matches
		.iter()
		.map(|(i, fam)| {
			let label = fam.unwrap_or(DEFAULT_READING_FONT);
			let picked = active_family == *fam;
			let (p, chosen, ctrl) = (page.clone(), fam.map(str::to_owned), control.clone());
			let lit = marks::arrives(ElementId::Name(format!("font-picked:{label}").into()), picked, window, cx);
			let tokens = &cx.look().tokens;
			// A row has one thing after its name, and the pick's check comes before the default's word.
			let suffix = if picked {
				Some(PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(tokens.bar.ink.opacity(lit)).into_any_element())
			} else if fam.is_none() {
				Some(Words::new("default", Role::Ui, tokens.bar.muted).named(PAGE, "font-def-tag").into_any_element())
			} else {
				None
			};
			let row = Key::new(ctl(PAGE, &format!("font-opt-{i}")), KeyKind::Bar)
				.role(gpui_kit::Role::RadioButton)
				.aria_toggled(picked.into())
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
				});
			// The picked row is the glass tile of every menu's.
			div()
				.relative()
				.w_full()
				.when(picked, |picked| picked.child(pixel::picked_row_backdrop(lit, cx)))
				.child(row)
				.into_any_element()
		})
		.collect();
	let trimmed = query.trim();
	if matches.is_empty() && fonts::loads(trimmed, cx) {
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
	let none = rows.is_empty().then(|| {
		let tokens = &cx.look().tokens;
		h_flex().h(tokens.menu.row).px(tokens.menu.side).child(Words::new("No fonts match.", Role::Ui, tokens.bar.muted).named(PAGE, "fonts-none"))
	});
	let list = fill::hover_list("settings-font", rows, cx.look().tokens.menu.row_hover, window, cx);
	let scroll = window.use_keyed_state("settings:font-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let list = v_flex().id(reg("scroll:settings:font-list")).w_full().max_h(px(FONT_LIST_H)).overflow_y_scroll().track_scroll(&scroll).child(list).children(none).test_support();
	let tokens = &cx.look().tokens.menu;
	// Larger text widens the list no further than its field.
	let wide = px(cx.look().tokens.widen(FONT_MENU_W));
	let width = phase.key_width.map_or(wide, |field| wide.min(field));
	let look = popup::Surface { fill: tokens.fill, size: popup::Size::even(width, tokens.padding), most: None, rows: None };
	let body = v_flex().w_full().gap(px(6.)).child(search_el).child(under_panel_fades(list, &scroll).flex_none());
	popup::surface("menu:settings-font", look, phase, false, body.into_any_element(), window, cx)
}

/// The font list's width: the font field's own in the controls' column, so their sides line up.
const FONT_MENU_W: f32 = CONTROLS_W - 2. * READING_SIDE;
/// How tall the fonts under the search field grow before they scroll (`max-h-72`).
const FONT_LIST_H: f32 = 288.;

/// Text size: a stop for each size, the knob gliding to a click or a key's stop. While the knob is
/// dragged only its number follows; the whole app takes the size when it is let go, so the page
/// never moves under the pointer.
fn text_size_block(page: &Entity<SettingsPage>, text_size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let active_idx = text_size_index(text_size);
	let shown = page.read(cx).size_draft.unwrap_or(active_idx).min(TEXT_SIZES.len() - 1);
	let pct = format!("{}%", (TEXT_SIZES[shown] * 100.0).round() as u32);
	let (filled, empty, text_one) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.surface.edge, tokens.text.one)
	};
	let (p_pick, p_slide) = (page.clone(), page.clone());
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
			ticks: Ticks::Every,
			focusable: true,
			reset_gen: 0,
			on_pick: Rc::new(move |idx, _, cx| {
				if let Some(&stop) = TEXT_SIZES.get(idx) {
					p_pick.update(cx, |p, cx| p.set_text_size(stop, cx));
				}
			}),
			on_slide: Some(Rc::new(move |idx, _, cx| p_slide.update(cx, |p, cx| p.slide_text_size(idx, cx)))),
		},
		window,
		cx,
	));
	slider_row("Text size", Role::Section, "size", pct, track, text_one)
}

/// A slider under its name in `role`, with its value at the row's end.
pub(super) fn slider_row(name: &'static str, role: Role, thing: &str, value: String, track: gpui_kit::Div, ink: gpui_kit::Hsla) -> AnyElement {
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new(name, role, ink).named(PAGE, &format!("{thing}-lbl")))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.gap(px(14.))
				.child(track)
				.child(div().w(px(56.)).flex_none().flex().justify_end().child(Words::new(value, Role::Count, ink).named(PAGE, &format!("{thing}-val")))),
		)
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
	fn appearance_slider_and_anchored_font_popup_work_in_headless_window() {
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
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(1200.)), |window, cx| {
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
		if std::env::var_os(crate::headless::GS_LAYOUT_PICTURES).is_some() {
			headless::save_picture(&mut cx, window, "p4-settings-appearance-1500");
		}

		// Click the 125% stop on the Text Size slider and verify live state update.
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "size-4"), cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert!((cx.update(|cx| frame.read(cx).view_state().text_size) - 1.25).abs() < 0.01);

		// Click the anchored Reading font trigger and verify the .lh-pop menu mounts.
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "font-trigger"), cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let menu_id = reg("menu:settings-font");
		let has_menu = cx.update_window(window, |_, window, _| window.elements().into_iter().any(|el| el.path().last() == Some(&menu_id))).unwrap();
		assert!(has_menu, "Reading font trigger should mount anchored .lh-pop menu");
	}
}
