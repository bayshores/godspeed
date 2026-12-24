//! Quiet UI for Settings → Plugins: 2-column installed plugin list + `+ Add` and the
//! manifest-driven plugin sheet (`Toggle` / `Choice` / `Text` / `Number`).

use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, Window, div, px};
use gs_json::Json;

use super::settings_plugins_sheets::{draw_add_sheet, draw_broken_sheet, draw_empty_sheet, draw_remove_confirm};
#[cfg(all(test, target_os = "macos"))]
use crate::derive::settings_agent::SETTINGS_TWO_COL_MIN;
use crate::derive::settings_agent::SEGMENTED_MAX;
use crate::derive::settings_plugins::{plugin_line, update_for_plugin};
use crate::kit::choice::{ChoiceOption, OPTION_SIDE, SelectSpec, segmented, select, switch};
use crate::kit::error_line::error_line;
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
#[cfg(all(test, target_os = "macos"))]
use crate::look::compose::Room;
use crate::pages::settings_plugins::{SettingsPluginsPage, setting_text_value};
use crate::records::Read;
use crate::records::settings_plugins::{InstalledPluginRecord, InstalledPluginState, ListedPluginRecord, PluginSettingKind, PluginSettingSpec};

pub(super) const PAGE: &str = "settings-plugins";
/// How wide a setting's box and its Save key are together, and the most room the options of a choice drawn side by side take.
const CONTROL_WIDTH: Pixels = px(250.);

/// Renders Settings → Plugins inside its own scrolling page region (used by standalone layout checks).
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn draw(page: &Entity<SettingsPluginsPage>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let wide = room.size.width >= px(SETTINGS_TWO_COL_MIN);
	let content = draw_section(page, wide, window, cx);
	v_flex()
		.id(reg(&format!("scroll:settings-plugins:{}", room.width.name())))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.px(side)
		.py(px(24.))
		.items_center()
		.child(div().w_full().max_w(px(960.)).child(content))
		.test_support()
		.into_any_element()
}

/// Embeddable Plugins section (2-column when `wide`, stacked when narrow).
pub(crate) fn draw_section(page: &Entity<SettingsPluginsPage>, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (plugins, listed, picked_id, show_add, asking_remove, installing, error, teacher) = {
		let s = page.read(cx);
		(
			s.plugins.clone(),
			s.listed.clone(),
			s.picked_id.clone(),
			s.show_add,
			s.asking_remove,
			s.installing.clone(),
			s.sheet_error(),
			s.teacher_name.clone(),
		)
	};
	let installed = match plugins {
		Read::Ready(items) => items,
		Read::Waiting { .. } => {
			return Words::new("Loading plugins…", Role::Body, cx.look().tokens.text.two).named(PAGE, "loading").into_any_element();
		}
		Read::Failed(_) => {
			let retry_page = page.clone();
			return error_line(PAGE, "load-error", "Couldn't load plugins.", move |_, cx| retry_page.update(cx, SettingsPluginsPage::reload), window, cx);
		}
	};

	let nav = draw_plugin_list(page, &installed, picked_id.as_deref(), show_add, cx);
	let detail: AnyElement = if show_add {
		draw_add_sheet(page, &installed, &listed, &teacher, (installing.as_deref(), error), window, cx)
	} else if let Some(plugin) = picked_id.as_deref().and_then(|id| installed.iter().find(|p| p.id == id)) {
		match &plugin.state {
			InstalledPluginState::Loaded(_) => draw_plugin_sheet(page, plugin, listed.ready().map_or(&[][..], Vec::as_slice), &teacher, (asking_remove, installing.as_deref(), error), window, cx),
			InstalledPluginState::Broken { error: load_err } => draw_broken_sheet(page, plugin, load_err, asking_remove, error, cx),
		}
	} else {
		draw_empty_sheet(page, error, cx)
	};

	if wide {
		h_flex()
			.id(reg("settings-plugins:grid"))
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(div().w(px(260.)).flex_none().child(nav))
			.child(div().flex_1().min_w_0().child(detail))
			.test_support()
			.into_any_element()
	} else {
		v_flex()
			.id(reg("settings-plugins:stack"))
			.w_full()
			.gap(px(24.))
			.child(nav)
			.child(detail)
			.test_support()
			.into_any_element()
	}
}

fn draw_plugin_list(page: &Entity<SettingsPluginsPage>, installed: &[InstalledPluginRecord], picked_id: Option<&str>, show_add: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let rows: Vec<AnyElement> = installed
		.iter()
		.enumerate()
		.map(|(i, plugin)| {
			let active = !show_add && picked_id == Some(plugin.id.as_str());
			let active_ink = tokens.text.max;
			let click_page = page.clone();
			let id = plugin.id.clone();
			let badge = if matches!(plugin.state, InstalledPluginState::Broken { .. }) {
				Some(("Broken", if active { active_ink } else { tokens.error_ink() }))
			} else if plugin.is_disabled() {
				Some(("Off", if active { active_ink } else { tokens.text.two }))
			} else {
				None
			};
			let row_ink = if active { active_ink } else { tokens.text.one };
			let name = Words::new(plugin.display_name().to_owned(), Role::Ui, row_ink).upright().named(PAGE, &format!("plugin-name-{i}"));
			Key::new(ctl(PAGE, &format!("plugin-row-{i}")), KeyKind::Row)
				.role(gpui_kit::Role::Tab)
				.selected(active)
				.w_full()
				.h_auto()
				.min_h(tokens.size.key)
				.px(px(14.))
				.py(px(12.))
				.justify_between()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().flex().child(if active { name.medium() } else { name }.cut()))
				.children(badge.map(|(label, tint)| Words::new(label, Role::Ui, tint).upright().named(PAGE, &format!("plugin-badge-{i}"))))
				.on_click(move |_, _, cx| click_page.update(cx, |p, cx| p.pick_plugin(id.clone(), cx)))
				.into_any_element()
		})
		.collect();

	let add_page = page.clone();
	let add_ink = if show_add { tokens.text.max } else { tokens.text.one };
	let add_words = Words::new("Add", Role::Ui, add_ink).upright().named(PAGE, "add-tab-label");
	let add_row = Key::new(ctl(PAGE, "add-tab"), KeyKind::Row)
		.role(gpui_kit::Role::Tab)
		.selected(show_add)
		.w_full()
		.h_auto()
		.min_h(tokens.size.key)
		.px(px(14.))
		.py(px(12.))
		.gap(px(8.))
		.child(PixelIcon::new(PixelGlyph::Plus).size(px(10.)).color(add_ink))
		.child(if show_add { add_words.medium() } else { add_words })
		.on_click(move |_, _, cx| add_page.update(cx, SettingsPluginsPage::open_add));

	sheet(cx).flex().flex_col().w_full().p(px(8.)).children(rows).child(add_row).into_any_element()
}

fn draw_plugin_sheet(
	page: &Entity<SettingsPluginsPage>,
	plugin: &InstalledPluginRecord,
	listed: &[ListedPluginRecord],
	teacher: &str,
	(asking_remove, installing, error): (bool, Option<&str>, Option<SharedString>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let InstalledPluginState::Loaded(loaded) = &plugin.state else {
		return div().into_any_element();
	};
	let toggle_page = page.clone();
	let toggle_id = plugin.id.clone();
	let enable_sw = switch(
		PAGE,
		"plugin-enabled",
		loaded.enabled,
		format!("Enable {}", loaded.name),
		Rc::new(move |next, _, cx| toggle_page.update(cx, |p, cx| p.toggle_enabled(toggle_id.clone(), next, cx))),
		window,
		cx,
	);
	let about = plugin_line(&loaded.description, &loaded.network, &loaded.uses, teacher);
	let setting_rows: Vec<AnyElement> = loaded
		.settings
		.iter()
		.enumerate()
		.map(|(i, spec)| draw_setting_row(page, plugin, spec, loaded.values.get(&spec.key), i, window, cx))
		.collect();
	let settings_box = (!setting_rows.is_empty()).then(|| {
		let mut box_el = v_flex().w_full().children(setting_rows);
		if !loaded.enabled {
			box_el = box_el.opacity(0.55);
		}
		box_el
	});

	let has_update = update_for_plugin(plugin, listed).is_some();
	let foot = draw_plugin_footer(page, plugin, (&loaded.version, &loaded.author), has_update, asking_remove, installing, cx);
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "sheet-error").wraps());

	sheet(cx)
		.id(reg("settings-plugins:sheet"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(
			h_flex()
				.w_full()
				.min_h(px(48.))
				.items_center()
				.justify_between()
				.gap(px(16.))
				.child(Words::new(loaded.name.clone(), Role::Display, tokens.text.one).named(PAGE, "sheet-title").wraps())
				.child(enable_sw),
		)
		.child(Words::new(about, Role::Ui, tokens.text.two).named(PAGE, "sheet-about").wraps())
		.children(settings_box)
		.children(err_el)
		.child(foot)
		.test_support()
		.into_any_element()
}

fn draw_setting_row(
	page: &Entity<SettingsPluginsPage>,
	plugin: &InstalledPluginRecord,
	spec: &PluginSettingSpec,
	current: Option<&Json>,
	index: usize,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let val = current.unwrap_or(&spec.default);
	let thing = format!("setting-{index}");
	let control: AnyElement = match &spec.kind {
		PluginSettingKind::Toggle => {
			let on = val.as_bool().unwrap_or(false);
			let p = page.clone();
			let pid = plugin.id.clone();
			let key = spec.key.clone();
			switch(PAGE, &thing, on, spec.label.clone(), Rc::new(move |next, _, cx| p.update(cx, |s, cx| s.set_setting_value(pid.clone(), key.clone(), Json::from(next), cx))), window, cx)
		}
		PluginSettingKind::Choice(opts) if fits_side_by_side(opts, window, cx) => {
			let cur = val.as_str().unwrap_or_default();
			let picked = opts.iter().position(|o| o == cur).unwrap_or(0);
			let choice_opts = opts.iter().enumerate().map(|(j, o)| ChoiceOption { id: format!("opt-{index}-{j}").into(), label: o.clone().into() }).collect();
			let opts_owned = opts.clone();
			let p = page.clone();
			let pid = plugin.id.clone();
			let key = spec.key.clone();
			segmented(
				&format!("plugin-seg-{}-{index}", plugin.id),
				PAGE,
				choice_opts,
				picked,
				Rc::new(move |idx, _, cx| {
					if let Some(chosen) = opts_owned.get(idx) {
						p.update(cx, |s, cx| s.set_setting_value(pid.clone(), key.clone(), Json::from(chosen.as_str()), cx));
					}
				}),
				window,
				cx,
			)
		}
		PluginSettingKind::Choice(opts) => {
			let cur = val.as_str().unwrap_or_default();
			let picked = opts.iter().position(|o| o == cur);
			let choice_opts = opts.iter().enumerate().map(|(j, o)| ChoiceOption { id: format!("sel-{index}-{j}").into(), label: o.clone().into() }).collect();
			let opts_owned = opts.clone();
			let p = page.clone();
			let pid = plugin.id.clone();
			let key = spec.key.clone();
			div()
				.w(px(210.))
				.flex_none()
				.child(select(
					SelectSpec { id: format!("plugin-sel-{}-{index}", plugin.id).into(), page: PAGE, thing: thing.clone().into(), name: spec.label.clone().into(), placeholder: "Choose".into(), options: choice_opts, picked },
					Rc::new(move |idx, _, cx| {
						if let Some(chosen) = opts_owned.get(idx) {
							p.update(cx, |s, cx| s.set_setting_value(pid.clone(), key.clone(), Json::from(chosen.as_str()), cx));
						}
					}),
					window,
					cx,
				))
				.into_any_element()
		}
		PluginSettingKind::Text | PluginSettingKind::Number { .. } => {
			let initial = setting_text_value(plugin, &spec.key, &spec.default);
			let input = page.update(cx, |s, cx| s.ensure_text_input(&plugin.id, &spec.key, spec.kind.clone(), initial, window, cx));
			let save_page = page.clone();
			let pid = plugin.id.clone();
			let key = spec.key.clone();
			let kind = spec.kind.clone();
			let save_btn = keys::quiet(PAGE, &format!("{thing}-save"), "Save", cx)
				.aria_label(format!("Save, {}", spec.label))
				.on_click(move |_, _, cx| save_page.update(cx, |s, cx| s.save_field_setting(pid.clone(), key.clone(), kind.clone(), cx)));
			h_flex()
				.w(CONTROL_WIDTH)
				.flex_none()
				.items_center()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(field(PAGE, &thing, spec.label.clone(), &input, None, window, cx)))
				.child(save_btn)
				.into_any_element()
		}
	};
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(24.))
		.py(px(14.))
		.child(div().flex_1().min_w_0().child(Words::new(spec.label.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("{thing}-label")).wraps()))
		.child(control)
		.into_any_element()
}

/// Whether the options of a choice are drawn side by side: few of them, and short enough to leave
/// the setting's own name its room.
fn fits_side_by_side(options: &[String], window: &Window, cx: &App) -> bool {
	options.len() <= SEGMENTED_MAX && options.iter().map(|option| width_of(option, Role::Key, window, cx) + OPTION_SIDE * 2.).sum::<Pixels>() <= CONTROL_WIDTH
}

fn draw_plugin_footer(
	page: &Entity<SettingsPluginsPage>,
	plugin: &InstalledPluginRecord,
	(version, author): (&str, &str),
	has_update: bool,
	asking_remove: bool,
	installing: Option<&str>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	if asking_remove {
		return draw_remove_confirm(page, plugin, cx);
	}
	let meta = match (version.is_empty(), author.is_empty()) {
		(false, false) => format!("{version} by {author}"),
		(false, true) => version.to_owned(),
		(true, false) => author.to_owned(),
		(true, true) => String::new(),
	};
	let folder = plugin.folder.clone();
	let show_page = page.clone();
	let show_btn = keys::quiet(PAGE, "show-folder", "Show folder", cx).on_click(move |_, _, cx| show_page.update(cx, |s, cx| s.reveal_plugin_folder(&folder, cx)));
	let updating = installing == Some(plugin.id.as_str());
	let update_btn = has_update.then(|| {
		let p = page.clone();
		let id = plugin.id.clone();
		let mut btn = keys::plain(PAGE, "update-plugin", if updating { "Updating…" } else { "Update" }, cx);
		if installing.is_some() {
			btn = btn.disabled(true);
		} else {
			btn = btn.on_click(move |_, _, cx| p.update(cx, |s, cx| s.install_from_catalog(id.clone(), cx)));
		}
		btn
	});
	let ask_page = page.clone();
	// A finished update would put back a plugin removed while it ran.
	let remove_btn = keys::plain(PAGE, "remove-plugin", "Remove", cx).disabled(updating).on_click(move |_, _, cx| {
		ask_page.update(cx, |s, cx| {
			s.clear_error();
			s.asking_remove = true;
			cx.notify();
		});
	});
	h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap_x(px(24.))
		.gap_y(px(12.))
		.pt(px(24.))
		.child(div().min_w_0().max_w_full().child(Words::new(meta, Role::Ui, tokens.text.two).named(PAGE, "plugin-meta").cut()))
		.child(h_flex().flex_none().items_center().gap(px(8.)).children(update_btn).child(show_btn).child(remove_btn))
		.into_any_element()
}
