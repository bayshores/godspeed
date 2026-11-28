//! Command's command bar and its palette. At rest the bar is a field in the frame bar, and it has
//! the keys when the window opens. A click on it, or a word typed into it, opens the palette under
//! it over a dimmed page: the field keeps the caret, the rows re-rank with no motion as words are
//! typed and the first is selected, ↑ and ↓ move the selection, Enter or a click runs a row, and Esc
//! or a click on the dim closes it. It grows down from the field on the settle spring as it fades
//! in, and fades out as it closes. At a narrow window the bar is a key, and the field sits at the
//! palette's top. The palette's Study row is the one place in this look where a topic is typed to
//! start a lesson.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, Global, KeyDownEvent, MouseButton, SharedString, Subscription, TestSupportExt as _, WeakEntity, Window, div, px};

use super::bar::{BAR, FieldPlace};
use super::marks::mark;
use super::palette_rows::{Kind, Named, Row, Run, Sources, sections};
use super::tokens::{GROUP_HEAD, PALETTE_DIM, PALETTE_IN, PALETTE_OUT, SETTLE_MOVE, overlay_row, overlay_shadow};
use crate::derive::home::starter_label;
use crate::frame::Frame;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::space_menu::space_menu;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::look::moves::Move;
use crate::motion::{self, Travel};
use crate::pages::home::{Card, HomeModel, SpaceRef, colour_of};
use crate::pages::home_next::Lead;
use crate::pages::{Place, SpacePage};
use crate::records::Read;

/// The palette's least width, and its room from the window's sides.
/// The Study row's space chooser is at most this wide.
const CHOOSER: f32 = 240.;
const WIDE: f32 = 640.;
const SIDES: f32 = 16.;
/// Its top, just under the field.
const TOP: f32 = 46.;
const MOST: f32 = 520.;
/// It is never taller than the window less this.
const BELOW: f32 = 140.;
const ROW: f32 = 40.;
const FOOT: f32 = 36.;
/// How much the page dims under it.
const DIM: f32 = 0.45;

pub(crate) struct Palette {
	field: Entity<TextareaState>,
	open: bool,
	selected: usize,
	/// What Enter runs: the rows as last drawn, in order.
	rows: Vec<Run>,
	/// The space the Study row's chooser names, once the learner picked one.
	space: Option<SharedString>,
	frame: WeakEntity<Frame>,
	_field: Subscription,
}

/// The window's one palette.
struct Palettes(Entity<Palette>);

impl Global for Palettes {}

impl Palette {
	fn new(frame: WeakEntity<Frame>, window: &mut Window, cx: &mut Context<Palette>) -> Palette {
		let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 1).submit_on_enter(true).placeholder("Study or search"));
		let _field = cx.subscribe_in(&field, window, |palette: &mut Palette, field, event: &InputEvent, window, cx| match event {
			InputEvent::Change => {
				if !field.read(cx).value().is_empty() {
					palette.open = true;
				}
				palette.selected = 0;
				cx.notify();
			}
			InputEvent::PressEnter { .. } if palette.open => {
				if let Some(run) = palette.rows.get(palette.selected).cloned() {
					palette.run(run, window, cx);
				}
			}
			InputEvent::PressEnter { .. } => palette.show(window, cx),
			InputEvent::Focus | InputEvent::Blur => {}
		});
		// The closed command bar has the keys when the window opens, so typing opens the palette.
		let focused = field.clone();
		window.defer(cx, move |window, cx| focused.update(cx, |field, cx| field.focus(window, cx)));
		Palette { field, open: false, selected: 0, rows: Vec::new(), space: None, frame, _field }
	}

	/// Opens it, with the field taking the keys.
	pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<Palette>) {
		self.open = true;
		self.field.update(cx, |field, cx| field.focus(window, cx));
		cx.notify();
	}

	fn close(&mut self, window: &mut Window, cx: &mut Context<Palette>) {
		self.open = false;
		self.selected = 0;
		self.field.update(cx, |field, cx| field.set_value("", window, cx));
		cx.notify();
	}

	/// Runs a row and closes, and the closed bar gives up the keys to the page it went to.
	fn run(&mut self, run: Run, window: &mut Window, cx: &mut Context<Palette>) {
		self.close(window, cx);
		window.blur(cx);
		let Some(frame) = self.frame.upgrade() else { return };
		frame.update(cx, |frame, cx| match run {
			Run::Go(place) => frame.go(place, cx),
			Run::Pick(id) => {
				frame.home_page().clone().update(cx, |page, cx| page.pick(Some(id), cx));
				frame.go(Place::Home, cx);
			}
		});
	}

	/// ↑, ↓ and Esc while it is open; true when the key was its own.
	fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Palette>) -> bool {
		if !self.open {
			return false;
		}
		let last = self.rows.len().saturating_sub(1);
		match key {
			"up" => self.selected = self.selected.saturating_sub(1),
			"down" => self.selected = (self.selected + 1).min(last),
			"escape" => self.close(window, cx),
			_ => return false,
		}
		cx.notify();
		true
	}
}

/// The palette, made the first time Command's frame is drawn.
pub(super) fn palette(parts: &FrameParts, window: &mut Window, cx: &mut App) -> Entity<Palette> {
	if let Some(Palettes(palette)) = cx.try_global::<Palettes>() {
		return palette.clone();
	}
	let frame = parts.frame.downgrade();
	let palette = cx.new(|cx| Palette::new(frame, window, cx));
	cx.set_global(Palettes(palette.clone()));
	palette
}

/// Opens the palette from a key on a page, on its Study row once words are typed.
pub(super) fn show(window: &mut Window, cx: &mut App) {
	let Some(palette) = cx.try_global::<Palettes>().map(|palettes| palettes.0.clone()) else { return };
	palette.update(cx, |palette, cx| palette.show(window, cx));
}

/// The field itself, which takes ↑, ↓ and Esc before its text does.
fn field(palette: &Entity<Palette>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let open = palette.read(cx).open;
	let (size, line, tone) = if open { (tokens.type_.field.size, tokens.type_.field.line, tokens.text.one) } else { (tokens.type_.ui.size, tokens.type_.ui.line, tokens.text.two) };
	let text = Textarea::new(&palette.read(cx).field).appearance(false).font_family(tokens.fonts.ui).text_size(size).line_height(line).text_color(tone);
	let keys = palette.clone();
	div()
		.flex_1()
		.min_w_0()
		.capture_key_down(move |event: &KeyDownEvent, window, cx| {
			if keys.update(cx, |palette, cx| palette.key(&event.keystroke.key, window, cx)) {
				cx.stop_propagation();
			}
		})
		.child(text)
		.into_any_element()
}

/// The command bar in the frame bar: the well with its glyph, the field and "⌘N".
pub(super) fn well(palette: &Entity<Palette>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let opens = palette.clone();
	h_flex()
		.id(ctl("bar", "command"))
		.size_full()
		.px(px(10.))
		.gap(px(8.))
		.rounded(tokens.radius.field)
		.bg(tokens.surface.well)
		.cursor_text()
		.on_mouse_down(MouseButton::Left, move |_, window, cx| opens.update(cx, |palette, cx| palette.show(window, cx)))
		.child(Icon::new(IconName::Search).size(px(16.)).text_color(tokens.text.three))
		.child(field(palette, cx))
		.child(Words::new("⌘N", Role::Ui, tokens.text.three).named("bar", "command-key"))
		.test_support()
		.into_any_element()
}

/// The command bar as a key, at a narrow window.
pub(super) fn key(palette: &Entity<Palette>, cx: &App) -> Key {
	let opens = palette.clone();
	keys::icon("bar", "command", IconName::Search, "Study or search", cx).on_click(move |_, window, cx| opens.update(cx, |palette, cx| palette.show(window, cx)))
}

/// What the palette lists from: the open spaces, and Home's lessons, deadlines and topics.
fn sources(parts: &FrameParts) -> Sources {
	let spaces: Vec<SpaceRef> = parts.spaces.iter().map(|space| SpaceRef { id: space.id.clone(), name: space.name.clone(), colour: space.colour }).collect();
	let on = match &parts.place {
		Place::Space { id, .. } => Some(id.clone()),
		_ => None,
	};
	let home = parts.home.as_deref();
	let next = home.and_then(|home| home.next.ready());
	let main = next.filter(|_| parts.place == Place::Home).and_then(|next| match &next.lead {
		Lead::Week { card: Card::Deadline { words, done: false, .. }, .. } => words.key.map(|key| starter_label(key, &words.title).into()),
		Lead::Next { key, title, .. } => Some(starter_label(*key, title).into()),
		Lead::Week { .. } | Lead::Nothing => None,
	});
	let lessons = next.map(|next| next.unfinished.iter().enumerate().map(|(at, lesson)| Named { id: at.to_string().into(), name: lesson.title.clone(), colour: lesson.colour }).collect()).unwrap_or_default();
	let topics = next.map(|next| next.topics.iter().map(|topic| Named { id: topic.id.clone(), name: topic.name.clone(), colour: Some(topic.colour) }).collect()).unwrap_or_default();
	let deadlines = home.map(|home| deadlines(home, &spaces)).unwrap_or_default();
	Sources { spaces, on, main, lessons, deadlines, topics }
}

/// Home's open deadlines, by name.
fn deadlines(home: &HomeModel, spaces: &[SpaceRef]) -> Vec<Named> {
	let Read::Ready(week) = &home.week else { return Vec::new() };
	let items = week.columns.iter().flat_map(|column| &column.items);
	items
		.filter_map(|item| match week.cards.get(item.thing.id()) {
			Some(Card::Deadline { id, words, done: false, .. }) => Some(Named { id: id.clone(), name: words.title.clone(), colour: Some(colour_of(spaces, &item.space_id)) }),
			_ => None,
		})
		.collect()
}

/// A row's glyph: a place's, a space's square, or the kind's.
fn glyph(kind: Kind, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let icon = match kind {
		Kind::Space(colour) | Kind::Deadline(colour) => return mark(colour, None, px(16.), cx).into_any_element(),
		Kind::Study => IconName::Plus,
		Kind::Home => IconName::House,
		Kind::Ask => IconName::MessageCircle,
		Kind::Lesson => IconName::BookOpen,
		Kind::Topic => IconName::Network,
		Kind::Action => IconName::ChevronRight,
	};
	Icon::new(icon).size(px(16.)).text_color(tokens.text.two).into_any_element()
}

/// One row, `selected` or not, which runs on a click.
fn row(palette: &Entity<Palette>, row: &Row, selected: bool, spaces: &[SpaceRef], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let runs = (palette.clone(), row.run.clone());
	let words = div().flex_1().min_w_0().flex().child(Words::new(row.words.clone(), Role::Ui, tokens.text.one).named("palette", &row.thing).cut());
	let key = Key::new(ctl("palette", &row.thing), KeyKind::Flat).tones(overlay_row(selected)).w_full().h(px(ROW)).px(px(10.)).gap(px(12.)).child(div().size(px(16.)).flex_none().flex().items_center().justify_center().child(glyph(row.kind, cx))).child(words);
	let key = match (&row.pages, row.kind) {
		(Some(id), _) => key.trail(div(), page_words(palette, id, cx)),
		(None, Kind::Study) => key.children(chooser(palette, spaces, cx)),
		(None, _) => key,
	};
	key.on_click(move |_, window, cx| runs.0.update(cx, |palette, cx| palette.run(runs.1.clone(), window, cx))).into_any_element()
}

/// A space row's four page words, under the pointer, each going straight to its page.
fn page_words(palette: &Entity<Palette>, id: &SharedString, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = SpacePage::ALL.map(|page| {
		let thing = format!("pages-{id}-{}", page.name().to_lowercase());
		let runs = (palette.clone(), Run::Go(Place::Space { id: id.clone(), page }));
		let key = Key::new(ctl("palette", &thing), KeyKind::Flat).h(px(28.)).px(px(8.)).child(Words::new(page.name(), Role::Ui, tokens.text.two).named("palette", &thing));
		keys::own_press(key.on_click(move |_, window, cx| runs.0.update(cx, |palette, cx| palette.run(runs.1.clone(), window, cx)))).into_any_element()
	});
	h_flex().flex_none().gap(px(2.)).children(words).into_any_element()
}

/// The Study row's space chooser: the space on screen, else the first, until the learner picks.
fn chooser(palette: &Entity<Palette>, spaces: &[SpaceRef], cx: &App) -> Option<AnyElement> {
	let state = palette.read(cx);
	let chosen = state.space.as_ref().and_then(|id| spaces.iter().find(|space| &space.id == id)).or(spaces.first())?;
	let tokens = &cx.look().tokens;
	let name = div().min_w_0().flex().child(Words::new(chosen.name.clone(), Role::Ui, tokens.text.two).named("palette", "study-space").cut());
	let trigger = Key::new(ctl("palette", "study-space"), KeyKind::Flat).max_w(px(CHOOSER)).h(px(28.)).px(px(8.)).gap(px(8.)).child(mark(chosen.colour, None, px(12.), cx)).child(name).child(Icon::new(IconName::ChevronDown).flex_none().size(px(14.)).text_color(tokens.text.two));
	let picks = palette.clone();
	let menu = space_menu("palette-space", trigger, spaces, move |id, _, cx| {
		picks.update(cx, |palette, cx| {
			palette.space = Some(id);
			cx.notify();
		});
	});
	Some(div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu).into_any_element())
}

/// The palette over the dimmed page while it is open, and while it fades out.
pub(super) fn overlay(parts: &FrameParts, palette: &Entity<Palette>, place: FieldPlace, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let open = palette.read(cx).open;
	let (shown, dimmed, grown) = window.with_element_namespace("palette", |window| {
		let target = if open { 1. } else { 0. };
		let shown = motion::to("shown", target, if open { PALETTE_IN } else { PALETTE_OUT }, Travel::Tone, window, cx);
		let dimmed = motion::to("dim", target, if open { PALETTE_DIM } else { PALETTE_OUT }, Travel::Tone, window, cx);
		(shown, dimmed, motion::to("grown", target, if open { SETTLE_MOVE } else { Move::NONE }, Travel::Place, window, cx))
	});
	if !open && shown <= 0. {
		return None;
	}
	let typed = palette.read(cx).field.read(cx).value();
	let sources = sources(parts);
	let listed = sections(&typed, &sources);
	let runs: Vec<Run> = listed.iter().flat_map(|section| section.rows.iter().map(|row| row.run.clone())).collect();
	let selected = palette.read(cx).selected.min(runs.len().saturating_sub(1));
	let foot = listed.iter().flat_map(|section| &section.rows).nth(selected).map(|row| row.kind.what());
	palette.update(cx, |palette, _| palette.rows = runs);
	let viewport = window.viewport_size();
	let (left, width) = match place {
		FieldPlace::Well { left, width } => {
			let width = width.max(px(WIDE)).min(viewport.width - px(SIDES * 2.));
			(left.min(viewport.width - px(SIDES) - width), width)
		}
		FieldPlace::Key => (px(SIDES), viewport.width - px(SIDES * 2.)),
	};
	let most = px(MOST).min(viewport.height - px(BELOW));
	// Closing, it fades at its full height.
	let height = if open { most * grown } else { most };
	let panel = panel(palette, &listed, (selected, foot), place, &sources.spaces, cx);
	let panel = div().absolute().left(left).top(px(TOP)).w(width).max_h(height).flex().flex_col().overflow_hidden().opacity(shown).rounded(cx.look().tokens.radius.menu).child(panel);
	let floor = cx.look().tokens.surface.frame;
	let closes = palette.clone();
	let dim = div().id("palette:dim").absolute().left_0().right_0().bottom_0().top(px(BAR)).bg(floor.opacity(DIM * dimmed));
	let dim = if open { dim.occlude().on_click(move |_, window, cx| closes.update(cx, |palette, cx| palette.close(window, cx))) } else { dim };
	Some(div().absolute().inset_0().child(dim.test_support()).child(panel).into_any_element())
}

/// The panel: the field at a narrow window, the sections, and the foot band.
fn panel(palette: &Entity<Palette>, listed: &[super::palette_rows::Section], (selected, what): (usize, Option<&'static str>), place: FieldPlace, spaces: &[SpaceRef], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let top = (place == FieldPlace::Key).then(|| h_flex().h(px(48.)).flex_none().px(px(14.)).gap(px(8.)).child(Icon::new(IconName::Search).size(px(16.)).text_color(tokens.text.three)).child(field(palette, cx)));
	let mut at = 0;
	let groups = listed.iter().map(|section| {
		let head = section.name.map(|name| {
			let count = Words::new(section.rows.len().to_string(), Role::Ui, tokens.text.three).named("palette", &format!("{}-count", name.to_lowercase()));
			h_flex().h(px(GROUP_HEAD)).px(px(10.)).gap(px(8.)).child(Words::new(name, Role::Ui, tokens.text.three).named("palette", &name.to_lowercase())).child(count)
		});
		let rows: Vec<AnyElement> = section.rows.iter().map(|shown| {
			at += 1;
			row(palette, shown, at - 1 == selected, spaces, cx)
		}).collect();
		v_flex().w_full().children(head).children(rows)
	});
	let groups: Vec<_> = groups.collect();
	let list = v_flex().id(reg("scroll:palette")).flex_1().min_h_0().overflow_y_scroll().p(px(6.)).gap(px(8.)).children(groups).test_support();
	let actions = Key::new(ctl("palette", "actions"), KeyKind::Flat).h(px(28.)).px(px(8.)).child(Words::new("Actions", Role::Ui, tokens.text.two).named("palette", "actions"));
	let runs = (palette.clone(), Run::Go(Place::Outside("Actions")));
	let actions = actions.on_click(move |_, window, cx| runs.0.update(cx, |palette, cx| palette.run(runs.1.clone(), window, cx)));
	let what = what.map(|what| Words::new(what, Role::Ui, tokens.text.three).named("palette", "what"));
	let foot = h_flex().h(px(FOOT)).flex_none().px(px(12.)).bg(tokens.surface.raised).children(what).child(div().flex_1()).child(actions);
	v_flex()
		.id(reg("palette"))
		.w_full()
		.min_h_0()
		.bg(tokens.surface.overlay)
		.shadow(overlay_shadow())
		.rounded(tokens.radius.menu)
		.overflow_hidden()
		.children(top)
		.child(list)
		.child(foot)
		.test_support()
		.into_any_element()
}
