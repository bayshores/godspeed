//! The layout rules, read from the ids every control, text and region carries (`kit`'s id
//! scheme) on one drawn frame. Each rule returns one line per breach, naming the element and the
//! box it found.

use gpui_kit::test::ElementSnapshot;
use gpui_kit::{Bounds, ElementId, Pixels, Size, px};

use crate::look::compose::Width;
use crate::pages::activity::ActivityRoom;

/// Less than this is taken as touching, not as a breach.
const SLACK: f32 = 0.5;

/// One element the rules read: its own id and the ids of the elements around it, outermost first.
pub(super) struct Found {
	name: String,
	around: Vec<String>,
	path: Vec<ElementId>,
	bounds: Bounds<Pixels>,
	/// The part of it the scrolling regions around it show: all of it outside one.
	shown: Bounds<Pixels>,
}

impl Found {
	/// The elements of a frame that carry an id of the kit's scheme.
	pub(super) fn all(elements: &[ElementSnapshot]) -> Vec<Found> {
		let scrolling: Vec<&ElementSnapshot> = elements.iter().filter(|element| element.path().last().and_then(kit_name).is_some_and(|name| name.starts_with("reg:scroll:"))).collect();
		elements
			.iter()
			.filter_map(|element| {
				let (own, around) = element.path().split_last()?;
				let name = kit_name(own)?;
				let path = element.path().to_vec();
				let shown = scrolling.iter().filter(|region| path.len() > region.path().len() && path.starts_with(region.path())).fold(element.bounds(), |shown, region| shown.intersect(&region.bounds()));
				Some(Found { name, around: around.iter().filter_map(kit_name).collect(), path, bounds: element.bounds(), shown })
			})
			.collect()
	}

	fn is(&self, kinds: &[&str]) -> bool {
		kinds.iter().any(|kind| self.name.starts_with(kind))
	}

	fn inside(&self, other: &Found) -> bool {
		self.path.len() > other.path.len() && self.path.starts_with(&other.path)
	}

	fn scrolls(&self) -> bool {
		self.around.iter().any(|name| name.starts_with("reg:scroll:"))
	}

	fn shows(&self) -> String {
		let b = self.bounds;
		format!("{} at x {:.1} to {:.1}, y {:.1} to {:.1}", self.name, f32::from(b.left()), f32::from(b.right()), f32::from(b.top()), f32::from(b.bottom()))
	}
}

fn kit_name(id: &ElementId) -> Option<String> {
	let ElementId::Name(name) = id else { return None };
	["ctl:", "txt:", "cut:", "reg:"].iter().any(|kind| name.starts_with(kind)).then(|| name.to_string())
}

const CONTROLS_AND_TEXTS: &[&str] = &["ctl:", "txt:", "cut:"];
const TEXTS: &[&str] = &["txt:"];
const REGIONS: &[&str] = &["reg:"];

/// Rule 1: every control and text lies inside the window across, and down unless it scrolls.
pub(super) fn inside_the_window(found: &[Found], window: Size<Pixels>) -> Vec<String> {
	let (width, height) = (f32::from(window.width) + SLACK, f32::from(window.height) + SLACK);
	found
		.iter()
		.filter(|element| element.is(CONTROLS_AND_TEXTS))
		.filter(|element| {
			let b = element.bounds;
			let across = f32::from(b.left()) >= -SLACK && f32::from(b.right()) <= width;
			let down = element.scrolls() || (f32::from(b.top()) >= -SLACK && f32::from(b.bottom()) <= height);
			!(across && down)
		})
		.map(|element| format!("rule 1, outside the window: {}", element.shows()))
		.collect()
}

/// Rule 2: no two regions overlap, nor two controls or texts, unless one holds the other. Inside a
/// scrolling region only the part it shows is compared.
pub(super) fn not_covered(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	for kinds in [REGIONS, CONTROLS_AND_TEXTS] {
		let group: Vec<&Found> = found.iter().filter(|element| element.is(kinds)).collect();
		for (at, one) in group.iter().enumerate() {
			for other in &group[at + 1..] {
				if !one.inside(other) && !other.inside(one) && overlap(one.shown, other.shown) {
					breaches.push(format!("rule 2, covered: {} and {}", one.shows(), other.shows()));
				}
			}
		}
	}
	breaches
}

fn overlap(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
	let across = f32::from(a.right().min(b.right())) - f32::from(a.left().max(b.left()));
	let down = f32::from(a.bottom().min(b.bottom())) - f32::from(a.top().max(b.top()));
	across > SLACK && down > SLACK
}

/// Rule 3: a text not marked cut lies inside its nearest control or region; inside a scrolling
/// region only across, since the rest is reached by scrolling.
pub(super) fn no_text_cut_off(found: &[Found]) -> Vec<String> {
	found
		.iter()
		.filter(|element| element.is(TEXTS))
		.filter_map(|text| {
			let holder = found.iter().filter(|other| other.is(&["ctl:", "reg:"]) && text.inside(other)).max_by_key(|other| other.path.len())?;
			let (t, h) = (text.bounds, holder.bounds);
			let across = t.left() >= h.left() - px(SLACK) && t.right() <= h.right() + px(SLACK);
			let down = holder.name.starts_with("reg:scroll:") || (t.top() >= h.top() - px(SLACK) && t.bottom() <= h.bottom() + px(SLACK));
			(!(across && down)).then(|| format!("rule 3, cut off: {} in {}", text.shows(), holder.shows()))
		})
		.collect()
}

/// The week lane's picked name belongs to its own mark: 4 pt from its key, and of the marks on its
/// level (those level with its line), nearer to its own than to any other and at least 12 pt from
/// any other's square, which sits 2 pt inside its key. Marks stacked on other levels sit above or
/// below its line.
pub(super) fn lane_name(found: &[Found]) -> Vec<String> {
	let marks: Vec<&Found> = found.iter().filter(|element| element.name.starts_with("ctl:lane:")).collect();
	let mut breaches = Vec::new();
	for (name, id) in found.iter().filter_map(|element| Some((element, element.name.strip_prefix("cut:lane:name-")?))) {
		let own_id = format!("ctl:lane:{id}");
		let Some(own) = marks.iter().find(|mark| mark.name == own_id) else {
			breaches.push(format!("lane name, no mark of its own: {}", name.shows()));
			continue;
		};
		let near = across(name.bounds, own.bounds);
		if near > 4. + SLACK {
			breaches.push(format!("lane name, {near:.1} pt from its own mark: {} beside {}", name.shows(), own.shows()));
		}
		let level = |mark: &&&Found| f32::from(name.bounds.bottom().min(mark.bounds.bottom()) - name.bounds.top().max(mark.bounds.top())) > SLACK;
		for other in marks.iter().filter(|mark| mark.name != own_id).filter(level) {
			let far = across(name.bounds, other.bounds);
			if far <= near || far < 10. - SLACK {
				breaches.push(format!("lane name, {far:.1} pt from another mark: {} beside {}, its own {}", name.shows(), other.shows(), own.shows()));
			}
		}
	}
	breaches
}

/// How far apart two boxes are across; 0 where they meet or overlap.
fn across(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
	f32::from((a.left() - b.right()).max(b.left() - a.right())).max(0.)
}

/// Rule 5: the page area is as wide as the frame says it is, and the page was composed for the
/// width class of that room, which is `class`.
pub(super) fn room(found: &[Found], predicted: Pixels, class: Width) -> Vec<String> {
	let Some(page) = found.iter().find(|element| element.name == "reg:page") else { return vec!["rule 5: no page area".to_owned()] };
	let mut breaches = Vec::new();
	let drawn = page.bounds.size.width;
	if (f32::from(drawn) - f32::from(predicted)).abs() > 1. {
		breaches.push(format!("rule 5, the page area is {:.1} wide, not {:.1}: {}", f32::from(drawn), f32::from(predicted), page.shows()));
	}
	if Width::of(drawn) != class {
		breaches.push(format!("rule 5, the page area of {:.1} is {:?}, not {class:?}", f32::from(drawn), Width::of(drawn)));
	}
	// A page names the width it was composed for at the end of its region's id.
	let composed = format!(":{}", class.name());
	if !found.iter().any(|element| element.is(REGIONS) && element.name.ends_with(&composed) && element.inside(page)) {
		breaches.push(format!("rule 5, the page was not composed as {}", class.name()));
	}
	breaches
}

/// Rule 6: an open Activity is beside the page, `beside` wide, or in the page's place, `taken`
/// wide, as `room` says; "Hide" shows exactly where the room says the page is squeezed or gone,
/// and elsewhere the close key shows in a look whose Activity `closes`.
pub(super) fn activity(found: &[Found], room: Option<ActivityRoom>, (beside, taken): (Pixels, Pixels), closes: bool) -> Vec<String> {
	let named = |name: &str| found.iter().find(|element| element.name == name);
	let (activity, page) = (named("reg:activity"), named("reg:page"));
	let wide = |element: &Found, width: Pixels| (f32::from(element.bounds.size.width) - f32::from(width)).abs() <= 1.;
	let mut breaches = Vec::new();
	match (room, activity) {
		(None, None) => {}
		(None, Some(activity)) => breaches.push(format!("rule 6, Activity is drawn while closed: {}", activity.shows())),
		(Some(_), None) => breaches.push("rule 6, Activity is open and not drawn".to_owned()),
		(Some(ActivityRoom::Beside { .. }), Some(activity)) => {
			if !page.is_some_and(|page| activity.bounds.left() >= page.bounds.right()) || !wide(activity, beside) {
				breaches.push(format!("rule 6, Activity is not {:.1} wide beside the page: {}", f32::from(beside), activity.shows()));
			}
		}
		(Some(ActivityRoom::TakesPage), Some(activity)) => {
			if page.is_some() || !wide(activity, taken) {
				breaches.push(format!("rule 6, Activity does not take the page's {:.1}: {}", f32::from(taken), activity.shows()));
			}
		}
	}
	let hides = room.is_some_and(ActivityRoom::hides);
	for (key, wanted) in [("ctl:activity:hide", hides), ("ctl:activity:close", closes && room.is_some() && !hides)] {
		if named(key).is_some() != wanted {
			breaches.push(format!("rule 6, {key} is {}", if wanted { "missing" } else { "drawn where it should not be" }));
		}
	}
	breaches
}
