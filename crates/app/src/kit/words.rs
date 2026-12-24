//! `Words`: the one way a line of text is drawn, in the look's face, size, OpenType numerals,
//! quiet italic voice, and line height.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::{Rc, Weak};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::base::{ElementExt as _, SelectableText};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AnyView, App, Bounds, Context, Div, ElementId, Font, FontFeatures, FontStyle, Global, HighlightStyle, Hsla, Pixels, Role as A11yRole, ShapedLine, SharedString, Stateful, StyledText, TestSupportExt as _, TextRun, Window, WindowId, div, font, point, px, transparent_black};

use super::fade_end::fading;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::tokens::{Tokens, TypeRole, TypeScale};
use crate::motion::Travel;
use crate::motion::moment::Moment;

/// Old-style proportional figures for editorial reading prose.
static PROSE_NUMERALS: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("onum".into(), 1), ("pnum".into(), 1)])));
/// Lining proportional figures for crisp sans-serif interface text.
static UI_NUMERALS: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("lnum".into(), 1), ("pnum".into(), 1)])));
/// Lining tabular figures for counts, dates, timers and code so digits align in columns.
static TABULAR_NUMERALS: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("lnum".into(), 1), ("tnum".into(), 1)])));

/// Which of the look's type roles a line takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
	/// Shortcut hints, tags, compact marks (`text-sm`, 13 px).
	Small,
	Ui,
	Body,
	Key,
	/// The words on a main or danger tile.
	MainKey,
	Section,
	Title,
	/// What is asked, a deadline card's title and a mock's score (`text-ask`, 34 px light Geist).
	Ask,
	/// Card & section titles (`.lh-card-title`, 28 px light Geist).
	Display,
	/// A space page's large words (56 px light Geist).
	Large,
	/// Dates, clocks and counts (`font-count`, 14 px Geist with tabular figures).
	Count,
	/// The teacher's note, in italic.
	Note,
	/// The wordmark, in the display face; `narrow` on a narrow page.
	Mark { narrow: bool },
	/// The teacher's text in a lesson.
	Reading,
	Question,
	Talk,
	/// What a command or search is about, in the code face at the size of `Ui`.
	Code,
}

impl Role {
	fn in_scale(self, scale: &TypeScale) -> TypeRole {
		match self {
			Role::Small => scale.small,
			Role::Ui => scale.ui,
			Role::Body => scale.body,
			Role::Key => scale.key,
			Role::MainKey => scale.main_key,
			Role::Section => scale.section,
			Role::Title => scale.title,
			Role::Ask => scale.ask,
			Role::Display => scale.display,
			Role::Large => scale.large,
			Role::Count => scale.count,
			Role::Note => scale.note,
			Role::Mark { narrow: false } => scale.mark,
			Role::Mark { narrow: true } => scale.mark_narrow,
			Role::Reading => scale.reading,
			Role::Question => scale.question,
			Role::Talk => scale.talk,
			Role::Code => scale.ui,
		}
	}

	pub(crate) fn of(self, tokens: &Tokens) -> TypeRole {
		self.in_scale(&tokens.type_)
	}

	/// This role on the top bar's gently capped scale (`1.0×..=1.25×` of base size).
	pub(crate) fn fixed(self, tokens: &Tokens) -> TypeRole {
		self.in_scale(&tokens.bar_type)
	}

	fn face(self, tokens: &Tokens) -> SharedString {
		match self {
			Role::Note | Role::Reading | Role::Question | Role::Talk => tokens.fonts.reading.clone(),
			Role::Code => SharedString::from(tokens.fonts.mono),
			Role::Count | Role::Mark { .. } | Role::Ask | Role::Display | Role::Large | Role::Title | Role::Small | Role::Ui | Role::Body | Role::Key | Role::MainKey | Role::Section => SharedString::from(tokens.fonts.ui),
		}
	}

	/// Whether words in this role may slant: only the reading face has an italic. Geist and the
	/// mono faces have none, so they stay upright whatever a caller asks.
	fn can_slant(self) -> bool {
		matches!(self, Role::Note | Role::Reading | Role::Question | Role::Talk)
	}


	/// Whether this role uses tabular lining numerals instead of old-style proportional figures.
	fn is_tabular(self) -> bool {
		matches!(self, Role::Count | Role::Code)
	}

	/// OpenType numeral features for this role: tabular lining figures for counts and code,
	/// old-style proportional figures for reading prose, and lining proportional figures for UI.
	pub(crate) fn features(self) -> FontFeatures {
		if self.is_tabular() {
			TABULAR_NUMERALS.clone()
		} else if matches!(self, Role::Note | Role::Reading | Role::Question | Role::Talk) {
			PROSE_NUMERALS.clone()
		} else {
			UI_NUMERALS.clone()
		}
	}
}

/// Where the tooltip of a key or a cut label opens, so it never covers neighboring controls.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TipPlace {
	/// Under the key or label it names, or over it at the window's foot; with neither, under the pointer.
	#[default]
	Default,
	/// Above the truncated label, capped to its own width so buttons to its right stay clear.
	AboveWithin,
	/// Strictly below a top bar's lower edge, centered on the button and clamped inside the viewport.
	BelowBar(Pixels),
	/// Strictly below the enclosing top bar's lower edge, resolved dynamically from `popup::bar_edge`.
	BelowBarAuto,
}

#[derive(IntoElement)]
pub(crate) struct Words {
	text: SharedString,
	role: Role,
	color: Hsla,
	/// `<page>:<thing>` for its test id.
	name: Option<String>,
	fit: Fit,
	/// In the role's face at medium weight.
	medium: bool,
	/// Explicit slant override: `Some(true)` forces italic, `Some(false)` forces upright, `None`
	/// italicizes `Role::Note` in the reading serif while keeping sans-serif UI text upright.
	slant: Option<bool>,
	/// Joins the window's text selection, so a drag selects it and ⌘C copies it.
	selectable: bool,
	/// Keeps the 100% unscaled role size even when the user zooms text with ⌘+ / ⌘-.
	fixed: bool,
	/// Placement of the cut-text hover tooltip.
	tip_place: TipPlace,
	/// Suppresses the cut-text hover tooltip (for example while a trigger's own pop-up is open).
	no_tip: bool,
	/// Publishes this label's truncated bounds to `CutAnchors` without attaching an inner tooltip,
	/// so an enclosing `Key::cut_tip` can show a full-hitbox tooltip across the whole control.
	publish_cut: bool,
	/// Byte ranges drawn in their own style over the rest (the words Search found in a title).
	highlights: Vec<(Range<usize>, HighlightStyle)>,
}

/// How a line meets the end of its room.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fit {
	/// One line as wide as its text, so a line too long for its row shows past the row's edge in
	/// the layout check instead of hiding.
	Own,
	/// One line, cut with an ellipsis where the room ends.
	Cut,
	/// One line that fades out where the room ends, in place of an ellipsis (`kit::fade_end`).
	Fades,
	/// As many lines as the room needs, as wide as its parent.
	Wraps,
	/// Wrapped onto at most this many lines, the last cut with an ellipsis.
	Clamped(usize),
}

impl Words {
	pub(crate) fn new(text: impl Into<SharedString>, role: Role, color: Hsla) -> Words {
		Words {
			text: text.into(),
			role,
			color,
			name: None,
			fit: Fit::Own,
			medium: false,
			slant: None,
			selectable: false,
			fixed: false,
			tip_place: TipPlace::Default,
			no_tip: false,
			publish_cut: false,
			highlights: Vec::new(),
		}
	}

	/// Draws the byte ranges `runs` of its text in their own style.
	pub(crate) fn highlighted(mut self, runs: Vec<(Range<usize>, HighlightStyle)>) -> Words {
		self.highlights = runs;
		self
	}

	pub(crate) fn named(mut self, page: &str, thing: &str) -> Words {
		self.name = Some(format!("{page}:{thing}"));
		self
	}

	/// Cut with an ellipsis where the room ends, instead of taking its own width.
	pub(crate) fn cut(mut self) -> Words {
		self.fit = Fit::Cut;
		self
	}

	/// Fades out where the room ends, instead of taking its own width.
	pub(crate) fn fades(mut self) -> Words {
		self.fit = Fit::Fades;
		self
	}

	/// Wrapped onto as many lines as its parent's width needs.
	pub(crate) fn wraps(mut self) -> Words {
		self.fit = Fit::Wraps;
		self
	}

	/// Wrapped onto at most `lines` lines, and cut with an ellipsis only on the last.
	pub(crate) fn clamped(mut self, lines: usize) -> Words {
		self.fit = Fit::Clamped(lines);
		self
	}

	/// Lets a drag select the words, as the learner's own lines can be in the Tauri app. It needs
	/// a name, which its selection keeps across frames.
	pub(crate) fn selectable(mut self) -> Words {
		self.selectable = true;
		self
	}

	/// At medium weight, as a lesson's title in the head.
	pub(crate) fn medium(mut self) -> Words {
		self.medium = true;
		self
	}

	/// Slants words in the reading face; a role in another face stays upright.
	pub(crate) fn italic(mut self) -> Words {
		self.slant = Some(true);
		self
	}

	/// Keeps the line upright even when colored in a quiet ink (for interactive tabs, keys and links).
	pub(crate) fn upright(mut self) -> Words {
		self.slant = Some(false);
		self
	}

	/// Keeps the role's 100% size even when text size is zoomed, for fixed chrome like the top bar.
	pub(crate) fn fixed(mut self) -> Words {
		self.fixed = true;
		self
	}

	/// Places a cut label's hover tooltip cleanly away from adjacent buttons.
	pub(crate) fn tip_place(mut self, place: TipPlace) -> Words {
		self.tip_place = place;
		self
	}

	/// Places a cut top-bar label's tooltip strictly below the enclosing bar (clamped inside the viewport).
	pub(crate) fn in_bar(mut self) -> Words {
		self.tip_place = TipPlace::BelowBarAuto;
		self
	}

	/// Omits the cut-text hover tooltip even when cut.
	pub(crate) fn no_tip(mut self) -> Words {
		self.no_tip = true;
		self
	}

	/// Omits the inner tooltip while publishing truncated bounds to `CutAnchors` for `Key::cut_tip`.
	pub(crate) fn publish_cut(mut self) -> Words {
		self.no_tip = true;
		self.publish_cut = true;
		self
	}

	fn should_italicize(&self) -> bool {
		self.role.can_slant() && self.slant.unwrap_or(self.role == Role::Note)
	}
}

/// A box whose text is in `role` and `color`, for text another element draws: the teacher's
/// text, a line with math in it, the wait's sweeping sentence.
pub(crate) fn in_role(role: Role, color: Hsla, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let type_role = role.of(tokens);
	div()
		.font_family(role.face(tokens))
		.font_features(role.features())
		.text_size(type_role.size)
		.line_height(type_role.line)
		.font_weight(type_role.weight)
		.text_color(color)
}

/// Collapses line breaks into single spaces so single-line text shaping never panics on `\n` or `\r`.
pub(crate) fn single_line_text(text: &str) -> String {
	if !text.contains(['\r', '\n']) {
		return text.to_owned();
	}
	text.split(['\r', '\n']).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Shapes `text` onto a single line after normalizing any line breaks, preventing `gpui`'s
/// `shape_line` panic when user-authored text contains `\n` or `\r`.
pub(crate) fn shape_single_line(text: &str, font_size: Pixels, font: Font, color: Hsla, window: &Window) -> ShapedLine {
	let clean = single_line_text(text);
	let len = clean.len();
	let run = TextRun { len, font, color, background_color: None, underline: None, strikethrough: None };
	window.text_system().shape_line(SharedString::from(clean), font_size, &[run], None)
}

/// How wide `text` is on one line in `role`, as `Words::new` draws it.
pub(crate) fn width_of(text: &str, role: Role, window: &Window, cx: &App) -> Pixels {
	line_width(text, role, false, false, window, cx)
}

/// How wide `text` is on one line in `role` at medium weight, as `Words::medium` draws it.
pub(crate) fn medium_width_of(text: &str, role: Role, window: &Window, cx: &App) -> Pixels {
	line_width(text, role, true, false, window, cx)
}

/// How wide `text` is on one line as the top bar draws it (`Words::fixed`), at medium weight or not.
pub(crate) fn bar_width_of(text: &str, role: Role, medium: bool, window: &Window, cx: &App) -> Pixels {
	line_width(text, role, medium, true, window, cx)
}

/// Everything besides the text string that can change a single-line width measurement.
#[derive(Clone, PartialEq, Eq, Hash)]
struct WidthStyle {
	family: SharedString,
	size_bits: u32,
	weight_bits: u32,
	italic: bool,
	tabular: bool,
	scale_bits: u32,
}

/// Bounded two-generation width cache (at most `2 * WIDTH_CACHE_GEN` entries) so repeated scroll
/// frames and cut-tooltip checks hit O(1) without reshaping through the platform text system.
const WIDTH_CACHE_GEN: usize = 1024;

#[derive(Default)]
struct WidthCache {
	current: HashMap<WidthStyle, HashMap<String, Pixels>>,
	prev: HashMap<WidthStyle, HashMap<String, Pixels>>,
	current_len: usize,
}

impl WidthCache {
	fn get(&mut self, style: &WidthStyle, text: &str) -> Option<Pixels> {
		if let Some(width) = self.current.get(style).and_then(|map| map.get(text)).copied() {
			return Some(width);
		}
		let width = self.prev.get(style).and_then(|map| map.get(text)).copied()?;
		self.insert(style.clone(), text, width);
		Some(width)
	}

	fn insert(&mut self, style: WidthStyle, text: &str, width: Pixels) {
		if self.current_len >= WIDTH_CACHE_GEN {
			self.prev = std::mem::take(&mut self.current);
			self.current_len = 0;
		}
		let bucket = self.current.entry(style).or_default();
		if bucket.insert(text.to_owned(), width).is_none() {
			self.current_len += 1;
		}
	}
}

thread_local! {
	static WIDTH_CACHE: RefCell<WidthCache> = RefCell::default();
}

fn line_width(text: &str, role: Role, medium: bool, fixed: bool, window: &Window, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let type_role = if fixed { role.fixed(tokens) } else { role.of(tokens) };
	let family = role.face(tokens);
	let italic = matches!(role, Role::Note);
	let weight = if medium { gpui_kit::FontWeight::MEDIUM } else { type_role.weight };
	let tabular = role.is_tabular();
	let style_key = WidthStyle {
		family: family.clone(),
		size_bits: f32::from(type_role.size).to_bits(),
		weight_bits: weight.0.to_bits(),
		italic,
		tabular,
		scale_bits: window.scale_factor().to_bits(),
	};
	if let Some(cached) = WIDTH_CACHE.with_borrow_mut(|cache| cache.get(&style_key, text)) {
		return cached;
	}
	let clean: Cow<'_, str> = if text.contains(['\r', '\n']) { Cow::Owned(single_line_text(text)) } else { Cow::Borrowed(text) };
	let style = if italic { FontStyle::Italic } else { FontStyle::Normal };
	let face = Font { weight, style, features: role.features(), ..font(family) };
	let run = TextRun { len: clean.len(), font: face, color: tokens.text.one, background_color: None, underline: None, strikethrough: None };
	let width = window.text_system().layout_line(clean.as_ref(), type_role.size, &[run], None).width;
	WIDTH_CACHE.with_borrow_mut(|cache| cache.insert(style_key, text, width));
	width
}

/// Words only a screen reader gets, for a mark or a color that shows them.
pub(crate) fn heard_words(page: &str, name: &str, words: impl Into<SharedString>) -> Stateful<Div> {
	div().id(ElementId::Name(format!("heard:{page}:{name}").into())).role(A11yRole::Label).aria_value(words.into())
}

/// Whether `words` would print a formula's source. The learner's own words (which can be selected)
/// stay as typed.
#[cfg(test)]
fn shows_raw_math(words: &Words) -> bool {
	let marked = words.text.replace("$$", "$").split('$').skip(1).step_by(2).any(|inside| inside.contains(['\\', '^', '_', '=']));
	!words.selectable && (marked || words.text.contains("\\(") || words.text.contains("\\["))
}

impl RenderOnce for Words {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		#[cfg(test)]
		assert!(!shows_raw_math(&self), "math printed as its source, where `tool_words` draws it: {}", self.text);
		let tokens = &cx.look().tokens;
		let role = if self.fixed { self.role.fixed(tokens) } else { self.role.of(tokens) };
		let weight = if self.medium { gpui_kit::FontWeight::MEDIUM } else { role.weight };
		let italic = self.should_italicize();
		// Inside a space a quiet count takes the space's second ink, as `.font-count.text-ink-2`
		// does under `:root[data-space]`; outside one the spot is the main ink and it stays quiet.
		let color = if self.role == Role::Count && self.color == tokens.text.two && tokens.active_spot != tokens.text.one { tokens.active_spot } else { self.color };
		let line = div()
			.font_family(self.role.face(tokens))
			.font_features(self.role.features())
			.text_size(role.size)
			.line_height(role.line)
			.font_weight(weight)
			.text_color(color);
		let line = match self.fit {
			Fit::Own => line.whitespace_nowrap().flex_none(),
			Fit::Cut => line.whitespace_nowrap().min_w_0().max_w_full().overflow_hidden().text_ellipsis(),
			// Its own words are clear, for the layout; the fade draws them.
			Fit::Fades => line.relative().whitespace_nowrap().min_w_0().max_w_full().overflow_hidden().text_color(transparent_black()).child(fading(self.text.clone(), color)),
			// Words that wrap give way in a row, so the parts beside them keep their room.
			Fit::Wraps => line.whitespace_normal().w_full().min_w_0(),
			Fit::Clamped(lines) => line.whitespace_normal().w_full().min_w_0().line_clamp(lines).text_ellipsis(),
		};
		let line = if italic { line.italic() } else { line };
		let kind = if matches!(self.fit, Fit::Cut | Fit::Fades | Fit::Clamped(_)) { "cut" } else { "txt" };
		let full = self.text.clone();
		let text: AnyElement = match (&self.name, self.selectable) {
			(Some(name), true) => SelectableText::new(ElementId::Name(format!("sel:{name}").into()), self.text).highlights(self.highlights).into_any_element(),
			_ if !self.highlights.is_empty() => StyledText::new(self.text).with_highlights(self.highlights).into_any_element(),
			_ => self.text.into_any_element(),
		};
		let element: AnyElement = match self.name {
			Some(name) => {
				let line = line.id(ElementId::Name(format!("{kind}:{name}").into())).role(A11yRole::Label).aria_value(full.clone()).child(text);
				let lines = match self.fit {
					Fit::Cut | Fit::Fades => Some(1),
					Fit::Clamped(lines) => Some(lines),
					Fit::Own | Fit::Wraps => None,
				};
				match lines {
					Some(lines) if !self.no_tip || self.publish_cut => track_cut_and_tip(
						line,
						(full, self.role, self.medium, self.fixed, lines, self.tip_place, !self.no_tip, self.publish_cut),
						&name,
						window,
						cx,
					)
					.test_support()
					.into_any_element(),
					_ => line.test_support().into_any_element(),
				}
			}
			None => line.child(text).into_any_element(),
		};
		element
	}
}

type CutCell = Cell<Option<Bounds<Pixels>>>;

#[derive(Default)]
struct CutAnchors(HashMap<(WindowId, SharedString), Weak<CutCell>>);

impl Global for CutAnchors {}

const CUT_ANCHOR_PRUNE_AT: usize = 64;

fn register_cut_anchor(name: &str, cell: &Rc<CutCell>, window: &Window, cx: &mut App) {
	if !cx.has_global::<CutAnchors>() {
		cx.set_global(CutAnchors::default());
	}
	let key = (window.window_handle().window_id(), SharedString::from(name.to_owned()));
	let map = &mut cx.global_mut::<CutAnchors>().0;
	if let Some(slot) = map.get_mut(&key) {
		*slot = Rc::downgrade(cell);
		return;
	}
	if map.len() >= CUT_ANCHOR_PRUNE_AT {
		map.retain(|_, weak| weak.strong_count() > 0);
	}
	map.insert(key, Rc::downgrade(cell));
}

/// Returns the last painted bounds of a named cut `Words` (`<page>:<thing>`) if it was truncated.
pub(crate) fn cut_anchor(name: &str, window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
	let key = (window.window_handle().window_id(), SharedString::from(name.to_owned()));
	cx.try_global::<CutAnchors>()?.0.get(&key)?.upgrade()?.get()
}

/// Builds a tooltip for `text` anchored at `anchor` using `place` (resolving `BelowBarAuto` dynamically).
/// No words, no tip: a key whose part is on its way out names nothing.
pub(crate) fn placed_tooltip(text: SharedString, anchor: Bounds<Pixels>, place: TipPlace, window: &mut Window, cx: &mut App) -> AnyView {
	if text.is_empty() {
		return empty_tooltip(cx);
	}
	match place {
		TipPlace::BelowBarAuto => {
			let bar_bottom = super::popup::bar_edge(anchor, window, cx).unwrap_or(anchor.bottom());
			AnyView::from(cx.new(|cx| PlacedTip { text, anchor, key: None, place: TipPlace::BelowBar(bar_bottom), born: Moment::now(cx) }))
		}
		TipPlace::Default | TipPlace::AboveWithin | TipPlace::BelowBar(_) => AnyView::from(cx.new(|cx| PlacedTip { text, anchor, key: None, place, born: Moment::now(cx) })),
	}
}

/// The tip of a key in a bar that ends at `bar_bottom`. `key` holds where the key is drawn on the
/// latest frame: the tip stays under the key as it moves, and is gone once the key has moved out
/// from under a still pointer, as the "+" key does when the tab it made takes its place.
pub(crate) fn bar_key_tooltip(text: SharedString, anchor: Bounds<Pixels>, key: Rc<Cell<Option<Bounds<Pixels>>>>, bar_bottom: Pixels, cx: &mut App) -> AnyView {
	if text.is_empty() {
		return empty_tooltip(cx);
	}
	AnyView::from(cx.new(|cx| PlacedTip { text, anchor, key: Some(key), place: TipPlace::BelowBar(bar_bottom), born: Moment::now(cx) }))
}

/// A tooltip under the pointer, in glass over the window's own background like every part that
/// opens over words.
pub(crate) fn tip(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> AnyView {
	placed_tooltip(text.into(), Bounds::default(), TipPlace::Default, window, cx)
}

/// Empty tooltip returned when a label fits without truncation.
pub(crate) fn empty_tooltip(cx: &mut App) -> AnyView {
	AnyView::from(cx.new(|_| NoTip))
}

/// Measures a cut/clamped `Words` against its painted room, registering `cut_anchor` once on init
/// when `publish_cut` is true and attaching an inner tooltip when `attach_tip` is true.
fn track_cut_and_tip(
	line: gpui_kit::Stateful<Div>,
	(full, role, medium, fixed, lines, place, attach_tip, publish_cut): (SharedString, Role, bool, bool, usize, TipPlace, bool, bool),
	name: &str,
	window: &mut Window,
	cx: &mut App,
) -> gpui_kit::Stateful<Div> {
	let cut_bounds = window
		.use_keyed_state(ElementId::Name(format!("cut-seen:{name}").into()), cx, |window, cx| {
			let cell = Rc::new(Cell::new(None::<Bounds<Pixels>>));
			if publish_cut {
				register_cut_anchor(name, &cell, window, cx);
			}
			cell
		})
		.read(cx)
		.clone();
	// Cached O(1) text width measured once here so `on_prepaint` only compares two floats.
	let text_w = line_width(&full, role, medium, fixed, window, cx);
	let seen = cut_bounds.clone();
	let line = line.on_prepaint(move |bounds, _, _| seen.set((text_w > bounds.size.width * lines as f32 + px(0.5)).then_some(bounds)));
	if !attach_tip {
		return line;
	}
	let tip = full;
	line.tooltip(move |window, cx| match cut_bounds.get() {
		Some(anchor) => placed_tooltip(tip.clone(), anchor, place, window, cx),
		None => empty_tooltip(cx),
	})
}

/// A tooltip placed by the bounds of the key or cut label it names, so it never
/// covers neighboring action buttons (`Copy name` in Files, `Stop` in the teacher's sheet).
struct PlacedTip {
	text: SharedString,
	anchor: Bounds<Pixels>,
	/// Where the key it names is drawn on the latest frame, for a key that may move in its bar.
	key: Option<Rc<CutCell>>,
	place: TipPlace,
	/// When the tip came up, which its fade-in counts from.
	born: Moment,
}

impl Render for PlacedTip {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if let Some(key) = self.key.as_ref().and_then(|key| key.get()) {
			// gpui drops a tip only when the pointer moves, so one whose key has left draws nothing.
			if !key.contains(&window.mouse_position()) {
				return div();
			}
			self.anchor = key;
		}
		// Tells gpui this tip draws something, which keeps the next one warm (`docs/gpui-vendored.md`).
		window.tooltip_has_content();
		let text_w = line_width(&self.text, Role::Small, false, true, window, cx);
		let tokens = &cx.look().tokens;
		let bar = &tokens.bar;
		let tip_role = Role::Small.fixed(tokens);
		// The pop-ups' glass, with the corner of a key, as the menus' rows have: a tip is never a pill.
		let backdrop = Glass { fill: tokens.menu.fill, radius: tokens.radius.key, ..tokens.glass.panel };
		let mouse = window.mouse_position();
		// `window.rs::prepaint_tooltip` anchors a zero-sized tooltip root at `mouse + (1, 1)`.
		let origin = point(mouse.x + px(1.), mouse.y + px(1.));
		let viewport = window.viewport_size();
		let gap = px(6.);
		let edge_pad = px(8.);
		let pad_x = px(10.);

		let card_id = if matches!(self.place, TipPlace::BelowBar(_)) { "bar-tip:card" } else { "cut-tip:card" };
		let card_width = |max_w: Pixels| (text_w + pad_x * 2. + px(2.)).min(max_w).max(px(40.));
		let card = |w: Pixels| {
			div()
				.id(card_id)
				.relative()
				.w(w)
				.px(pad_x)
				.py(px(6.))
				.child(super::glass::over_words(backdrop))
				.font_family(Role::Small.face(tokens))
				.font_features(Role::Small.features())
				.text_size(tip_role.size)
				.line_height(tip_role.line)
				.text_color(bar.ink)
				.whitespace_normal()
				.child(self.text.clone())
				.test_support()
		};

		let placed = match self.place {
			TipPlace::BelowBar(bar_bottom) => {
				let max_w = (viewport.width - edge_pad * 2.).min(px(320.)).max(px(80.));
				let w = card_width(max_w);
				let ideal_left = self.anchor.center().x - w * 0.5;
				let left = ideal_left.clamp(edge_pad, (viewport.width - edge_pad - w).max(edge_pad));
				let top_edge = bar_bottom.max(self.anchor.bottom()) + gap;
				div().absolute().left(left - origin.x).top(top_edge - origin.y).child(card(w))
			}
			TipPlace::Default => {
				// Under the pointer, kept inside the window's sides; above it where the window's foot
				// leaves no room for its lines. A key's or cut label's tip clears the part itself, under
				// it or over it, so it never lies on its sign or words.
				let w = card_width(px(320.));
				let left = (edge_pad - origin.x).max(px(0.).min(viewport.width - edge_pad - w - origin.x));
				let lines = (f32::from(text_w) / f32::from(w - pad_x * 2.)).ceil().max(1.);
				let tall = tip_role.line * lines + px(12.);
				let own_words = self.anchor.size.width > px(0.);
				let below_at = if own_words { self.anchor.bottom() + gap } else { origin.y + POINTER_ROOM };
				let above_at = if own_words { self.anchor.top() - gap } else { origin.y - px(4.) };
				let at_left = div().absolute().left(left);
				if below_at + tall + edge_pad > viewport.height {
					at_left.bottom(origin.y - above_at).child(card(w))
				} else {
					at_left.top(below_at - origin.y).child(card(w))
				}
			}
			_ => {
				let max_w = self.anchor.size.width.max(px(120.)).min((viewport.width - self.anchor.left() - edge_pad).max(px(120.)));
				let dx = self.anchor.left() - origin.x;
				let w = card_width(max_w);
				if self.anchor.top() >= px(64.) {
					let bottom_edge = self.anchor.top() - gap;
					div().absolute().left(dx).bottom(origin.y - bottom_edge).child(card(w))
				} else {
					let top_edge = self.anchor.bottom() + gap;
					div().absolute().left(dx).top(top_edge - origin.y).child(card(w))
				}
			}
		};
		let fade = self.born.at(cx.look().moves.tip, Duration::ZERO, Travel::Tone, window, cx);
		div().size(px(0.)).opacity(fade).child(placed)
	}
}

/// Room a tooltip under the pointer leaves for the pointer itself.
const POINTER_ROOM: Pixels = px(16.);

/// A tooltip with nothing in it, for words that fit their room.
struct NoTip;

impl Render for NoTip {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		div()
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::look::derive_theme::{AppearanceSpec, derive_quiet_tokens};
	use crate::look::quiet;

	#[test]
	fn raw_math_is_told_from_money_and_from_the_learners_own_words() {
		let words = |text: &'static str| Words::new(text, Role::Body, quiet::tokens().text.one);
		for raw in ["At $x^2$", "Solve $$x^2=1$$", "$$a=1$$ then $b_1$", "So \\(x\\)", "So \\[x\\]"] {
			assert!(shows_raw_math(&words(raw)), "{raw} passed as words");
		}
		assert!(!shows_raw_math(&words("Between $5 and $10")));
		assert!(!shows_raw_math(&words("I got $x^2$").selectable()));
	}

	#[test]
	fn notes_and_explicit_italics_slant_while_ui_keys_counts_and_code_stay_upright() {
		let tokens = quiet::tokens();
		assert!(Words::new("Note", Role::Note, tokens.text.one).should_italicize());
		assert!(Words::new("Said", Role::Talk, tokens.text.one).italic().should_italicize());
		assert!(!Words::new("Title", Role::Body, tokens.text.one).italic().should_italicize(), "Geist has no italic");
		assert!(!Words::new("Hint", Role::Ui, tokens.text.two).italic().should_italicize(), "Geist has no italic");
		assert!(!Words::new("Hint", Role::Ui, tokens.text.two).should_italicize());
		assert!(!Words::new("Caption", Role::Body, tokens.text.three).should_italicize());
		assert!(!Words::new("Tag", Role::Small, tokens.text.two).should_italicize());
		assert!(!Words::new("Primary", Role::Body, tokens.text.one).should_italicize());
		assert!(!Words::new("Tab", Role::Section, tokens.text.two).upright().should_italicize());
		assert!(!Words::new("Press", Role::Key, tokens.text.two).should_italicize());
		assert!(!Words::new("12:30", Role::Count, tokens.text.two).should_italicize());
		assert!(!Words::new("x + 1", Role::Code, tokens.text.two).should_italicize());
	}

	#[test]
	fn reading_font_applies_to_question_and_talk_and_numerals_match_role() {
		let spec = AppearanceSpec { font_family: Some("Georgia".into()), ..AppearanceSpec::default() };
		let tokens = derive_quiet_tokens(&spec);
		assert_eq!(Role::Question.face(&tokens).as_ref(), "Georgia");
		assert_eq!(Role::Talk.face(&tokens).as_ref(), "Georgia");
		assert_eq!(Role::Reading.face(&tokens).as_ref(), "Georgia");
		assert_eq!(Role::Ui.face(&tokens).as_ref(), "Geist");
		assert_eq!(Role::Count.face(&tokens).as_ref(), "Geist");
		assert_eq!(Role::Reading.features().tag_value_list(), &[("onum".into(), 1), ("pnum".into(), 1)]);
		assert_eq!(Role::Body.features().tag_value_list(), &[("lnum".into(), 1), ("pnum".into(), 1)]);
		assert_eq!(Role::Count.features().tag_value_list(), &[("lnum".into(), 1), ("tnum".into(), 1)]);
		assert_eq!(Role::Code.features().tag_value_list(), &[("lnum".into(), 1), ("tnum".into(), 1)]);
	}

	#[test]
	fn single_line_text_removes_line_breaks_from_multiline_descriptions() {
		assert_eq!(single_line_text(""), "");
		assert_eq!(single_line_text("\n"), "");
		assert_eq!(single_line_text("\r\n"), "");
		assert_eq!(single_line_text("Plain title"), "Plain title");
		assert_eq!(single_line_text("Line one\nLine two"), "Line one Line two");
		assert_eq!(single_line_text("Line one\r\nLine two"), "Line one Line two");
		assert_eq!(single_line_text("  First line \r\n\n  Second line\rThird line  "), "First line Second line Third line");
		for sample in ["", "\n", "\r\n", "Line one\nLine two\r\nLine three"] {
			let cleaned = single_line_text(sample);
			assert!(!cleaned.contains('\n') && !cleaned.contains('\r'), "cleaned text must not contain line breaks: {cleaned:?}");
		}
	}
}

#[cfg(all(test, target_os = "macos"))]
mod headless_tests {
	use gpui_kit::{Context, px, size};

	use super::*;
	use crate::headless;

	struct EmptyView;

	impl Render for EmptyView {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			div().size_full()
		}
	}

	#[test]
	fn shape_single_line_handles_newlines_and_carriage_returns_without_panicking() {
		let mut cx = headless::context();
		let (window, _) = headless::open(&mut cx, size(px(400.), px(200.)), |_, cx| cx.new(|_| EmptyView));
		cx.update_window(window, |_, window, cx| {
			let tokens = &cx.look().tokens;
			let face = Font { family: tokens.fonts.ui.into(), ..Font::default() };
			for sample in ["", "\n", "\r\n", "Line one\nLine two", "Line one\r\n\r\nLine two"] {
				let shaped = shape_single_line(sample, px(16.), face.clone(), tokens.text.one, window);
				if !sample.trim().is_empty() {
					assert!(shaped.width > px(0.), "expected positive shaped width for {sample:?}");
				}
			}
		})
		.unwrap();
	}

	#[test]
	fn a_count_draws_every_digit_at_one_width_so_a_changing_count_holds_still() {
		let mut cx = headless::context();
		let (window, _) = headless::open(&mut cx, size(px(400.), px(200.)), |_, cx| cx.new(|_| EmptyView));
		cx.update_window(window, |_, window, cx| {
			let width = |text: &str, role: Role| line_width(text, role, false, false, window, cx);
			assert_eq!(width("111", Role::Count), width("888", Role::Count), "a count's digits are not tabular");
			assert!(width("111", Role::Ui) < width("888", Role::Ui), "interface digits measured tabular too, so this test cannot see the difference");
		})
		.unwrap();
	}

	/// Two names in 90 point boxes, far apart: one long enough to be cut, one that fits.
	#[cfg(target_os = "macos")]
	struct TwoNames;

	#[cfg(target_os = "macos")]
	impl Render for TwoNames {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let ink = cx.look().tokens.text.one;
			let slot = |left: f32, words: Words| div().absolute().top(gpui_kit::px(20.)).left(gpui_kit::px(left)).w(gpui_kit::px(90.)).flex().child(words);
			div()
				.size_full()
				.bg(cx.look().tokens.surface.page)
				.child(slot(20., Words::new("Lecture 2 - Conditional Independence.md", Role::Ui, ink).named("t", "long").cut()))
				.child(slot(400., Words::new("Notes", Role::Ui, ink).named("t", "short").cut()))
		}
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_cut_name_shows_in_full_on_hover_and_one_that_fits_shows_no_tip() {
		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{AppContext as _, Bounds, MouseMoveEvent, PlatformInput, point, px, size};
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, size(px(720.), px(240.)), |_, cx| cx.new(|_| TwoNames));
		let mut hover_and_look = |x: f32| {
			for _ in 0..2 {
				cx.run_until_parked();
				cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			}
			let at = point(px(x), px(30.));
			cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }), cx)).unwrap();
			cx.background_executor.advance_clock(std::time::Duration::from_secs(2));
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			let picture = crate::headless::picture(&mut cx, window, "words-full-on-hover");
			crate::headless::ink_in(&picture, Bounds::new(point(px(x - 60.), px(45.)), size(px(300.), px(120.))))
		};
		assert!(hover_and_look(60.) > 200, "the cut name showed no tooltip");
		assert_eq!(hover_and_look(420.), 0, "a name that fits showed a tooltip");
	}

	/// A tip under the pointer at `at` in a 400 by 300 window, as drawn.
	#[cfg(target_os = "macos")]
	fn tip_at(at: gpui_kit::Point<Pixels>) -> Bounds<Pixels> {
		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{MouseMoveEvent, PlatformInput};
		struct Tipped;
		impl Render for Tipped {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				div().id("tipped").size_full().tooltip(|window, cx| tip("Shows the whole plan as a map, step by step", window, cx))
			}
		}
		let mut cx = headless::context();
		let (window, _) = headless::open(&mut cx, size(px(400.), px(300.)), |_, cx| cx.new(|_| Tipped));
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }), cx);
		})
		.unwrap();
		cx.background_executor.advance_clock(std::time::Duration::from_secs(2));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			window.find(ElementId::Name("cut-tip:card".into())).bounds()
		})
		.unwrap()
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_tip_under_the_pointer_stays_inside_the_window_and_goes_above_at_its_foot() {
		let middle = tip_at(point(px(150.), px(100.)));
		assert!(middle.top() > px(100.), "under the pointer: {middle:?}");
		let foot_right = tip_at(point(px(395.), px(290.)));
		assert!(foot_right.bottom() < px(290.) && foot_right.right() <= px(400.), "above the pointer, inside the right side: {foot_right:?}");
		let left = tip_at(point(px(2.), px(100.)));
		assert!(left.left() >= px(8.), "kept off the left side: {left:?}");
	}

	/// Two tipped boxes side by side, and words that fit below them, in a 400 by 300 window, for the
	/// tips' delay and warm-up.
	#[cfg(target_os = "macos")]
	struct TwoTips;

	#[cfg(target_os = "macos")]
	impl Render for TwoTips {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let tipped = |name: &'static str, left: f32| div().id(name).absolute().left(px(left)).top(px(0.)).w(px(150.)).h(px(100.)).tooltip(move |window, cx| tip(name, window, cx));
			// Words that fit their room, whose tip is empty.
			let ink = cx.look().tokens.text.one;
			let fits = div().absolute().left(px(0.)).top(px(150.)).w(px(90.)).flex().child(Words::new("Notes", Role::Ui, ink).named("t", "fits").cut());
			// A title cut on its third line, whose tip names the whole of it.
			let title = div().absolute().left(px(200.)).top(px(150.)).w(px(120.)).flex().child(Words::new("Midterm 2 on conditional probability and Bayes rule, in three days from now on", Role::Ui, ink).named("t", "title").clamped(3));
			// A part on its way out, whose key names nothing.
			let nameless = div().id("nameless").absolute().left(px(0.)).top(px(105.)).w(px(150.)).h(px(40.)).tooltip(|window, cx| tip("", window, cx));
			div().size_full().child(tipped("first", 0.)).child(tipped("second", 200.)).child(fits).child(title).child(nameless)
		}
	}

	/// The two boxes' window, its pointer, and what the tips look like, driven by the test clock.
	#[cfg(target_os = "macos")]
	struct Pointer {
		cx: gpui_kit::HeadlessAppContext,
		window: gpui_kit::AnyWindowHandle,
	}

	#[cfg(target_os = "macos")]
	impl Pointer {
		fn new() -> Pointer {
			let mut cx = headless::context();
			let (window, _) = headless::open(&mut cx, size(px(400.), px(300.)), |_, cx| cx.new(|_| TwoTips));
			let mut pointer = Pointer { cx, window };
			pointer.draw();
			pointer
		}

		fn draw(&mut self) {
			use gpui_kit::test::TestWindowExt as _;
			self.cx.run_until_parked();
			self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx)).unwrap();
		}

		fn wait(&mut self, ms: u64) {
			self.cx.background_executor.advance_clock(std::time::Duration::from_millis(ms));
			self.draw();
		}

		/// Moves the pointer to `at` and draws the frame that answers it.
		fn move_to(&mut self, at: gpui_kit::Point<Pixels>) {
			use gpui_kit::{MouseMoveEvent, PlatformInput};
			self.cx.update_window(self.window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }), cx)).unwrap();
			self.draw();
		}

		/// A press and release at `at`.
		fn press(&mut self, at: gpui_kit::Point<Pixels>) {
			use gpui_kit::MouseButton;
			use gpui_kit::test::TestEventExt as _;
			self.cx.update_window(self.window, |_, window, cx| window.pointer_down(at, MouseButton::Left, cx)).unwrap();
			self.cx.update_window(self.window, |_, window, cx| window.pointer_up(at, MouseButton::Left, cx)).unwrap();
			self.draw();
		}

		fn shows_a_tip(&mut self) -> bool {
			use gpui_kit::test::TestWindowExt as _;
			self.cx.update_window(self.window, |_, window, _| window.try_find(ElementId::Name("cut-tip:card".into())).is_some()).unwrap()
		}
	}

	#[cfg(target_os = "macos")]
	const FIRST: gpui_kit::Point<Pixels> = point(px(50.), px(50.));
	#[cfg(target_os = "macos")]
	const SECOND: gpui_kit::Point<Pixels> = point(px(250.), px(50.));
	#[cfg(target_os = "macos")]
	const FITS: gpui_kit::Point<Pixels> = point(px(20.), px(160.));
	#[cfg(target_os = "macos")]
	const NOWHERE: gpui_kit::Point<Pixels> = point(px(200.), px(250.));
	#[cfg(target_os = "macos")]
	const TITLE: gpui_kit::Point<Pixels> = point(px(210.), px(153.));
	#[cfg(target_os = "macos")]
	const NAMELESS: gpui_kit::Point<Pixels> = point(px(50.), px(120.));

	#[cfg(target_os = "macos")]
	#[test]
	fn the_first_tip_waits_half_a_second_after_the_pointer_comes() {
		let mut pointer = Pointer::new();
		pointer.move_to(FIRST);
		pointer.wait(499);
		assert!(!pointer.shows_a_tip(), "a tip showed before 500 ms");
		pointer.wait(2);
		assert!(pointer.shows_a_tip(), "no tip showed after 500 ms");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_tip_asked_for_while_another_is_up_or_within_a_second_of_one_closing_opens_at_once() {
		let mut pointer = Pointer::new();
		pointer.move_to(FIRST);
		pointer.wait(600);
		pointer.move_to(SECOND);
		assert!(pointer.shows_a_tip(), "the next tip waited though one was up");
		pointer.move_to(NOWHERE);
		assert!(!pointer.shows_a_tip(), "a tip stayed after the pointer left");
		pointer.wait(900);
		pointer.move_to(FIRST);
		assert!(pointer.shows_a_tip(), "a tip 900 ms after one closed waited");
		pointer.move_to(NOWHERE);
		pointer.wait(1100);
		pointer.move_to(SECOND);
		assert!(!pointer.shows_a_tip(), "a tip 1.1 s after one closed opened at once");
		pointer.wait(501);
		assert!(pointer.shows_a_tip(), "a cold tip never showed");
	}

	/// How far the tip under `at`, 400 by 300, is from its window's background, summed.
	#[cfg(target_os = "macos")]
	fn tip_weight(pointer: &mut Pointer, frame: usize) -> f32 {
		use gpui_kit::test::TestWindowExt as _;
		let card = pointer.cx.update_window(pointer.window, |_, window, _| window.find(ElementId::Name("cut-tip:card".into())).bounds()).unwrap();
		let picture = headless::picture(&mut pointer.cx, pointer.window, &format!("tip-fade-{frame:02}"));
		let to_pixel = |at: Pixels| (f32::from(at) * picture.scale).round() as u32;
		let background = *picture.image.get_pixel(0, 0);
		let mut weight = 0_f32;
		for y in to_pixel(card.top())..to_pixel(card.bottom()).min(picture.image.height()) {
			for x in to_pixel(card.left())..to_pixel(card.right()).min(picture.image.width()) {
				weight += picture.image.get_pixel(x, y).0.iter().zip(background.0).map(|(a, b)| f32::from(a.abs_diff(b))).sum::<f32>();
			}
		}
		weight
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_tip_fades_in_by_a_tenth_a_frame_at_most() {
		let mut pointer = Pointer::new();
		pointer.move_to(FIRST);
		pointer.wait(500);
		let mut weights = vec![tip_weight(&mut pointer, 0)];
		for frame in 1..=20 {
			pointer.cx.background_executor.advance_clock(std::time::Duration::from_micros(8333));
			pointer.draw();
			weights.push(tip_weight(&mut pointer, frame));
		}
		let whole = weights[20];
		let shares: Vec<f32> = weights.iter().map(|weight| weight / whole).collect();
		assert!(shares[0] < 0.2, "the tip is already there when it comes: {shares:?}");
		assert!(shares[6] > 0.2 && shares[6] < 0.85, "the tip is not part way in at 50 ms: {shares:?}");
		let steepest = shares.windows(2).map(|pair| pair[1] - pair[0]).fold(0_f32, f32::max);
		assert!(steepest <= 0.1, "the tip changes {steepest} of its look in one frame: {shares:?}");
		assert!((shares[20] - 1.).abs() < 1e-3);
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn words_that_fit_draw_no_tip_and_leave_the_next_tip_waiting() {
		let mut pointer = Pointer::new();
		pointer.move_to(FITS);
		pointer.wait(600);
		assert!(!pointer.shows_a_tip(), "words that fit showed a tip");
		pointer.move_to(FIRST);
		assert!(!pointer.shows_a_tip(), "an empty tip warmed the next one");
		pointer.wait(501);
		assert!(pointer.shows_a_tip(), "the tip never came");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn going_back_to_the_first_part_after_a_warm_tip_fades_a_new_tip_in() {
		let mut pointer = Pointer::new();
		pointer.move_to(FIRST);
		pointer.wait(700);
		let first_whole = tip_weight(&mut pointer, 100);
		pointer.move_to(SECOND);
		pointer.wait(300);
		pointer.move_to(FIRST);
		let first_again = tip_weight(&mut pointer, 101);
		assert!(first_again < first_whole * 0.5, "the first part's old tip came back at full strength: {first_again} against {first_whole}");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_press_that_takes_an_empty_tip_away_does_not_spoil_the_warmth_of_a_later_tip() {
		let mut pointer = Pointer::new();
		pointer.move_to(FITS);
		pointer.wait(600);
		pointer.press(FITS);
		pointer.move_to(FIRST);
		pointer.wait(600);
		assert!(pointer.shows_a_tip(), "the first tip never came");
		pointer.move_to(NOWHERE);
		pointer.wait(200);
		pointer.move_to(SECOND);
		assert!(pointer.shows_a_tip(), "the tip after a tip that went off waited its delay");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_press_that_takes_a_tip_away_leaves_the_next_one_waiting() {
		let mut pointer = Pointer::new();
		pointer.move_to(FIRST);
		pointer.wait(600);
		pointer.press(FIRST);
		assert!(!pointer.shows_a_tip(), "the tip stayed through a press");
		pointer.move_to(point(px(51.), px(51.)));
		assert!(!pointer.shows_a_tip(), "a nudge after a press brought the tip back at once");
		pointer.wait(499);
		assert!(!pointer.shows_a_tip());
		pointer.wait(2);
		assert!(pointer.shows_a_tip(), "the tip never came back");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn the_tip_of_a_cut_title_never_lies_over_the_titles_own_words() {
		use gpui_kit::test::TestWindowExt as _;
		let mut pointer = Pointer::new();
		pointer.move_to(TITLE);
		pointer.wait(600);
		assert!(pointer.shows_a_tip(), "the cut title showed no tip");
		let (title, card) = pointer
			.cx
			.update_window(pointer.window, |_, window, _| (window.find(ElementId::Name("cut:t:title".into())).bounds(), window.find(ElementId::Name("cut-tip:card".into())).bounds()))
			.unwrap();
		assert!(!title.intersects(&card), "the tip {card:?} lies over the title {title:?}");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_part_whose_tip_names_nothing_shows_no_tip_and_warms_nothing() {
		let mut pointer = Pointer::new();
		pointer.move_to(NAMELESS);
		pointer.wait(700);
		assert!(!pointer.shows_a_tip(), "a tip with no words drew an empty card");
		pointer.move_to(FIRST);
		assert!(!pointer.shows_a_tip(), "a tip with no words warmed the next one");
	}
}
