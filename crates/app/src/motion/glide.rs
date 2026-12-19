//! The height glide: a box whose content grows or shrinks glides to its new height with the look's
//! glide move, since gpui does not move a size to an automatic one. The content is measured as it
//! is laid out, so the glide starts one frame after the change; before its first measure the box
//! takes the content's own height. A row's key that comes and goes glides its width the same way.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use super::room::Room;
use super::{Travel, held, inert, redraw_next_frame, to};
use crate::kit::pixel;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;

/// `content` in a box named `id` that glides to its height.
pub(crate) fn glide(id: &str, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	glide_inner(id, None, Kind::Plain, content, window, cx)
}

/// `content` in a box named `id` that glides to its height, growing in from nothing when it `arrives`
/// rather than starting at its own height.
pub(crate) fn glide_in(id: &str, arrives: bool, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	glide_inner(id, None, if arrives { Kind::Arrives } else { Kind::Plain }, content, window, cx)
}

/// As `glide`, but while `follow` the box takes the content's own height at once: for content
/// whose parts travel by themselves then, so the box never lags behind them.
pub(crate) fn glide_unless(id: &str, follow: bool, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	glide_inner(id, None, if follow { Kind::Follows } else { Kind::Plain }, content, window, cx)
}

/// `content` in a box named `id` that glides to its height while filling the collapsing/expanding
/// wrapper with `backdrop` so a card folds smoothly instead of leaving dead empty space below it.
pub(crate) fn glide_card(id: &str, backdrop: Hsla, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	glide_inner(id, Some(backdrop), Kind::Plain, content, window, cx)
}

/// `content` in a box named `id` that comes in and goes as `shown` turns, on the look's key move.
/// Coming, its width glides from nothing to the content's own, with the row's `gap` beside it, so
/// what stands beside it slides, and the content fades in once the room is nearly open. Going, the
/// content fades out in its place, taking no press, and only then does its room glide shut. Either
/// way it is never cut off while it shows. Under Reduce Motion rooms change at once. Called every
/// frame, with no content while there is none, so the first time it comes it comes from nothing;
/// it draws nothing once it has gone.
pub(crate) fn comes_and_goes(id: &str, shown: bool, gap: Pixels, content: Option<AnyElement>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let id = ElementId::Name(format!("glide:comes:{id}").into());
	let at = Room::of(&id, shown, window, cx);
	let content = content.filter(|_| at.drawn())?;
	let outer = width_box(&id, at.room, content, window, cx).mr(-gap * (1. - at.room)).opacity(at.fade);
	let outer = if shown { outer } else { inert(outer) };
	Some(outer.id(id).test_support().into_any_element())
}

/// A box `room` of the way to its content's width, gliding to that width as it changes. Before its
/// first measure it is the content's width at rest and nothing while it opens.
fn width_box(id: &ElementId, room: f32, content: impl IntoElement, window: &mut Window, cx: &mut App) -> Div {
	let glide = cx.look().moves.glide;
	let (width, target, measured) = window.with_element_namespace(id.clone(), |window| {
		let measured = window.use_keyed_state("measured", cx, |_, _| None::<Pixels>);
		let target = *measured.read(cx);
		let width = target.map(|target| to("width", target, glide, Travel::Place, window, cx));
		(width, target, measured)
	});
	let width = match width {
		Some(width) => Some(width * room),
		None => (room < 1.).then_some(px(0.)),
	};
	// A flex row, so the content is measured at its own width, not the box's.
	let inner = div().flex_none().on_children_prepainted(move |children, window, cx| {
		let Some(own) = children.first().map(|child| child.size.width) else { return };
		if *measured.read(cx) != Some(own) {
			measured.update(cx, |measured, _| *measured = Some(own));
			redraw_next_frame(window);
		}
	});
	// It clips only while it moves, so a focus ring around the content at rest shows whole.
	let moving = room < 1. || width.zip(target).is_some_and(|(width, target)| (width - target).abs() > px(0.5));
	div().relative().flex().flex_none().when_some(width, |outer, width| outer.w(width)).when(moving, |outer| outer.overflow_hidden()).child(inner.child(div().flex_none().child(content)))
}

/// What a glide box does besides gliding to its content's height.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
	Plain,
	/// Grows in from nothing rather than starting at its content's height.
	Arrives,
	/// Takes its content's height at once.
	Follows,
}

fn glide_inner(id: &str, backdrop: Option<Hsla>, kind: Kind, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ElementId::Name(format!("glide:{id}").into());
	let glide = cx.look().moves.glide;
	let (height, measured) = window.with_element_namespace(id.clone(), |window| {
		// One that arrives starts at 0 px, so its first measure glides open from there.
		let measured = window.use_keyed_state("measured", cx, move |_, _| (kind == Kind::Arrives).then_some(px(0.)));
		// The height it was held at last frame while it followed. It goes on following until its
		// content holds still, as it is measured a frame late, so a glide never starts from a
		// height already left behind.
		let followed = window.use_keyed_state("followed", cx, |_, _| None::<Pixels>);
		let target = *measured.read(cx);
		let follows = kind == Kind::Follows || followed.read(cx).is_some_and(|held| Some(held) != target);
		followed.update(cx, |held, _| *held = target.filter(|_| follows));
		// While it follows, the glide is held at the content's height, so it starts from there after.
		let mv = if follows { Move::NONE } else { glide };
		let height = target.map(|target| to("height", target, mv, Travel::Place, window, cx));
		(height.filter(|_| !follows), measured)
	});
	// Neither part shrinks to the box, so the content is measured at its own height.
	let inner = div().flex_none().on_children_prepainted(move |children, window, cx| {
		let Some(own) = children.first().map(|child| child.size.height) else { return };
		if *measured.read(cx) != Some(own) {
			measured.update(cx, |measured, _| {
				*measured = Some(own);
			});
			redraw_next_frame(window);
		}
	});
	let outer = div().id(id).relative().overflow_hidden();
	outer
		.when_some(height, |outer, height| outer.h(height))
		.children(backdrop.map(|bg| pixel::notched_backdrop(bg, None)))
		.child(inner.child(div().flex_none().child(content)))
		.test_support()
		.into_any_element()
}

/// `content` in a collapsible box named `id` that glides open to its content height and glides
/// shut over the actual content (inert to clicks while closing) before unmounting at 0 px.
pub(crate) fn glide_open(id: &str, open: bool, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	open_box(id, open, false, |_, _| content.into_any_element(), window, cx)
}

/// As `glide_open`, for what shows while there is `now`, built from it by `build`: shutting, it
/// shows the last one, and once shut it builds nothing, so the last one is let go and the states
/// its parts keep lapse.
pub(crate) fn glide_open_held<T: Clone + 'static>(id: &str, now: Option<T>, build: impl FnOnce(T, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	held_box(id, now, false, build, window, cx)
}

/// As `glide_open_held`, with the letters kept to the room: coming, the room glides open first and
/// the content fades in once the room is nearly open; going, the content fades out in place and only
/// then does the room glide shut. So its words never show cut by a room still opening or closing.
pub(crate) fn glide_open_held_staged<T: Clone + 'static>(id: &str, now: Option<T>, build: impl FnOnce(T, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	held_box(id, now, true, build, window, cx)
}

fn held_box<T: Clone + 'static>(id: &str, now: Option<T>, staged: bool, build: impl FnOnce(T, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	open_box(
		id,
		now.is_some(),
		staged,
		|window, cx| match held(id, now, window, cx) {
			Some(kept) => build(kept, window, cx),
			None => div().into_any_element(),
		},
		window,
		cx,
	)
}

/// The box of `glide_open`, which builds its `content` only while it is drawn. A `staged` box keeps
/// its room while its content still shows, and shows its content only once the room is nearly open.
fn open_box(id: &str, open: bool, staged: bool, content: impl FnOnce(&mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ElementId::Name(format!("glide:{id}").into());
	let mv = cx.look().moves.glide;
	let (height, measured, share_was) = window.with_element_namespace(id.clone(), |window| {
		// A box that starts closed seeds `measured` at 0 px so its height transition is already
		// anchored at 0 px when opened, avoiding a 1-frame full-height flash before gliding open.
		let measured = window.use_keyed_state("measured", cx, |_, _| (!open).then_some(px(0.)));
		// How much of its content showed on the last frame, which keeps a staged room open.
		let share_was = window.use_keyed_state("share", cx, |_, _| 0_f32);
		let keeps_room = open || (staged && *share_was.read(cx) > 0.);
		let target = if keeps_room { *measured.read(cx) } else { Some(px(0.)) };
		let height = target.map(|target| to("height", target, mv, Travel::Place, window, cx));
		(height, measured, share_was)
	});
	if !open && height.is_none_or(|h| h <= px(0.5)) {
		return div().id(id).w_full().h(px(0.)).overflow_hidden().test_support().into_any_element();
	}
	// What it holds fades as it shuts, so its last row is never cut off whole, and back if it opens
	// again on the way. Once shut the fade lapses, so a box that opens shows it whole.
	let room_open = height.zip(*measured.read(cx)).is_some_and(|(height, own)| own > px(0.) && height >= own * OPEN_BEFORE_FADE);
	let shows = open && (!staged || room_open);
	let shown = window.with_element_namespace(id.clone(), |window| to("shown", if shows { 1. } else { 0. }, cx.look().moves.key, Travel::Tone, window, cx)).clamp(0., 1.);
	share_was.update(cx, |share, _| *share = shown);
	let mut inner = div().flex_none().when(shown < 1., |inner| inner.opacity(shown));
	if open {
		inner = inner.on_children_prepainted(move |children, window, cx| {
			let Some(own) = children.first().map(|child| child.size.height) else { return };
			if *measured.read(cx) != Some(own) {
				measured.update(cx, |measured, _| {
					*measured = Some(own);
				});
				redraw_next_frame(window);
			}
		});
	} else {
		inner = inert(inner);
	}
	let outer = div().id(id).w_full().overflow_hidden();
	outer.when_some(height, |outer, height| outer.h(height)).child(inner.child(div().flex_none().child(content(window, cx)))).test_support().into_any_element()
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{Context, ElementId, IntoElement, Render, TestAppContext, div, px};

	use super::*;
	use crate::look::{Look, quiet};

	struct ToggleBox {
		tall: bool,
	}

	impl Render for ToggleBox {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let h = if self.tall { px(140.) } else { px(34.) };
			glide("test-box", div().w(px(200.)).h(h), window, cx)
		}
	}

	#[gpui_kit::test]
	fn glide_wakes_next_frame_on_expand_and_collapse(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_global(Look { tokens: quiet::tokens(), moves: quiet::moves(), backdrop: crate::look::ground::Backdrop::fog_start(), leaving: None }));
		let (view, cx) = cx.add_window_view(|_, _| ToggleBox { tall: false });
		// Initial paint measures 34 px.
		cx.update(|window, cx| {
			window.draw(cx).clear(cx);
			window.simulate_next_frame(cx);
			window.draw(cx).clear(cx);
		});
		let id = ElementId::Name("glide:test-box".into());
		let start_h = cx.update(|window, _| f32::from(window.find(id.clone()).bounds().size.height));
		assert!((start_h - 34.).abs() < 1., "expected folded height 34, got {start_h}");

		// Expand without calling manual `window.refresh()`: prepaint MUST wake a next frame.
		view.update(cx, |b, cx| {
			b.tall = true;
			cx.notify();
		});
		cx.update(|window, cx| window.draw(cx).clear(cx));
		let woke = cx.update(|window, cx| window.simulate_next_frame(cx));
		assert!(woke > 0, "expanding glide must schedule a next-frame wakeup without extra input");
		for _ in 0..40 {
			cx.executor().advance_clock(Duration::from_millis(16));
			let more = cx.update(|window, cx| {
				window.draw(cx).clear(cx);
				window.simulate_next_frame(cx)
			});
			if more == 0 {
				break;
			}
		}
		let expanded_h = cx.update(|window, _| f32::from(window.find(id.clone()).bounds().size.height));
		assert!((expanded_h - 140.).abs() < 1., "glide must settle to 140 px on its own frames, got {expanded_h}");

		// Collapse back to 34 px strictly via app-requested frames (zero leftover black void).
		view.update(cx, |b, cx| {
			b.tall = false;
			cx.notify();
		});
		cx.update(|window, cx| window.draw(cx).clear(cx));
		let woke = cx.update(|window, cx| window.simulate_next_frame(cx));
		assert!(woke > 0, "collapsing glide must schedule a next-frame wakeup without extra input");
		for _ in 0..40 {
			cx.executor().advance_clock(Duration::from_millis(16));
			let more = cx.update(|window, cx| {
				window.draw(cx).clear(cx);
				window.simulate_next_frame(cx)
			});
			if more == 0 {
				break;
			}
		}
		let collapsed_h = cx.update(|window, _| f32::from(window.find(id).bounds().size.height));
		assert!((collapsed_h - 34.).abs() < 1., "glide must collapse back to 34 px with no leftover void, got {collapsed_h}");
	}

	struct HeldBox {
		words: Option<&'static str>,
		builds: std::rc::Rc<std::cell::Cell<u32>>,
	}

	impl Render for HeldBox {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let builds = self.builds.clone();
			glide_open_held(
				"held",
				self.words,
				move |words, _, _| {
					builds.set(builds.get() + 1);
					div().id(words).h(px(40.)).child(words).test_support().into_any_element()
				},
				window,
				cx,
			)
		}
	}

	/// A held box shutting shows the last words it had (its part is named by them) all the way down, and once shut it draws
	/// nothing and builds nothing more.
	#[gpui_kit::test]
	fn a_held_box_shuts_over_its_last_words_then_builds_nothing(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_global(Look { tokens: quiet::tokens(), moves: quiet::moves(), backdrop: crate::look::ground::Backdrop::fog_start(), leaving: None }));
		let builds = std::rc::Rc::new(std::cell::Cell::new(0));
		let (view, cx) = cx.add_window_view(|_, _| HeldBox { words: Some("Alpha"), builds: builds.clone() });
		let frame = |cx: &mut gpui_kit::VisualTestContext| {
			cx.executor().advance_clock(Duration::from_millis(16));
			cx.update(|window, cx| {
				window.draw(cx).clear(cx);
				window.simulate_next_frame(cx)
			})
		};
		for _ in 0..40 {
			frame(cx);
		}
		let words = ElementId::Name("Alpha".into());
		view.update(cx, |held, cx| {
			held.words = None;
			cx.notify();
		});
		let mut shutting = 0;
		while frame(cx) > 0 {
			if cx.update(|window, _| window.try_find(words.clone()).is_some()) {
				shutting += 1;
			}
			assert!(shutting < 100, "the held box never shut");
		}
		assert!(shutting >= 6, "the held box shut in {shutting} frames, too few to be seen");
		let shut = builds.get();
		for _ in 0..5 {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		}
		assert!(cx.update(|window, _| window.try_find(words.clone()).is_none()), "a shut held box still draws its words");
		assert_eq!(builds.get(), shut, "a shut held box still builds its words");
	}
}
