//! Quiet UI for Settings → Plugins: 2-column installed plugin list + `+ Add` and the
//! manifest-driven `PluginSheet` (`Toggle` / `Choice` / `Text` / `Number`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_json::Json;

use super::settings_plugins_sheets::{draw_add_sheet, draw_broken_sheet, draw_empty_sheet, draw_remove_confirm};
#[cfg(all(test, target_os = "macos"))]
use crate::derive::settings_agent::SETTINGS_TWO_COL_MIN;
use crate::derive::settings_agent::{SEGMENTED_MAX, plugin_line, update_for_plugin};
use crate::kit::choice::{ChoiceOption, SelectSpec, segmented, select, switch};
use crate::kit::error_line::error_line;
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
#[cfg(all(test, target_os = "macos"))]
use crate::look::compose::Room;
use crate::pages::settings_plugins::{SettingsPluginsPage, setting_text_value};
use crate::records::Read;
use crate::records::settings_plugins::{InstalledPluginRecord, InstalledPluginState, ListedPluginRecord, PluginSettingKind, PluginSettingSpec};

pub(super) const PAGE: &str = "settings-plugins";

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
	let (plugins, listed, picked_id, show_add, asking_remove, busy, error, teacher) = {
		let s = page.read(cx);
		(
			s.plugins.clone(),
			s.listed.clone(),
			s.picked_id.clone(),
			s.show_add,
			s.asking_remove,
			s.busy.clone(),
			s.error.clone(),
			s.teacher_name.clone(),
		)
	};
	let installed = match plugins {
		Read::Ready(items) => items,
		Read::Waiting { .. } => {
			return Words::new("Loading plugins...", Role::Body, cx.look().tokens.text.two).named(PAGE, "loading").into_any_element();
		}
		Read::Failed(_) => {
			let retry_page = page.clone();
			return error_line(PAGE, "load-error", "Couldn't load plugins.", move |_, cx| retry_page.update(cx, SettingsPluginsPage::reload), cx);
		}
	};

	let nav = draw_plugin_list(page, &installed, picked_id.as_deref(), show_add, cx);
	let detail: AnyElement = if show_add {
		draw_add_sheet(page, &installed, &listed, &teacher, busy.as_deref(), error, cx)
	} else if let Some(plugin) = picked_id.as_deref().and_then(|id| installed.iter().find(|p| p.id == id)) {
		match &plugin.state {
			InstalledPluginState::Loaded(_) => draw_plugin_sheet(page, plugin, &listed, &teacher, (asking_remove, busy.as_deref(), error), window, cx),
			InstalledPluginState::Broken { error: load_err } => draw_broken_sheet(page, plugin, load_err, asking_remove, busy.as_deref(), error, cx),
		}
	} else {
		draw_empty_sheet(page, cx)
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
			let click_page = page.clone();
			let id = plugin.id.clone();
			let badge = if matches!(plugin.state, InstalledPluginState::Broken { .. }) {
				Some(("Broken", if active { tokens.text.one } else { tokens.status.wrong }))
			} else if plugin.is_disabled() {
				Some(("Off", if active { tokens.text.one } else { tokens.text.three }))
			} else {
				None
			};
			let color = if active { tokens.text.one } else { tokens.text.two };
			let mut row = Key::new(ctl(PAGE, &format!("plugin-row-{i}")), KeyKind::Flat)
				.selected(active)
				.w_full()
				.h(tokens.size.nav_row)
				.px(px(12.))
				.justify_between()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().flex().child(Words::new(plugin.display_name().to_owned(), Role::Body, color).upright().named(PAGE, &format!("plugin-name-{i}")).cut()))
				.children(badge.map(|(label, tint)| Words::new(label, Role::Ui, tint).upright().named(PAGE, &format!("plugin-badge-{i}"))))
				.on_click(move |_, _, cx| click_page.update(cx, |p, cx| p.pick_plugin(id.clone(), cx)));
			if active {
				row = row.fill(tokens.surface.highlight);
			}
			row.into_any_element()
		})
		.collect();

	let add_page = page.clone();
	let mut add_row = Key::new(ctl(PAGE, "add-tab"), KeyKind::Flat)
		.selected(show_add)
		.w_full()
		.h(tokens.size.nav_row)
		.px(px(12.))
		.gap(px(8.))
		.child(Icon::new(IconName::Plus).size(px(14.)).text_color(if show_add { tokens.text.one } else { tokens.text.two }))
		.child(Words::new("Add", Role::Body, if show_add { tokens.text.one } else { tokens.text.two }).upright().named(PAGE, "add-tab-label"))
		.on_click(move |_, _, cx| add_page.update(cx, SettingsPluginsPage::open_add));
	if show_add {
		add_row = add_row.fill(tokens.surface.highlight);
	}

	let mut list = sheet(None, cx).flex().flex_col().w_full().p(px(8.)).gap(px(2.)).children(rows);
	if !installed.is_empty() {
		list = list.child(div().w_full().py(px(6.)).child(div().w_full().h(px(1.)).bg(tokens.surface.border)));
	}
	list.child(add_row).into_any_element()
}

fn draw_plugin_sheet(
	page: &Entity<SettingsPluginsPage>,
	plugin: &InstalledPluginRecord,
	listed: &[ListedPluginRecord],
	teacher: &str,
	(asking_remove, busy, error): (bool, Option<&str>, Option<SharedString>),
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
		let mut box_el = v_flex().w_full().gap(px(14.)).children(setting_rows);
		if !loaded.enabled {
			box_el = box_el.opacity(0.55);
		}
		box_el
	});

	let has_update = update_for_plugin(plugin, listed).is_some();
	let foot = draw_plugin_footer(page, plugin, (&loaded.version, &loaded.author), has_update, asking_remove, busy, cx);
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "sheet-error").wraps());

	sheet(None, cx)
		.id(reg("settings-plugins:sheet"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(18.))
		.child(
			v_flex()
				.w_full()
				.gap(px(6.))
				.child(
					h_flex()
						.w_full()
						.items_center()
						.justify_between()
						.gap(px(12.))
						.child(Words::new(loaded.name.clone(), Role::Display, tokens.text.one).named(PAGE, "sheet-title"))
						.child(enable_sw),
				)
				.child(Words::new(about, Role::Ui, tokens.text.two).named(PAGE, "sheet-about").wraps()),
		)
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
		PluginSettingKind::Choice(opts) if opts.len() <= SEGMENTED_MAX => {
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
					SelectSpec { id: format!("plugin-sel-{}-{index}", plugin.id).into(), page: PAGE, thing: thing.clone().into(), placeholder: "Choose".into(), options: choice_opts, picked },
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
				.on_click(move |_, _, cx| save_page.update(cx, |s, cx| s.save_field_setting(pid.clone(), key.clone(), kind.clone(), cx)));
			h_flex()
				.w(px(250.))
				.flex_none()
				.items_center()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(field(PAGE, &thing, &input, None, window, cx)))
				.child(save_btn)
				.into_any_element()
		}
	};
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(14.))
		.child(div().flex_1().min_w_0().child(Words::new(spec.label.clone(), Role::Body, tokens.text.one).named(PAGE, &format!("{thing}-label")).wraps()))
		.child(control)
		.into_any_element()
}

fn draw_plugin_footer(
	page: &Entity<SettingsPluginsPage>,
	plugin: &InstalledPluginRecord,
	(version, author): (&str, &str),
	has_update: bool,
	asking_remove: bool,
	busy: Option<&str>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	if asking_remove {
		return draw_remove_confirm(page, plugin, busy.is_some(), cx);
	}
	let meta = match (version.is_empty(), author.is_empty()) {
		(false, false) => format!("v{version} · {author}"),
		(false, true) => format!("v{version}"),
		(true, false) => author.to_owned(),
		(true, true) => String::new(),
	};
	let folder = plugin.folder.clone();
	let show_page = page.clone();
	let show_btn = keys::quiet(PAGE, "show-folder", "Show folder", cx).on_click(move |_, _, cx| show_page.update(cx, |s, cx| s.reveal_plugin_folder(&folder, cx)));
	let update_btn = has_update.then(|| {
		let p = page.clone();
		let id = plugin.id.clone();
		let mut btn = keys::plain(PAGE, "update-plugin", if busy == Some(plugin.id.as_str()) { "Updating..." } else { "Update" }, cx);
		if busy.is_some() {
			btn = btn.opacity(0.5);
		} else {
			btn = btn.on_click(move |_, _, cx| p.update(cx, |s, cx| s.install_from_catalog(id.clone(), cx)));
		}
		btn
	});
	let ask_page = page.clone();
	let remove_btn = keys::quiet(PAGE, "remove-plugin", "Remove", cx).on_click(move |_, _, cx| {
		ask_page.update(cx, |s, cx| {
			s.asking_remove = true;
			s.error = None;
			cx.notify();
		});
	});
	v_flex()
		.w_full()
		.pt(px(12.))
		.gap(px(10.))
		.child(div().w_full().h(px(1.)).bg(tokens.surface.border))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(12.))
				.child(Words::new(meta, Role::Count, tokens.text.three).named(PAGE, "plugin-meta"))
				.child(h_flex().flex_none().items_center().gap(px(8.)).children(update_btn).child(show_btn).child(remove_btn)),
		)
		.into_any_element()
}
