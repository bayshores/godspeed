//! Quiet's Settings shell (`Place::Settings`):
//! - Linear-style Quiet Settings sidebar on wide rooms (`<- Back` + General, Appearance, Teacher,
//!   Teaching, Plugins with sliding active fill) and horizontal tab strip on narrow rooms.
//! - Right scrolling content pane rendering General, Appearance (full parity), Teacher, Teaching
//!   (including the full-page Instructions editor), and Plugins.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use crate::derive::settings_agent::SETTINGS_TWO_COL_MIN;
use crate::frame::{Frame, act};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::placeholder::block;
use crate::kit::settings::PAGE;
use crate::kit::settings::appearance::appearance_section;
use crate::kit::settings::general::general_section;
use crate::kit::settings_plugins;
use crate::kit::settings_teacher;
use crate::kit::settings_teaching;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::fill;
use crate::pages::settings::{SettingsPage, SettingsSection};
use crate::records::Read;
use crate::updater::UpdateSnapshot;

/// Everything needed to render Settings for a room.
pub(crate) struct SettingsModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<SettingsPage>,
	pub(crate) text_size: f32,
	pub(crate) update_snapshot: Option<UpdateSnapshot>,
}

/// Renders the Quiet Settings page.
pub(crate) fn settings(model: &SettingsModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let (section, record, error, teacher, teaching, plugins) = {
		let s = model.page.read(cx);
		(s.section, s.record.clone(), s.error.clone(), s.teacher.clone(), s.teaching.clone(), s.plugins.clone())
	};
	if section == SettingsSection::Teaching && teaching.read(cx).open_instructions_area.is_some() {
		return settings_teaching::draw(&teaching, room, window, cx);
	}
	let side = cx.look().tokens.space.page_side.at(room.width);
	let wide_shell = room.size.width >= px(820.);
	let wide_appearance = room.size.width >= px(1060.);
	let pane_width = if wide_shell { room.size.width - px(200.) } else { room.size.width };
	let wide_two_col = pane_width >= px(SETTINGS_TWO_COL_MIN);

	let content: AnyElement = match &record {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.gap(px(16.))
			.child(block(px(360.), px(44.), cx))
			.child(block(px(560.), px(140.), cx))
			.child(block(px(560.), px(140.), cx))
			.into_any_element(),
		Read::Failed(_) => {
			let p = model.page.clone();
			let text_two = cx.look().tokens.text.two;
			v_flex()
				.w_full()
				.gap(px(12.))
				.child(Words::new("Settings could not be loaded.", Role::Body, text_two).named(PAGE, "load-failed"))
				.child(h_flex().child(keys::plain(PAGE, "retry", "Try again", cx).on_click(move |_, _, cx| p.update(cx, SettingsPage::reload))))
				.into_any_element()
		}
		Read::Ready(snap) => {
			let section_body = match section {
				SettingsSection::General => general_section(&model.page, snap, model.update_snapshot.as_ref(), window, cx),
				SettingsSection::Appearance => appearance_section(&model.page, snap, model.text_size, wide_appearance, window, cx),
				SettingsSection::Teacher => settings_teacher::draw_section(&teacher, window, cx),
				SettingsSection::Teaching => settings_teaching::draw_section(&teaching, wide_two_col, window, cx),
				SettingsSection::Plugins => settings_plugins::draw_section(&plugins, wide_two_col, window, cx),
			};
			let tokens = &cx.look().tokens;
			let err_el = error.map(|msg| {
				div()
					.w_full()
					.p(px(10.))
					.rounded(tokens.radius.row)
					.bg(tokens.surface.hover)
					.child(Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "save-error").wraps())
			});
			v_flex()
				.w_full()
				.gap(px(16.))
				.child(Words::new(section.label(), Role::Title, tokens.text.one).named(PAGE, "section-title"))
				.children(err_el)
				.child(section_body)
				.into_any_element()
		}
	};

	let scroll_body = v_flex()
		.id(reg_fills(&format!("scroll:settings:{}", room.width.name()), "fills the settings pane height and scrolls"))
		.flex_1()
		.min_w_0()
		.h_full()
		.overflow_y_scroll()
		.px(side)
		.py(px(24.))
		.child(div().w_full().max_w(px(900.)).mx_auto().child(content))
		.test_support();

	if wide_shell {
		let nav = settings_sidebar(&model.frame, &model.page, section, window, cx);
		h_flex().size_full().min_w_0().min_h_0().child(nav).child(scroll_body).into_any_element()
	} else {
		let strip = settings_top_strip(&model.frame, &model.page, section, side, window, cx);
		v_flex().size_full().min_w_0().min_h_0().child(strip).child(scroll_body).into_any_element()
	}
}

fn settings_sidebar(frame: &Entity<Frame>, page: &Entity<SettingsPage>, active: SettingsSection, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let back = Key::new(ctl(PAGE, "back"), KeyKind::Flat)
		.w_full()
		.h(tokens.size.nav_row)
		.px(px(8.))
		.gap(px(6.))
		.child(Icon::new(IconName::ChevronLeft).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Back", Role::Ui, tokens.text.two).named(PAGE, "back"))
		.on_click(act(frame, window, Frame::back));

	let rows: Vec<AnyElement> = SettingsSection::ALL
		.iter()
		.map(|&sec| {
			let picked = sec == active;
			let fg = if picked { tokens.text.one } else { tokens.text.two };
			let p = page.clone();
			Key::new(ctl(PAGE, &format!("nav-{}", sec.id())), KeyKind::Flat)
				.slid(picked)
				.w_full()
				.h(tokens.size.nav_row)
				.px(px(10.))
				.child(Words::new(sec.label(), Role::Ui, fg).named(PAGE, &format!("nav-lbl-{}", sec.id())))
				.on_click(move |_, _, cx| p.update(cx, |p, cx| p.select_section(sec, cx)))
				.into_any_element()
		})
		.collect();
	let picked_idx = SettingsSection::ALL.iter().position(|s| *s == active);
	let (tone, nav_bg) = (tokens.surface.selected, tokens.surface.hover);
	let list = fill::sliding("settings-nav", v_flex().w_full().gap(px(2.)).children(rows), picked_idx, tone, window, cx);

	v_flex()
		.id(reg_fills("settings:nav", "fills the settings sidebar height beside the content"))
		.w(px(200.))
		.h_full()
		.flex_none()
		.p(px(12.))
		.gap(px(12.))
		.bg(nav_bg)
		.child(back)
		.child(list)
		.test_support()
		.into_any_element()
}

fn settings_top_strip(frame: &Entity<Frame>, page: &Entity<SettingsPage>, active: SettingsSection, side: gpui_kit::Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let back = keys::icon(PAGE, "back", IconName::ChevronLeft, "Back", cx).on_click(act(frame, window, Frame::back));
	let tabs: Vec<AnyElement> = SettingsSection::ALL
		.iter()
		.map(|&sec| {
			let picked = sec == active;
			let fg = if picked { tokens.text.one } else { tokens.text.two };
			let p = page.clone();
			Key::new(ctl(PAGE, &format!("nav-{}", sec.id())), KeyKind::Flat)
				.slid(picked)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.child(Words::new(sec.label(), Role::Ui, fg).named(PAGE, &format!("nav-lbl-{}", sec.id())))
				.on_click(move |_, _, cx| p.update(cx, |p, cx| p.select_section(sec, cx)))
				.into_any_element()
		})
		.collect();
	let picked_idx = SettingsSection::ALL.iter().position(|s| *s == active);
	let tone = tokens.surface.selected;
	let strip = fill::sliding("settings-nav-top", h_flex().gap(px(2.)).children(tabs), picked_idx, tone, window, cx);

	h_flex()
		.id(reg("settings:nav-top"))
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.px(side)
		.pt(px(12.))
		.child(back)
		.child(strip)
		.test_support()
		.into_any_element()
}
