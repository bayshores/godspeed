//! Secondary sheets for Settings → Plugins: add-plugin catalog, broken plugin details, empty
//! state, and inline plugin removal confirmation.

use std::path::Path;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, div, px};

use super::settings_plugins::PAGE;
use crate::derive::settings_agent::{addable_plugins, plugin_line};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::settings_plugins::SettingsPluginsPage;
use crate::records::settings_plugins::{InstalledPluginRecord, ListedPluginRecord};

#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "used by Settings Plugins; verified in layout_check::screens_settings_agent"))]
pub(super) fn draw_empty_sheet(page: &Entity<SettingsPluginsPage>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let add_page = page.clone();
	v_flex()
		.id(reg("settings-plugins:empty"))
		.w_full()
		.p(px(28.))
		.gap(px(12.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.hover)
		.child(Words::new("No plugins yet.", Role::Section, tokens.text.one).named(PAGE, "empty-title"))
		.child(Words::new("Add a plugin from godspeed's reviewed list or from a folder on your computer.", Role::Body, tokens.text.two).named(PAGE, "empty-body").wraps())
		.child(h_flex().pt(px(4.)).child(keys::plain(PAGE, "empty-add", "Add a plugin", cx).on_click(move |_, _, cx| add_page.update(cx, SettingsPluginsPage::open_add))))
		.test_support()
		.into_any_element()
}

#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "used by Settings Plugins; verified in layout_check::screens_settings_agent"))]
pub(super) fn draw_remove_confirm(page: &Entity<SettingsPluginsPage>, plugin: &InstalledPluginRecord, is_busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let cancel_page = page.clone();
	let confirm_page = page.clone();
	let id = plugin.id.clone();
	let keep = keys::quiet(PAGE, "remove-keep", "Keep", cx).on_click(move |_, _, cx| {
		cancel_page.update(cx, |s, cx| {
			s.asking_remove = false;
			cx.notify();
		});
	});
	let mut rm = keys::danger(PAGE, "remove-confirm", if is_busy { "Removing..." } else { "Remove" }, cx);
	if is_busy {
		rm = rm.opacity(0.5);
	} else {
		rm = rm.on_click(move |_, _, cx| confirm_page.update(cx, |s, cx| s.confirm_remove(id.clone(), cx)));
	}
	v_flex()
		.w_full()
		.pt(px(12.))
		.gap(px(10.))
		.child(div().w_full().h(px(1.)).bg(tokens.surface.track))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(12.))
				.child(
					Words::new(format!("Remove {}? Its settings are deleted.", plugin.display_name()), Role::Body, tokens.text.one)
						.named(PAGE, "remove-question")
						.wraps(),
				)
				.child(h_flex().flex_none().gap(px(8.)).child(keep).child(rm)),
		)
		.into_any_element()
}

#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "used by Settings Plugins; verified in layout_check::screens_settings_agent"))]
pub(super) fn draw_broken_sheet(
	page: &Entity<SettingsPluginsPage>,
	plugin: &InstalledPluginRecord,
	load_err: &str,
	asking_remove: bool,
	busy: Option<&str>,
	error: Option<SharedString>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let folder = plugin.folder.clone();
	let foot = if asking_remove {
		draw_remove_confirm(page, plugin, busy.is_some(), cx)
	} else {
		let show_btn = keys::quiet(PAGE, "broken-folder", "Show folder", cx).on_click(move |_, _, cx| cx.reveal_path(Path::new(&folder)));
		let ask_page = page.clone();
		let rm_btn = keys::quiet(PAGE, "broken-remove", "Remove", cx).on_click(move |_, _, cx| {
			ask_page.update(cx, |s, cx| {
				s.asking_remove = true;
				cx.notify();
			});
		});
		h_flex().w_full().justify_end().gap(px(8.)).child(show_btn).child(rm_btn).into_any_element()
	};
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "broken-action-error").wraps());
	v_flex()
		.id(reg("settings-plugins:broken"))
		.w_full()
		.p(px(22.))
		.gap(px(14.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.hover)
		.child(Words::new(plugin.id.clone(), Role::Section, tokens.text.one).named(PAGE, "broken-title"))
		.child(Words::new("This plugin couldn't load.", Role::Body, tokens.status.wrong).named(PAGE, "broken-label"))
		.child(Words::new(load_err.to_owned(), Role::Code, tokens.text.two).named(PAGE, "broken-reason").wraps())
		.children(err_el)
		.child(foot)
		.test_support()
		.into_any_element()
}

#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "used by Settings Plugins; verified in layout_check::screens_settings_agent"))]
pub(super) fn draw_add_sheet(
	page: &Entity<SettingsPluginsPage>,
	installed: &[InstalledPluginRecord],
	listed: &[ListedPluginRecord],
	teacher: &str,
	busy: Option<&str>,
	error: Option<SharedString>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let addable = addable_plugins(listed, installed);
	let catalog_rows: Vec<AnyElement> = addable
		.iter()
		.enumerate()
		.map(|(i, entry)| {
			let p = page.clone();
			let id = entry.id.clone();
			let adding = busy == Some(entry.id.as_str());
			let mut add_btn = keys::plain(PAGE, &format!("catalog-add-{i}"), if adding { "Adding..." } else { "Add" }, cx);
			if busy.is_some() {
				add_btn = add_btn.opacity(0.5);
			} else {
				add_btn = add_btn.on_click(move |_, _, cx| p.update(cx, |s, cx| s.install_from_catalog(id.clone(), cx)));
			}
			let line = plugin_line(&entry.description, &entry.network, &entry.uses, teacher);
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(14.))
				.p(px(12.))
				.rounded(tokens.radius.row)
				.bg(tokens.surface.page)
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(3.))
						.child(Words::new(entry.name.clone(), Role::Body, tokens.text.one).named(PAGE, &format!("catalog-name-{i}")))
						.child(Words::new(line, Role::Ui, tokens.text.two).named(PAGE, &format!("catalog-about-{i}")).wraps()),
				)
				.child(add_btn)
				.into_any_element()
		})
		.collect();

	let catalog_body: AnyElement = if catalog_rows.is_empty() {
		Words::new("All listed plugins are already installed.", Role::Ui, tokens.text.three).named(PAGE, "catalog-empty").wraps().into_any_element()
	} else {
		v_flex().w_full().gap(px(8.)).children(catalog_rows).into_any_element()
	};

	let folder_page = page.clone();
	let mut choose_btn = keys::plain(PAGE, "folder-choose", if busy == Some("folder") { "Adding..." } else { "Choose" }, cx);
	if busy.is_some() {
		choose_btn = choose_btn.opacity(0.5);
	} else {
		choose_btn = choose_btn.on_click(move |_, _, cx| folder_page.update(cx, SettingsPluginsPage::pick_folder_dialog));
	}
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "add-error").wraps());

	v_flex()
		.id(reg("settings-plugins:add"))
		.w_full()
		.p(px(22.))
		.gap(px(16.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.hover)
		.child(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new("Add a plugin", Role::Section, tokens.text.one).named(PAGE, "add-title"))
				.child(Words::new("Checked by godspeed.", Role::Ui, tokens.text.two).named(PAGE, "add-subtitle")),
		)
		.child(catalog_body)
		.children(err_el)
		.child(
			v_flex()
				.w_full()
				.pt(px(12.))
				.gap(px(10.))
				.child(div().w_full().h(px(1.)).bg(tokens.surface.track))
				.child(
					h_flex()
						.w_full()
						.items_center()
						.justify_between()
						.gap(px(12.))
						.child(
							v_flex()
								.flex_1()
								.min_w_0()
								.gap(px(2.))
								.child(Words::new("From a folder", Role::Body, tokens.text.one).named(PAGE, "from-folder-title"))
								.child(Words::new("Install a plugin from a folder on your computer.", Role::Ui, tokens.text.three).named(PAGE, "from-folder-hint").wraps()),
						)
						.child(choose_btn),
				),
		)
		.test_support()
		.into_any_element()
}
