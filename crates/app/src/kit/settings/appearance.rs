//! Settings -> Appearance: all 6 Background presets (Graphite, Night, Black, Midnight, Forest,
//! Paper light) + Custom hex color, anchored `.lh-pop` Reading font picker, `v0.6.83` interactive
//! `2 px`-track + `14×14 px` square-thumb Text size slider (`75%..=200%`), macOS App icon pictures
//! with `18 px` `.lh-icon-ring`, and a live lesson Preview card.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Bounds, Entity, Hsla, Image, ImageFormat, ImageSource, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, SharedString, TestSupportExt as _, Window, canvas, div, fill, img, point, px, relative, size};

use super::{PAGE, filter_fonts, settings_group};
use crate::motion::fill;
use crate::kit::field::field;
use crate::kit::focus;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel::{self, SHEET_STEP};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup::{self, HostSpec};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::{BACKGROUND_PRESETS, DEFAULT_READING_FONT, GRAPHITE_HEX, ICON_CHOICES, preset_swatch};
use crate::pages::settings::SettingsPage;
use crate::records::settings_page::{AppearanceSettingsRecord, SettingsSnapshot};
use crate::view_state::{TEXT_SIZES, snap_text_size};

/// Thumb side length (`14×14 px`) and track thickness (`2 px`) of the `v0.6.83` Text size slider.
const SLIDER_THUMB: f32 = 14.;
const SLIDER_TRACK_H: f32 = 2.;
/// `.lh-icon-ring` border radius (`18 px`, `globals.css:871-873`).
const ICON_RING_RADIUS: f32 = 18.;

/// Maps a local pointer x position along a slider track of width `track_w` to its nearest stop in
/// `TEXT_SIZES` (`0..TEXT_SIZES.len()`).
pub(crate) fn slider_stop_for_x(local_x: f32, track_w: f32) -> usize {
	let max_idx = TEXT_SIZES.len().saturating_sub(1);
	if max_idx == 0 || track_w <= SLIDER_THUMB {
		return 0;
	}
	let half = SLIDER_THUMB * 0.5;
	let usable = (track_w - SLIDER_THUMB).max(1.);
	let share = ((local_x - half) / usable).clamp(0., 1.);
	(share * max_idx as f32).round() as usize
}

/// Returns the normalized thumb center ratio (`0.0..=1.0`) for `stop_idx`.
pub(crate) fn slider_thumb_ratio(stop_idx: usize) -> f32 {
	let max_idx = TEXT_SIZES.len().saturating_sub(1);
	if max_idx == 0 { 0. } else { (stop_idx.min(max_idx) as f32) / (max_idx as f32) }
}

/// Nearest index in `TEXT_SIZES` for `text_size`.
pub(crate) fn text_size_index(text_size: f32) -> usize {
	let snapped = snap_text_size(text_size);
	TEXT_SIZES
		.iter()
		.position(|&s| (s - snapped).abs() < 0.01)
		.unwrap_or(2)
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

/// A palette as a notched page of its own with three lines of its ink (`ThemeTile`), framed in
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
	// A card with no head, its two controls 24 px apart (`appearance-section.tsx`).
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
				.h(px(32.))
				.px(px(10.))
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
				.h(px(32.))
				.px(px(10.))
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
	let tokens = &cx.look().tokens;
	let fill_color = tokens.surface.overlay;
	let rim = (tokens.bar.rim != fill_color).then_some(tokens.bar.rim);
	v_flex()
		.id(reg("settings:font-menu"))
		.relative()
		.w(px(288.))
		.p(px(8.))
		.gap(px(6.))
		.child(pixel::stepped_popup_backdrop(fill_color, rim, [SHEET_STEP; 4]))
		.child(search_el)
		.child(v_flex().id(reg("scroll:settings:font-list")).w_full().max_h(px(210.)).overflow_y_scroll().child(list).test_support())
		.test_support()
		.into_any_element()
}

#[derive(Clone, Copy, Default)]
struct SliderDrag {
	dragging: bool,
	draft_idx: Option<usize>,
}

fn slider_track_canvas(ratio: f32, bounds_cell: Rc<Cell<Bounds<Pixels>>>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (filled_color, empty_color) = (tokens.text.one, tokens.surface.edge);
	canvas(
		move |bounds, _, _| bounds_cell.set(bounds),
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= SLIDER_THUMB || h <= 0. {
				return;
			}
			let half = SLIDER_THUMB * 0.5;
			let thumb_cx = half + (w - SLIDER_THUMB) * ratio;
			let track_y = (h - SLIDER_TRACK_H) * 0.5;
			let left_w = (thumb_cx - half).max(0.);
			let right_w = (w - half - thumb_cx).max(0.);
			window.paint_quad(fill(Bounds::new(bounds.origin + point(px(half), px(track_y)), size(px(left_w), px(SLIDER_TRACK_H))), filled_color));
			window.paint_quad(fill(Bounds::new(bounds.origin + point(px(thumb_cx), px(track_y)), size(px(right_w), px(SLIDER_TRACK_H))), empty_color));
			let thumb = Bounds::new(bounds.origin + point(px(thumb_cx - half), px((h - SLIDER_THUMB) * 0.5)), size(px(SLIDER_THUMB), px(SLIDER_THUMB)));
			window.paint_quad(fill(thumb, filled_color));
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

fn slider_stop_cells(page: &Entity<SettingsPage>, drag: &Entity<SliderDrag>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	TEXT_SIZES
		.iter()
		.enumerate()
		.map(|(i, &stop)| {
			let (p_click, p_key, d_click) = (page.clone(), page.clone(), drag.clone());
			let id = ctl(PAGE, &format!("size-{i}"));
			let seg = div()
				.id(id.clone())
				.flex_1()
				.h_full()
				.cursor_pointer()
				.on_click(move |_, _, cx| {
					d_click.update(cx, |d, _| *d = SliderDrag::default());
					p_click.update(cx, |p, cx| p.set_text_size(stop, cx));
				})
				.on_key_down(move |event: &KeyDownEvent, _, cx| {
					let next = match event.keystroke.key.as_str() {
						"left" | "down" => Some(i.saturating_sub(1)),
						"right" | "up" => Some((i + 1).min(TEXT_SIZES.len() - 1)),
						"enter" | "space" => Some(i),
						_ => None,
					};
					if let Some(idx) = next {
						cx.stop_propagation();
						p_key.update(cx, |p, cx| p.set_text_size(TEXT_SIZES[idx], cx));
					}
				})
				.test_support();
			focus::take(seg, &id, px(0.), window, cx).into_any_element()
		})
		.collect()
}

fn text_size_block(page: &Entity<SettingsPage>, text_size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let saved_idx = text_size_index(text_size);
	let drag = window.use_keyed_state("settings:text-size-drag", cx, |_, _| SliderDrag::default());
	let bounds_cell = window.use_keyed_state("settings:text-size-bounds", cx, |_, _| Rc::new(Cell::new(Bounds::<Pixels>::default()))).read(cx).clone();
	let active_idx = drag.read(cx).draft_idx.unwrap_or(saved_idx);
	let pct = format!("{}%", (TEXT_SIZES[active_idx] * 100.0).round() as u32);
	let track_canvas = slider_track_canvas(slider_thumb_ratio(active_idx), bounds_cell.clone(), cx);
	let stops = slider_stop_cells(page, &drag, window, cx);

	let (d_down, b_down, p_down) = (drag.clone(), bounds_cell.clone(), page.clone());
	let (d_move, b_move) = (drag.clone(), bounds_cell.clone());
	let (d_up, b_up, p_up) = (drag.clone(), bounds_cell, page.clone());
	let (d_out, p_out) = (drag, page.clone());
	let track = div()
		.id(reg("settings:text-size-slider"))
		.relative()
		.flex_1()
		.min_w(px(140.))
		.h(px(24.))
		.cursor_pointer()
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
			let b = b_down.get();
			let idx = slider_stop_for_x(f32::from(event.position.x - b.origin.x), f32::from(b.size.width));
			d_down.update(cx, |d, cx| {
				*d = SliderDrag { dragging: true, draft_idx: Some(idx) };
				cx.notify();
			});
			p_down.update(cx, |p, cx| p.set_text_size(TEXT_SIZES[idx], cx));
		})
		.on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
			if !d_move.read(cx).dragging {
				return;
			}
			if event.pressed_button != Some(MouseButton::Left) {
				d_move.update(cx, |d, cx| {
					*d = SliderDrag::default();
					cx.notify();
				});
				return;
			}
			let b = b_move.get();
			let idx = slider_stop_for_x(f32::from(event.position.x - b.origin.x), f32::from(b.size.width));
			if d_move.read(cx).draft_idx != Some(idx) {
				d_move.update(cx, |d, cx| {
					d.draft_idx = Some(idx);
					cx.notify();
				});
			}
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, _, cx| {
			if !d_up.read(cx).dragging {
				return;
			}
			let b = b_up.get();
			let idx = slider_stop_for_x(f32::from(event.position.x - b.origin.x), f32::from(b.size.width));
			d_up.update(cx, |d, cx| {
				*d = SliderDrag::default();
				cx.notify();
			});
			p_up.update(cx, |p, cx| p.set_text_size(TEXT_SIZES[idx], cx));
		})
		.on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
			if let Some(idx) = d_out.read(cx).draft_idx {
				d_out.update(cx, |d, cx| {
					*d = SliderDrag::default();
					cx.notify();
				});
				p_out.update(cx, |p, cx| p.set_text_size(TEXT_SIZES[idx], cx));
			}
		})
		.child(track_canvas)
		.child(h_flex().size_full().children(stops))
		.test_support();

	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new("Text size", Role::Section, tokens.text.one).named(PAGE, "size-lbl"))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.gap(px(14.))
				.child(track)
				.child(div().w(px(56.)).flex_none().flex().justify_end().child(Words::new(pct, Role::Count, tokens.text.one).named(PAGE, "size-val"))),
		)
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

/// The picker's pictures, the same ones the Mac icon is made from (`scripts/make-icons.mjs`).
const ICON_PICTURES: [(&str, &[u8]); 3] = [
	("graphite", include_bytes!("../../../../../public/app-icons/graphite.svg")),
	("paper", include_bytes!("../../../../../public/app-icons/paper.svg")),
	("classic", include_bytes!("../../../../../public/app-icons/classic.svg")),
];

fn icon_tile(name: &str, slug: &str, active: bool, on_pick: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bytes = ICON_PICTURES.iter().find(|(s, _)| *s == slug).map_or(ICON_PICTURES[0].1, |(_, b)| *b);
	let picture = img(ImageSource::Image(Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec())))).size(px(56.));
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
	let body = div().id(reg("settings:preview-prose")).w_full().child(page.read(cx).preview.clone()).test_support().into_any_element();
	settings_group("preview", "Preview", vec![body], cx)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn text_size_slider_maps_pointer_positions_and_ratios_across_the_75_to_200_ladder() {
		assert_eq!(slider_stop_for_x(0., 220.), 0);
		assert_eq!(slider_stop_for_x(7., 220.), 0);
		assert_eq!(slider_stop_for_x(213., 220.), TEXT_SIZES.len() - 1);
		assert_eq!(slider_stop_for_x(999., 220.), TEXT_SIZES.len() - 1);
		assert!((slider_thumb_ratio(0) - 0.).abs() < 1e-4);
		assert!((slider_thumb_ratio(TEXT_SIZES.len() - 1) - 1.).abs() < 1e-4);
		assert_eq!(text_size_index(0.75), 0);
		assert_eq!(text_size_index(1.0), 2);
		assert_eq!(text_size_index(1.25), 4);
		assert_eq!(text_size_index(2.0), TEXT_SIZES.len() - 1);
		for i in 0..TEXT_SIZES.len() {
			let track_w = 220.;
			let x = SLIDER_THUMB * 0.5 + (track_w - SLIDER_THUMB) * slider_thumb_ratio(i);
			assert_eq!(slider_stop_for_x(x, track_w), i, "stop {i} should round-trip cleanly");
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
