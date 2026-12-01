//! The confidence bars: one per level, 1 to 5, its right of answered over it, filled to how often
//! an answer given at it was right (the wrong color for a sure level that falls short), with a line
//! where the fill would be if the confidence held, and the level under each bar. A bar's tooltip
//! says its word and how often it was right. On first show each bar fills from empty a little
//! after the one before it; later it glides to its new share.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, TestSupportExt as _, Window, div, px};

use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::progress::Bar;

const BAR_WIDTH: f32 = 52.;
const BAR_HEIGHT: f32 = 110.;
const APART: f32 = 14.;
/// The target line, edged in the page's color so it shows over the fill.
const LINE: f32 = 3.;
const LINE_EDGE: f32 = 1.;

pub(crate) fn confidence_bars(page: &str, bars: &[Bar], window: &mut Window, cx: &mut App) -> AnyElement {
	let key = ElementId::Name(format!("bars:{page}").into());
	let shown = *window.use_keyed_state(key.clone(), cx, |_, cx| Moment::now(cx)).read(cx);
	let moves = cx.look().moves.meter;
	let columns: Vec<AnyElement> = window.with_element_namespace(key, |window| {
		bars.iter()
			.enumerate()
			.map(|(at, bar)| {
				let share = motion::to(at, bar.share, moves.glide, Travel::Place, window, cx);
				let first = shown.at(moves.first, moves.apart * u32::try_from(at).unwrap_or(0), Travel::Place, window, cx);
				column(page, bar, share * first, cx)
			})
			.collect()
	});
	h_flex().flex_none().gap(px(APART)).items_start().children(columns).into_any_element()
}

/// One bar `filled` of its height, its count over it and its level under it.
fn column(page: &str, bar: &Bar, filled: f32, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fill = if bar.short { tokens.status.wrong } else { tokens.status.right };
	let tip = bar.tip.clone();
	let line_top = (BAR_HEIGHT * (1. - bar.target)).clamp(0., BAR_HEIGHT - LINE);
	let track = div()
		.id(ElementId::Name(format!("bar:{page}:{}", bar.level).into()))
		.relative()
		.w(px(BAR_WIDTH))
		.h(px(BAR_HEIGHT))
		.flex_none()
		.overflow_hidden()
		.bg(tokens.surface.page)
		.child(div().id(ElementId::Name(format!("bar-fill:{page}:{}", bar.level).into())).absolute().left_0().right_0().bottom_0().h(px(BAR_HEIGHT * filled.clamp(0., 1.))).bg(fill).test_support())
		.child(div().absolute().left_0().right_0().top(px(line_top - LINE_EDGE)).h(px(LINE + LINE_EDGE * 2.)).bg(tokens.surface.page))
		.child(div().absolute().left_0().right_0().top(px(line_top)).h(px(LINE)).bg(tokens.text.one))
		.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
	let count = Words::new(bar.count.clone(), Role::Count, tokens.text.one).named(page, &format!("level-count-{}", bar.level));
	let level = Words::new(bar.level.to_string(), Role::Ui, tokens.text.one).named(page, &format!("level-{}", bar.level));
	v_flex().items_center().gap(px(6.)).child(count).child(track).child(level).into_any_element()
}
