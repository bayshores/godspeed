//! Home left `Spaces` column (`296 px` wide): each open space with its colored square,
//! wrapping title, and compact topic-strength ramp bar underneath.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px, relative};
use gs_core::study::progress::TopicStatus;

use crate::frame::{Frame, go_to};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::meters::status_color;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::home::SpaceRow;
use crate::pages::{Place, SpacePage};

/// Renders the Home left `Spaces` column: open spaces with colored square +
/// wrapping name + compact strength ramp bar.
pub(crate) fn spaces_column(spaces: &[SpaceRow], scrollable: bool, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
	let rows: Vec<AnyElement> = spaces.iter().map(|space| space_entry(space, frame, window, cx)).collect();
	let col = v_flex()
		.w_full()
		.min_w_0()
		.px(px(4.))
		.pt(px(8.))
		.pb(px(24.))
		.gap(px(10.))
		.children(rows);
	if scrollable {
		col.id(reg("scroll:home-spaces"))
			.size_full()
			.min_h_0()
			.overflow_y_scroll()
			.test_support()
			.into_any_element()
	} else {
		col.into_any_element()
	}
}

fn space_entry(space: &SpaceRow, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("space-{}", space.id);
	let spot = tokens.spaces[space.color_index % tokens.spaces.len()].spot;
	let target = Place::Space { id: space.id.clone(), page: SpacePage::Progress };

	let top = h_flex()
		.w_full()
		.min_w_0()
		.items_start()
		.gap(px(10.))
		.child(div().pt(px(7.)).flex_none().child(square(space.color_index, cx)))
		.child(div().flex_1().min_w_0().child(Words::new(space.name.clone(), Role::Ui, tokens.text.one).named("home", &thing).wraps()));

	let bar = div().w_full().pl(px(20.)).child(strength_ramp(&space.segments, cx));

	Key::new(ctl("home", &thing), KeyKind::Flat)
		.row_accent(spot)
		.flex_col()
		.items_stretch()
		.w_full()
		.min_w_0()
		.px(px(8.))
		.py(px(8.))
		.gap(px(8.))
		.child(top)
		.child(bar)
		.on_click(go_to(frame, target, window))
		.into_any_element()
}

/// Compact horizontal strength ramp bar (`5 px` tall, max `148 px` wide) showing tested topic
/// shares in ramp colors (strong green, shaky yellow, weak red) + remaining dim track.
fn strength_ramp(segments: &[(TopicStatus, u32)], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let total: u32 = segments.iter().map(|(_, n)| *n).sum();
	if total == 0 {
		return div().w(px(84.)).h(px(5.)).rounded(px(2.)).bg(tokens.surface.track).into_any_element();
	}
	let bar_w = (total as f32 * 14.).clamp(64., 148.);
	let segs: Vec<AnyElement> = segments
		.iter()
		.filter(|(_, n)| *n > 0)
		.map(|(status, n)| {
			let share = *n as f32 / total as f32;
			let color = match status {
				TopicStatus::Untested => tokens.surface.track,
				other => status_color(*other, cx),
			};
			div().h_full().w(relative(share)).rounded(px(2.)).bg(color).into_any_element()
		})
		.collect();
	h_flex().w(px(bar_w)).h(px(5.)).gap(px(2.)).children(segs).into_any_element()
}
