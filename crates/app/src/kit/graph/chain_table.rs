//! Full-bleed `"All facts"` Chain Table overlay: lists every fact grouped by birth lesson or
//! notes file, its reasoning chains (`A ∧ B ⟹ C`), and expandable fact statements, with fuzzy
//! search, sorting (`Name`, `Facts`, `Created`), tri-state checkboxes, and a bottom PickedBar
//! offering `Clear` and `Delete`.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::derive::graph_chain::{
	ChainSort, ChainSortCol, ClusterGroup, GroupKind, ReasoningChain, TickMark, chains_for_propositions, count_line, fact_count, group_chains, group_display_name, matching_chains, tick_state,
};
use crate::kit::field::on_page;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::settings::page_title;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::graph::GraphModel;
use crate::records::graph::{GraphProposition, GraphSnapshotView};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};

const SORTS: [(ChainSortCol, &str, &str); 3] = [
	(ChainSortCol::Name, "Name", "sort-name"),
	(ChainSortCol::Props, "Facts", "sort-props"),
	(ChainSortCol::Created, "Created", "sort-created"),
];

type PropIndex = Rc<HashMap<SharedString, usize>>;

#[derive(Default)]
struct ChainTableCache {
	data_key: Option<(u64, usize, usize)>,
	prop_idx: PropIndex,
	all_chains: Rc<Vec<ReasoningChain>>,
	query: String,
	sort: ChainSort,
	groups: Option<Rc<Vec<ClusterGroup>>>,
}

fn cached_chain_groups(model: &GraphModel, snap: &GraphSnapshotView, window: &mut Window, cx: &mut App) -> (PropIndex, Rc<Vec<ClusterGroup>>) {
	let data_key = (model.page.read(cx).data_version, snap.propositions.len(), snap.chains.len());
	let cache = window.use_keyed_state("graph:chain-table-cache", cx, |_, _| ChainTableCache::default());
	let needs_data = cache.read(cx).data_key != Some(data_key);
	if !needs_data {
		let st = cache.read(cx);
		if let Some(groups) = &st.groups
			&& st.query == model.chain_query
			&& st.sort == model.chain_sort
		{
			return (Rc::clone(&st.prop_idx), Rc::clone(groups));
		}
	}
	let (prop_idx, all_chains) = if needs_data {
		let prop_idx = Rc::new(snap.propositions.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect());
		let all_chains = Rc::new(chains_for_propositions(&snap.propositions, &snap.chains));
		(prop_idx, all_chains)
	} else {
		let st = cache.read(cx);
		(Rc::clone(&st.prop_idx), Rc::clone(&st.all_chains))
	};
	let by_id: HashMap<&str, &GraphProposition> = snap.propositions.iter().map(|n| (n.id.as_ref(), n)).collect();
	let matched = matching_chains(&all_chains, &by_id, &model.chain_query);
	let groups = Rc::new(group_chains(&matched, &by_id, &snap.sessions, &snap.file_sources, model.chain_sort));
	cache.update(cx, |st, _| {
		st.data_key = Some(data_key);
		st.prop_idx = Rc::clone(&prop_idx);
		st.all_chains = all_chains;
		st.query = model.chain_query.clone();
		st.sort = model.chain_sort;
		st.groups = Some(Rc::clone(&groups));
	});
	(prop_idx, groups)
}

/// Renders the All-facts chain table overlay covering the Graph page area.
pub(crate) fn chain_table_overlay(model: &GraphModel, snap: &GraphSnapshotView, pad_x: Pixels, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let search_box = div().w(px(240.)).max_w_full().child(on_page(PAGE, "chains-search", &model.chain_search, None, window, cx));
	let (prop_idx, groups) = cached_chain_groups(model, snap, window, cx);
	let tokens = &cx.look().tokens;
	let searching = !model.chain_query.trim().is_empty();

	let close_page = model.page.clone();
	let close_key = Key::new(ctl(PAGE, "chains-close"), KeyKind::Plain)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.child(Icon::new(IconName::Close).size(px(13.)).text_color(tokens.text.two))
		.child(Words::new("Close", Role::Key, tokens.text.one).named(PAGE, "chains-close-label"))
		.on_click(move |_, window, cx| close_page.update(cx, |g, cx| g.close_chains(window, cx)));

	let header = h_flex()
		.w_full()
		.flex_wrap()
		.items_end()
		.gap(px(16.))
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(6.))
				.child(page_title(PAGE, "chains-title", "All facts", narrow, cx))
				.child(Words::new(count_line(snap.propositions.len(), model.space_name.as_deref()), Role::Count, tokens.text.two).named(PAGE, "chains-count")),
		)
		.child(search_box)
		.child(close_key);

	let mut sort_row = h_flex().w_full().flex_wrap().items_center().gap(px(6.)).child(Words::new("Sort by", Role::Ui, tokens.text.two).named(PAGE, "chains-sort-label"));
	for (col, label, slug) in SORTS {
		let on = model.chain_sort.col == col;
		let page = model.page.clone();
		let arrow = on.then(|| {
			PixelIcon::new(PixelGlyph::Chevron).rotate(if model.chain_sort.asc { 270 } else { 90 }).color(tokens.text.two)
		});
		let key = Key::new(ctl(PAGE, slug), if on { KeyKind::Plain } else { KeyKind::Flat })
			.h(tokens.size.bar_key)
			.px(px(10.))
			.gap(px(4.))
			.child(Words::new(label, Role::Ui, if on { tokens.text.one } else { tokens.text.two }).named(PAGE, &format!("{slug}-label")))
			.children(arrow)
			.on_click(move |_, _, cx| page.update(cx, |g, cx| g.toggle_chain_sort(col, cx)));
		sort_row = sort_row.child(key);
	}

	let mut list = sheet(None, cx).flex().flex_col().w_full().px(px(24.)).py(px(16.)).gap(px(6.));
	if groups.is_empty() {
		list = list.child(Words::new("No matching facts.", Role::Ui, tokens.text.two).named(PAGE, "chains-nomatch"));
	} else {
		for (gi, group) in groups.iter().enumerate() {
			list = list.child(cluster_block(model, group, (&snap.propositions, &prop_idx), gi, searching, cx));
		}
	}

	let picked_bar = (!model.chain_selection.is_empty()).then(|| picked_selection_bar(model, pad_x, cx));

	let scroll_body = div()
		.id(reg_fills("graph:chains-scroll", "all-facts table scrolls in the page area"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.child(
			v_flex()
				.w_full()
				.max_w(tokens.size.page_max_w)
				.mx_auto()
				.px(pad_x)
				.pt(px(40.))
				.pb(px(64.))
				.gap(px(16.))
				.child(header)
				.child(Words::new("Picking a file or a fact also picks the facts it builds on.", Role::Ui, tokens.text.two).named(PAGE, "chains-hint").wraps())
				.child(sort_row)
				.child(list),
		)
		.test_support();

	v_flex().id(reg_fills("graph:chains", "all-facts overlay fills the graph area")).size_full().min_h_0().child(scroll_body).children(picked_bar).test_support().into_any_element()
}

fn cluster_block(
	model: &GraphModel,
	group: &ClusterGroup,
	props: (&[GraphProposition], &HashMap<SharedString, usize>),
	gi: usize,
	searching: bool,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let open = searching || model.expanded_clusters.contains(&group.key);
	let mark = tick_state(&group.node_ids, &model.chain_selection);
	let next_select = mark != TickMark::Checked;
	let tick_page = model.page.clone();
	let group_ids = group.node_ids.clone();
	let toggle_page = model.page.clone();
	let gkey = group.key.clone();
	let display = group_display_name(group);
	let date: SharedString = group.newest_created_at.chars().take(10).collect::<String>().into();
	let lesson_tag = (group.kind == GroupKind::Chat).then(|| {
		div()
			.flex_none()
			.px(px(6.))
			.py(px(2.))
			.rounded(tokens.radius.key)
			.border_1()
			.border_color(tokens.surface.border)
			.bg(tokens.surface.page)
			.child(Words::new("Lesson", Role::Ui, tokens.text.two).named(PAGE, &format!("cluster-tag-{gi}")))
	});

	let head_row = h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.py(px(6.))
		.child(tick_box(&format!("cluster-tick-{gi}"), mark, move |_, cx| tick_page.update(cx, |g, cx| g.toggle_chain_nodes(group_ids.clone(), next_select, cx)), cx))
		.child(expander(&format!("cluster-exp-{gi}"), open, move |_, cx| toggle_page.update(cx, |g, cx| g.toggle_cluster(gkey.clone(), cx)), cx))
		.child(div().flex_1().min_w_0().child(Words::new(display, Role::Body, if group.label.is_some() { tokens.text.one } else { tokens.text.three }).named(PAGE, &format!("cluster-name-{gi}")).cut()))
		.children(lesson_tag)
		.child(Words::new(fact_count(group.node_ids.len()), Role::Count, tokens.text.two).named(PAGE, &format!("cluster-count-{gi}")))
		.child(Words::new(date, Role::Count, tokens.text.three).named(PAGE, &format!("cluster-date-{gi}")));

	let mut block = v_flex().w_full().gap(px(2.)).child(head_row);
	if open {
		for (ci, chain) in group.chains.iter().enumerate() {
			block = block.child(chain_block(model, chain, props, gi, ci, cx));
		}
	}
	block.into_any_element()
}

fn picked_selection_bar(model: &GraphModel, pad_x: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let clear_page = model.page.clone();
	let del_page = model.page.clone();
	let n = model.chain_selection.len();
	let clear_key = Key::new(ctl(PAGE, "chains-clear"), KeyKind::Bar)
		.h(tokens.size.bar_key)
		.px(px(12.))
		.child(Words::new("Clear", Role::Ui, tokens.bar.muted).named(PAGE, "chains-clear-label"))
		.on_click(move |_, _, cx| clear_page.update(cx, |g, cx| g.clear_chain_selection(cx)));
	h_flex()
		.id(reg("graph:picked-bar"))
		.w_full()
		.flex_none()
		.px(pad_x)
		.py(px(10.))
		.bg(tokens.bar.fill)
		.border_t_1()
		.border_color(tokens.bar.rim)
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new(format!("{} picked", fact_count(n)), Role::Count, tokens.bar.ink).named(PAGE, "picked-summary"))
		.child(
			h_flex()
				.items_center()
				.gap(px(8.))
				.child(clear_key)
				.child(keys::danger(PAGE, "chains-delete", "Delete", cx).on_click(move |_, window, cx| del_page.update(cx, |g, cx| g.ask_delete_selected(window, cx)))),
		)
		.test_support()
		.into_any_element()
}

fn chain_block(
	model: &GraphModel,
	chain: &ReasoningChain,
	(props, prop_idx): (&[GraphProposition], &HashMap<SharedString, usize>),
	gi: usize,
	ci: usize,
	cx: &App,
) -> AnyElement {
	let prop_of = |id: &str| prop_idx.get(id).and_then(|&i| props.get(i));
	let tokens = &cx.look().tokens;
	let ids = chain.all_ids();
	let open = model.expanded_chains.contains(&chain.id);
	let mark = tick_state(&ids, &model.chain_selection);
	let next_select = mark != TickMark::Checked;
	let tick_page = model.page.clone();
	let tick_ids = ids.clone();
	let exp_page = model.page.clone();
	let cid = chain.id.clone();

	let mut chips = h_flex().flex_1().min_w_0().flex_wrap().items_center().gap_x(px(6.)).gap_y(px(4.));
	for (i, id) in ids.iter().enumerate() {
		if i > 0 {
			let sym = if i + 1 == ids.len() { "⟹" } else { "∧" };
			chips = chips.child(Words::new(sym, Role::Ui, tokens.text.three).named(PAGE, &format!("chain-op-{gi}-{ci}-{i}")));
		}
		let name = prop_of(id.as_str()).map_or(id.as_str(), |n| n.name.as_ref()).to_owned();
		chips = chips.child(
			div()
				.px(px(8.))
				.py(px(2.))
				.rounded(tokens.radius.key)
				.border_1()
				.border_color(tokens.surface.border)
				.bg(tokens.surface.page)
				.child(Words::new(name, Role::Ui, tokens.text.one).named(PAGE, &format!("chain-chip-{gi}-{ci}-{i}")).wraps()),
		);
	}

	let date: SharedString = prop_of(chain.conclusion.as_str()).map_or("", |n| n.created_at.as_ref()).chars().take(10).collect::<String>().into();
	let row = h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.pl(px(28.))
		.py(px(5.))
		.child(tick_box(&format!("chain-tick-{gi}-{ci}"), mark, move |_, cx| tick_page.update(cx, |g, cx| g.toggle_chain_nodes(tick_ids.clone(), next_select, cx)), cx))
		.child(expander(&format!("chain-exp-{gi}-{ci}"), open, move |_, cx| exp_page.update(cx, |g, cx| g.toggle_chain(cid.clone(), cx)), cx))
		.child(chips)
		.child(Words::new(fact_count(ids.len()), Role::Count, tokens.text.two).named(PAGE, &format!("chain-cnt-{gi}-{ci}")))
		.child(Words::new(date, Role::Count, tokens.text.three).named(PAGE, &format!("chain-dt-{gi}-{ci}")));

	let mut out = v_flex().w_full().child(row);
	if open {
		for (fi, id) in ids.iter().enumerate() {
			let Some(node) = prop_of(id.as_str()) else { continue };
			let checked = model.chain_selection.contains(id.as_str());
			let mark = if checked { TickMark::Checked } else { TickMark::Empty };
			let f_page = model.page.clone();
			let fid = id.clone();
			out = out.child(
				h_flex()
					.w_full()
					.items_start()
					.gap(px(8.))
					.pl(px(56.))
					.py(px(4.))
					.child(tick_box(&format!("prop-tick-{gi}-{ci}-{fi}"), mark, move |_, cx| f_page.update(cx, |g, cx| g.toggle_chain_nodes(vec![fid.clone()], !checked, cx)), cx))
					.child(div().flex_1().min_w_0().child(Words::new(node.statement.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("prop-stmt-{gi}-{ci}-{fi}")).wraps())),
			);
		}
	}
	out.into_any_element()
}

fn expander(slug: &str, open: bool, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	Key::new(ctl(PAGE, slug), KeyKind::Flat)
		.aria_label(if open { "Collapse group" } else { "Expand group" })
		.aria_expanded(open)
		.size(px(24.))
		.justify_center()
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(if open { 90 } else { 0 }).color(tokens.text.two))
		.on_click(move |_, window, cx| on_click(window, cx))
		.into_any_element()
}

fn tick_box(slug: &str, mark: TickMark, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bg = match mark {
		TickMark::Empty => tokens.surface.hover,
		TickMark::Mixed => tokens.surface.selected,
		TickMark::Checked => tokens.keys.main.rest,
	};
	let inner = match mark {
		TickMark::Empty => None,
		TickMark::Mixed => Some(div().w(px(8.)).h(px(2.)).bg(tokens.text.one).into_any_element()),
		TickMark::Checked => Some(Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.on_main).into_any_element()),
	};
	let toggled = match mark {
		TickMark::Empty => gpui_kit::Toggled::False,
		TickMark::Mixed => gpui_kit::Toggled::Mixed,
		TickMark::Checked => gpui_kit::Toggled::True,
	};
	Key::new(ctl(PAGE, slug), KeyKind::Flat)
		.role(gpui_kit::Role::CheckBox)
		.aria_label("Select")
		.aria_toggled(toggled)
		.size(px(24.))
		.justify_center()
		.child(div().size(px(16.)).rounded(tokens.radius.key).border_1().border_color(tokens.surface.border).bg(bg).flex().items_center().justify_center().children(inner))
		.on_click(move |_, window, cx| on_click(window, cx))
		.into_any_element()
}
