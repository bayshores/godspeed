//! The "Ideas" key in an Ask box with something to aim at, and the list it opens: the target
//! first, then what the teacher can do with it. The first row names the target; a press there
//! turns the same list into the page's targets, and a press on one shows its rows (Esc or Left
//! goes back to them). A row does its thing at once: the teacher is told, the box takes the start
//! of a sentence, or what a page's own key starts begins.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Div, ElementId, Entity, EntityId, KeyDownEvent, SharedString, WeakEntity, Window, div, px};
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};

use crate::derive::ideas::{ChatFact, IdeaFacts, Run, Target, actions, has_targets, targets};
use crate::frame::Frame;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuCursor, MenuEnd, MenuItem, RowHost};
use crate::kit::popup::{self, HostSpec, OnCancel, OnKey, PopupControl, Surface};
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::motion::words::{Pace, WordsChange};
use crate::motion::{inert, seconds_since};
use crate::writing::WritingBox;

/// Past this, or past the room on its side of the key, the list scrolls.
const MOST_H: f32 = 360.;

/// Tells the teacher a picked row: what, on what, and the name of the new chat when one starts.
pub(crate) type OnAsk = Rc<dyn Fn(IdeaPick, IdeaOn, SharedString, &mut App)>;

/// What the Ideas key on a page is drawn from and acts on.
pub(crate) struct IdeasSpec {
	pub(crate) page: &'static str,
	pub(crate) facts: Rc<IdeaFacts>,
	/// The open chat, on a chat's page.
	pub(crate) chat: Option<ChatFact>,
	/// The page's Ask box, which a row needing one more detail fills.
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) frame: WeakEntity<Frame>,
	pub(crate) on_ask: OnAsk,
	/// A pick cannot go now: the key waits, inactive in its place.
	pub(crate) off: bool,
}

/// Where a picked row's run goes.
struct Runner {
	writing: Entity<WritingBox>,
	frame: WeakEntity<Frame>,
	on_ask: OnAsk,
}

impl Runner {
	fn run(&self, run: Run, window: &mut Window, cx: &mut App) {
		match run {
			Run::Ask { pick, on, title } => (self.on_ask)(pick, on, title, cx),
			Run::Fill(start) => self.writing.update(cx, |writing, cx| writing.begin(start, window, cx)),
			Run::Start(start) => {
				if let Some(frame) = self.frame.upgrade() {
					frame.update(cx, |frame, cx| frame.start_idea(start, window, cx));
				}
			}
		}
	}
}

/// The target the list is on, by its id since its place can change while the list is open, and
/// whether the list shows the targets instead.
#[derive(Clone, Default, PartialEq)]
struct View {
	target: SharedString,
	choosing: bool,
}

/// What the list shows for one opening. A change slides (`motion/words.rs`): going to a target's
/// rows the lists travel left, going back to the targets right, the old and the new together.
struct Aimed {
	change: WordsChange<View>,
	/// Where the slide's clock starts.
	epoch: Instant,
	open_gen: u64,
}

impl Aimed {
	fn new(open_gen: u64, cx: &App) -> Aimed {
		Aimed { change: WordsChange::settled(View::default()), epoch: cx.background_executor().now(), open_gen }
	}

	fn view(&self) -> View {
		self.change.words().clone()
	}
}

/// What a press on one row does.
#[derive(Clone)]
enum Pick {
	/// Show the targets.
	Choose,
	/// Show this target's rows.
	Aim(SharedString),
	Run(Run),
}

/// One row of the list as it stands: the name it is drawn under, what it does and to what (its
/// `id`, the same wherever the row stands), its square (a space's color), words, end and press.
struct Row {
	thing: String,
	id: SharedString,
	square: Option<usize>,
	words: SharedString,
	end: Option<MenuEnd>,
	pick: Pick,
}

/// The list as it stands: the head (the target's name, which leads to the targets, when there are
/// others), the rows, and whether the rows are the targets.
struct Shown {
	head: Option<Row>,
	rows: Vec<Row>,
	choosing: bool,
}

/// What the list is drawn from while it is open.
struct Aims {
	list: Vec<Target>,
	facts: Rc<IdeaFacts>,
	chat: Option<ChatFact>,
}

fn shown(aims: &Aims, view: &View) -> Shown {
	let list = &aims.list;
	let at = list.iter().position(|target| target.id() == view.target).unwrap_or(0);
	if view.choosing {
		let rows = list
			.iter()
			.enumerate()
			.map(|(index, target)| Row {
				thing: format!("target-{index}"),
				id: target.id(),
				square: target.square,
				words: target.name.clone(),
				end: Some(if index == at { MenuEnd::Picked } else { MenuEnd::Deeper }),
				pick: Pick::Aim(target.id()),
			})
			.collect();
		return Shown { head: None, rows, choosing: true };
	}
	let Some(target) = list.get(at) else { return Shown { head: None, rows: Vec::new(), choosing: false } };
	let head = (list.len() > 1).then(|| Row { thing: "target".into(), id: "target".into(), square: target.square, words: target.name.clone(), end: None, pick: Pick::Choose });
	let id = target.id();
	let rows = actions(target, &aims.facts, aims.chat.as_ref())
		.into_iter()
		.enumerate()
		.map(|(index, action)| Row { thing: format!("row-{index}"), id: format!("{id}:{}", action.words).into(), square: None, words: action.words, end: None, pick: Pick::Run(action.run) })
		.collect();
	Shown { head, rows, choosing: false }
}

/// Back from the targets to the rows of the one the list was on; false when the rows show.
fn back(held: &Held, window: &mut Window, cx: &mut App) -> bool {
	let view = held.aimed.read(cx).view();
	if view.choosing {
		press(Pick::Aim(view.target), held, window, cx);
	}
	view.choosing
}

/// The list's state and where it is drawn, for a press.
struct Held {
	aimed: Entity<Aimed>,
	cursor: Entity<MenuCursor>,
	control: PopupControl,
	parent: EntityId,
	runner: Rc<Runner>,
}

/// Carries out `pick`: a change of list stays open with no row lit; a row closes the list and runs.
fn press(pick: Pick, held: &Held, window: &mut Window, cx: &mut App) {
	let next = match pick {
		Pick::Run(run) => {
			held.control.close(window, cx);
			held.runner.run(run, window, cx);
			return;
		}
		Pick::Choose => View { choosing: true, ..held.aimed.read(cx).view() },
		Pick::Aim(target) => View { target, choosing: false },
	};
	// The targets come in from the left, a target's rows from the right.
	let way = if next.choosing { -1. } else { 1. };
	held.aimed.update(cx, |aimed, cx| {
		let now = seconds_since(aimed.epoch, cx);
		aimed.change.go(next.clone(), way, (cx.reduce_motion(), Pace::Zen), now, move |left| *left == next);
	});
	held.cursor.update(cx, |cursor, _| {
		cursor.lit = None;
		cursor.keyed = false;
	});
	cx.notify(held.parent);
}

/// What every layer of the open list is drawn from.
struct Layers<'a> {
	aims: &'a Aims,
	page: &'static str,
	name: &'a str,
	held: &'a Rc<Held>,
	host: &'a RowHost<'a>,
}

/// The list as `view` shows it. `tail` ends every name in a leaving copy, so no name is drawn twice.
fn layer(layers: &Layers<'_>, view: &View, tail: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let Layers { aims, page, name, held, host } = *layers;
	let now = shown(aims, view);
	let item = |row: Row| {
		let (held, pick) = ((*held).clone(), row.pick);
		MenuItem {
			id: format!("{page}-ideas-{}{tail}", row.thing).into(),
			square: row.square,
			label: row.words,
			end: row.end,
			danger: false,
			on_pick: Rc::new(move |window, cx| press(pick.clone(), &held, window, cx)),
		}
	};
	let lone = (now.head.is_none() && !now.choosing).then(|| aims.list.first().map(|target| menu::head(&format!("{page}-ideas-target{tail}"), target.square, target.name.clone(), cx))).flatten();
	let back = now.head.map(item);
	let items: Vec<MenuItem> = now.rows.into_iter().map(item).collect();
	let rows = menu::render_deeper(&format!("{name}{tail}"), host, back, items, window, cx);
	div().w_full().children(lone).child(rows).into_any_element()
}

/// Every list the slide draws now: lists on their way out under the one coming in, each named
/// apart, asking for the next frame while one moves.
fn sliding(layers: &Layers<'_>, aimed: &Entity<Aimed>, window: &mut Window, cx: &mut App) -> Div {
	let (drawn, moving) = {
		let aimed = aimed.read(cx);
		let now = seconds_since(aimed.epoch, cx);
		(aimed.change.layers(now), aimed.change.moving(now))
	};
	if moving {
		window.request_animation_frame();
	}
	let last = drawn.len().saturating_sub(1);
	let lists = drawn.into_iter().enumerate().map(|(at, list)| {
		let shown = div().w_full().opacity(list.opacity);
		if at < last {
			let body = layer(layers, &list.words, &format!("-was{}", list.change), window, cx);
			inert(shown.absolute().top_0().left(px(list.shift))).child(body).into_any_element()
		} else {
			let body = layer(layers, &list.words, "", window, cx);
			shown.relative().left(px(list.shift)).child(body).into_any_element()
		}
	});
	div().relative().w_full().children(lists.collect::<Vec<_>>())
}

/// The `"Ideas"` key on a page's writing row, opening the list upward; none when the page has
/// nothing to aim at.
pub(crate) fn ideas_card(spec: IdeasSpec, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let IdeasSpec { page, facts, chat, writing, frame, on_ask, off } = spec;
	if !has_targets(&facts, chat.is_some()) {
		return None;
	}
	let tokens = &cx.look().tokens;
	let id = SharedString::from(format!("{page}-ideas"));
	let trigger = Key::new(ctl(page, "ideas"), KeyKind::Tile).h(tokens.size.key).px(px(14.)).disabled(off).child(Words::new("Ideas", Role::Key, tokens.text.one).named(page, "ideas"));
	if off {
		// The teacher started work while the list was open: it closes, and plays its leave.
		if popup::is_shown(&id, cx) {
			popup::close(&id, window, cx);
		} else {
			return Some(trigger.into_any_element());
		}
	}
	// Its side is picked once per opening, for its longest list, so a later longer list has room there.
	let tallest = Some(px(MOST_H) + cx.look().tokens.menu.padding * 2.);
	if !popup::is_shown(&id, cx) {
		return Some(popup::host(HostSpec { id, anchor: Anchor::BottomLeft, hang: false, on_release: false, on_open: None, on_key: None, tallest }, trigger, |_, _, _, _| div().into_any_element(), window, cx));
	}
	// Built only while the list is open: the deadlines' order and the chat's rows.
	let list = targets(&facts, chat.as_ref(), gs_base::clock::now_ms());
	let aims = Rc::new(Aims { list, facts, chat });
	let aimed = window.use_keyed_state(ElementId::Name(format!("ideas-aim:{page}").into()), cx, |_, cx| Aimed::new(0, cx));
	let cursor = window.use_keyed_state(menu::cursor_key(&id), cx, |_, _| MenuCursor::default());
	let parent = window.current_view();
	let runner = Rc::new(Runner { writing, frame, on_ask });
	let on_key: OnKey = Rc::new({
		let (aimed, cursor, aims, runner) = (aimed.clone(), cursor.clone(), aims.clone(), runner.clone());
		move |event: &KeyDownEvent, control: &PopupControl, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			let view = aimed.read(cx).view();
			let now = shown(&aims, &view);
			let rows: Vec<Pick> = now.head.iter().chain(&now.rows).map(|row| row.pick.clone()).collect();
			let key = event.keystroke.key.as_str();
			let lit = cursor.read(cx).lit;
			let pick = match key {
				"enter" | "space" => lit.and_then(|at| rows.get(at).cloned()),
				"left" if now.head.is_some() => Some(Pick::Choose),
				"left" if now.choosing => Some(Pick::Aim(view.target)),
				"right" if now.choosing => lit.and_then(|at| rows.get(at).cloned()),
				_ => {
					if let Some(next) = (!rows.is_empty()).then(|| menu::walked(lit, key, rows.len())).flatten() {
						cx.stop_propagation();
						window.prevent_default();
						cursor.update(cx, |cursor, _| {
							cursor.lit = Some(next);
							cursor.keyed = true;
						});
						cx.notify(parent);
					}
					return;
				}
			};
			cx.stop_propagation();
			window.prevent_default();
			if let Some(pick) = pick {
				let held = Held { aimed: aimed.clone(), cursor: cursor.clone(), control: control.clone(), parent, runner: runner.clone() };
				press(pick, &held, window, cx);
			}
		}
	});
	let name = format!("menu:{id}");
	Some(popup::host(
		HostSpec { id, anchor: Anchor::BottomLeft, hang: false, on_release: false, on_open: None, on_key: Some(on_key), tallest },
		trigger,
		move |control, phase, window, cx| {
			if aimed.read(cx).open_gen != phase.open_gen {
				aimed.update(cx, |aimed, cx| *aimed = Aimed::new(phase.open_gen, cx));
			}
			if cursor.read(cx).open_gen != phase.open_gen {
				cursor.update(cx, |cursor, _| *cursor = MenuCursor { lit: None, keyed: false, open_gen: phase.open_gen });
			}
			// A list just opened, or one whose target is gone, goes to the first target and stays on it.
			let view = aimed.read(cx).view();
			if let Some(first) = aims.list.first().filter(|_| aims.list.iter().all(|target| target.id() != view.target)) {
				let target = first.id();
				aimed.update(cx, |aimed, _| aimed.change.renew(View { target, ..view }));
			}
			let now = shown(&aims, &aimed.read(cx).view());
			menu::follow_rows(&name, &cursor, now.head.iter().chain(&now.rows).map(|row| row.id.clone()).collect(), window, cx);
			let held = Rc::new(Held { aimed: aimed.clone(), cursor: cursor.clone(), control: control.clone(), parent, runner: runner.clone() });
			let step: OnCancel = Rc::new({
				let held = held.clone();
				move |window, cx| back(&held, window, cx)
			});
			// Only while open: the leave draws this body too, and a step given then would outlive the close.
			if phase.open {
				control.on_cancel(step, cx);
			}
			let host = RowHost { cursor: &cursor, control: &control, parent };
			let layers = Layers { aims: &aims, page, name: &name, held: &held, host: &host };
			let lists = sliding(&layers, &aimed, window, cx);
			let look = {
				let m = &cx.look().tokens.menu;
				Surface { fill: m.fill, size: popup::Size::even(m.width, m.padding), most: Some(px(MOST_H)) }
			};
			// A change of list glides the far edge; the edge at the key holds.
			let body = glide(&name, lists, window, cx);
			popup::surface(&name, look, phase, false, body, window, cx)
		},
		window,
		cx,
	))
}
