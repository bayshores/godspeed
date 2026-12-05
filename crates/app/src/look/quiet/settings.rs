//! Settings page (`Place::Settings`):
//! - `64 px` (`44 px` narrow) Literata Light `"Settings"` page title + horizontal tabs bar
//!   (`General`, `Appearance`, `Teaching`, `Plugins`, `Teacher`) on a `2 px` bottom rule.
//! - Scrolling body rendering sheet cards for General, Appearance, Teaching (including the
//!   full-page Instructions editor), Plugins, and Teacher.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use crate::kit::corner_room;
use crate::derive::settings_agent::SETTINGS_TWO_COL_MIN;
use crate::frame::Frame;
use crate::kit::keys;
use crate::kit::placeholder::block;
use crate::kit::settings::appearance::appearance_section;
use crate::kit::settings::general::general_section;
use crate::kit::settings::{PAGE, page_title, tab_key_bare, tab_row_sliding};
use crate::kit::settings_plugins;
use crate::kit::settings_teacher;
use crate::kit::settings_teaching;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::settings::{SettingsPage, SettingsSection};
use crate::records::Read;
use crate::updater::UpdateSnapshot;

/// Horizontal tab order for the Settings sections.
fn settings_tabs() -> [SettingsSection; 5] {
	let [general, appearance, teacher, teaching, plugins] = SettingsSection::ALL;
	[general, appearance, teaching, plugins, teacher]
}

/// Everything needed to render Settings for a room.
pub(crate) struct SettingsModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<SettingsPage>,
	pub(crate) text_size: f32,
	pub(crate) update_snapshot: Option<UpdateSnapshot>,
}

/// Renders the Settings page with horizontal tabs and sheet cards.
pub(crate) fn settings(model: &SettingsModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let _ = model.frame.entity_id();
	let (section, record, error, teacher, teaching, plugins) = {
		let s = model.page.read(cx);
		(s.section, s.record.clone(), s.error.clone(), s.teacher.clone(), s.teaching.clone(), s.plugins.clone())
	};
	if section == SettingsSection::Teaching && teaching.read(cx).open_instructions_area.is_some() {
		return settings_teaching::draw(&teaching, room, window, cx);
	}
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let page_max_w = tokens.size.page_max_w;
	let room_w = f32::from(room.size.width);
	let narrow = room_w < 900.;
	let wide_appearance = room_w >= 1060.;
	let wide_two_col = room_w >= SETTINGS_TWO_COL_MIN;

	let title = page_title(PAGE, "title", "Settings", narrow, cx);
	let sections = settings_tabs();
	let picked_idx = sections.iter().position(|&sec| sec == section);
	let underline = tokens.text.one;
	let tabs: Vec<AnyElement> = sections
		.into_iter()
		.map(|sec| {
			let picked = sec == section;
			let p = model.page.clone();
			tab_key_bare(PAGE, &format!("nav-{}", sec.id()), sec.label(), picked, cx)
				.on_click(move |_, _, cx| p.update(cx, |p, cx| p.select_section(sec, cx)))
				.into_any_element()
		})
		.collect();
	let nav = tab_row_sliding((reg("settings:nav"), "settings:nav"), tabs, picked_idx, (underline, px(2.)), window, cx).test_support();

	let content: AnyElement = match &record {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.gap(px(24.))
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
				SettingsSection::General => general_section(&model.page, snap, model.update_snapshot.as_ref(), room_w, window, cx),
				SettingsSection::Appearance => appearance_section(&model.page, snap, model.text_size, wide_appearance, window, cx),
				// Wide, the card takes the first of two columns.
				SettingsSection::Teacher => {
					let card = settings_teacher::draw_section(&teacher, window, cx);
					if room_w >= 1000. { h_flex().w_full().items_start().gap(px(24.)).child(div().flex_1().min_w_0().child(card)).child(div().flex_1()).into_any_element() } else { card }
				}
				SettingsSection::Teaching => settings_teaching::draw_section(&teaching, wide_two_col, window, cx),
				SettingsSection::Plugins => settings_plugins::draw_section(&plugins, wide_two_col, window, cx),
			};
			let tokens = &cx.look().tokens;
			let err_el = error.map(|msg| {
				div()
					.w_full()
					.p(px(10.))
					.rounded(tokens.radius.row)
					.border_1()
					.border_color(tokens.surface.border)
					.bg(tokens.surface.sheet)
					.child(Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "save-error").wraps())
			});
			v_flex().w_full().gap(px(16.)).children(err_el).child(section_body).into_any_element()
		}
	};

	v_flex()
		.id(reg_fills(&format!("scroll:settings:{}", room.width.name()), "fills the settings pane height and scrolls"))
		.size_full()
		.min_w_0()
		.min_h_0()
		.overflow_y_scroll()
		.child(
			v_flex()
				.w_full()
				.max_w(page_max_w + side * 2.)
				.mx_auto()
				.px(side)
				.pt(px(40.))
				.pb(px(64.))
				.child(title)
				.child(div().w_full().pt(px(32.)).child(nav))
				.child(div().w_full().pt(px(24.)).child(content)),
		)
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}
