//! Placeholders: blocks at the content's own sizes, standing where a part of a page will be while
//! its read is out. Nothing shows until the read has waited `DELAY`; then the blocks pulse with the
//! look's loop, and when the read lands the content fades in where they stood. A read that failed
//! shows its error line in the part's place.

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{Animation, AnimationExt as _, AnyElement, App, Div, ElementId, Entity, Pixels, Window, div};

use super::error_line::error_line;
use super::pencil::wake_at;
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::feed::Feed;

/// How long a read may take before placeholders show.
const DELAY: Duration = Duration::from_millis(150);

/// What a part of a page remembers between frames: whether placeholders stood for it, and when
/// its content took their place.
#[derive(Clone, Copy, Default)]
struct Stand {
	shown: bool,
	revealed: Option<Moment>,
}

fn stand_key(part: &str) -> ElementId {
	ElementId::Name(format!("stand:{part}").into())
}

/// One block `width` by `height` in the look's placeholder fill.
pub(crate) fn block(width: Pixels, height: Pixels, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().w(width).h(height).flex_none().rounded(tokens.radius.key).bg(tokens.surface.placeholder)
}

/// `blocks` standing for the part `part` of a page, whose read began at `since`: unseen until it
/// has waited `DELAY`, then pulsing, and still at the middle of the pulse under reduced motion.
fn waiting<E: Styled + IntoElement + 'static>(part: &str, since: Instant, blocks: E, window: &mut Window, cx: &mut App) -> AnyElement {
	let stand = window.use_keyed_state(stand_key(part), cx, |_, _| Stand::default());
	if cx.background_executor().now().saturating_duration_since(since) < DELAY {
		// The blocks keep the part's room unseen; wake once at the end of `DELAY`.
		wake_at(since + DELAY, window, cx);
		return blocks.opacity(0.).into_any_element();
	}
	stand.update(cx, |stand, _| *stand = Stand { shown: true, revealed: None });
	let pulse = cx.look().moves.placeholder;
	if cx.reduce_motion() {
		return blocks.opacity((pulse.low + pulse.high) / 2.).into_any_element();
	}
	let id = ElementId::Name(format!("pulse:{part}").into());
	blocks
		.with_animation(id, Animation::new(pulse.period).repeat_synced(), move |blocks, delta| {
			let wave = (1. - (std::f32::consts::TAU * delta).cos()) / 2.;
			blocks.opacity(pulse.low + (pulse.high - pulse.low) * wave)
		})
		.into_any_element()
}

/// The part `part`'s content, once its read has landed: it fades in with the look's reveal where
/// placeholders stood, and is there at once where none did.
fn landed<E: Styled + IntoElement>(part: &str, content: E, window: &mut Window, cx: &mut App) -> AnyElement {
	let stand = window.use_keyed_state(stand_key(part), cx, |_, _| Stand::default());
	let Stand { shown, revealed } = *stand.read(cx);
	if !shown {
		return content.into_any_element();
	}
	let moment = revealed.unwrap_or_else(|| {
		let moment = Moment::now(cx);
		stand.update(cx, |stand, _| stand.revealed = Some(moment));
		moment
	});
	let reveal = cx.look().moves.placeholder.reveal;
	content.opacity(moment.at(reveal, Duration::ZERO, Travel::Tone, window, cx)).into_any_element()
}

/// Reads again every read that failed.
fn retry(frame: &Entity<Frame>) -> impl Fn(&mut Window, &mut App) + 'static {
	let frame = frame.clone();
	move |_, cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, Feed::retry);
	}
}

/// The part `name` of `page` by its read: `blocks` while it waits, the content once it lands, the
/// error line `failed` if it failed. Nothing when `content` gives nothing.
pub(crate) fn part<T>((page, name): (&str, &str), read: &Read<T>, blocks: impl FnOnce(&App) -> Div, content: impl FnOnce(&T, &mut Window, &mut App) -> Option<AnyElement>, (failed, frame): (&'static str, &Entity<Frame>), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page_part = format!("{page}:{name}");
	Some(match read {
		Read::Waiting { since } => {
			let blocks = blocks(cx);
			waiting(&page_part, *since, blocks, window, cx)
		}
		Read::Ready(value) => {
			let content = content(value, window, cx)?;
			landed(&page_part, div().w_full().child(content), window, cx)
		}
		Read::Failed(_) => error_line(page, &format!("{name}-failed"), failed, retry(frame), window, cx),
	})
}
