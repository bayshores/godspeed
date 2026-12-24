//! Date and time fields.
//!
//! `date_field` wraps GPUI Kit's `DatePicker` inside a Quiet filled well with zero border, and
//! `time_field` wraps `gpui_kit::base::TimeField` (never `component::TimeField`, which draws an
//! outline) in the same Quiet well with OpenType `tnum` tabular figures and `tokens.surface.selected`
//! segment highlight.

use std::sync::Arc;

use gpui_kit::base::{FocusableExt as _, HourCycle, TimeField, TimeFieldSegment, TimeFieldSegmentState, TimeFieldState, TimePrecision};
use gpui_kit::component::Size;
use gpui_kit::component::date_picker::{DatePicker, DatePickerState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Entity, Focusable as _, FontFeatures, Role, SharedString, Stateful, Window, div, px};
use jiff::civil::{Date, DateTime, Time};

use super::field::{self, WellSpec};
use crate::look::ActiveLook as _;

/// Equal-width digits (OpenType `tnum`), so edited times stay aligned.
fn tabular_figures() -> FontFeatures {
	FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// Formats `date` as `YYYY-MM-DD`, matching stored deadline dates.
pub(crate) fn format_date(date: Date) -> String {
	format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// Parses a `YYYY-MM-DD` date string into a civil `Date`.
pub(crate) fn parse_date(text: &str) -> Option<Date> {
	text.trim().parse::<Date>().ok()
}

/// Formats `time` at `precision` and `hour_cycle`.
pub(crate) fn format_time(time: Time, precision: TimePrecision, hour_cycle: HourCycle) -> String {
	precision.truncate(time).strftime(precision.format(hour_cycle)).to_string()
}

/// Parses `HH:MM` or `HH:MM:SS` into a civil `Time`.
pub(crate) fn parse_time(text: &str) -> Option<Time> {
	let trimmed = text.trim();
	let mut parts = trimmed.split(':');
	let hour: i8 = parts.next()?.parse().ok()?;
	let minute: i8 = parts.next()?.parse().ok()?;
	let second: i8 = match parts.next() {
		Some(sec) => sec.parse().ok()?,
		None => 0,
	};
	if parts.next().is_some() {
		return None;
	}
	Time::new(hour, minute, second, 0).ok()
}

/// Formats `value` as `YYYY-MM-DD HH:MM` (or with seconds) using `precision` and `hour_cycle`.
#[cfg_attr(not(test), expect(dead_code, reason = "used by date-time pickers and tests"))]
pub(crate) fn format_date_time(value: DateTime, precision: TimePrecision, hour_cycle: HourCycle) -> String {
	format!("{} {}", format_date(value.date()), format_time(value.time(), precision, hour_cycle))
}

/// Parses `YYYY-MM-DD HH:MM` (or `YYYY-MM-DDTHH:MM[:SS]`) into a civil `DateTime`.
#[cfg_attr(not(test), expect(dead_code, reason = "used by date-time pickers and tests"))]
pub(crate) fn parse_date_time(text: &str) -> Option<DateTime> {
	let trimmed = text.trim();
	let (date_part, time_part) = trimmed.split_once(' ').or_else(|| trimmed.split_once('T'))?;
	let date = parse_date(date_part)?;
	let time = parse_time(time_part)?;
	Some(date.to_datetime(time))
}

/// A Quiet date (or date-and-time) picker styled with `field::well` and zero trigger border.
/// Esc closes its calendar pop-up and returns focus to the trigger.
pub(crate) fn date_field(
	page: &str,
	thing: &str,
	state: &Entity<DatePickerState>,
	placeholder: impl Into<SharedString>,
	error: Option<SharedString>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let focused = state.read(cx).focus_handle(cx).contains_focused(window, cx);
	let tokens = &cx.look().tokens;
	let (side, height) = (tokens.field.side, tokens.field.height);
	// The calendar hangs from the picker's own box, so that box is as large as the visible field.
	// The picker always pads its words itself, so the box adds only the rest of the field's side.
	let picker = DatePicker::new(state)
		.flex()
		.flex_col()
		.justify_center()
		.h(height)
		.px(side - Size::Medium.input_px())
		.appearance(false)
		.focus_ring(false)
		.placeholder(placeholder)
		.font_family(tokens.fonts.ui)
		.text_size(tokens.type_.body.size)
		.line_height(tokens.type_.body.line)
		.text_color(tokens.text.one);
	field::well(WellSpec { page, thing, focused, full_width: true, error }, named_group(page, thing, "Date").flex_1().min_w_0().mx(-side).child(picker), window, cx)
}

/// A Quiet segmented time field built on `gpui_kit::base::TimeField` (zero border), using
/// `field::well`, tabular figures (`tnum`), and `tokens.surface.selected` on the active segment.
pub(crate) fn time_field(page: &str, thing: &str, state: &Entity<TimeFieldState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	let focused = state.read(cx).focus_handle(cx).is_focused(window);
	let tokens = &cx.look().tokens;
	let (selected_bg, text_one, text_three, ui_font, body_size, body_line) = (
		tokens.surface.selected,
		tokens.text.one,
		tokens.text.three,
		tokens.fonts.ui,
		tokens.type_.body.size,
		tokens.type_.body.line,
	);
	let inner = TimeField::new(ElementId::Name(format!("time:{page}:{thing}").into()), state)
		.flex()
		.items_center()
		.gap(px(1.))
		.font_family(ui_font)
		.font_features(tabular_figures())
		.text_size(body_size)
		.line_height(body_line)
		.text_color(text_three)
		.render_segment(move |segment: TimeFieldSegment, seg: TimeFieldSegmentState, _, _| {
			let seg_el = segment.px(px(3.)).py(px(1.)).rounded(px(4.)).text_color(text_one);
			let seg_el = if seg.is_selected() { seg_el.bg(selected_bg) } else { seg_el };
			seg_el.into_any_element()
		});
	field::well(WellSpec { page, thing, focused, full_width: false, error }, named_group(page, thing, "Time").child(inner), window, cx)
}

/// The library's date and time boxes take no name, so a group round each says what it holds.
fn named_group(page: &str, thing: &str, name: &'static str) -> Stateful<Div> {
	div().id(ElementId::Name(format!("{page}:{thing}:group").into())).role(Role::Group).aria_label(name)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn date_and_time_format_and_round_trip() {
		let day = Date::constant(2026, 11, 29);
		assert_eq!(format_date(day), "2026-11-29");
		assert_eq!(parse_date("2026-11-29"), Some(day));
		assert_eq!(parse_date("not-a-date"), None);

		let morning = Time::constant(9, 30, 45, 0);
		assert_eq!(format_time(morning, TimePrecision::Minute, HourCycle::H23), "09:30");
		assert_eq!(format_time(morning, TimePrecision::Second, HourCycle::H23), "09:30:45");
		assert_eq!(format_time(morning, TimePrecision::Minute, HourCycle::H12), "09:30 AM");
		assert_eq!(parse_time("09:30"), Some(Time::constant(9, 30, 0, 0)));
		assert_eq!(parse_time("09:30:45"), Some(morning));
		assert_eq!(parse_time("25:00"), None);
		assert_eq!(parse_time("09:30:00:00"), None);

		let dt = day.to_datetime(Time::constant(14, 15, 0, 0));
		let formatted = format_date_time(dt, TimePrecision::Minute, HourCycle::H23);
		assert_eq!(formatted, "2026-11-29 14:15");
		assert_eq!(parse_date_time(&formatted), Some(dt));
		assert_eq!(parse_date_time("2026-11-29T14:15:00"), Some(dt));
		assert_eq!(parse_date_time("2026-11-29"), None);
	}
}
