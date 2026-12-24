//! The layout rules, read from the ids every control, text and region carries (`kit`'s id
//! scheme) on one drawn frame. Each rule returns one line per breach, naming the element and the
//! box it found.

use gpui_kit::test::{ElementSnapshot, TestQueryExt as _};
use gpui_kit::{Bounds, ElementId, Pixels, Point, Size, Window, point, px};
use gs_json::Json;

use crate::kit::corner_card::{ROW_REACH, TITLE_RIGHT_RESERVE};
use crate::kit::keys::{CORNER_MARK, LIT_MARK, ROW_MARK};
use crate::kit::marks::TICK_MARK;
use crate::kit::pixel::DITHER_BAND;
use crate::kit::popup::{Bar, POPUP_EDGE};
use crate::kit::scroll_edges::{SCROLL_TRACK, SCROLLBAR_W};
use crate::kit::space_sidebar;
use crate::look::compose::Width;

/// The shell in the window's bottom right corner (`kit/notice.rs`) that holds the corner card, and
/// over it the notices that leave by themselves where they would reach it centered at the foot.
const CORNER_SLOT: &str = "reg:corner-slot";
/// The corner card's place in the shell, which holds one card at a time.
const CORNER_CARD: &str = "reg:corner-card";
/// A corner card resting as its title alone.
const TITLE_ROW: &str = "reg:corner-title";
/// The notices that leave by themselves.
pub(super) const NOTICES: &str = "reg:notices";
/// The bar across the window's top.
const TOP_BAR: &str = "reg:top-bar";

/// Less than this is taken as touching, not as a breach.
const SLACK: f32 = 0.5;
/// A region smaller than this is a control or a strip, not a box the hollow-box rule checks.
const BOX_MIN_WIDTH: f32 = 160.;
const BOX_MIN_HEIGHT: f32 = 120.;
/// An empty band between two drawn things is hollow past this height and past this share of its
/// box.
const HOLLOW_LEAST: f32 = 160.;
const HOLLOW_SHARE: f32 = 0.35;
/// WCAG 2.2 AA minimum target size (`24×24 px`) for interactive controls (rule 17).
const MIN_HIT_TARGET: f32 = 24.;

/// One element the rules read: its own id and the ids of the elements around it, outermost first.
pub(super) struct Found {
	pub(super) name: String,
	around: Vec<String>,
	path: Vec<ElementId>,
	pub(super) bounds: Bounds<Pixels>,
	/// The part of it the clipping regions around it (`reg:scroll:`, `reg:pan:`, `reg:sideways:`,
	/// `reg:clip:`, `glide:`) and the tab row's cut show: all of it outside one.
	shown: Bounds<Pixels>,
	/// The part of it the clips that hold what they show in place (`reg:clip:`, `glide:`, the tab
	/// row's cut) show: where a press reaches it, since a hit test stops at a clip. A clip that
	/// scrolls or pans moves the rest into reach.
	answers: Bounds<Pixels>,
	/// True when the element sits inside a height `glide:`, a pan surface or a moving tab row.
	clipped_move: bool,
	/// True when the element is disabled in the accessibility tree.
	disabled: bool,
	/// True when the element or one of its descendants exposes an AccessKit role.
	has_a11y_role: bool,
	/// True when the element sits strictly inside an ancestor `Role::Slider` (pointer-only stop cell).
	in_slider: bool,
	/// True when the frame painted it: not hidden, not clear, not clipped away.
	pub(super) visible: bool,
	/// True for a row in a list (`Key::list_row`, or a menu's `RowHost::short`), which is not a key.
	list_row: bool,
}

fn clips_region(id: &ElementId) -> bool {
	let ElementId::Name(name) = id else { return false };
	["reg:scroll:", "reg:pan:", "reg:sideways:", "reg:clip:", "glide:"].iter().any(|kind| name.starts_with(kind))
}

/// The span a moving tab row draws of the tile an element sits in, where the row marks one: the
/// row draws a tile only up to the next one (`tab-shown:<key>` beside `tab-tile:<key>`), and cuts
/// its press the same. A pop-up opened from a tile is a view of its own and is not cut.
fn tab_cuts(elements: &[ElementSnapshot]) -> impl Fn(&[ElementId]) -> Option<Bounds<Pixels>> + '_ {
	let spans: Vec<(&str, Bounds<Pixels>)> = elements
		.iter()
		.filter_map(|element| match element.path().last() {
			Some(ElementId::Name(name)) => name.strip_prefix("tab-shown:").map(|key| (key, element.bounds())),
			_ => None,
		})
		.collect();
	move |path| {
		let at = path.iter().position(|id| matches!(id, ElementId::Name(name) if name.starts_with("tab-tile:")))?;
		let ElementId::Name(tile) = &path[at] else { return None };
		let in_view = path[at..].iter().any(is_view);
		let key = tile.strip_prefix("tab-tile:")?;
		spans.iter().find(|(span, _)| *span == key).filter(|_| !in_view).map(|(_, bounds)| *bounds)
	}
}

/// A pop-up or a dialog. It is drawn over the page, under the ids of the key that opened it.
fn is_view(id: &ElementId) -> bool {
	matches!(id, ElementId::Name(name) if VIEWS.iter().any(|view| name.starts_with(view)))
}

/// A clip that does not scroll or pan, so what it cuts off cannot be brought into reach.
fn clips_in_place(id: &ElementId) -> bool {
	let ElementId::Name(name) = id else { return false };
	["reg:clip:", "glide:"].iter().any(|kind| name.starts_with(kind))
}

impl Found {
	/// The elements of a frame that carry an id of the kit's scheme.
	pub(super) fn all(elements: &[ElementSnapshot]) -> Vec<Found> {
		// The rules see a space page's parts where they are drawn, one size up from 1600 wide.
		let sized = SizedUp::of(elements);
		let drawn = |element: &ElementSnapshot| sized.as_ref().and_then(|sized| sized.drawn(element)).unwrap_or_else(|| element.bounds());
		let clipping: Vec<&ElementSnapshot> = elements.iter().filter(|element| element.path().last().is_some_and(clips_region)).collect();
		let a11y_paths: Vec<&[ElementId]> = elements.iter().filter(|element| element.role().is_some()).map(|element| element.path()).collect();
		let slider_paths: Vec<&[ElementId]> =
			elements.iter().filter(|element| element.role() == Some(gpui_kit::Role::Slider)).map(|element| element.path()).collect();
		let row_paths: Vec<&[ElementId]> =
			elements.iter().map(ElementSnapshot::path).filter(|path| matches!(path.last(), Some(ElementId::Name(name)) if name.as_ref() == ROW_MARK)).collect();
		let tab_cut = tab_cuts(elements);
		elements
			.iter()
			.filter_map(|element| {
				let (own, around) = element.path().split_last()?;
				let name = kit_name(own)?;
				let path = element.path().to_vec();
				// The page's clips do not cut a view drawn over it: only those inside the view do.
				let view = path.iter().rposition(is_view).unwrap_or(0);
				let around_clips: Vec<&&ElementSnapshot> = clipping.iter().filter(|region| (view + 1..path.len()).contains(&region.path().len()) && path.starts_with(region.path())).collect();
				let shown = around_clips.iter().fold(drawn(element), |shown, region| shown.intersect(&drawn(region)));
				// A clip that scrolls or pans brings what it holds into reach: only the clips in place
				// inside the innermost of those cut where a press lands.
				let in_place = |region: &&&ElementSnapshot| region.path().last().is_some_and(clips_in_place);
				let moving = around_clips.iter().filter(|region| !in_place(region)).max_by_key(|region| region.path().len());
				let moved_from = moving.map_or(0, |region| region.path().len());
				let mut answers = around_clips.iter().filter(|region| region.path().len() > moved_from && in_place(region)).fold(drawn(element), |answers, region| answers.intersect(&drawn(region)));
				// The clips in place around that scroll area may cut it: what they leave of it is all
				// the room it has to bring a key into, so a larger key never shows whole.
				if let Some(port) = moving {
					let whole = drawn(port);
					let left = around_clips.iter().filter(|region| region.path().len() < moved_from && in_place(region)).fold(whole, |left, region| left.intersect(&drawn(region)));
					if left.size.height < whole.size.height {
						answers.size.height = answers.size.height.min(left.size.height);
					}
					if left.size.width < whole.size.width {
						answers.size.width = answers.size.width.min(left.size.width);
					}
				}
				let (shown, answers) = match tab_cut(&path) {
					Some(span) => (shown.intersect(&span), answers.intersect(&span)),
					None => (shown, answers),
				};
				// A pan surface or horizontal scroll strip moves what it holds, so only its shown part
				// counts; a tab row's tile is drawn moved from its place while it travels.
				let clipped_move = around.iter().any(|id| {
					matches!(id, ElementId::Name(name) if name.starts_with("glide:") || name.starts_with("reg:pan:") || name.starts_with("reg:sideways:"))
						|| is_region(id, "reg:tab-row")
				});
				let disabled = element.disabled() == Some(true);
				let has_a11y_role = element.role().is_some() || a11y_paths.iter().any(|p| p.len() > path.len() && p.starts_with(&path));
				let in_slider = slider_paths.iter().any(|slider| path.len() > slider.len() && path.starts_with(slider));
				let list_row = row_paths.iter().any(|row| row.len() == path.len() + 1 && row.starts_with(&path));
				Some(Found { name, around: around.iter().filter_map(kit_name).collect(), path, bounds: drawn(element), shown, answers, clipped_move, disabled, has_a11y_role, in_slider, visible: element.visible(), list_row })
			})
			.collect()
	}

	fn is(&self, kinds: &[&str]) -> bool {
		kinds.iter().any(|kind| self.name.starts_with(kind))
	}

	pub(super) fn inside(&self, other: &Found) -> bool {
		(self.path.len() > other.path.len() && self.path.starts_with(&other.path)) || on_its_line(self, other)
	}

	pub(super) fn scrolls(&self) -> bool {
		self.around.iter().any(|name| name.starts_with("reg:scroll:"))
	}

	/// The name of an enabled control and the part of it a press reaches now.
	pub(super) fn pressable(&self) -> Option<(&str, Bounds<Pixels>)> {
		(self.is(&["ctl:"]) && !self.disabled && self.visible).then(|| (self.name.as_str(), self.shown.intersect(&self.answers)))
	}

	/// The part of it the clipping regions around it show.
	pub(super) fn shown(&self) -> Bounds<Pixels> {
		self.shown
	}

	pub(super) fn region_base(&self) -> &str {
		region_base(&self.name)
	}

	fn fills_reason(&self) -> Option<&str> {
		self.name.split_once("|fills=").map(|(_, why)| why)
	}

	fn shows(&self) -> String {
		let b = self.bounds;
		format!("{} at x {:.1} to {:.1}, y {:.1} to {:.1}", self.name, f32::from(b.left()), f32::from(b.right()), f32::from(b.top()), f32::from(b.bottom()))
	}
}

/// The region's name without any `|fills=<why>` suffix.
pub(super) fn region_base(name: &str) -> &str {
	name.split_once("|fills=").map_or(name, |(base, _)| base)
}

/// Whether `id` names the region `wanted` (for example `"reg:page"`), with or without `|fills=...`.
pub(super) fn is_region(id: &ElementId, wanted: &str) -> bool {
	matches!(id, ElementId::Name(name) if region_base(name) == wanted)
}

/// The region `name` and the elements inside it: what the rules read of a dialog, which covers the
/// page on purpose.
pub(super) fn within(found: Vec<Found>, name: &str) -> Vec<Found> {
	let Some(region) = found.iter().find(|element| element.region_base() == name).map(|region| region.path.clone()) else { return Vec::new() };
	found.into_iter().filter(|element| element.path.starts_with(&region)).collect()
}

/// The part of the scroll region `region` its edge does not fade: all of it but a band at each end
/// it scrolls toward.
fn unfaded_part(region: &Found) -> Bounds<Pixels> {
	let (b, band) = (region.shown, px(DITHER_BAND));
	if region.is(&["reg:sideways:"]) {
		Bounds::from_corners(point(b.left() + band, b.top()), point(b.right() - band, b.bottom()))
	} else {
		Bounds::from_corners(point(b.left(), b.top() + band), point(b.right(), b.bottom() - band))
	}
}

fn fades(element: &Found) -> bool {
	element.is(&["reg:scroll:", "reg:sideways:"])
}

/// Whether a scroll region's edge fades any of `shown`, which lies over that region, on purpose:
/// for a mark, which carries no path of regions around it.
pub(super) fn in_a_fade(found: &[Found], shown: Bounds<Pixels>) -> bool {
	found.iter().filter(|region| fades(region) && region.shown.contains(&shown.center())).any(|region| shown.intersect(&unfaded_part(region)) != shown)
}

/// The words the looks sweep judges, each with the part of it that shows and whether a key that
/// cannot be pressed now holds them (WCAG 1.4.3 leaves those out, so they keep a floor of their
/// own). Left out are words the frame does not draw, words a scroll region's edge fades on
/// purpose, wholly or in part, and words a part floats over (`not_covered` lets one) or an open
/// menu or pop-up lies over. With a dialog or a sheet open, only its words, since the page behind
/// it recedes on purpose.
pub(super) fn judged_words(found: &[Found]) -> Vec<(&str, Bounds<Pixels>, bool)> {
	let sheet = sheet(found).map(|id| format!("reg:hang:{id}"));
	let dialogs: Vec<&Found> = found.iter().filter(|element| element.region_base().starts_with("reg:dialog:") || sheet.as_deref() == Some(element.region_base())).collect();
	let disabled: Vec<&Found> = found.iter().filter(|element| element.disabled).collect();
	let fading: Vec<&Found> = found.iter().filter(|element| fades(element)).collect();
	let unfaded = |words: &Found| fading.iter().filter(|region| words.inside(region)).all(|region| words.shown.intersect(&unfaded_part(region)) == words.shown);
	let open = overlay(found).and_then(|name| found.iter().find(|element| element.region_base() == name));
	let floating: Vec<&Found> = found.iter().filter(|element| element.is(REGIONS) && floats_in(element).is_some()).collect();
	let under = |words: &Found, part: &Found| !words.inside(part) && overlap(words.shown, part.shown);
	let covered = |words: &Found| open.is_some_and(|open| under(words, open)) || (floats_in(words).is_none() && floating.iter().any(|part| under(words, part)));
	found
		.iter()
		.filter(|element| element.is(&["txt:", "cut:"]) && element.visible)
		.filter(|words| dialogs.is_empty() || dialogs.iter().any(|dialog| words.inside(dialog)))
		.filter(|words| unfaded(words) && !covered(words))
		.map(|words| (words.name.as_str(), words.shown, words.disabled || disabled.iter().any(|control| words.inside(control))))
		.collect()
}

/// The region of what lies open over the page on purpose (a dialog, else a menu or a pop-up card),
/// whose rules are read on it alone, as the dialog and pop-up tests read them.
pub(super) fn overlay(found: &[Found]) -> Option<String> {
	["reg:dialog:", "reg:menu:", "reg:card:"].iter().find_map(|kind| found.iter().map(Found::region_base).find(|name| name.starts_with(kind)).map(str::to_owned))
}

/// The sheet hanging from the top bar (Search, the teacher's), by its id, when one is open with no
/// overlay (`overlay`) over it: the page under it recedes on purpose.
pub(super) fn sheet(found: &[Found]) -> Option<String> {
	if overlay(found).is_some() {
		return None;
	}
	found.iter().find_map(|element| element.region_base().strip_prefix("reg:hang:")).map(str::to_owned)
}

/// Where what lies open in front of the page shows, if anything does: an overlay, else a sheet.
pub(super) fn front_shown(found: &[Found]) -> Option<Bounds<Pixels>> {
	let name = overlay(found).or_else(|| sheet(found).map(|id| format!("reg:hang:{id}")))?;
	found.iter().find(|element| element.region_base() == name).map(|region| region.shown)
}

/// Whether the region `name` is drawn.
pub(super) fn has_region(found: &[Found], name: &str) -> bool {
	found.iter().any(|element| element.region_base() == name)
}

/// A key by its name, the part of it that shows, and its words' boxes.
pub(super) type KeyWithWords<'a> = (&'a str, Bounds<Pixels>, Vec<Bounds<Pixels>>);

/// The enabled controls that hold words: the keys the looks sweep hovers and presses.
pub(super) fn keys_with_words(found: &[Found]) -> Vec<KeyWithWords<'_>> {
	found
		.iter()
		.filter(|element| element.is(&["ctl:"]) && !element.disabled)
		.filter_map(|key| {
			let words: Vec<Bounds<Pixels>> = found.iter().filter(|words| words.is(&["txt:", "cut:"]) && words.inside(key)).map(|words| words.shown).collect();
			(!words.is_empty()).then_some((key.name.as_str(), key.shown, words))
		})
		.collect()
}

/// The ids of `found`, in its order.
pub(super) fn names(found: &[Found]) -> Vec<String> {
	found.iter().map(|element| element.name.clone()).collect()
}

/// The lit keys a frame draws, by name, from the mark a key carries where it takes the lit glass.
pub(super) fn lit_keys(elements: &[ElementSnapshot]) -> Vec<String> {
	lit_paths(elements).filter_map(|path| path.iter().rev().find_map(kit_name)).collect()
}

/// The path of each lit key's mark: the key's own path, then the mark.
fn lit_paths(elements: &[ElementSnapshot]) -> impl Iterator<Item = &[ElementId]> {
	elements.iter().map(ElementSnapshot::path).filter(|path| matches!(path.last(), Some(ElementId::Name(name)) if name.as_ref() == LIT_MARK))
}

/// The regions that are a view of their own over the page: a pop-up and a dialog. A corner card is
/// one too.
const VIEWS: [&str; 3] = ["reg:popup:", "reg:hang:", "reg:dialog:"];

/// The corner card `path` is in, or is: the first region inside the corner slot. A card stays until
/// answered.
pub(super) fn corner_card(path: &[ElementId]) -> Option<String> {
	let slot = path.iter().position(|id| is_region(id, CORNER_SLOT))?;
	let card = path[slot + 1..].iter().filter_map(kit_name).find(|name| name.starts_with("reg:"))?;
	Some(region_base(&card).to_owned())
}

/// The view a lit key is in: its corner card, else the innermost pop-up or dialog around it, else
/// the page.
fn view_of(path: &[ElementId]) -> String {
	corner_card(path)
		.or_else(|| path.iter().rev().filter_map(kit_name).find(|name| VIEWS.iter().any(|view| name.starts_with(view))).map(|name| region_base(&name).to_owned()))
		.unwrap_or_else(|| "the page".to_owned())
}

/// A lit key where none may be: in a corner card, a second one in a view, or a row in a list.
pub(super) fn lit_breaches(elements: &[ElementSnapshot]) -> Vec<String> {
	[lit_keys_in_cards(elements), one_lit_key_per_view(elements), lit_rows(elements)].concat()
}

/// A row in a list is never lit: its list's pick is the fill that slides behind it (`Key::slid`).
fn lit_rows(elements: &[ElementSnapshot]) -> Vec<String> {
	let rows: Vec<&[ElementId]> = elements
		.iter()
		.map(ElementSnapshot::path)
		.filter(|path| matches!(path.last(), Some(ElementId::Name(name)) if name.as_ref() == ROW_MARK))
		.filter_map(|path| path.split_last().map(|(_, key)| key))
		.collect();
	lit_paths(elements)
		.filter_map(|path| {
			let (_, key) = path.split_last()?;
			let name = key.iter().rev().find_map(kit_name)?;
			rows.contains(&key).then(|| format!("a lit list row: {name}"))
		})
		.collect()
}

/// A view lights one key at most: the one main action of the page, of a pop-up or of a dialog.
fn one_lit_key_per_view(elements: &[ElementSnapshot]) -> Vec<String> {
	lit_per_view(lit_paths(elements))
}

/// The views that light two keys or more.
fn lit_per_view<'a>(lit: impl Iterator<Item = &'a [ElementId]>) -> Vec<String> {
	let mut views: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
	for path in lit {
		if let Some(key) = path.iter().rev().find_map(kit_name) {
			views.entry(view_of(path)).or_default().push(key);
		}
	}
	views.into_iter().filter(|(_, keys)| keys.len() > 1).map(|(view, keys)| format!("two lit keys in one view, {view}: {}", keys.join(", "))).collect()
}

/// A corner card comes to the learner, so it holds no lit key: the page under it keeps its own.
fn lit_keys_in_cards(elements: &[ElementSnapshot]) -> Vec<String> {
	lit_paths(elements)
		.filter_map(|path| {
			let card = corner_card(path)?;
			let key = path.iter().rev().find_map(kit_name)?;
			Some(format!("lit key in a corner card: {key} in {card}"))
		})
		.collect()
}

fn kit_name(id: &ElementId) -> Option<String> {
	let ElementId::Name(name) = id else { return None };
	["ctl:", "txt:", "cut:", "reg:"].iter().any(|kind| name.starts_with(kind)).then(|| name.to_string())
}

const CONTROLS_AND_TEXTS: &[&str] = &["ctl:", "txt:", "cut:"];
const REGIONS: &[&str] = &["reg:"];

/// Rule 1: every control and text lies inside the window across, and down unless it scrolls.
pub(super) fn inside_the_window(found: &[Found], window: Size<Pixels>) -> Vec<String> {
	let (width, height) = (f32::from(window.width) + SLACK, f32::from(window.height) + SLACK);
	found
		.iter()
		.filter(|element| element.is(CONTROLS_AND_TEXTS))
		.filter(|element| {
			let b = if element.clipped_move {
				if element.shown.size.width <= px(SLACK) || element.shown.size.height <= px(SLACK) {
					return false;
				}
				element.shown
			} else {
				element.bounds
			};
			let across = f32::from(b.left()) >= -SLACK && f32::from(b.right()) <= width;
			let down = element.scrolls() || (f32::from(b.top()) >= -SLACK && f32::from(b.bottom()) <= height);
			!(across && down)
		})
		.map(|element| format!("rule 1, outside the window: {}", element.shows()))
		.collect()
}

/// Regions drawn floating over the page on purpose: the bottom corner slot and the notices centered
/// at the window's foot, on a deferred overlay layer, the magnifier's mini-map, the sidebar, which
/// lies over the page in a narrow window (beside the page, `page_room` holds the page clear of it),
/// the open file's pane on a space's page, which `covers_hide_the_page` checks, the Graph's
/// panel at the picture's left, and the sidebar's key, a tile drawn over the top bar.
const FLOATING: &[&str] = &[
	"reg:corner-slot",
	NOTICES,
	"reg:magnifier:mini-map",
	SIDEBAR,
	SIDEBAR_KEY,
	COVERS[0],
	"reg:graph:panel-float",
	"reg:graph:canvas",
];

/// Regions nothing of the page is drawn under: the open file's pane on a space's page, which stands
/// beside a page 992 points wide or wider and covers a narrower one whole.
const COVERS: &[&str] = &["reg:progress:file-pane"];

/// Floating regions that must still never overlap each other: the sidebar over the page ends left
/// of the corner card that stays. A notice that leaves by itself floats over it like any pop-up.
const FLOATING_APART: &[(&str, &str)] = &[(SIDEBAR, "reg:corner-card")];

/// The space's sidebar, beside the page or over it.
const SIDEBAR: &str = "reg:sidebar";
/// The sidebar's key: a tile drawn over the top bar.
const SIDEBAR_KEY: &str = "reg:sidebar:key";

/// The room the page has in a window `window_w` wide, with the bar's words `grown`: all of it, less the sidebar's slot while the
/// sidebar stands beside the page.
pub(super) fn page_room(found: &[Found], window_w: Pixels, grown: f32) -> Pixels {
	let beside = found.iter().find(|element| element.region_base() == SIDEBAR).map(|sidebar| f32::from(sidebar.bounds.size.width)).filter(|&width| space_sidebar::docks(f32::from(window_w), width, grown));
	beside.map_or(window_w, |width| window_w - px(space_sidebar::slot_width(width)))
}

/// A space page's parts are drawn one size up about their corner from 1600 wide, while a frame
/// records each element where it was laid out, before the size up.
pub(super) struct SizedUp {
	parts: Vec<ElementId>,
	corner: Point<Pixels>,
	up: f32,
}

impl SizedUp {
	/// The size up of the page in `elements`, if one is drawn larger than it was laid out.
	pub(super) fn of(elements: &[ElementSnapshot]) -> Option<SizedUp> {
		let region = |base: &str| elements.iter().find(|el| el.path().last().is_some_and(|id| matches!(id, ElementId::Name(name) if region_base(name) == base)));
		let (page, parts) = (region("reg:progress:laid")?, region("reg:progress:parts")?);
		let up = page.bounds().size.width / parts.bounds().size.width;
		((up - 1.).abs() >= 1e-3).then(|| SizedUp { parts: parts.path().to_vec(), corner: parts.bounds().origin, up })
	}

	/// Where `element` is drawn, if it is among the parts.
	pub(super) fn drawn(&self, element: &ElementSnapshot) -> Option<Bounds<Pixels>> {
		let at = |p: Point<Pixels>| point(self.corner.x + (p.x - self.corner.x) * self.up, self.corner.y + (p.y - self.corner.y) * self.up);
		element.path().starts_with(&self.parts).then(|| Bounds::from_corners(at(element.bounds().origin), at(element.bounds().bottom_right())))
	}
}

/// The floating region `element` is or sits in, if any.
fn floats_in(element: &Found) -> Option<&'static str> {
	FLOATING.iter().copied().find(|floating| is_in(element, floating))
}

/// Whether `element` is the region `region` or sits in it.
fn is_in(element: &Found, region: &str) -> bool {
	element.region_base() == region || element.around.iter().any(|name| region_base(name) == region)
}

/// The keys shown inside the region `region`.
pub(super) fn keys_in<'a>(found: &'a [Found], region: &'a str) -> impl Iterator<Item = &'a Found> {
	found.iter().filter(move |part| part.visible && part.is(&["ctl:"]) && is_in(part, region))
}

/// Whether two elements of different floating regions are still kept apart (`FLOATING_APART`).
fn kept_apart(one: &Found, other: &Found) -> bool {
	FLOATING_APART.iter().any(|&(a, b)| (is_in(one, a) && is_in(other, b)) || (is_in(one, b) && is_in(other, a)))
}

/// Whether `part` of the top bar lies wholly on `line`, one line of the two-line bar. A line is a
/// clear layer behind its keys, not a box around them, so it holds them by place.
fn on_its_line(part: &Found, line: &Found) -> bool {
	let is_line = [Bar::TopUpper, Bar::TopLower].iter().any(|bar| line.region_base().strip_prefix("reg:") == Some(bar.name()));
	is_line && is_in(part, "reg:top-bar") && part.shown.intersect(&line.shown) == part.shown
}

/// Rule 2: no two regions overlap, nor two controls or texts, unless one holds the other. Inside a
/// scrolling region only the part it shows is compared. Elements in a floating region are compared
/// only against others in the same one, so the corner card never collides with the notices,
/// without treating intentional floating over the page as a breach.
pub(super) fn not_covered(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	for kinds in [REGIONS, CONTROLS_AND_TEXTS] {
		let group: Vec<&Found> = found.iter().filter(|element| element.is(kinds)).collect();
		for (at, one) in group.iter().enumerate() {
			for other in &group[at + 1..] {
				if floats_in(one) != floats_in(other) && !kept_apart(one, other) {
					continue;
				}
				if !one.inside(other) && !other.inside(one) && overlap(one.shown, other.shown) {
					breaches.push(format!("rule 2, covered: {} and {}", one.shows(), other.shows()));
				}
			}
		}
	}
	breaches
}

/// A cover hides the page whole: nothing under it is drawn but what it holds and what floats over
/// everything, so the page never shows cut in part where the learner works on it. The page stays
/// laid out under it, hidden, so its keys keep their focus.
pub(super) fn covers_hide_the_page(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	for cover in found.iter().filter(|element| COVERS.contains(&element.region_base())) {
		let under = found.iter().filter(|element| element.visible && floats_in(element).is_none() && !element.inside(cover) && !cover.inside(element) && overlap(element.shown, cover.shown));
		breaches.extend(under.map(|element| format!("cover, the page shows in part: {} under {}", element.shows(), cover.shows())));
	}
	breaches
}

/// The lasting corner card lies over no part of the page of the `kinds` given (`"ctl:"` for its
/// keys, `"txt:"` and `"cut:"` for its words). The card's own keys and words are not asked.
pub(super) fn card_clear_of(found: &[Found], kinds: &[&str]) -> Vec<String> {
	let Some(card) = found.iter().find(|element| element.region_base() == CORNER_CARD) else { return Vec::new() };
	found
		.iter()
		.filter(|part| part.visible && part.is(kinds) && !is_in(part, CORNER_SLOT) && overlap(part.shown, card.shown))
		.map(|part| format!("a corner card covers the page: {} under {}", part.shows(), card.shows()))
		.collect()
}

/// The lasting corner card covers neither the top bar nor a pop-up or dialog.
pub(super) fn card_clear_of_the_bar_and_pop_ups(found: &[Found]) -> Vec<String> {
	let Some(card) = found.iter().find(|element| element.region_base() == CORNER_CARD) else { return Vec::new() };
	found
		.iter()
		.filter(|part| part.visible && (part.region_base() == TOP_BAR || VIEWS.iter().any(|view| part.name.starts_with(view))) && overlap(part.shown, card.shown))
		.map(|part| format!("a corner card covers {}: {}", part.shows(), card.shows()))
		.collect()
}

/// The page runs on past the lasting corner card to its own foot, and the card floats over it. So a
/// part of the page (a control, a text or a region, outside the corner slot and whatever else
/// floats) that is drawn and laid out across the card's top edge is shown below that edge too: no
/// clip around it ends at that edge, as the page's scroll did when it ended at the cards.
pub(super) fn cut_at_the_cards(found: &[Found]) -> Vec<String> {
	let Some(card) = found.iter().find(|element| element.region_base() == CORNER_CARD) else { return Vec::new() };
	let edge = f32::from(card.bounds.top());
	found
		.iter()
		.filter(|part| part.visible && floats_in(part).is_none())
		.filter(|part| f32::from(part.bounds.top()) < edge - SLACK && f32::from(part.bounds.bottom()) > edge + SLACK)
		.filter(|part| (f32::from(part.shown.bottom()) - edge).abs() <= SLACK)
		.map(|part| format!("cut at the corner card's top edge {edge:.1}: {} shows only above it", part.shows()))
		.collect()
}

/// The cards drawn in the corner card's place: one at most.
pub(super) fn corner_cards(found: &[Found]) -> Vec<&Found> {
	found.iter().filter(|card| card.is(REGIONS) && card.around.last().is_some_and(|holder| region_base(holder) == CORNER_CARD)).collect()
}

/// Every corner card is made one way. Its title (its first line of own words, its texts outside its
/// keys) stands on the lines of the section size, `title_line` apart. Its title, its row of keys and
/// what its rows hold start at one left edge, its two sides are equally wide, no key reaches past a
/// side, and every key of its bottom row sits on one line (never stretched full width to push its
/// neighbor onto a second row). A row (a control marked a list row, or one holding more than one
/// text, which no key does) reaches out past both sides by the same reach, so what it holds starts
/// at that edge. The row of keys is the keys under all its words; a card whose only key stands
/// beside its title, a ×, has no row of keys.
pub(super) fn cards_made_one_way(found: &[Found], title_line: f32, body_line: f32, padding: f32, title_row_h: f32) -> Vec<String> {
	let mut breaches = Vec::new();
	let cards = corner_cards(found);
	for card in cards {
		if card.region_base() == TITLE_ROW {
			breaches.extend(title_row_made_one_way(found, card, body_line, padding, title_row_h));
			continue;
		}
		let own = |part: &&Found| part.inside(card) && !part.around[card.around.len() + 1..].iter().any(|name| name.starts_with("ctl:"));
		let words: Vec<&Found> = found.iter().filter(|part| part.is(&["txt:", "cut:"])).filter(own).collect();
		let is_row = |control: &&Found| control.list_row || found.iter().filter(|text| text.is(&["txt:", "cut:"]) && text.inside(control)).count() > 1;
		let (rows, keys): (Vec<&Found>, Vec<&Found>) = found.iter().filter(|part| part.is(&["ctl:"])).filter(own).partition(is_row);
		let Some(title) = words.iter().min_by(|a, b| f32::from(a.bounds.top()).total_cmp(&f32::from(b.bounds.top()))) else { continue };
		let lines = f32::from(title.bounds.size.height) / title_line;
		if lines < 0.5 || (lines - lines.round()).abs() > 0.05 {
			breaches.push(format!("a corner card's title is not on lines {title_line:.0} apart, the section size's: {} in {}", title.shows(), card.shows()));
		}
		let left = f32::from(title.bounds.left());
		let side = left - f32::from(card.bounds.left());
		let inner_right = f32::from(card.bounds.right()) - side;
		let right = words.iter().chain(&keys).map(|part| f32::from(part.bounds.right())).fold(left, f32::max);
		if (right - inner_right).abs() > SLACK {
			breaches.push(format!("a corner card's sides differ, {side:.1} at the left and {:.1} at the right: {}", f32::from(card.bounds.right()) - right, card.shows()));
		}
		for key in keys.iter().filter(|key| f32::from(key.bounds.left()) < left - SLACK || f32::from(key.bounds.right()) > inner_right + SLACK) {
			breaches.push(format!("a key reaches past its corner card's side: {} in {}", key.shows(), card.shows()));
		}
		let under_words = words.iter().map(|word| f32::from(word.bounds.bottom())).fold(f32::MIN, f32::max);
		let row: Vec<&&Found> = keys.iter().filter(|key| f32::from(key.bounds.top()) >= under_words - SLACK).collect();
		let foot = row.iter().map(|key| f32::from(key.bounds.bottom())).fold(f32::MIN, f32::max);
		if let Some(first) = row.iter().filter(|key| (f32::from(key.bounds.bottom()) - foot).abs() <= SLACK).min_by(|a, b| f32::from(a.bounds.left()).total_cmp(&f32::from(b.bounds.left())))
			&& (f32::from(first.bounds.left()) - left).abs() > SLACK
		{
			breaches.push(format!("a corner card's keys start {:.1} right of its title's left edge {left:.1}: {} in {}", f32::from(first.bounds.left()) - left, first.shows(), card.shows()));
		}
		for key in &row {
			if (f32::from(key.bounds.bottom()) - foot).abs() > SLACK {
				breaches.push(format!("a corner card's keys wrapped onto a second row: {} in {}", key.shows(), card.shows()));
			}
		}
		let reach = f32::from(ROW_REACH);
		for row in rows {
			let (out_left, out_right) = (left - f32::from(row.bounds.left()), f32::from(row.bounds.right()) - inner_right);
			if (out_left - reach).abs() > SLACK || (out_right - reach).abs() > SLACK {
				breaches.push(format!("a corner card's row reaches {out_left:.1} past its title's left edge and {out_right:.1} past its right side, not {reach:.0} past each: {} in {}", row.shows(), card.shows()));
			}
		}
	}
	breaches
}

/// A card resting as its title is made the one way too: its one key is its whole face, matching
/// the foot notice pill's height (`size.title_row`), its title stays on one single line (`body_line`),
/// starts `padding` in from its left edge, is vertically centered, and stays clear of the trailing
/// expand chevron on its right.
fn title_row_made_one_way(found: &[Found], card: &Found, body_line: f32, padding: f32, expected_h: f32) -> Vec<String> {
	let inside = |kinds: &[&str]| found.iter().filter(|part| part.is(kinds) && part.inside(card)).collect::<Vec<_>>();
	let (keys, words) = (inside(&["ctl:"]), inside(&["txt:", "cut:"]));
	let ([face], [title]) = (&keys[..], &words[..]) else {
		return vec![format!("a corner card's title row holds {} keys and {} texts, not its face and its title: {}", keys.len(), words.len(), card.shows())];
	};
	let mut breaches = Vec::new();
	let edges = |b: Bounds<Pixels>| [b.left(), b.top(), b.right(), b.bottom()].map(f32::from);
	if edges(face.bounds).iter().zip(edges(card.bounds)).any(|(face, card)| (face - card).abs() > SLACK) {
		breaches.push(format!("a corner card's title row is not one key across its face: {} in {}", face.shows(), card.shows()));
	}
	let card_h = f32::from(card.bounds.size.height);
	if (card_h - expected_h).abs() > SLACK {
		breaches.push(format!("a corner card's title row is {card_h:.1} tall, not {expected_h:.0}: {}", card.shows()));
	}
	let title_h = f32::from(title.bounds.size.height);
	if (title_h - body_line).abs() > SLACK {
		breaches.push(format!("a corner card's title row is not one single line ({body_line:.0}): {title_h:.1} in {}", title.shows()));
	}
	let [left, top, right, bottom] = edges(card.bounds);
	let [t_left, t_top, t_right, t_bottom] = edges(title.bounds);
	if (t_left - left - padding).abs() > SLACK {
		breaches.push(format!("a corner card's title row has {:.1} at its left, not the card's padding {padding:.0}: {}", t_left - left, title.shows()));
	}
	let (top_room, bottom_room) = (t_top - top, bottom - t_bottom);
	if (top_room - bottom_room).abs() > SLACK {
		breaches.push(format!("a corner card's title row is off-center vertically ({top_room:.1} top, {bottom_room:.1} bottom): {}", title.shows()));
	}
	if right - t_right < TITLE_RIGHT_RESERVE - SLACK {
		breaches.push(format!("a corner card's title row's title runs {:.1} from its right edge, inside its chevron reserve {TITLE_RIGHT_RESERVE:.0}: {}", right - t_right, title.shows()));
	}
	breaches
}

fn overlap(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
	let across = f32::from(a.right().min(b.right())) - f32::from(a.left().max(b.left()));
	let down = f32::from(a.bottom().min(b.bottom())) - f32::from(a.top().max(b.top()));
	across > SLACK && down > SLACK
}

/// Rule 3: a text lies inside its nearest control or region; a text marked cut, which ends where
/// its room does, only up and down; inside a scrolling region only across, since the rest is reached
/// by scrolling, and not at all in a wide formula's or table's sideways scroll (`reg:sideways:`) or
/// a box that clips on purpose (`reg:clip:`, made only by `kit::clipping` and
/// `kit::clipping_while`). A table's cells are regions inside its scroll, so a formula wider than
/// its cell still fails. Drawn math counts as text (`txt:math`).
pub(super) fn no_text_cut_off(found: &[Found]) -> Vec<String> {
	found
		.iter()
		.filter(|element| element.is(&["txt:", "cut:"]))
		.filter_map(|text| {
			let holder = found.iter().filter(|other| other.is(&["ctl:", "reg:"]) && text.inside(other)).max_by_key(|other| other.path.len())?;
			if holder.name.starts_with("reg:sideways:") || holder.name.starts_with("reg:clip:") {
				return None;
			}
			let (t, h) = (text.bounds, holder.bounds);
			let across = text.is(&["cut:"]) || (t.left() >= h.left() - px(SLACK) && t.right() <= h.right() + px(SLACK));
			// Exempt vertical clipping only when a height glide sits strictly between the holder
			// and this text, never for controls or nested regions inside a glide.
			let glides_between = text.path[holder.path.len()..].iter().any(|id| matches!(id, ElementId::Name(name) if name.starts_with("glide:")));
			let down = holder.name.starts_with("reg:scroll:") || glides_between || (t.top() >= h.top() - px(SLACK) && t.bottom() <= h.bottom() + px(SLACK));
			(!(across && down)).then(|| format!("rule 3, cut off: {} in {}", text.shows(), holder.shows()))
		})
		.collect()
}

/// Rule 9: every tile of the tab row lies across inside it, so a long name or a crumb never pushes
/// a tab under the window buttons or the bar's keys; what does not fit folds into "N more".
pub(super) fn tabs_in_row(found: &[Found]) -> Vec<String> {
	let Some(row) = found.iter().find(|element| region_base(&element.name) == "reg:tab-row") else { return Vec::new() };
	let (left, right) = (row.bounds.left() - px(SLACK), row.bounds.right() + px(SLACK));
	found
		.iter()
		.filter(|element| element.is(&["ctl:nav:"]) && element.inside(row) && (element.bounds.left() < left || element.bounds.right() > right))
		.map(|tile| format!("rule 9, a tab tile reaches outside the tab row: {} in {}", tile.shows(), row.shows()))
		.collect()
}

/// Rule 8: the choice tiles of one line are all as tall as its tallest.
pub(super) fn choice_tiles_level(found: &[Found]) -> Vec<String> {
	let tiles: Vec<&Found> = found
		.iter()
		.filter(|tile| {
			tile.name
				.strip_prefix("ctl:lesson:choice-")
				.or_else(|| tile.name.strip_prefix("reg:lesson:choice-"))
				.is_some_and(|at| at.parse::<usize>().is_ok())
		})
		.collect();
	let mut breaches = Vec::new();
	for (at, tile) in tiles.iter().enumerate() {
		for other in &tiles[at + 1..] {
			let one_line = (f32::from(tile.bounds.top()) - f32::from(other.bounds.top())).abs() < SLACK;
			if one_line && (f32::from(tile.bounds.size.height) - f32::from(other.bounds.size.height)).abs() >= SLACK {
				breaches.push(format!("rule 8, tiles of one line differ in height: {} and {}", tile.shows(), other.shows()));
			}
		}
	}
	breaches
}

/// Rule 15: plan and problem cells sharing a horizontal band with non-overlapping X ranges align
/// top and bottom, vertically stacked right-column `Plan` and problem rows share one left edge,
/// step/problem numbers sharing a horizontal row share one top line, and any unfolded Hide plan
/// and Plan map controls stay grouped close to the cells.
pub(super) fn plan_cells_level(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	let plan_cells: Vec<&Found> = found
		.iter()
		.filter(|el| el.name.starts_with("reg:lesson:plan-") && el.name.ends_with("-cell"))
		.collect();
	let problem_cells: Vec<&Found> = found
		.iter()
		.filter(|el| {
			el.name
				.strip_prefix("ctl:lesson:problem-")
				.is_some_and(|rest| !rest.is_empty() && !rest.starts_with("choice-") && !rest.starts_with("segment-"))
		})
		.collect();
	for (kind, group) in [("plan", &plan_cells), ("problem", &problem_cells)] {
		for (at, one) in group.iter().enumerate() {
			for other in &group[at + 1..] {
				let same_band = f32::from(one.bounds.top()) < f32::from(other.bounds.bottom()) - SLACK && f32::from(other.bounds.top()) < f32::from(one.bounds.bottom()) - SLACK;
				let x_disjoint = f32::from(one.bounds.right()) <= f32::from(other.bounds.left()) + SLACK
					|| f32::from(other.bounds.right()) <= f32::from(one.bounds.left()) + SLACK;
				if same_band && x_disjoint {
					if (f32::from(one.bounds.top()) - f32::from(other.bounds.top())).abs() >= SLACK
						|| (f32::from(one.bounds.bottom()) - f32::from(other.bounds.bottom())).abs() >= SLACK
					{
						breaches.push(format!("rule 15, {kind} cells of one row are not level: {} and {}", one.shows(), other.shows()));
					}
				} else if !same_band && !x_disjoint && (f32::from(one.bounds.left()) - f32::from(other.bounds.left())).abs() >= SLACK {
					breaches.push(format!("rule 15, vertical {kind} rows do not share one left edge: {} and {}", one.shows(), other.shows()));
				}
			}
		}
	}
	let numbers: Vec<&Found> = found
		.iter()
		.filter(|el| (el.name.starts_with("txt:lesson:plan-") || el.name.starts_with("txt:lesson:problem-")) && el.name.ends_with("-number"))
		.collect();
	for (at, one) in numbers.iter().enumerate() {
		for other in &numbers[at + 1..] {
			let x_disjoint = f32::from(one.bounds.right()) <= f32::from(other.bounds.left()) + SLACK
				|| f32::from(other.bounds.right()) <= f32::from(one.bounds.left()) + SLACK;
			let same_band = x_disjoint && (f32::from(one.bounds.top()) - f32::from(other.bounds.top())).abs() < 40.;
			if same_band && (f32::from(one.bounds.top()) - f32::from(other.bounds.top())).abs() > 2.5 {
				breaches.push(format!("rule 15, plan numbers of one row jump vertically: {} and {}", one.shows(), other.shows()));
			}
		}
	}
	let has_collapse = found.iter().any(|el| el.name == "txt:lesson:plan-collapse");
	if has_collapse
		&& let (Some(collapse), Some(map_btn)) = (
			found.iter().find(|el| el.name == "ctl:lesson:plan"),
			found.iter().find(|el| el.name == "ctl:lesson:plan-map-open"),
		)
	{
		let horiz_gap = f32::from(map_btn.bounds.left()) - f32::from(collapse.bounds.right());
		if horiz_gap > 120. {
			breaches.push(format!("rule 15, Plan map floats {:.1} pt away from Hide plan: {} and {}", horiz_gap, collapse.shows(), map_btn.shows()));
		}
		if let Some(first_cell) = plan_cells.first() {
			let vert_gap = f32::from(first_cell.bounds.top()) - f32::from(map_btn.bounds.bottom());
			if vert_gap > 28. {
				breaches.push(format!("rule 15, Plan map sits {:.1} pt above the step cells: {} and {}", vert_gap, map_btn.shows(), first_cell.shows()));
			}
		}
	}
	breaches
}

/// Whether the content of the scrolling region `region` reaches past its top or its bottom.
fn overflows(found: &[Found], region: &Found) -> bool {
	let (top, bottom) = (f32::from(region.bounds.top()) - SLACK, f32::from(region.bounds.bottom()) + SLACK);
	found.iter().filter(|element| element.inside(region)).any(|element| f32::from(element.bounds.top()) < top || f32::from(element.bounds.bottom()) > bottom)
}

/// How far the content of the scrolling region `region` reaches past its top and its bottom, together.
fn overflow(found: &[Found], region: &Found) -> f32 {
	let inside = found.iter().filter(|element| element.inside(region));
	let (top, bottom) = inside.fold((f32::from(region.bounds.top()), f32::from(region.bounds.bottom())), |(top, bottom), element| (top.min(f32::from(element.bounds.top())), bottom.max(f32::from(element.bounds.bottom()))));
	(f32::from(region.bounds.top()) - top) + (bottom - f32::from(region.bounds.bottom()))
}

/// Whether `track` is the scrollbar gutter of `region`: just right of it, from its top.
fn gutter_of(track: &Found, region: &Found) -> bool {
	(f32::from(region.bounds.right()) - f32::from(track.bounds.left())).abs() < SLACK && (f32::from(region.bounds.top()) - f32::from(track.bounds.top())).abs() < SLACK
}

fn is_track(element: &Found) -> bool {
	element.region_base().strip_prefix("reg:") == Some(SCROLL_TRACK)
}

/// Rule 11: a region with edge fades that scrolls by less than two fade bands nearly fits, and a
/// control only partly shown in it is cut by a fade the learner has no reason to scroll past, as a
/// key half under the bottom fade of a panel a few points too short. Drag grips are skipped as in
/// rule 12, and so is a control taller than two fade bands (a whole diagram that opens on a click),
/// since the fade hides only a sliver of it.
pub(super) fn almost_fits(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	for region in found.iter().filter(|element| element.is(&["reg:scroll:"])) {
		let over = overflow(found, region);
		if over <= SLACK || over >= 2. * DITHER_BAND || !found.iter().any(|track| is_track(track) && gutter_of(track, region)) {
			continue;
		}
		for control in found.iter().filter(|element| element.is(&["ctl:"]) && !element.name.ends_with("resize") && element.inside(region)) {
			let (shown, whole) = (f32::from(control.shown.size.height), f32::from(control.bounds.size.height));
			if whole <= 2. * DITHER_BAND && shown > SLACK && shown < whole - SLACK {
				breaches.push(format!("rule 11, almost fits: {} scrolls {over:.1} pt, so {} is cut", region.shows(), control.shows()));
			}
		}
	}
	breaches
}

/// Rule 10: while a `reg:scroll:` region's content overflows it, so its scrollbar shows, no control
/// or text lies on the bar, the right `SCROLLBAR_W` of the gutter just right of the region.
/// Every gutter must stand just right of a region, or the rule could not see it.
pub(super) fn under_the_scrollbar(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	for track in found.iter().filter(|element| is_track(element)) {
		// A gutter beside no region would leave this rule and rule 11 blind to it, so it is a breach.
		let Some(region) = found.iter().filter(|element| element.is(&["reg:scroll:"])).find(|region| gutter_of(track, region)) else {
			breaches.push(format!("rule 10, a scrollbar's gutter stands beside no scrolling region, so rules 10 and 11 cannot read it: {}", track.shows()));
			continue;
		};
		if !overflows(found, region) {
			continue;
		}
		let t = track.bounds;
		let bar = Bounds::from_corners(point(t.right() - px(SCROLLBAR_W), t.top()), t.bottom_right());
		for element in found.iter().filter(|element| element.is(CONTROLS_AND_TEXTS) && overlap(element.shown, bar)) {
			breaches.push(format!("rule 10, under the scrollbar of {}: {}", region.shows(), element.shows()));
		}
	}
	breaches
}

/// Rule 12: a control lies on no region it is not inside, as a key placed over a picture would.
/// A region inside the control is its own, a floating region is compared as in rule 2, and a drag
/// grip (a control named `...resize`, a few points wide) lies on the edge of the panel it resizes.
pub(super) fn control_over_region(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	for control in found.iter().filter(|element| element.is(&["ctl:"]) && !element.name.ends_with("resize")) {
		for region in found.iter().filter(|element| element.is(REGIONS)) {
			if floats_in(control) == floats_in(region) && !control.inside(region) && !region.inside(control) && overlap(control.shown, region.shown) {
				breaches.push(format!("rule 12, a control over a region it is not in: {} over {}", control.shows(), region.shows()));
			}
		}
	}
	breaches
}

/// Each pop-up drawn open: its key (`reg:pop-key:<id>`), its own region (`reg:hang:<id>` when it
/// hangs from a bar, `reg:popup:<id>` when it floats) and whether it hangs.
fn pop_ups(found: &[Found]) -> impl Iterator<Item = (&Found, &Found, bool)> {
	found.iter().filter(|element| element.is(&["reg:pop-key:"])).filter_map(|key| {
		let id = &key.name["reg:pop-key:".len()..];
		let (hang, float) = (format!("reg:hang:{id}"), format!("reg:popup:{id}"));
		let popup = found.iter().find(|element| element.name == hang || element.name == float)?;
		Some((key, popup, popup.name == hang))
	})
}

/// Rule 13: a pop-up opened from a key in a bar hangs from it as Tauri's `.lh-hang` does: its
/// surface starts at the lower edge of the bar that holds the key, and its left or right side lines
/// up with the key's, unless the window's edge pushed it in. A hanging pop-up whose key sits in no
/// bar, or that draws no menu, card or sheet, is a breach too, so the rule never passes what it cannot read.
pub(super) fn hanging(found: &[Found], window: Size<Pixels>) -> Vec<String> {
	// Each line of a two-line top bar is a bar of its own, so the bar holding a key is the
	// smallest one around it.
	let bars: Vec<&Found> = found.iter().filter(|element| Bar::ALL.iter().any(|bar| element.region_base().strip_prefix("reg:") == Some(bar.name()))).collect();
	let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() < SLACK;
	let mut breaches = Vec::new();
	for (key, popup, _) in pop_ups(found).filter(|(_, _, hangs)| *hangs) {
		let middle = key.bounds.center().y;
		let holder = bars.iter().filter(|bar| bar.bounds.top() <= middle && middle <= bar.bounds.bottom()).min_by(|a, b| f32::from(a.bounds.size.height).total_cmp(&f32::from(b.bounds.size.height)));
		let Some(edge) = holder.map(|bar| bar.bounds.bottom()) else {
			breaches.push(format!("rule 13, a hanging pop-up's key sits in no bar: {}", key.shows()));
			continue;
		};
		let Some(surface) = found.iter().find(|element| element.inside(popup) && element.is(&["reg:menu:", "reg:card:", "reg:sheet:"])) else {
			breaches.push(format!("rule 13, a hanging pop-up draws no menu, card or sheet: {}", popup.shows()));
			continue;
		};
		let (s, k) = (surface.bounds, key.bounds);
		if !near(s.top(), edge) {
			breaches.push(format!("rule 13, a pop-up from a key in a bar does not start at the bar's lower edge {:.1}: {} under {}", f32::from(edge), surface.shows(), key.shows()));
		}
		let lined_up = near(s.left(), k.left()) || near(s.right(), k.right());
		let pushed_in = near(s.left(), POPUP_EDGE) || near(s.right(), window.width - POPUP_EDGE);
		if !lined_up && !pushed_in {
			breaches.push(format!("rule 13, a pop-up from a key in a bar is not lined up with its key: {} under {}", surface.shows(), key.shows()));
		}
	}
	breaches
}

/// Rule 14: a pop-up never covers the key that opened it; with no room under the key it opens above.
pub(super) fn key_in_sight(found: &[Found]) -> Vec<String> {
	pop_ups(found)
		.filter(|(key, popup, _)| overlap(key.bounds, popup.bounds))
		.map(|(key, popup, _)| format!("rule 14, a pop-up covers the key that opened it: {} over {}", popup.shows(), key.shows()))
		.collect()
}

/// Rule 16: a pop-up floating off a key below the bars never covers a bar, so the bars and the
/// window buttons in the top one stay in sight. A pop-up from a key in a bar is rule 13's.
pub(super) fn bars_in_sight(found: &[Found]) -> Vec<String> {
	let bars: Vec<&Found> = found.iter().filter(|element| Bar::ALL.iter().any(|bar| element.region_base().strip_prefix("reg:") == Some(bar.name()))).collect();
	let in_a_bar = |key: &Found| bars.iter().any(|bar| bar.bounds.top() <= key.bounds.center().y && key.bounds.center().y <= bar.bounds.bottom());
	let mut breaches = Vec::new();
	for (_, popup, _) in pop_ups(found).filter(|(key, _, hangs)| !*hangs && !in_a_bar(key)) {
		for bar in bars.iter().filter(|bar| overlap(bar.bounds, popup.bounds)) {
			breaches.push(format!("rule 16, a floating pop-up covers a bar: {} over {}", popup.shows(), bar.shows()));
		}
	}
	breaches
}

/// Rule 5: the page area is as wide as the frame says it is, and the page was composed for the
/// width class of that room, which is `class`.
pub(super) fn room(found: &[Found], predicted: Pixels, class: Width) -> Vec<String> {
	let Some(page) = found.iter().find(|element| element.region_base() == "reg:page") else { return vec!["rule 5: no page area".to_owned()] };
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
	if !found.iter().any(|element| element.is(REGIONS) && element.region_base().ends_with(&composed) && element.inside(page)) {
		breaches.push(format!("rule 5, the page was not composed as {}", class.name()));
	}
	breaches
}

/// The tallest empty band, top to bottom, between two boxes that none of them crosses, naming the
/// box above and the box below. Room above the first box and under the last does not count.
fn empty_band<'a>(boxes: &[(&'a str, f32, f32)]) -> Option<(f32, &'a str, &'a str)> {
	let mut sorted = boxes.to_vec();
	sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
	let first = *sorted.first()?;
	let mut above = first;
	let mut best: Option<(f32, &'a str, &'a str)> = None;
	for &(name, top, bottom) in &sorted[1..] {
		let gap = top - above.2;
		if gap > 0. && best.is_none_or(|(was, _, _)| gap > was) {
			best = Some((gap, above.0, name));
		}
		if bottom > above.2 {
			above = (name, top, bottom);
		}
	}
	best
}

fn is_hollow(band: f32, height: f32) -> bool {
	band > HOLLOW_LEAST.max(HOLLOW_SHARE * height)
}

/// Hollow box: a region at least 160 by 120 pt has no empty band taller than 160 pt and than 35%
/// of its height between two things it draws, unless it explicitly says why with `reg_fills`.
/// A region whose only named part is a formula is a line of words around it, so it counts whole.
pub(super) fn hollow_boxes(found: &[Found]) -> Vec<String> {
	let mut breaches = Vec::new();
	for region in found.iter().filter(|element| element.is(REGIONS)) {
		if region.fills_reason().is_some_and(|why| !why.trim().is_empty()) {
			continue;
		}
		let box_ = region.shown;
		let (width, height) = (f32::from(box_.size.width), f32::from(box_.size.height));
		if width < BOX_MIN_WIDTH || height < BOX_MIN_HEIGHT {
			continue;
		}
		let drawn: Vec<(&str, f32, f32)> = found
			.iter()
			.filter(|item| {
				item.inside(region)
					&& (item.is(CONTROLS_AND_TEXTS)
						|| (item.is(REGIONS) && !found.iter().any(|child| child.inside(item) && child.is(CONTROLS_AND_TEXTS) && child.name != "txt:math")))
			})
			.filter_map(|item| {
				let part = item.shown.intersect(&box_);
				(part.size.width > px(0.) && part.size.height > px(0.)).then(|| (item.name.as_str(), f32::from(part.top()), f32::from(part.bottom())))
			})
			.collect();
		if let Some((band, above, below)) = empty_band(&drawn)
			&& is_hollow(band, height)
		{
			breaches.push(format!("hollow box: {} is {height:.0} pt tall with an empty band of {band:.0} pt ({:.0}%) between {above} and {below}", region.shows(), 100. * band / height));
		}
	}
	breaches
}

/// Tab reach ring check: a control's focus ring (drawn `outside` beyond its bounds) lies inside
/// the window across, and down unless the control scrolls.
pub(super) fn ring_inside_the_window(name: &str, bounds: Bounds<Pixels>, scrolls: bool, outside: Pixels, window: Size<Pixels>) -> Option<String> {
	let (left, right) = (f32::from(bounds.left() - outside), f32::from(bounds.right() + outside));
	let (top, bottom) = (f32::from(bounds.top() - outside), f32::from(bounds.bottom() + outside));
	let across = left >= -SLACK && right <= f32::from(window.width) + SLACK;
	let down = scrolls || (top >= -SLACK && bottom <= f32::from(window.height) + SLACK);
	(!(across && down)).then(|| format!("tab reach, focus ring outside the window: {name} ring at x {left:.1} to {right:.1}, y {top:.1} to {bottom:.1}"))
}

/// Drag grips (`*resize`) and non-key display elements (`tab_order::TAKE_NO_KEYS`) are exempt from
/// the `24×24 px` interactive target size check.
fn exempt_from_hit_target(name: &str) -> bool {
	name.ends_with("resize") || super::tab_order::TAKE_NO_KEYS.iter().any(|part| name.contains(part))
}

/// Only drag grips, heatmap cells, and the studied-days tooltip are exempt from exposing a role.
fn exempt_from_a11y_role(name: &str) -> bool {
	name.ends_with("resize") || name.contains(":fact-") || name == "ctl:head:studied"
}

/// A key is a glass tile with the key's radius, never a pill (`docs/ui-rules.md`): no key with corners
/// of its own has them half its height or more.
pub(super) fn no_pills(elements: &[ElementSnapshot]) -> Vec<String> {
	elements
		.iter()
		.filter_map(|mark| {
			let (ElementId::Name(name), key_path) = mark.path().split_last()? else { return None };
			let radius: f32 = name.strip_prefix(CORNER_MARK)?.parse().ok()?;
			let key = elements.iter().find(|element| element.path() == key_path)?;
			let high = f32::from(key.bounds().size.height);
			(high > SLACK && radius >= high / 2. - SLACK).then(|| format!("a pill, corners {radius:.0} on a key {high:.0} high: {}", key_path.iter().rev().find_map(kit_name).unwrap_or_default()))
		})
		.collect()
}

/// The roles of what a learner presses, picks or types in, as the tree a screen reader reads writes them.
const CONTROL_ROLES: &[&str] = &[
	"Button", "CheckBox", "Switch", "RadioButton", "Tab", "Link", "MenuItem", "MenuItemCheckBox", "MenuItemRadio", "ListBoxOption", "TreeItem", "ComboBox",
	"Slider", "TimeInput", "TextInput", "MultilineTextInput", "SearchInput", "PasswordInput",
];

/// The tree a screen reader reads of the frame last drawn, as JSON.
fn read_tree(window: &Window) -> Json {
	let tree = window.debug_a11y_tree_json().expect("the test's window draws no tree for a screen reader");
	gs_json::parse(&tree).expect("the tree is written as JSON")
}

pub(super) fn heard(window: &Window, control: &ElementId) -> Option<String> {
	let control = format!("{control:?}");
	let tree = read_tree(window);
	let (_, node) = tree["nodes"].as_obj()?.iter().find(|(_, node)| node["element_id"].as_str() == Some(control.as_str()))?;
	node["aria"]["label"].as_str().or(node["aria"]["value"].as_str()).map(str::to_owned)
}

/// Every control in the frame last drawn has a name for VoiceOver, which it says with the control:
/// one it was given, the words drawn in it, or that of a group right round it. And `silent_ticks`.
pub(super) fn silent_controls(window: &Window) -> Vec<String> {
	let tree = read_tree(window);
	let nodes = tree["nodes"].as_obj().expect("the tree has nodes");
	let named = |node: &Json| node["aria"]["label"].as_str().is_some_and(|label| !label.trim().is_empty());
	let groups = nodes.iter().map(|(_, node)| node).filter(|node| node["aria"]["role"].as_str() == Some("Group") && named(node));
	let grouped: Vec<&str> = groups.flat_map(|group| group["children"].items()).filter_map(Json::as_str).collect();
	let silent = nodes.iter().filter(|(id, node)| node["aria"]["role"].as_str().is_some_and(|role| CONTROL_ROLES.contains(&role)) && !named(node) && !grouped.contains(&id.as_str()));
	let mut found: Vec<String> = silent.map(|(_, node)| format!("a {} with no name for VoiceOver: {}", node["aria"]["role"].as_str().unwrap_or_default(), node["element_id"].as_str().unwrap_or_default())).collect();
	found.extend(silent_ticks(&window.elements()));
	found
}

/// A key that holds a check box or an on-off mark says aloud whether it is ticked.
fn silent_ticks(elements: &[ElementSnapshot]) -> Vec<String> {
	elements
		.iter()
		.filter(|mark| matches!(mark.path().last(), Some(ElementId::Name(name)) if name.as_ref() == TICK_MARK))
		.filter_map(|mark| {
			let at = mark.path().iter().rposition(|id| matches!(id, ElementId::Name(name) if name.starts_with("ctl:")))?;
			let key_path = &mark.path()[..=at];
			let key = elements.iter().find(|element| element.path() == key_path)?;
			key.checked().is_none().then(|| kit_name(&key_path[at])).flatten().map(|name| format!("a check box that does not say whether it is ticked: {name}"))
		})
		.collect()
}

/// A list row's least height, the shortest row when the owner decided that a list row keeps its
/// height and is not held to a key's.
const ROW_LEAST: f32 = 30.;

/// The least height of a pressable thing: a key's, and the top bar's tiles' inside the bar.
#[derive(Clone, Copy)]
pub(super) struct KeyHeights {
	pub(super) key: Pixels,
	pub(super) bar: Pixels,
}

/// Rule 17: every enabled interactive control meets the WCAG 2.2 AA `24×24 px` minimum hit target
/// and exposes an AccessKit role (either on itself or on an inner input/switch control). Every
/// pressable thing, enabled or not, is a key high, the top bar's tiles' inside the bar: no key is
/// smaller (`docs/ui-rules.md`). A list row is not a key, and keeps at least a row's least. Each is
/// measured where a press reaches it, after the clips that hold it in place.
pub(super) fn accessibility(found: &[Found], least: KeyHeights) -> Vec<String> {
	let mut breaches = Vec::new();
	for control in found.iter().filter(|el| el.is(&["ctl:"]) && !el.in_slider) {
		let (w, h) = (f32::from(control.answers.size.width), f32::from(control.answers.size.height));
		if w <= SLACK || h <= SLACK {
			continue;
		}
		// A pop-up is drawn under the ids of the key that opened it, so one opened from the top bar
		// holds what it holds by what that is, not by the bar's tiles.
		let in_pop_up = control.around.iter().any(|name| name.starts_with("reg:hang:") || name.starts_with("reg:popup:"));
		let in_bar = !in_pop_up && control.around.iter().any(|name| [TOP_BAR, SIDEBAR_KEY].contains(&region_base(name)));
		let (high, what) = match (control.list_row, in_bar) {
			(true, _) => (ROW_LEAST, "a list row under a row's least height"),
			(false, true) => (f32::from(least.bar), "a pressable thing in the top bar under its tiles' height"),
			(false, false) => (f32::from(least.key), "a pressable thing under a key's height"),
		};
		if h < high - SLACK && !exempt_from_hit_target(&control.name) {
			breaches.push(format!("rule 17, {what} ({h:.1}, not {high:.0}): {}", control.shows()));
		}
		if control.disabled {
			continue;
		}
		let flex_shrunk_tab = control.name.starts_with("ctl:nav:space-") && control.around.iter().any(|a| region_base(a) == "reg:tab-row");
		if !exempt_from_hit_target(&control.name) && ((!flex_shrunk_tab && w < MIN_HIT_TARGET - SLACK) || h < MIN_HIT_TARGET - SLACK) {
			breaches.push(format!("rule 17, hit target under 24x24 pt ({w:.1}x{h:.1}): {}", control.shows()));
		}
		if !control.has_a11y_role && !exempt_from_a11y_role(&control.name) {
			breaches.push(format!("rule 17, interactive control has no AccessKit role: {}", control.shows()));
		}
	}
	breaches
}

#[cfg(test)]
mod tests {
	use gpui_kit::size;

	use super::*;

	fn found_item(name: &str, path: &[&str], (x, y, w, h): (f32, f32, f32, f32)) -> Found {
		let bounds = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
		let path: Vec<ElementId> = path.iter().map(|part| ElementId::Name((*part).to_owned().into())).collect();
		let around = path[..path.len().saturating_sub(1)].iter().filter_map(kit_name).collect();
		Found { name: name.to_owned(), around, path, bounds, shown: bounds, answers: bounds, clipped_move: false, disabled: false, has_a11y_role: true, in_slider: false, visible: true, list_row: false }
	}

	#[test]
	fn a_cover_fails_while_the_page_shows_under_it_in_part() {
		let page = |words_shown: bool| {
			let words = Found { visible: words_shown, ..found_item("reg:progress:words", &["reg:progress:narrow", "reg:progress:words"], (80., 100., 500., 200.)) };
			vec![
				found_item("reg:progress:narrow", &["reg:progress:narrow"], (0., 0., 720., 800.)),
				found_item("reg:progress:file-pane", &["reg:progress:narrow", "reg:progress:file-pane"], (25., 24., 670., 752.)),
				found_item("txt:ow-file:name", &["reg:progress:narrow", "reg:progress:file-pane", "txt:ow-file:name"], (40., 40., 200., 20.)),
				words,
			]
		};
		assert_eq!(covers_hide_the_page(&page(true)).len(), 1, "the words drawn under the cover fail");
		assert!(covers_hide_the_page(&page(false)).is_empty(), "the page hidden whole under the cover passes");
	}

	#[test]
	fn cut_off_math_fails_unless_it_scrolls_sideways_or_its_box_clips_on_purpose() {
		let wide_math_in = |holder: &str| {
			vec![found_item(holder, &[holder], (0., 0., 300., 40.)), found_item("txt:math", &[holder, "txt:math"], (0., 0., 520., 30.))]
		};
		assert_eq!(no_text_cut_off(&wide_math_in("reg:lesson:card")).len(), 1, "math past its card fails");
		assert!(no_text_cut_off(&wide_math_in("reg:sideways:math-1-0")).is_empty(), "a formula's own sideways scroll lets it through");
		let (table, cell) = ("reg:sideways:table-0", "reg:table-cell-1-1");
		let in_a_cell = vec![
			found_item(table, &[table], (0., 0., 300., 40.)),
			found_item(cell, &[table, cell], (200., 0., 200., 40.)),
			found_item("txt:math", &[table, cell, "txt:math"], (212., 0., 250., 30.)),
		];
		assert_eq!(no_text_cut_off(&in_a_cell).len(), 1, "math past its cell fails in a table that scrolls too");
		assert!(no_text_cut_off(&wide_math_in("reg:clip:lesson:answered-0")).is_empty(), "a deliberate clip lets it through");
		assert_eq!(no_text_cut_off(&wide_math_in("reg:pan:plan-popup-nodes")).len(), 1, "a pan surface is no exemption");
	}

	#[test]
	fn a_clip_name_is_set_only_with_its_clip() {
		let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
		let mut bare = Vec::new();
		let mut dirs = vec![src];
		while let Some(dir) = dirs.pop() {
			for entry in std::fs::read_dir(&dir).unwrap().flatten() {
				let path = entry.path();
				if path.is_dir() {
					dirs.push(path);
				} else if std::fs::read_to_string(&path).is_ok_and(|text| text.contains(".id(reg(\"clip:") || text.contains(".id(reg(&format!(\"clip:")) {
					bare.push(path.display().to_string());
				}
			}
		}
		assert!(bare.is_empty(), "name a clipping box with kit::clipping, which also clips: {bare:?}");
	}

	#[test]
	fn hollow_box_catches_stretched_boxes_and_exempts_only_stated_fills() {
		let card = |name: &str| {
			vec![
				found_item(name, &[name], (0., 0., 400., 600.)),
				found_item("txt:card:title", &[name, "txt:card:title"], (16., 16., 200., 24.)),
				found_item("ctl:card:ok", &[name, "ctl:card:ok"], (16., 550., 80., 32.)),
			]
		};
		assert_eq!(hollow_boxes(&card("reg:card")).len(), 1, "a tall empty band between title and foot fails");
		assert!(hollow_boxes(&card("reg:card|fills=keeps actions at the foot")).is_empty(), "a stated fills reason lets it through");
		assert_eq!(hollow_boxes(&card("reg:card|fills=")).len(), 1, "an empty fills reason is not exempted");
		assert_eq!(hollow_boxes(&card("reg:card|fills=   ")).len(), 1, "a blank fills reason is not exempted");
		let compact = vec![
			found_item("reg:card", &["reg:card"], (0., 0., 400., 220.)),
			found_item("txt:card:title", &["reg:card", "txt:card:title"], (16., 16., 200., 24.)),
			found_item("ctl:card:ok", &["reg:card", "ctl:card:ok"], (16., 160., 80., 32.)),
		];
		assert!(hollow_boxes(&compact).is_empty(), "a band under 160 pt is not hollow");
		let one = vec![
			found_item("reg:card", &["reg:card"], (0., 0., 400., 600.)),
			found_item("txt:card:only", &["reg:card", "txt:card:only"], (16., 240., 200., 24.)),
		];
		assert!(hollow_boxes(&one).is_empty(), "a box with one item has no band between two");
		let question = |inside: &str| {
			vec![
				found_item("reg:card", &["reg:card"], (0., 0., 400., 600.)),
				found_item("reg:card:question", &["reg:card", "reg:card:question"], (16., 16., 360., 500.)),
				found_item(inside, &["reg:card", "reg:card:question", inside], (16., 16., 60., 24.)),
				found_item("ctl:card:ok", &["reg:card", "ctl:card:ok"], (16., 550., 80., 32.)),
			]
		};
		assert!(hollow_boxes(&question("txt:math")).iter().all(|breach| !breach.contains(" reg:card ")), "the words around a formula fill their region");
		assert!(hollow_boxes(&question("txt:card:title")).iter().any(|breach| breach.contains(" reg:card ")), "a named title does not fill its region");
	}

	#[test]
	fn under_the_scrollbar_catches_a_key_on_the_bar_only_while_the_region_overflows() {
		let scroller = |content_h: f32, key: (f32, f32, f32, f32)| {
			vec![
				found_item("reg:list", &["reg:list"], (0., 0., 412., 300.)),
				found_item("reg:scroll:list", &["reg:list", "reg:scroll:list"], (0., 0., 400., 300.)),
				found_item("txt:list:row", &["reg:list", "reg:scroll:list", "txt:list:row"], (0., 0., 400., content_h)),
				found_item("reg:scroll-track", &["reg:list", "reg:scroll-track"], (400., 0., 12., 300.)),
				found_item("ctl:list:more", &["reg:list", "ctl:list:more"], key),
			]
		};
		let on_bar = (380., 10., 30., 20.);
		assert_eq!(under_the_scrollbar(&scroller(900., on_bar)).len(), 1, "a key on the bar of a list that scrolls fails");
		assert!(under_the_scrollbar(&scroller(200., on_bar)).is_empty(), "no bar shows while nothing overflows");
		assert!(under_the_scrollbar(&scroller(900., (360., 10., 40., 20.))).is_empty(), "a key that ends where the gutter starts is clear");
	}

	#[test]
	fn almost_fits_catches_a_key_cut_by_a_region_a_few_points_too_short() {
		let panel = |content_h: f32, key: (f32, f32, f32, f32), shown_h: f32| {
			let mut key = found_item("ctl:panel:next", &["reg:panel", "reg:scroll:panel", "ctl:panel:next"], key);
			key.shown.size.height = px(shown_h);
			vec![
				found_item("reg:panel", &["reg:panel"], (0., 0., 400., 300.)),
				found_item("reg:scroll:panel", &["reg:panel", "reg:scroll:panel"], (0., 0., 400., 300.)),
				found_item("txt:panel:words", &["reg:panel", "reg:scroll:panel", "txt:panel:words"], (0., 0., 400., content_h)),
				found_item("reg:scroll-track", &["reg:panel", "reg:scroll-track"], (400., 0., 12., 300.)),
				key,
			]
		};
		assert_eq!(almost_fits(&panel(320., (0., 280., 120., 40.), 20.)).len(), 1, "a key half under the foot of a region 20 pt too short fails");
		assert!(almost_fits(&panel(320., (0., 200., 120., 40.), 40.)).is_empty(), "a key shown whole is fine");
		assert!(almost_fits(&panel(900., (0., 280., 120., 40.), 20.)).is_empty(), "a region with a long way to scroll is read by scrolling");
		assert!(almost_fits(&panel(300., (0., 200., 120., 40.), 40.)).is_empty(), "a region that fits has nothing cut");
		assert!(almost_fits(&panel(320., (0., 100., 400., 210.), 200.)).is_empty(), "a tall control with a sliver under the fade is still seen");
		let mut no_fades = panel(320., (0., 280., 120., 40.), 20.);
		no_fades.retain(|element| !is_track(element));
		assert!(almost_fits(&no_fades).is_empty(), "a region with no edge fades is not dimmed where it cuts");
	}

	#[test]
	fn control_over_region_catches_a_key_laid_on_a_picture_it_is_not_in() {
		let figure = |key_path: &[&str]| {
			vec![
				found_item("reg:figure", &["reg:figure"], (0., 0., 400., 300.)),
				found_item("reg:figure:image", &["reg:figure", "reg:figure:image"], (0., 40., 400., 260.)),
				found_item("ctl:figure:enlarge", key_path, (300., 50., 90., 26.)),
			]
		};
		assert_eq!(control_over_region(&figure(&["reg:figure", "ctl:figure:enlarge"])).len(), 1, "a key placed over the picture fails");
		assert!(control_over_region(&figure(&["reg:figure", "reg:figure:image", "ctl:figure:enlarge"])).is_empty(), "a key inside the region it lies on is its own");
	}

	/// A box as `found_item` takes it: x, y, width, height.
	type At = (f32, f32, f32, f32);

	/// The bars given, a key `reg:pop-key:m` and the menu `reg:menu:m` hanging from it.
	fn hanging_menu(bars: &[(&str, At)], key: At, menu: At) -> Vec<Found> {
		let mut found: Vec<Found> = bars.iter().map(|(name, at)| found_item(name, &[name], *at)).collect();
		found.push(found_item("reg:pop-key:m", &["reg:pop-key:m"], key));
		found.push(found_item("reg:hang:m", &["reg:hang:m"], menu));
		found.push(found_item("reg:menu:m", &["reg:hang:m", "reg:menu:m"], menu));
		found
	}

	#[test]
	fn hanging_catches_a_menu_off_its_bar_or_its_key() {
		let window = size(px(1200.), px(800.));
		let bar = [("reg:top-bar", (0., 0., 1200., 48.))];
		let key = (1000., 6., 60., 36.);
		assert!(hanging(&hanging_menu(&bar, key, (810., 48., 250., 200.)), window).is_empty(), "a menu at the bar's edge with its right side on the key's passes");
		assert_eq!(hanging(&hanging_menu(&bar, key, (810., 52., 250., 200.)), window).len(), 1, "a menu 4 pt under the bar's edge fails");
		assert_eq!(hanging(&hanging_menu(&bar, key, (800., 48., 250., 200.)), window).len(), 1, "a menu lined up with neither side of its key fails");
		let by_the_edge = (1150., 6., 50., 36.);
		assert!(hanging(&hanging_menu(&bar, by_the_edge, (942., 48., 250., 200.)), window).is_empty(), "a menu the window's edge pushed in passes");
	}

	#[test]
	fn hanging_reads_the_line_of_a_two_line_bar_that_holds_the_key() {
		let window = size(px(800.), px(800.));
		let bars = [("reg:top-bar", (0., 0., 800., 96.)), ("reg:top-bar:upper", (0., 0., 800., 48.)), ("reg:top-bar:lower", (0., 48., 800., 48.))];
		let key = (600., 6., 60., 36.);
		assert!(hanging(&hanging_menu(&bars, key, (410., 48., 250., 200.)), window).is_empty(), "a menu at the edge of the key's line passes");
		assert_eq!(hanging(&hanging_menu(&bars, key, (410., 96., 250., 200.)), window).len(), 1, "a menu at the edge of the whole bar fails");
	}

	#[test]
	fn a_line_of_the_bar_holds_what_lies_wholly_on_it() {
		let bar = || found_item("reg:top-bar", &["reg:top-bar"], (0., 0., 800., 96.));
		let line = || found_item("reg:top-bar:lower", &["reg:top-bar", "reg:top-bar:lower"], (0., 48., 800., 48.));
		let covered = |name: &str, around: &[&str], at: At| not_covered(&[bar(), line(), found_item(name, around, at)]).len();
		assert_eq!(covered("reg:tab-row", &["reg:top-bar", "reg:tab-row"], (16., 48., 500., 48.)), 0, "a part of the bar on the line passes");
		assert_eq!(covered("reg:tab-row", &["reg:top-bar", "reg:tab-row"], (16., 40., 500., 48.)), 1, "a part of the bar that spills off the line fails");
		assert_eq!(covered("reg:other", &["reg:other"], (16., 48., 500., 48.)), 2, "a part of the page over the bar's line fails");
	}

	#[test]
	fn hanging_reports_a_key_in_no_bar_and_leaves_floating_pop_ups_alone() {
		let window = size(px(1200.), px(800.));
		let bar = [("reg:top-bar", (0., 0., 1200., 48.))];
		let below_the_bar = (600., 300., 60., 36.);
		assert_eq!(hanging(&hanging_menu(&bar, below_the_bar, (410., 336., 250., 200.)), window).len(), 1, "a hanging menu whose key sits in no bar fails");
		let mut floating = hanging_menu(&bar, below_the_bar, (600., 340., 250., 200.));
		for element in &mut floating {
			element.name = element.name.replace("reg:hang:", "reg:popup:");
		}
		assert!(hanging(&floating, window).is_empty(), "a floating pop-up is not rule 13's");
	}

	#[test]
	fn key_in_sight_catches_a_pop_up_over_its_key() {
		let pop_up = |at: At| vec![found_item("reg:pop-key:f", &["reg:pop-key:f"], (100., 100., 80., 32.)), found_item("reg:popup:f", &["reg:popup:f"], at)];
		assert_eq!(key_in_sight(&pop_up((100., 120., 250., 200.))).len(), 1, "a pop-up drawn over its key fails");
		assert!(key_in_sight(&pop_up((100., 136., 250., 200.))).is_empty(), "a pop-up 4 pt under its key passes");
		assert!(key_in_sight(&pop_up((100., 0., 250., 96.))).is_empty(), "a pop-up 4 pt above its key passes");
	}

	#[test]
	fn bars_in_sight_catches_a_floating_pop_up_over_a_bar() {
		let pop_up = |key: At, at: At| {
			vec![
				found_item("reg:top-bar", &["reg:top-bar"], (0., 0., 1200., 48.)),
				found_item("reg:pop-key:f", &["reg:pop-key:f"], key),
				found_item("reg:popup:f", &["reg:popup:f"], at),
			]
		};
		let low_key = (100., 300., 80., 32.);
		assert_eq!(bars_in_sight(&pop_up(low_key, (100., 20., 250., 276.))).len(), 1, "a pop-up reaching over the top bar fails");
		assert!(bars_in_sight(&pop_up(low_key, (100., 56., 250., 240.))).is_empty(), "a pop-up under the top bar passes");
		assert!(bars_in_sight(&pop_up((100., 6., 80., 36.), (100., 46., 250., 200.))).is_empty(), "a pop-up from a key in the bar is rule 13's");
	}

	#[test]
	fn plan_cells_level_catches_jagged_rows_and_orphaned_plan_map() {
		let level = vec![
			found_item("ctl:lesson:plan", &["reg:lesson:plan-strip", "ctl:lesson:plan"], (12., 10., 90., 30.)),
			found_item("txt:lesson:plan-collapse", &["reg:lesson:plan-strip", "ctl:lesson:plan", "txt:lesson:plan-collapse"], (28., 14., 68., 21.)),
			found_item("ctl:lesson:plan-map-open", &["reg:lesson:plan-strip", "ctl:lesson:plan-map-open"], (110., 10., 96., 30.)),
			found_item("reg:lesson:plan-0-cell", &["reg:lesson:plan-strip", "reg:lesson:plan-0-cell"], (12., 48., 180., 96.)),
			found_item("reg:lesson:plan-1-cell", &["reg:lesson:plan-strip", "reg:lesson:plan-1-cell"], (202., 48., 180., 96.)),
			found_item("txt:lesson:plan-0-number", &["reg:lesson:plan-0-cell", "txt:lesson:plan-0-number"], (20., 56., 12., 20.)),
			found_item("txt:lesson:plan-1-number", &["reg:lesson:plan-1-cell", "txt:lesson:plan-1-number"], (210., 56., 12., 20.)),
		];
		assert!(plan_cells_level(&level).is_empty(), "aligned cells and grouped header pass");
		let jagged = vec![
			found_item("reg:lesson:plan-0-cell", &["reg:lesson:plan-0-cell"], (12., 59., 180., 74.)),
			found_item("reg:lesson:plan-1-cell", &["reg:lesson:plan-1-cell"], (202., 48., 180., 96.)),
		];
		assert_eq!(plan_cells_level(&jagged).len(), 1, "vertically centered jagged cells fail");
		let jagged_problems = vec![
			found_item("ctl:lesson:problem-1", &["ctl:lesson:problem-1"], (12., 59., 180., 74.)),
			found_item("ctl:lesson:problem-2", &["ctl:lesson:problem-2"], (202., 48., 180., 96.)),
		];
		assert_eq!(plan_cells_level(&jagged_problems).len(), 1, "jagged problem cells fail");
		let jumped_numbers = vec![
			found_item("txt:lesson:plan-0-number", &["reg:lesson:plan-0-cell", "txt:lesson:plan-0-number"], (20., 67., 12., 20.)),
			found_item("txt:lesson:plan-1-number", &["reg:lesson:plan-1-cell", "txt:lesson:plan-1-number"], (210., 56., 12., 20.)),
		];
		assert_eq!(plan_cells_level(&jumped_numbers).len(), 1, "vertically jumping step numbers fail");
		let orphaned = vec![
			found_item("ctl:lesson:plan", &["ctl:lesson:plan"], (12., 10., 90., 30.)),
			found_item("txt:lesson:plan-collapse", &["ctl:lesson:plan", "txt:lesson:plan-collapse"], (28., 14., 68., 21.)),
			found_item("ctl:lesson:plan-map-open", &["ctl:lesson:plan-map-open"], (1280., 10., 130., 30.)),
			found_item("reg:lesson:plan-0-cell", &["reg:lesson:plan-0-cell"], (12., 80., 180., 96.)),
		];
		assert_eq!(plan_cells_level(&orphaned).len(), 2, "wide gap and vertical float both fail");
		let vertical_ok = vec![
			found_item("reg:lesson:plan-0-cell", &["reg:ow-right:plan", "reg:lesson:plan-0-cell"], (1080., 120., 320., 36.)),
			found_item("reg:lesson:plan-1-cell", &["reg:ow-right:plan", "reg:lesson:plan-1-cell"], (1080., 160., 320., 54.)),
			found_item("txt:lesson:problem-1-number", &["reg:ow-right:plan", "txt:lesson:problem-1-number"], (1106., 126., 12., 20.)),
			found_item("txt:lesson:problem-2-number", &["reg:ow-right:plan", "txt:lesson:problem-2-number"], (1106., 162., 12., 20.)),
		];
		assert!(plan_cells_level(&vertical_ok).is_empty(), "aligned vertical right-column Plan rows and numbers pass");
		let vertical_drifted = vec![
			found_item("reg:lesson:plan-0-cell", &["reg:ow-right:plan", "reg:lesson:plan-0-cell"], (1080., 120., 320., 36.)),
			found_item("reg:lesson:plan-1-cell", &["reg:ow-right:plan", "reg:lesson:plan-1-cell"], (1088., 160., 312., 36.)),
		];
		assert_eq!(plan_cells_level(&vertical_drifted).len(), 1, "misaligned vertical right-column Plan rows fail");
	}

	#[test]
	fn ring_inside_the_window_catches_controls_hugging_the_edge() {
		let window = size(px(800.), px(600.));
		let inset = Bounds::new(point(px(8.), px(8.)), size(px(100.), px(32.)));
		assert!(ring_inside_the_window("ctl:p:ok", inset, false, px(2.), window).is_none());
		let edge = Bounds::new(point(px(0.), px(8.)), size(px(100.), px(32.)));
		assert!(ring_inside_the_window("ctl:p:edge", edge, false, px(2.), window).is_some(), "a control at x=0 pushes its 2 pt ring outside");
		let below = Bounds::new(point(px(8.), px(700.)), size(px(100.), px(32.)));
		assert!(ring_inside_the_window("ctl:p:below", below, false, px(2.), window).is_some());
		assert!(ring_inside_the_window("ctl:p:below", below, true, px(2.), window).is_none(), "a scrolling control checks across only");
	}

	fn high() -> KeyHeights {
		KeyHeights { key: px(40.), bar: px(36.) }
	}

	#[test]
	fn rule_17_wants_every_pressable_thing_a_key_high_the_top_bars_tiles_36_and_a_list_row_30_in_a_pop_up_too() {
		let at = |name: &str, holder: &str, h: f32| found_item(name, &[holder, name], (0., 0., 60., h));
		assert!(accessibility(&[at("ctl:p:go", "reg:page", 40.)], high()).is_empty(), "a key on a page is 40");
		assert_eq!(accessibility(&[at("ctl:p:small", "reg:page", 36.)], high()).len(), 1, "a 36 point key on a page fails");
		assert!(accessibility(&[at("ctl:head:more", "reg:top-bar", 36.)], high()).is_empty(), "the top bar's tiles are 36");
		assert_eq!(accessibility(&[at("ctl:head:crumb", "reg:top-bar", 28.)], high()).len(), 1, "a 28 point tile in the bar fails");
		let mut off = at("ctl:p:off", "reg:page", 30.);
		off.disabled = true;
		assert_eq!(accessibility(&[off], high()).len(), 1, "a switched-off key is still a key high");
		let row = |h: f32| Found { list_row: true, ..at("ctl:p:row", "reg:page", h) };
		assert!(accessibility(&[row(30.)], high()).is_empty(), "a list row keeps its height down to a row's least");
		assert_eq!(accessibility(&[row(28.)], high()).len(), 1, "a list row under a row's least fails");
		// A pop-up opened from a bar key is drawn under the bar's ids.
		for kind in ["reg:popup:menu", "reg:hang:sheet"] {
			let inside = |h: f32| found_item("ctl:pop:go", &["reg:top-bar", "ctl:head:more", kind, "ctl:pop:go"], (0., 0., 60., h));
			assert_eq!(accessibility(&[inside(36.)], high()).len(), 1, "a 36 point key in {kind} opened from the top bar fails");
			assert!(accessibility(&[Found { list_row: true, ..inside(30.) }], high()).is_empty(), "a list row in {kind} opened from the top bar keeps a row's least");
		}
	}

	#[test]
	fn a_key_with_corners_half_its_height_or_more_is_a_pill() {
		use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
		use gpui_kit::{AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

		use crate::kit::ctl;
		use crate::kit::keys::{Key, KeyKind};
		use crate::look::ActiveLook as _;

		struct Probe;
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let tokens = &cx.look().tokens;
				let key = |thing: &str| Key::new(ctl("probe", thing), KeyKind::Tile).h(tokens.size.key).w(px(120.));
				div().flex().gap(px(8.)).p(px(16.)).child(key("pill").corner(tokens.radius.raised)).child(key("tile").corner(tokens.radius.key)).child(key("plain"))
			}
		}
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, size(px(480.), px(120.)), |_, cx| cx.new(|_| Probe));
		let (found, raised) = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				(no_pills(&window.elements()), f32::from(cx.look().tokens.radius.raised))
			})
			.unwrap();
		assert_eq!(found, [format!("a pill, corners {raised:.0} on a key 40 high: ctl:probe:pill")], "only the key with a raised card's corners is a pill");
	}

	#[test]
	fn a_control_says_its_name_and_a_check_box_whether_it_is_ticked() {
		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Toggled, Window, div};

		use crate::kit::ctl;
		use crate::kit::keys::{Key, KeyKind};
		use crate::kit::marks::bar_check_box;

		struct Probe;
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let mut key = |thing: &str| Key::new(ctl("probe", thing), KeyKind::Bar).size(px(40.)).child(bar_check_box(ElementId::Name(thing.to_owned().into()), true, window, cx));
				let whole = key("whole").aria_label("Done").aria_toggled(Toggled::True);
				let (no_state, no_name, bare) = (key("no-state").aria_label("Done"), key("no-name").aria_toggled(Toggled::False), key("bare"));
				div().flex().gap(px(8.)).p(px(16.)).child(whole).child(no_state).child(no_name).child(bare)
			}
		}
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, size(px(480.), px(120.)), |_, cx| cx.new(|_| Probe));
		let mut found = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				silent_controls(window)
			})
			.unwrap();
		found.sort();
		assert_eq!(
			found,
			[
				"a Button with no name for VoiceOver: Name(\"ctl:probe:bare\")",
				"a Button with no name for VoiceOver: Name(\"ctl:probe:no-name\")",
				"a check box that does not say whether it is ticked: ctl:probe:bare",
				"a check box that does not say whether it is ticked: ctl:probe:no-state",
			]
		);
	}

	#[test]
	fn a_row_in_a_list_picked_with_the_lit_glass_is_a_breach_and_one_on_the_sliding_fill_is_not() {
		use gpui_kit::base::Selectable as _;
		use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
		use gpui_kit::{AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

		use crate::kit::ctl;
		use crate::kit::keys::{Key, KeyKind};
		use crate::look::ActiveLook as _;

		struct Probe;
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let tokens = &cx.look().tokens;
				let row = |thing: &str| Key::new(ctl("probe", thing), KeyKind::Row).list_row().h(px(30.)).w(px(200.));
				div().flex().flex_col().gap(px(8.)).p(px(16.)).child(row("lit").selected(true)).child(row("slid").slid(true)).child(Key::new(ctl("probe", "tile"), KeyKind::Tile).h(tokens.size.key).w(px(120.)))
			}
		}
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, size(px(320.), px(160.)), |_, cx| cx.new(|_| Probe));
		let found = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				lit_rows(&window.elements())
			})
			.unwrap();
		assert_eq!(found, ["a lit list row: ctl:probe:lit"], "only the row picked with the lit glass is a breach");
	}

	#[test]
	fn rule_17_measures_a_key_where_a_press_reaches_it_after_the_clips_that_hold_it_in_place() {
		use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
		use gpui_kit::{AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, TestSupportExt as _, Window, div};

		use crate::kit::ctl;
		use crate::kit::keys::{Key, KeyKind};
		use crate::look::ActiveLook as _;

		struct Probe;
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let tokens = &cx.look().tokens;
				// Each holder shows the top 34 points of a 40-point key.
				let held = |region: &str, thing: &str| {
					let key = Key::new(ctl("probe", thing), KeyKind::Tile).h(tokens.size.key).w(px(120.));
					div().id(ElementId::Name(region.to_owned().into())).h(px(34.)).overflow_hidden().child(key).test_support()
				};
				// A scroll area inside a clip, and a clip inside a scroll area: each shows the same.
				let nested = |outer: &str, inner: &str, thing: &str| div().id(ElementId::Name(outer.to_owned().into())).h(px(34.)).overflow_hidden().child(held(inner, thing)).test_support();
				div()
					.flex()
					.gap(px(8.))
					.p(px(16.))
					.child(held("glide:probe", "in-glide"))
					.child(held("reg:clip:probe", "in-clip"))
					.child(held("reg:scroll:probe", "in-scroll"))
					.child(nested("glide:probe-around", "reg:scroll:probe-in", "scroll-in-glide"))
					.child(nested("reg:scroll:probe-around", "glide:probe-in", "glide-in-scroll"))
					// A scroll area 60 high that the clip around it cuts to 34 never shows its key whole.
					.child(div().id("glide:probe-cuts").h(px(34.)).overflow_hidden().child(div().id("reg:scroll:probe-cut").h(px(60.)).overflow_hidden().child(Key::new(ctl("probe", "scroll-cut-by-glide"), KeyKind::Tile).h(tokens.size.key).w(px(120.))).test_support()).test_support())
			}
		}
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, size(px(900.), px(120.)), |_, cx| cx.new(|_| Probe));
		let breaches = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				accessibility(&Found::all(&window.elements()), high())
			})
			.unwrap();
		let things = ["in-glide", "in-clip", "in-scroll", "scroll-in-glide", "glide-in-scroll", "scroll-cut-by-glide"];
		let cut: Vec<&str> = things.into_iter().filter(|thing| breaches.iter().any(|breach| breach.contains("(34.0, not 40)") && breach.contains(&format!("ctl:probe:{thing} ")))).collect();
		assert_eq!(
			cut,
			["in-glide", "in-clip", "glide-in-scroll", "scroll-cut-by-glide"],
			"a key cut by a clip that holds it in place answers 34 high; one in a scroll area scrolls into reach, unless a clip around the scroll area cuts it lower than the key: {breaches:?}"
		);
	}

	#[test]
	fn a_part_of_a_tab_tile_is_covered_only_within_the_span_the_row_draws_and_a_pop_up_from_it_is_not_cut() {
		use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
		use gpui_kit::{AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, TestSupportExt as _, Window, div};

		use crate::kit::ctl;
		use crate::kit::keys::{Key, KeyKind};
		use crate::look::ActiveLook as _;

		struct Probe;
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let tokens = &cx.look().tokens;
				let named = |name: &str| ElementId::Name(name.to_owned().into());
				let key = |thing: &str| Key::new(ctl("probe", thing), KeyKind::Tile).h(tokens.size.key).w(px(120.));
				// A tile laid out 120 wide and drawn over its first 80, as a row draws a tile whose
				// end lies under the next one, and another key from `other_left`.
				let row = |top: f32, tile: &str, inner: AnyElement, other: &str, other_left: f32| {
					div()
						.absolute()
						.top(px(top))
						.left(px(16.))
						.w(px(300.))
						.h(tokens.size.key)
						.child(div().id(named(&format!("tab-shown:{tile}"))).absolute().left_0().top_0().w(px(80.)).h_full().test_support())
						.child(div().id(named(&format!("tab-tile:{tile}"))).absolute().left_0().top_0().child(inner).test_support())
						.child(div().absolute().left(px(other_left)).top_0().child(key(other)))
				};
				div()
					.size_full()
					.child(row(16., "drawn", key("in-drawn").into_any_element(), "over-drawn", 60.))
					.child(row(80., "cut", key("in-cut").into_any_element(), "over-cut", 90.))
					.child(row(144., "menu", div().id(named("reg:popup:probe")).child(key("in-popup")).test_support().into_any_element(), "over-popup", 90.))
			}
		}
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, size(px(480.), px(220.)), |_, cx| cx.new(|_| Probe));
		let breaches = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				not_covered(&Found::all(&window.elements()))
			})
			.unwrap();
		let covered: Vec<&str> = ["drawn", "cut", "popup"].into_iter().filter(|thing| breaches.iter().any(|breach| breach.contains(&format!("ctl:probe:in-{thing} ")) && breach.contains(&format!("ctl:probe:over-{thing} ")))).collect();
		assert_eq!(covered, ["drawn", "popup"], "a key over a tile's drawn span is covered, one over only its cut-away end is not, and a pop-up from a tile is not cut: {breaches:?}");
	}

	#[test]
	fn a_view_lights_one_key_and_a_pop_up_or_dialog_is_a_view_of_its_own() {
		let path = |names: &[&str]| -> Vec<ElementId> { names.iter().map(|name| ElementId::Name((*name).to_owned().into())).collect() };
		let send = path(&["reg:page", "ctl:ask:send", LIT_MARK]);
		let model = path(&["reg:page", "reg:popup:model", "ctl:model:use", LIT_MARK]);
		let other = path(&["reg:page", "ctl:ask:keep", LIT_MARK]);
		let saved = path(&["reg:dialog:space", "ctl:space:save", LIT_MARK]);
		let restart = path(&["reg:corner-slot", "reg:update-banner", "ctl:settings:update-restart", LIT_MARK]);
		assert_eq!(corner_card(&restart).as_deref(), Some("reg:update-banner"), "a card is the first region in the corner slot");
		assert_eq!(corner_card(&path(&["reg:notices", "ctl:notice:key"])), None, "a notice that leaves by itself stands outside the corner slot and is not a card");
		assert!(lit_per_view([send.as_slice(), model.as_slice(), saved.as_slice()].into_iter()).is_empty(), "the page, a pop-up and a dialog each light one");
		assert_eq!(lit_per_view([send.as_slice(), other.as_slice()].into_iter()), ["two lit keys in one view, the page: ctl:ask:send, ctl:ask:keep"]);
	}

	#[test]
	fn rule_17_catches_small_hit_targets_and_missing_accesskit_roles() {
		let good = vec![found_item("ctl:home:ok", &["ctl:home:ok"], (10., 10., 40., 40.))];
		assert!(accessibility(&good, high()).is_empty(), "a key-high control with an AccessKit role passes");

		let small = vec![found_item("ctl:home:tiny", &["ctl:home:tiny"], (10., 10., 16., 16.))];
		assert_eq!(accessibility(&small, high()).len(), 2, "a 16x16 interactive control fails rule 17 twice: its hit target and its height");

		let mut unlabeled = found_item("ctl:home:bare", &["ctl:home:bare"], (10., 10., 40., 40.));
		unlabeled.has_a11y_role = false;
		assert_eq!(accessibility(&[unlabeled], high()).len(), 1, "a control without an AccessKit role fails rule 17");

		let mut slider_cell = found_item("ctl:settings:size-0", &["ctl:settings:size", "ctl:settings:size-0"], (10., 10., 18., 28.));
		slider_cell.has_a11y_role = false;
		slider_cell.in_slider = true;
		assert!(accessibility(&[slider_cell], high()).is_empty(), "pointer-only stop cells inside a Role::Slider are skipped");

		let resize = vec![found_item("ctl:sidebar:resize", &["ctl:sidebar:resize"], (300., 0., 8., 600.))];
		assert!(accessibility(&resize, high()).is_empty(), "resize drag grips are exempt from 24x24 target size");

		let fact_square = vec![found_item("ctl:graph:fact-0", &["ctl:graph:fact-0"], (10., 10., 8., 8.))];
		assert!(accessibility(&fact_square, high()).is_empty(), "a fact square, reached on the Graph, is exempt from 24x24 size");
	}
}
