//! All facts: a sheet over the Graph listing every fact once, under the chat or notes file it was
//! born in. A press picks only the fact pressed, a group's mark only the facts born there; Delete
//! asks first, in the sheet's own foot.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Role as A11yRole, SharedString, TestSupportExt as _, Toggled, Window, div, px};

use super::PAGE;
use super::delete_ask::delete_question;
use crate::derive::all_facts::{FactGroup, FactRow, FactSort, TickMark, built_on_by_picked, fact_count, group_facts, tick_state};
use crate::kit::choice::{self, ChoiceOption};
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::dialog::{self, Card};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::on_off;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::{SCROLL_GUTTER, with_panel_fades};
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words};
use crate::kit::{ROW_GAP, ctl, field, reg};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide_open;
use crate::motion::moment::Moment;
use crate::pages::graph::{DeleteAsk, GraphPage};
use crate::records::graph::{GraphChainRecord, GraphSnapshotView};

const NAME: &str = "graph-all-facts";
const WIDTH: f32 = 880.;
/// How far past the list's edges rows are drawn, so a fast scroll never shows an empty band.
const OVERSCAN: f32 = 360.;
const SORTS: [(FactSort, &str, &str); 3] = [(FactSort::Name, "sort-name", "Name"), (FactSort::Facts, "sort-facts", "Facts"), (FactSort::Created, "sort-created", "Created")];
/// Said on a fact that a picked fact builds on: deleting the picked one leaves it.
const BUILT_ON: &str = "A picked fact builds on it";

/// The groups as last worked out, kept while the facts, the search and the sort stay the same.
#[derive(Default)]
struct GroupsCache {
	key: Option<(u64, String, FactSort)>,
	groups: Rc<Vec<FactGroup>>,
}

/// The All facts sheet while it is open or leaving.
pub(crate) fn all_facts_sheet(page: &Entity<GraphPage>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	page.update(cx, |g, cx| g.sweep_all_facts(window, cx));
	let open = page.update(cx, |g, _| g.all_facts.take())?;
	let busy = page.read(cx).all_facts_ask().is_some_and(|ask| ask.busy);
	let body = sheet_body(page, window, cx);
	let card = Card { name: NAME, title: "All facts".into(), width: dialog::width(px(WIDTH), window, cx), body, has_cancel: false };
	let back = page.clone();
	let drawn = dialog::draw_with(&open, card, !busy, move |window, cx| back.update(cx, |g, cx| g.all_facts_back(window, cx)), window, cx);
	page.update(cx, |g, _| g.all_facts = Some(open));
	Some(drawn)
}

fn sheet_body(page: &Entity<GraphPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let g = page.read(cx);
	// The data is shared, so holding it through the draw copies a pointer, not the facts.
	let Some(data) = g.data.ready().map(Rc::clone) else {
		return div().into_any_element();
	};
	let Some(snap) = data.snapshot.as_ref() else {
		return div().into_any_element();
	};
	let (version, query, sort, picked, open_groups, ask, search) =
		(g.data_version, g.facts_query.clone(), g.fact_sort, Rc::clone(&g.picked_facts), Rc::clone(&g.open_groups), g.all_facts_ask().cloned(), g.facts_search.clone());
	let scroll = g.facts_scroll.clone();
	let running = g.delete_ask.as_ref().is_some_and(|ask| ask.busy);
	let groups = cached_groups(snap, (version, &query, sort), window, cx);
	let built_on = cached_built_on(&snap.chains, version, &picked, window, cx);
	let searching = !query.trim().is_empty();

	let sort_page = page.clone();
	let sorts = choice::segmented(
		"graph-fact-sort",
		PAGE,
		SORTS.iter().map(|(_, id, label)| ChoiceOption { id: (*id).into(), label: (*label).into() }).collect(),
		SORTS.iter().position(|(s, _, _)| *s == sort).unwrap_or(2),
		Rc::new(move |index, _, cx| sort_page.update(cx, |g, cx| g.sort_facts(SORTS[index.min(2)].0, cx))),
		window,
		cx,
	);
	let controls = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w(px(200.)).child(field::field(PAGE, "facts-search", "Search facts", &search, None, window, cx)))
		.child(sorts);

	let tokens = &cx.look().tokens;
	let hint = Words::new("Picking a fact picks only that fact. Facts it builds on stay as they are.", Role::Ui, tokens.text.two).named(PAGE, "facts-hint").wraps();

	let mut lines: Vec<Line> = Vec::new();
	for (gi, group) in groups.iter().enumerate() {
		let open = searching || open_groups.contains(&group.key);
		lines.push(Line::Group(gi, open));
		if open {
			lines.extend((0..group.facts.len()).map(|fi| Line::Fact(gi, fi)));
		}
	}
	// Only the rows in sight are drawn; every row is one height, so the rest are spacers as tall.
	let band = ViewportBand::from_scroll(&scroll, OVERSCAN).unwrap_or(ViewportBand { top: 0., bottom: 1200. });
	let row_h = f32::from(tokens.size.list_row);
	let slots = plan_viewport(lines.len(), 0., band, |_| (row_h + ROW_GAP, false));
	let mut rows: Vec<AnyElement> = Vec::with_capacity(slots.len() + 1);
	if groups.is_empty() {
		rows.push(Words::new("No facts match.", Role::Ui, tokens.text.two).named(PAGE, "facts-none").into_any_element());
	}
	for slot in slots {
		rows.push(match slot {
			// The spacer takes the place of the rows and the gaps between them.
			ViewportSlot::Gap(h) => div().w_full().flex_none().h(px(h - ROW_GAP)).into_any_element(),
			ViewportSlot::Item(at) => match lines[at] {
				Line::Group(gi, open) => group_row(page, &groups[gi], gi, (open, searching), &picked, window, cx),
				Line::Fact(gi, fi) => {
					let fact = &groups[gi].facts[fi];
					fact_row(page, fact, (gi, fi), picked.contains(&fact.id), built_on.contains(&fact.id), window, cx)
				}
			},
		});
	}
	// The list is as tall as its rows, and shrinks to scroll once the sheet meets the window's foot.
	let list = div()
		.id(reg("scroll:graph:all-facts"))
		.flex_shrink(1.)
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(v_flex().w_full().gap(px(ROW_GAP)).children(rows))
		.test_support();
	let list = with_panel_fades(list, &scroll).mr(px(-SCROLL_GUTTER));

	let foot = foot(page, (picked.len(), running), ask.as_ref(), snap, window, cx);
	v_flex().w_full().max_h(dialog::body_room(window, cx)).gap(px(14.)).child(controls).child(hint).child(list).child(foot).into_any_element()
}

/// A row of the list: a group, open or folded, or a fact in an open group, by place.
#[derive(Clone, Copy)]
enum Line {
	Group(usize, bool),
	Fact(usize, usize),
}

fn cached_groups(snap: &GraphSnapshotView, (version, query, sort): (u64, &str, FactSort), window: &mut Window, cx: &mut App) -> Rc<Vec<FactGroup>> {
	let key = (version, query.to_owned(), sort);
	let cache = window.use_keyed_state("graph:all-facts-groups", cx, |_, _| GroupsCache::default());
	if cache.read(cx).key.as_ref() == Some(&key) {
		return Rc::clone(&cache.read(cx).groups);
	}
	let groups = Rc::new(group_facts(&snap.propositions, &snap.chains, (&snap.sessions, &snap.file_sources), query, sort));
	cache.update(cx, |c, _| {
		c.key = Some(key);
		c.groups = Rc::clone(&groups);
	});
	groups
}

/// What the picked facts build on, kept while the facts and the picks stay the same.
#[derive(Default)]
struct BuiltOnCache {
	/// The facts' version and the picks `built_on` was worked out for.
	from: Option<(u64, Rc<HashSet<String>>)>,
	built_on: Rc<HashSet<String>>,
}

fn cached_built_on(chains: &[GraphChainRecord], version: u64, picked: &Rc<HashSet<String>>, window: &mut Window, cx: &mut App) -> Rc<HashSet<String>> {
	let cache = window.use_keyed_state("graph:all-facts-built-on", cx, |_, _| BuiltOnCache::default());
	let held = cache.read(cx);
	if held.from.as_ref().is_some_and(|(at, picks)| *at == version && Rc::ptr_eq(picks, picked)) {
		return Rc::clone(&held.built_on);
	}
	let built_on = Rc::new(built_on_by_picked(chains, picked));
	cache.update(cx, |c, _| {
		c.from = Some((version, Rc::clone(picked)));
		c.built_on = Rc::clone(&built_on);
	});
	built_on
}

fn group_row(page: &Entity<GraphPage>, group: &FactGroup, gi: usize, (open, searching): (bool, bool), picked: &HashSet<String>, window: &mut Window, cx: &mut App) -> AnyElement {
	let ids = group.ids();
	let tick = tick_state(&ids, picked);
	let name = group.name();
	let fold_label = format!("{} {name}", if open { "Fold" } else { "Unfold" });
	let mark = on_off(ElementId::Name(format!("on-off:facts-group:{}", group.key).into()), tick, window, cx);
	let tokens = &cx.look().tokens;
	let pick_page = page.clone();
	let pick = Key::new(ctl(PAGE, &format!("pick-group-{gi}")), KeyKind::Row)
		.role(A11yRole::CheckBox)
		.aria_label(name.clone())
		.aria_toggled(toggled(tick))
		.flex_1()
		.min_w_0()
		.h(tokens.size.list_row)
		.px(px(12.))
		.gap(px(12.))
		.child(mark)
		.child(div().flex_1().min_w_0().child(Words::new(name, Role::Ui, if group.label.is_some() { tokens.text.one } else { tokens.text.two }).named(PAGE, &format!("group-name-{gi}")).cut()))
		.child(Words::new(group.count_line(), Role::Ui, tokens.text.two).named(PAGE, &format!("group-count-{gi}")))
		.on_click(move |_, _, cx| pick_page.update(cx, |g, cx| g.set_picked(ids.clone(), tick != TickMark::Checked, cx)));
	let fold_page = page.clone();
	let key = group.key.clone();
	let fold = Key::new(ctl(PAGE, &format!("fold-group-{gi}")), KeyKind::Row)
		.aria_label(fold_label)
		.aria_expanded(open)
		.size(tokens.size.key)
		.justify_center()
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 270 } else { 90 }).color(tokens.text.two))
		// A search opens every group, so a press would change a fold that does not show.
		.leaving(searching)
		.on_click(move |_, _, cx| fold_page.update(cx, |g, cx| g.toggle_group(key.clone(), cx)));
	h_flex().w_full().items_center().gap(px(4.)).pr(px(6.)).child(pick).child(fold).into_any_element()
}

fn fact_row(page: &Entity<GraphPage>, fact: &FactRow, (gi, fi): (usize, usize), on: bool, built_on: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	// The line saying a picked fact builds on this one fades in where it appears.
	let note = built_on.then(|| {
		let shown = Moment::first_drawn(ElementId::Name(format!("graph:built-on:{}", fact.id).into()), window, cx);
		let fade = shown.at(cx.look().moves.arrive, Duration::ZERO, Travel::Tone, window, cx);
		div().flex_none().opacity(fade).child(Words::new(BUILT_ON, Role::Ui, cx.look().tokens.text.two).named(PAGE, &format!("fact-built-on-{gi}-{fi}")))
	});
	let mark = on_off(ElementId::Name(format!("on-off:fact:{}", fact.id).into()), if on { TickMark::Checked } else { TickMark::Empty }, window, cx);
	let tokens = &cx.look().tokens;
	let chain = fact.chain.clone().map(|line| div().flex_1().min_w_0().child(Words::new(line, Role::Ui, tokens.text.two).named(PAGE, &format!("fact-chain-{gi}-{fi}")).cut()));
	let page = page.clone();
	let id = fact.id.clone();
	Key::new(ctl(PAGE, &format!("pick-fact-{gi}-{fi}")), KeyKind::Row)
		.role(A11yRole::CheckBox)
		.aria_label(SharedString::from(fact.name.clone()))
		.aria_toggled(if on { Toggled::True } else { Toggled::False })
		.w_full()
		.h(tokens.size.list_row)
		.pl(px(40.))
		.pr(px(12.))
		.gap(px(12.))
		.child(mark)
		.child(div().flex_none().max_w(px(320.)).child(Words::new(fact.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("fact-name-{gi}-{fi}")).cut()))
		.children(chain)
		.children(note)
		.on_click(move |_, _, cx| page.update(cx, |g, cx| g.set_picked(vec![id.clone()], !on, cx)))
		.into_any_element()
}

/// The foot: how many are picked with Clear and Delete, or the question before they go. It glides
/// open with the first pick and grows as the question opens. Delete waits while a delete runs.
fn foot(page: &Entity<GraphPage>, (picked, running): (usize, bool), ask: Option<&DeleteAsk>, snap: &GraphSnapshotView, window: &mut Window, cx: &mut App) -> AnyElement {
	// While it glides shut it keeps saying the last count, not "0 facts picked".
	let last = window.use_keyed_state("graph:all-facts-last-picked", cx, |_, _| picked.max(1));
	if picked > 0 && *last.read(cx) != picked {
		last.update(cx, |n, _| *n = picked);
	}
	let shown = *last.read(cx);
	let inner = match ask {
		Some(ask) => delete_question(page, ask, &snap.chains, window, cx),
		None => picked_line(page, shown, running, cx),
	};
	let well = inset(cx).w_full().child(inner);
	// Only the list gives way to the sheet's room; the foot keeps its height.
	div().w_full().flex_none().child(glide_open("graph-all-facts-foot", picked > 0 || ask.is_some(), well, window, cx)).into_any_element()
}

fn picked_line(page: &Entity<GraphPage>, n: usize, running: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (clear_page, delete_page) = (page.clone(), page.clone());
	h_flex()
		.w_full()
		.min_h(px(56.))
		.pl(px(16.))
		.pr(px(8.))
		.gap(px(8.))
		.items_center()
		.child(div().flex_1().min_w_0().child(Words::new(format!("{} picked", fact_count(n)), Role::Ui, tokens.text.one).named(PAGE, "picked-count")))
		.child(keys::plain(PAGE, "picked-clear", "Clear", cx).on_click(move |_, _, cx| clear_page.update(cx, |g, cx| g.clear_picked_facts(cx))))
		.child(keys::danger(PAGE, "picked-delete", "Delete", cx).disabled(running).on_click(move |_, _, cx| delete_page.update(cx, |g, cx| g.ask_delete_picked(cx))))
		.into_any_element()
}

fn toggled(tick: TickMark) -> Toggled {
	match tick {
		TickMark::Empty => Toggled::False,
		TickMark::Mixed => Toggled::Mixed,
		TickMark::Checked => Toggled::True,
	}
}
