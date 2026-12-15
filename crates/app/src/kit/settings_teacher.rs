//! Settings → Teacher, one page: who the teacher is, how it teaches, the rules it follows, what it
//! remembered, and its setup folded shut.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use crate::kit::agent_card::draw_agent_card;
use crate::kit::error_line::error_line;
use crate::kit::field::field;
use crate::kit::reg;
use crate::kit::settings::settings_row;
use crate::kit::settings_teacher_setup::draw_setup;
use crate::kit::settings_teaching::{draw_rules_card, draw_teaching_card};
use crate::kit::settings_teaching_panels::draw_remembered;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::settings_teacher::SettingsTeacherPage;
use crate::pages::settings_teaching::SettingsTeachingPage;
use crate::records::Read;

pub(super) const PAGE: &str = "settings-teacher";

/// Minimum room width in logical pixels for two columns of cards.
pub(crate) const TEACHER_TWO_COL_AT: f32 = 1000.;

/// The tab's cards: one column when narrow, with Setup last. When `wide`, the teacher, how it
/// teaches and its setup sit left, and the two lists that grow, rules and notes, sit right.
pub(crate) fn draw_section(teacher: &Entity<SettingsTeacherPage>, teaching: &Entity<SettingsTeachingPage>, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let who = draw_teacher_card(teacher, window, cx);
	let setup = draw_setup(teacher, teaching, window, cx);
	let (how, lists): (AnyElement, Vec<AnyElement>) = match teaching.read(cx).settings.clone() {
		Read::Ready(view) => (
			draw_teaching_card(teaching, &view, window, cx),
			vec![draw_rules_card(teaching, &view, window, cx), draw_remembered(teaching, &view.teacher_name, cx)],
		),
		Read::Waiting { .. } => (Words::new("Loading how it teaches...", Role::Body, cx.look().tokens.text.two).named(PAGE, "loading").into_any_element(), Vec::new()),
		Read::Failed(_) => {
			let retry = teaching.clone();
			(error_line(PAGE, "load-error", "Couldn't load how it teaches.", move |_, cx| retry.update(cx, SettingsTeachingPage::reload), window, cx), Vec::new())
		}
	};
	if wide {
		h_flex()
			.id(reg("settings-teacher:columns"))
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(v_flex().flex_1().min_w_0().gap(px(24.)).child(who).child(how).child(setup))
			.child(v_flex().flex_1().min_w_0().gap(px(24.)).children(lists))
			.test_support()
			.into_any_element()
	} else {
		v_flex().id(reg("settings-teacher:stack")).w_full().gap(px(24.)).child(who).child(how).children(lists).child(setup).test_support().into_any_element()
	}
}

/// "Your teacher": the agent's card, then the name the teacher goes by.
fn draw_teacher_card(page: &Entity<SettingsTeacherPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (setup, name_input, name_error) = {
		let s = page.read(cx);
		(s.agent_setup.clone(), s.name_input.clone(), s.name_error.clone())
	};
	let agent = draw_agent_card(&setup, window, cx);
	let name_field = field(PAGE, "name", &name_input, name_error, window, cx);
	let tokens = &cx.look().tokens;
	sheet(cx)
		.id(reg("settings-teacher:card"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(h_flex().w_full().min_h(px(48.)).items_center().child(Words::new("Your teacher", Role::Display, tokens.text.one).named(PAGE, "heading")))
		.child(agent)
		.child(settings_row("name", "Name", None, div().w(px(200.)).child(name_field).into_any_element(), cx))
		.test_support()
		.into_any_element()
}
