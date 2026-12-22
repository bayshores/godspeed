//! The tabs' names in a crowded bar, with real class names: the bar shortens names before it drops
//! the tags and drops the tags before it folds a tab; a name that does not fit fades out at its end,
//! with no "…"; and a name changes width by traveling, never in one frame.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput};
use gs_base::clock;

use super::screens_tab_row::{next_frame, resize, with_spaces};
use super::{open, settle};
use crate::headless::{self, Picture};
use crate::kit::words::{Role, bar_width_of};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;

/// Real class names, long and short, as a learner names spaces.
const LONG_NAMES: [&str; 8] = [
	"CSE 21 Mathematics for Algorithms and Systems Analysis",
	"Linear algebra",
	"PHYS 2B Electricity and Magnetism",
	"Spanish 3: Preterite, Imperfect and the Subjunctive Mood",
	"History of the Modern Middle East since 1914",
	"Organic Chemistry II with the Thursday laboratory section",
	"Music Theory II: Chromatic Harmony and Voice Leading",
	"Introduction to Psychology: Memory, Learning and Cognition",
];

/// The usual data with `count` spaces under real class names; the first three have deadlines.
pub(super) fn long_named(count: usize, now: i64) -> Snapshot {
	let mut snap = with_spaces(count, now);
	if let Read::Ready(spaces) = &mut snap.spaces {
		for (space, name) in spaces.iter_mut().zip(LONG_NAMES) {
			space.name = name.into();
		}
	}
	snap
}

/// The first space's page, whose tab is open.
pub(super) fn first_space() -> Place {
	Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }
}

/// What the bar draws now: whether "N more" shows, how many tags its tabs show, and each tab's name
/// with its box and its words.
struct Drawn {
	more: bool,
	tags: usize,
	names: Vec<(String, Bounds<Pixels>, &'static str)>,
}

fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, count: usize) -> Drawn {
	cx.update_window(window, |_, window, _| {
		let named = |name: &str| window.try_find(ElementId::Name(name.to_owned().into())).map(|el| el.bounds());
		let ids = ["spc_prob", "spc_span", "spc_lin"].into_iter().map(str::to_owned).chain((3..count).map(|at| format!("spc_{at}")));
		let names = ids.zip(LONG_NAMES).filter_map(|(id, words)| named(&format!("cut:nav:space-{id}")).map(|bounds| (id, bounds, words))).collect();
		let tags = window
			.elements()
			.iter()
			.filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("txt:nav:work-") || name.starts_with("txt:nav:days-")))
			.count();
		Drawn { more: named("ctl:nav:more-spaces").is_some(), tags, names }
	})
	.unwrap()
}

/// The strongest ink the words in `name` draw from `from` to `to` points from its left: the most a
/// pixel there differs from the tile's glass just before the words.
fn peak(picture: &Picture, name: Bounds<Pixels>, (from, to): (f32, f32)) -> f32 {
	let at = |x: f32| (x * picture.scale) as u32;
	let (top, bottom) = (f32::from(name.top()), f32::from(name.bottom()));
	let glass = *picture.image.get_pixel(at(f32::from(name.left()) - 4.), at((top + bottom) / 2.));
	let mut most: f32 = 0.;
	for y in at(top)..at(bottom) {
		for x in at(f32::from(name.left()) + from)..at(f32::from(name.left()) + to) {
			let p = picture.image.get_pixel(x, y);
			most = most.max((0..3).map(|c| (f32::from(p[c]) - f32::from(glass[c])).abs()).sum::<f32>());
		}
	}
	most
}

/// A name cut at the end of its box fades out there: nothing in its last 10 points is drawn at more
/// than three quarters of the strength of its first half. A "…" draws its last dot there whole.
fn fades_out(picture: &Picture, name: Bounds<Pixels>) -> Option<String> {
	let width = f32::from(name.size.width);
	let (first_half, end) = (peak(picture, name, (0., width / 2.)), peak(picture, name, (width - 10., width)));
	(end > first_half * 0.75).then(|| format!("its last 10 points draw at {end:.0}, its first half at {first_half:.0}"))
}

/// Over three, five and eight spaces with real class names, at seven window widths: a bar that drops
/// its tags shows every tab it can, so "N more" shows only once no tag does; at 1600, the tabs right
/// of the sidebar, three spaces keep every tag; and every name cut short fades out at its end. The pictures are kept for a look.
#[test]
fn a_crowded_bar_shortens_names_before_it_drops_tags_and_drops_tags_before_it_folds() {
	let now = clock::now_ms();
	let mut faults = Vec::new();
	let mut checked = 0usize;
	for count in [3, 5, 8] {
		let (mut cx, window, _) = open(1100., move |_| long_named(count, now), first_space());
		settle(&mut cx, window);
		for width in [1100., 1280., 1440., 1600., 1920., 2200., 720.] {
			resize(&mut cx, window, width);
			// The tabs that fold ride out only once the bar is in its new form.
			settle(&mut cx, window);
			let picture = headless::picture(&mut cx, window, &format!("tab-names-{count}-spaces-{width}"));
			let bar = drawn(&mut cx, window, count);
			let at = format!("{count} spaces at {width}");
			if bar.more && bar.tags > 0 {
				faults.push(format!("{at}: a tab folds into \"N more\" while {} tags show", bar.tags));
			}
			if count == 3 && width == 1600. && bar.tags == 0 {
				faults.push(format!("{at}: the tabs dropped their tags"));
			}
			for (id, bounds, words) in &bar.names {
				let whole = cx.update_window(window, |_, window, cx| f32::from(bar_width_of(words, Role::Ui, id == "spc_prob", window, cx))).unwrap();
				if whole > f32::from(bounds.size.width) + 1. {
					checked += 1;
					faults.extend(fades_out(&picture, *bounds).map(|fault| format!("{at}: {id}'s name is cut and {fault}")));
				}
			}
		}
	}
	assert!(checked > 0, "no tab name was cut short to verify its end fade");
	assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Opening another space's tab at 1440 with three long names gives the names other rooms; each
/// travels there over frames, none taking more than half its change in one frame or turning back.
#[test]
fn a_name_changes_width_by_traveling_when_another_tab_opens() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(1440., move |_| long_named(3, now), first_space());
	settle(&mut cx, window);
	let before = drawn(&mut cx, window, 3);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_lin".into(), page: SpacePage::Progress }, cx)));
	let mut widths: Vec<Vec<f32>> = before.names.iter().map(|(_, bounds, _)| vec![f32::from(bounds.size.width)]).collect();
	for _ in 0..90 {
		next_frame(&mut cx, window);
		let now = drawn(&mut cx, window, 3);
		for ((id, _, _), track) in before.names.iter().zip(&mut widths) {
			if let Some((_, bounds, _)) = now.names.iter().find(|(other, _, _)| other == id) {
				track.push(f32::from(bounds.size.width));
			}
		}
	}
	let mut faults = Vec::new();
	let mut moved = 0usize;
	for ((id, _, _), track) in before.names.iter().zip(&widths) {
		let steps: Vec<f32> = track.windows(2).map(|pair| pair[1] - pair[0]).filter(|step| step.abs() > 0.5).collect();
		let total: f32 = steps.iter().sum();
		if steps.iter().any(|step| step.signum() != total.signum()) {
			faults.push(format!("{id}'s name turned back: {steps:?}"));
		}
		if total.abs() > 12. {
			moved += 1;
			if steps.iter().any(|step| step.abs() > total.abs() / 2.) {
				faults.push(format!("{id}'s name changed {total:.1} with more than half of it in one frame: {steps:?}"));
			}
		}
	}
	assert!(moved > 0, "no tab name changed width by more than 12 points when another tab opened");
	assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Hovering a tab whose name fades out shows its full name in a tip under the bar; hovering a tab
/// whose name fits whole shows no tip.
#[test]
fn a_faded_tab_shows_its_full_name_in_a_tip_and_a_whole_name_shows_none() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(1440., move |_| long_named(3, now), first_space());
	settle(&mut cx, window);
	let hover = |cx: &mut HeadlessAppContext, id: &str| {
		let bounds = cx.update_window(window, |_, window, _| window.find(ElementId::Name(format!("ctl:nav:space-{id}").into())).bounds()).unwrap();
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: bounds.center(), ..Default::default() }), cx);
		})
		.unwrap();
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			window.try_find(ElementId::Name("bar-tip:card".into())).map(|el| el.bounds())
		})
		.unwrap()
	};
	assert!(hover(&mut cx, "spc_prob").is_some(), "the faded open tab showed no tip with its full name");
	assert!(hover(&mut cx, "spc_lin").is_some(), "the faded closed tab showed no tip with its full name");
	assert!(hover(&mut cx, "spc_span").is_none(), "Linear algebra fits whole and showed a tip");
}

/// Visiting a page with no open space (Settings) and returning to the same space keeps the open
/// tab's measured width consistent on frame 1 instead of doubling its name width.
#[test]
fn returning_to_a_space_from_settings_keeps_its_tab_width_on_the_first_frame() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(1440., move |_| long_named(3, now), first_space());
	settle(&mut cx, window);
	let bounds_of = |cx: &mut HeadlessAppContext, name: &str| cx.update_window(window, |_, window, _| window.find(ElementId::Name(name.to_owned().into())).bounds()).unwrap();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut cx, window);
	let on_settings = bounds_of(&mut cx, "tab-tile:space:spc_prob");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(first_space(), cx)));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let shown = bounds_of(&mut cx, "tab-shown:space:spc_prob");
	let tile = bounds_of(&mut cx, "tab-tile:space:spc_prob");
	let diff = (f32::from(shown.size.width) - f32::from(tile.size.width)).abs();
	assert!(diff <= 2., "returning from Settings put the open tab's drawn span ({:.1}) {diff:.1}pt off its laid-out tile ({:.1})", f32::from(shown.size.width), f32::from(tile.size.width));
	assert!(
		f32::from(shown.size.width) <= f32::from(on_settings.size.width) + 2.,
		"returning from Settings ballooned the open tab's span from {:.1} to {:.1}",
		f32::from(on_settings.size.width),
		f32::from(shown.size.width),
	);
}
