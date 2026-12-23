//! Quiet host view for a Space plugin tab (`Place::Plugin { space, plugin }`).
//! The plugin itself runs on demand in `browser::PluginSession`'s dedicated Wry `PageWindow`;
//! this tab shows its title, what it does and uses, live window status, and Open/Focus/Close controls.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, px};

use crate::derive::settings_plugins::plugin_line;
use crate::kit::corner_room;
use crate::frame::Frame;
use crate::kit::keys;
use crate::kit::gone;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::lesson_bar::{LessonBar, PluginWindowStatus};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;

const PAGE: &str = "plugin-tab";

/// Everything needed to compose a Space plugin tab.
pub(crate) struct PluginTabModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) bar: Option<Entity<LessonBar>>,
	pub(crate) space_id: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) plugin_id: SharedString,
	pub(crate) teacher: SharedString,
}

/// Renders the Space plugin tab host view, or `"This page doesn't exist."` when the plugin is
/// uninstalled or switched off.
pub(crate) fn plugin_tab(model: &PluginTabModel, room: Room, cx: &mut App) -> AnyElement {
	let Some(bar_entity) = &model.bar else {
		return gone::gone(&model.frame);
	};
	let (shown, status) = {
		let bar = bar_entity.read(cx);
		let shown = bar.space_plugin(&model.plugin_id).cloned();
		let status = bar.space_plugin_status(&model.plugin_id, &model.space_id);
		(shown, status)
	};
	let Some(shown) = shown else {
		return gone::gone(&model.frame);
	};

	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);

	let (status_line, status_color) = match &status {
		PluginWindowStatus::Closed => (SharedString::from("Opens in its own window so the browser uses no memory until needed."), tokens.text.two),
		PluginWindowStatus::Opening => (SharedString::from("Opening plugin window…"), tokens.text.two),
		PluginWindowStatus::Open => (SharedString::from(format!("{} is open in its own window.", shown.name)), tokens.status.right),
		PluginWindowStatus::Failed(why) => (SharedString::from(format!("{} didn't load: {why}", shown.name)), tokens.error_ink()),
	};

	let (open_bar, pid, sid, sname) = (bar_entity.clone(), shown.id.clone(), model.space_id.clone(), model.space_name.clone());
	let primary_label = match status {
		PluginWindowStatus::Open | PluginWindowStatus::Opening => "Focus window",
		PluginWindowStatus::Failed(_) => "Try again",
		PluginWindowStatus::Closed => "Open window",
	};
	let primary_btn = keys::main(PAGE, "open", primary_label, cx).on_click(move |_, _, cx| {
		open_bar.update(cx, |bar, cx| bar.open_space_plugin(&pid, &sid, &sname, true, cx));
	});

	let close_btn = matches!(status, PluginWindowStatus::Open | PluginWindowStatus::Opening).then(|| {
		let close_bar = bar_entity.clone();
		keys::quiet(PAGE, "close", "Close window", cx).on_click(move |_, _, cx| {
			close_bar.update(cx, LessonBar::close_space_plugin);
		})
	});

	let card = crate::kit::sheet::sheet(cx)
		.id(reg("plugin-tab:card"))
		.flex()
		.flex_col()
		.w_full()
		.max_w(px(560.))
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new(shown.name.clone(), Role::Display, tokens.text.one).named(PAGE, "name").wraps())
				.children(shown.summary.map(|sum| Words::new(plugin_line(&sum, &shown.network, &shown.uses, &model.teacher), Role::Body, tokens.text.two).named(PAGE, "summary").wraps())),
		)
		.child(Words::new(status_line, Role::Ui, status_color).named(PAGE, "status").wraps())
		.child(h_flex().w_full().flex_wrap().items_center().gap(px(8.)).child(primary_btn).children(close_btn))
		.test_support();

	v_flex()
		.id(reg_fills(&format!("scroll:plugin-tab:{}", room.width.name()), "fills the plugin tab area height"))
		.size_full()
		.min_w_0()
		.overflow_y_scroll()
		.px(side)
		.pt(px(24.))
		.pb(px(64.))
		.items_center()
		.child(card)
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}
