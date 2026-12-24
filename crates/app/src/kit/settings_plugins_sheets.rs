//! Secondary sheets for Settings → Plugins: add-plugin catalog, broken plugin details, empty
//! state, and inline plugin removal confirmation.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, px};

use super::settings_plugins::PAGE;
use crate::derive::settings_plugins::{addable_plugins, plugin_line};
use crate::kit::error_line::error_line;
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::settings_plugins::SettingsPluginsPage;
use crate::records::Read;
use crate::records::settings_plugins::{InstalledPluginRecord, ListedPluginRecord};

pub(super) fn draw_empty_sheet(page: &Entity<SettingsPluginsPage>, error: Option<SharedString>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "empty-error").wraps());
	let add_page = page.clone();
	sheet(cx)
		.id(reg("settings-plugins:empty"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(Words::new("No plugins yet.", Role::Display, tokens.text.one).named(PAGE, "empty-title"))
		.child(Words::new("Add a plugin from godspeed's reviewed list or from a folder on your computer.", Role::Body, tokens.text.two).named(PAGE, "empty-body").wraps())
		.children(err_el)
		.child(h_flex().pt(px(4.)).child(keys::plain(PAGE, "empty-add", "Add a plugin", cx).on_click(move |_, _, cx| add_page.update(cx, SettingsPluginsPage::open_add))))
		.test_support()
		.into_any_element()
}

pub(super) fn draw_remove_confirm(page: &Entity<SettingsPluginsPage>, plugin: &InstalledPluginRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let busy = page.read(cx).busy.as_deref();
	let cancel_page = page.clone();
	let confirm_page = page.clone();
	let id = plugin.id.clone();
	let keep = keys::quiet(PAGE, "remove-keep", "Keep", cx).on_click(move |_, _, cx| {
		cancel_page.update(cx, |s, cx| {
			s.asking_remove = false;
			cx.notify();
		});
	});
	let mut rm = keys::danger(PAGE, "remove-confirm", if busy == Some(plugin.id.as_str()) { "Removing…" } else { "Remove" }, cx);
	if busy.is_some() {
		rm = rm.disabled(true);
	} else {
		rm = rm.on_click(keys::once(move |_, cx| confirm_page.update(cx, |s, cx| s.confirm_remove(id.clone(), cx))));
	}
	v_flex()
		.w_full()
		.pt(px(16.))
		.gap(px(10.))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(12.))
				.child(
					Words::new(format!("Remove {}? Its settings and everything it saved are deleted.", plugin.display_name()), Role::Body, tokens.text.one)
						.named(PAGE, "remove-question")
						.wraps(),
				)
				.child(h_flex().flex_none().gap(px(8.)).child(keep).child(rm)),
		)
		.into_any_element()
}

pub(super) fn draw_broken_sheet(
	page: &Entity<SettingsPluginsPage>,
	plugin: &InstalledPluginRecord,
	load_err: &str,
	asking_remove: bool,
	error: Option<SharedString>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let folder = plugin.folder.clone();
	let foot = if asking_remove {
		draw_remove_confirm(page, plugin, cx)
	} else {
		let show_page = page.clone();
		let show_btn = keys::quiet(PAGE, "broken-folder", "Show folder", cx).on_click(move |_, _, cx| show_page.update(cx, |s, cx| s.reveal_plugin_folder(&folder, cx)));
		let ask_page = page.clone();
		let rm_btn = keys::quiet(PAGE, "broken-remove", "Remove", cx).on_click(move |_, _, cx| {
			ask_page.update(cx, |s, cx| {
				s.asking_remove = true;
				cx.notify();
			});
		});
		h_flex().w_full().justify_end().gap(px(8.)).child(show_btn).child(rm_btn).into_any_element()
	};
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "broken-action-error").wraps());
	sheet(cx)
		.id(reg("settings-plugins:broken"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(Words::new(plugin.id.clone(), Role::Display, tokens.text.one).named(PAGE, "broken-title").wraps())
		.child(Words::new("This plugin couldn't load.", Role::Body, tokens.error_ink()).named(PAGE, "broken-label"))
		.child(Words::new(load_err.to_owned(), Role::Code, tokens.text.two).named(PAGE, "broken-reason").wraps())
		.children(err_el)
		.child(foot)
		.test_support()
		.into_any_element()
}

/// The listed plugins still to add, each with its Add key, or that every one is installed.
fn draw_catalog(page: &Entity<SettingsPluginsPage>, addable: &[&ListedPluginRecord], teacher: &str, installing: Option<&str>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if addable.is_empty() {
		return Words::new("All listed plugins are already installed.", Role::Ui, tokens.text.three).named(PAGE, "catalog-empty").wraps().into_any_element();
	}
	let catalog_rows: Vec<AnyElement> = addable
		.iter()
		.enumerate()
		.map(|(i, entry)| {
			let p = page.clone();
			let id = entry.id.clone();
			let adding = installing == Some(entry.id.as_str());
			let add_words = if adding { "Adding…" } else { "Add" };
			let mut add_btn = keys::plain(PAGE, &format!("catalog-add-{i}"), add_words, cx).aria_label(format!("{add_words} {}", entry.name));
			if installing.is_some() {
				add_btn = add_btn.disabled(true);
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
				.bg(tokens.surface.well)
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
	v_flex().w_full().gap(px(8.)).children(catalog_rows).into_any_element()
}

/// The Add sheet: the catalog as far as it is read, and a plugin from a folder, which needs no
/// catalog and so shows also while it loads or after it failed.
pub(super) fn draw_add_sheet(
	page: &Entity<SettingsPluginsPage>,
	installed: &[InstalledPluginRecord],
	listed: &Read<Vec<ListedPluginRecord>>,
	teacher: &str,
	(installing, error): (Option<&str>, Option<SharedString>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let catalog_body = match listed {
		Read::Ready(listed) => draw_catalog(page, &addable_plugins(listed, installed), teacher, installing, cx),
		Read::Waiting { .. } => Words::new("Loading plugins…", Role::Ui, cx.look().tokens.text.three).named(PAGE, "catalog-loading").into_any_element(),
		Read::Failed(_) => {
			let retry_page = page.clone();
			error_line(PAGE, "catalog-error", "Couldn't load the plugin list.", move |_, cx| retry_page.update(cx, SettingsPluginsPage::reload_listed), window, cx)
		}
	};
	let tokens = &cx.look().tokens;

	let folder_page = page.clone();
	let mut choose_btn = keys::plain(PAGE, "folder-choose", if installing == Some("folder") { "Adding…" } else { "Choose" }, cx);
	if installing.is_some() {
		choose_btn = choose_btn.disabled(true);
	} else {
		choose_btn = choose_btn.on_click(move |_, _, cx| folder_page.update(cx, SettingsPluginsPage::pick_folder_dialog));
	}
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "add-error").wraps());

	sheet(cx)
		.id(reg("settings-plugins:add"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(16.))
		.child(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new("Add a plugin", Role::Display, tokens.text.one).named(PAGE, "add-title"))
				.child(Words::new("Checked by godspeed.", Role::Ui, tokens.text.two).named(PAGE, "add-subtitle")),
		)
		.child(catalog_body)
		.children(err_el)
		.child(
			v_flex()
				.w_full()
				.pt(px(16.))
				.gap(px(10.))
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
