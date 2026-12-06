//! Grouped file sections and individual file rows (with tick box, type badge, status/coverage
//! meter or problem-list link, speech-tool install line, and More menu) for the Space Files tab.

use std::collections::HashSet;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::spaces::today_note::day_label;

use super::model::{EntryRow, FileRowState, RowPick, ShownGroup, ShownItem, file_state, pick_of, studied_fill};
use super::row_menu::row_more_menu;
use crate::frame::{Frame, go_to};
use crate::kit::fold::{self, FoldSpec};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{check_box, step_blocks};
use crate::kit::meters::meter;
use crate::kit::pixel;
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::Place;
use crate::pages::files::FilesPage;
use crate::records::files::{FileCoverage, FileTopicLink, FileWork, SpaceFile, SpaceFilesData};

pub(crate) const PAGE: &str = "files";

/// Exact layout heights used for viewport culling on large file lists.
const FILE_ROW_HEIGHT: f32 = 44.0;
const INSTALL_EXTRA_HEIGHT: f32 = 38.0;
const LABELED_ITEM_PAD: f32 = 10.0;
/// Group card top padding (20) + fold head min height (40) + fold gap (6).
pub(crate) const GROUP_HEAD_HEIGHT: f32 = 66.0;
pub(crate) const GROUP_CARD_GAP: f32 = 12.0;
const GROUP_FOOT_HEIGHT: f32 = 24.0;
const GROUP_COLLAPSED_HEIGHT: f32 = 84.0;

/// Visibility window in scroll-content coordinates used to cull off-screen rows into spacers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CullWindow {
	pub(crate) vis_top: f32,
	pub(crate) vis_bot: f32,
}

impl CullWindow {
	fn intersects(self, top: f32, height: f32) -> bool {
		top + height >= self.vis_top && top <= self.vis_bot
	}
}

#[derive(Debug, PartialEq)]
enum CullEntry {
	Spacer(f32),
	Keep(usize),
}

fn file_row_height(file: &SpaceFile) -> f32 {
	if file.status == FileStatus::NeedsWhisper { FILE_ROW_HEIGHT + INSTALL_EXTRA_HEIGHT } else { FILE_ROW_HEIGHT }
}

pub(crate) fn item_height(item: &ShownItem) -> f32 {
	let rows_h: f32 = item.rows.iter().map(|r| file_row_height(&r.file)).sum();
	if item.label.is_some() { rows_h + LABELED_ITEM_PAD } else { rows_h }
}

/// Estimated y origin where `group_cards` begin inside `scroll:files`, shared between viewport
/// culling and jump-to-file scrolling so both agree when `New files` or `Recent changes` sit above.
pub(crate) fn groups_top_y(has_head: bool, has_error: bool, new_shown: Option<(usize, bool)>, stacked_recent: Option<(usize, bool)>) -> f32 {
	let mut y = 24.0;
	if has_head {
		y += 96.0 + 24.0;
	}
	if has_error {
		y += 24.0 + 24.0;
	}
	if let Some((count, collapsed)) = new_shown {
		y += if collapsed { GROUP_COLLAPSED_HEIGHT } else { 120.0 + count as f32 * FILE_ROW_HEIGHT } + 24.0;
	}
	if let Some((count, collapsed)) = stacked_recent {
		y += if collapsed { GROUP_COLLAPSED_HEIGHT } else { 96.0 + count as f32 * 30.0 } + GROUP_CARD_GAP;
	}
	y
}

/// Estimated total height of one `file_group_card` (open or collapsed) for running scroll offsets.
pub(crate) fn group_card_height(group: &ShownGroup, collapsed: bool) -> f32 {
	if collapsed {
		GROUP_COLLAPSED_HEIGHT
	} else {
		GROUP_HEAD_HEIGHT + group.items.iter().map(item_height).sum::<f32>() + GROUP_FOOT_HEIGHT
	}
}

/// Coalesces off-screen items (where `!keep_open[i]`) into contiguous spacer heights while keeping
/// every item intersecting `[vis_top, vis_bot]` or marked `keep_open`.
fn cull_runs(heights: &[f32], keep_open: &[bool], start_y: f32, window: CullWindow) -> Vec<CullEntry> {
	let mut out = Vec::new();
	let mut y = start_y;
	let mut skipped = 0.0f32;
	for (i, &h) in heights.iter().enumerate() {
		if window.intersects(y, h) || keep_open.get(i).copied().unwrap_or(false) {
			if skipped > 0.0 {
				out.push(CullEntry::Spacer(skipped));
				skipped = 0.0;
			}
			out.push(CullEntry::Keep(i));
		} else {
			skipped += h;
		}
		y += h;
	}
	if skipped > 0.0 {
		out.push(CullEntry::Spacer(skipped));
	}
	out
}

fn row_menu_shown(buf: &mut String, file_id: &str, cx: &App) -> bool {
	buf.clear();
	buf.push_str("file-row:");
	buf.push_str(file_id);
	popup::is_shown(buf, cx)
}

/// Shared rendering context passed to group and row helpers.
#[derive(Clone, Copy)]
pub(crate) struct RowContext<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) page: &'a Entity<FilesPage>,
	pub(crate) new_ids: &'a HashSet<SharedString>,
	pub(crate) color_index: usize,
	/// Optional prefix for element IDs when a file row renders outside the main group list (e.g. `"new-"`).
	pub(crate) id_prefix: &'a str,
	/// File currently pulsed with an arrival highlight after jumping from Recent changes or Graph.
	pub(crate) highlighted: Option<&'a SharedString>,
	/// Inline topic chips fit at medium and wider rooms; narrow rooms keep them in the inspector.
	pub(crate) show_topics: bool,
}

/// Per-row status and selection state bundled for `file_row`.
#[derive(Clone, Copy)]
pub(crate) struct RowMeta<'a> {
	pub(crate) coverage: Option<FileCoverage>,
	pub(crate) work: Option<&'a FileWork>,
	pub(crate) top_topic: Option<&'a FileTopicLink>,
	pub(crate) pick: RowPick,
	pub(crate) boxes: bool,
	pub(crate) disabled: bool,
}

fn row_meta<'a>(record: &'a SpaceFilesData, picked: &[SharedString], (boxes, disabled): (bool, bool), file_id: &SharedString) -> RowMeta<'a> {
	RowMeta {
		coverage: record.coverage.get(file_id).copied(),
		work: record.work.get(file_id),
		top_topic: record.file_topics.get(file_id).and_then(|v| v.first()),
		pick: pick_of(picked, file_id),
		boxes,
		disabled,
	}
}

fn render_culled_group(
	ctx: RowContext<'_>,
	group: &ShownGroup,
	record: &SpaceFilesData,
	(picked, boxes, disabled): (&[SharedString], bool, bool),
	(cull_win, body_top): (CullWindow, f32),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let mut menu_buf = String::with_capacity(32);
	let item_heights: Vec<f32> = group.items.iter().map(item_height).collect();
	let mut item_tops = Vec::with_capacity(group.items.len());
	let mut keep_open = Vec::with_capacity(group.items.len());
	let mut y = body_top;
	for (item, &h) in group.items.iter().zip(&item_heights) {
		item_tops.push(y);
		let visible = cull_win.intersects(y, h);
		let open_menu = !visible && item.rows.iter().any(|r| row_menu_shown(&mut menu_buf, &r.file.id, cx));
		keep_open.push(open_menu);
		y += h;
	}
	let plan = cull_runs(&item_heights, &keep_open, body_top, cull_win);
	let mut items = Vec::with_capacity(plan.len());
	for entry in plan {
		match entry {
			CullEntry::Spacer(h) => items.push(div().w_full().h(px(h)).flex_none().into_any_element()),
			CullEntry::Keep(idx) => {
				let item = &group.items[idx];
				let item_top = item_tops[idx];
				let rows: Vec<AnyElement> = if item.label.is_none() && item.rows.len() > 1 {
					let row_heights: Vec<f32> = item.rows.iter().map(|r| file_row_height(&r.file)).collect();
					let mut row_open = Vec::with_capacity(item.rows.len());
					let mut ry = item_top;
					for (r, &rh) in item.rows.iter().zip(&row_heights) {
						row_open.push(!cull_win.intersects(ry, rh) && row_menu_shown(&mut menu_buf, &r.file.id, cx));
						ry += rh;
					}
					cull_runs(&row_heights, &row_open, item_top, cull_win)
						.into_iter()
						.map(|e| match e {
							CullEntry::Spacer(h) => div().w_full().h(px(h)).flex_none().into_any_element(),
							CullEntry::Keep(ri) => {
								let r = &item.rows[ri];
								file_row(ctx, r, row_meta(record, picked, (boxes, disabled), &r.file.id), window, cx)
							}
						})
						.collect()
				} else {
					item.rows.iter().map(|r| file_row(ctx, r, row_meta(record, picked, (boxes, disabled), &r.file.id), window, cx)).collect()
				};
				items.push(render_shown_item(item, rows, cx));
			}
		}
	}
	v_flex().w_full().children(items).into_any_element()
}

/// One collapsible group of files in the Files tab's Groups view.
pub(crate) fn file_group_card(
	ctx: RowContext<'_>,
	group: &ShownGroup,
	record: &SpaceFilesData,
	(collapsed, cull): (bool, Option<(CullWindow, f32)>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (boxes, disabled, picked) = {
		let state = ctx.page.read(cx);
		(state.boxes_shown(), state.busy, state.picked.clone())
	};
	let body = if collapsed {
		v_flex().w_full().into_any_element()
	} else if let Some(cull_pair) = cull {
		render_culled_group(ctx, group, record, (&picked, boxes, disabled), cull_pair, window, cx)
	} else {
		let items: Vec<AnyElement> = group
			.items
			.iter()
			.map(|item| {
				let rows: Vec<AnyElement> = item.rows.iter().map(|e| file_row(ctx, e, row_meta(record, &picked, (boxes, disabled), &e.file.id), window, cx)).collect();
				render_shown_item(item, rows, cx)
			})
			.collect();
		v_flex().w_full().children(items).into_any_element()
	};
	let p_toggle = ctx.page.clone();
	let group_key = group.key.clone();
	let count_label = format!("{} {}", group.count, if group.count == 1 { "file" } else { "files" });
	let fold_el = fold::fold(
		FoldSpec {
			page: PAGE,
			thing: format!("group-{}", group.key).into(),
			motion_key: format!("files:group:{}", group.key).into(),
			title: group.label.clone(),
			count: Some(count_label.into()),
			open: !collapsed,
			card: true,
		},
		body,
		move |_, _, cx| p_toggle.update(cx, |p, cx| p.toggle_group(group_key.clone(), cx)),
		window,
		cx,
	);
	sheet(Some(ctx.color_index), cx).id(reg(&format!("files:group:{}", group.key))).flex().flex_col().w_full().px(px(24.)).pt(px(20.)).pb(px(24.)).child(fold_el).test_support().into_any_element()
}

fn render_shown_item(item: &ShownItem, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
	if let Some(label) = &item.label {
		// An entry's name and day stand in a column beside its files.
		let tokens = &cx.look().tokens;
		let label_pt = if item.date.is_some() { px(6.) } else { px(11.) };
		let date_el = item.date.as_ref().map(|d| Words::new(day_label(d), Role::Count, tokens.text.two).named(PAGE, &format!("item-date-{}", item.key)));
		h_flex()
			.w_full()
			.items_start()
			.gap(px(12.))
			.py(px(5.))
			.child(v_flex().w(px(110.)).flex_none().pt(label_pt).child(Words::new(label.clone(), Role::Ui, tokens.text.one).medium().named(PAGE, &format!("item-{}", item.key)).cut().tip_place(TipPlace::AboveWithin)).children(date_el))
			.child(v_flex().flex_1().min_w_0().children(rows))
			.into_any_element()
	} else {
		v_flex().w_full().children(rows).into_any_element()
	}
}

/// Shared notched pixel extension tile (`PDF`, `MD`, etc.) used in file rows and the Folders inspector.
pub(super) fn ext_badge(ext: impl Into<SharedString>, is_study: bool, id_suffix: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (badge_bg, badge_fg) = if is_study { (tokens.text.one, tokens.surface.page) } else { (tokens.surface.well, tokens.text.two) };
	div()
		.relative()
		.h(px(32.))
		.w(px(48.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(pixel::notched_backdrop(badge_bg, None))
		.child(Words::new(ext, Role::Count, badge_fg).upright().named(PAGE, id_suffix))
		.into_any_element()
}

/// One file row: optional tick box, extension badge, file name + `.tex` + `New` chip, Study/Info
/// tag, optional top matched Graph topic chip, status/coverage/problem-blocks slot, and More menu.
pub(crate) fn file_row(ctx: RowContext<'_>, entry: &EntryRow, meta: RowMeta<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let RowMeta { coverage, work, top_topic, pick, boxes, disabled } = meta;
	let file = &entry.file;
	let pfx = ctx.id_prefix;
	let state = file_state(file, coverage);
	let picked = pick == RowPick::Picked;
	let held = pick == RowPick::Held;
	let is_highlighted = ctx.highlighted.is_some_and(|h| h == &file.id);
	let flash_alpha = {
		let mv = cx.look().moves.done.check;
		window.with_element_namespace(gpui_kit::ElementId::Name(format!("file-flash:{pfx}{}", file.id).into()), |window| {
			motion::to("bg", if is_highlighted { 1.0f32 } else { 0.0f32 }, mv, Travel::Tone, window, cx).clamp(0.0, 1.0)
		})
	};
	let main_btn = {
		let tokens = &cx.look().tokens;
		let check = boxes.then(|| check_box(picked, (tokens.spaces[ctx.color_index % tokens.spaces.len()].fill, tokens.surface.track, tokens.text.on_space), cx));
		let badge = ext_badge(entry.ext.clone(), file.kind == FileKind::Study, &format!("{pfx}ext-{}", file.id), cx);
		let tex_el = entry.has_tex_source.then(|| Words::new(".tex", Role::Small, tokens.text.three).named(PAGE, &format!("{pfx}tex-{}", file.id)));
		let new_el = (pfx.is_empty() && !ctx.new_ids.is_empty() && ctx.new_ids.contains(&file.id)).then(|| {
			div()
				.h(tokens.size.chip)
				.px(px(6.))
				.flex()
				.items_center()
				.rounded(tokens.radius.block)
				.bg(tokens.surface.highlight)
				.child(Words::new("New", Role::Small, tokens.text.one).named(PAGE, &format!("{pfx}new-{}", file.id)))
		});
		let kind_label = if file.kind == FileKind::Study { "Study" } else { "Info" };
		let p_pick = ctx.page.clone();
		let pick_id = file.id.clone();
		let spot = tokens.spaces[ctx.color_index % tokens.spaces.len()].spot;
		Key::new(ctl(PAGE, &format!("{pfx}pick-{}", file.id)), KeyKind::Flat)
			.row_accent(spot)
			.flex_1()
			.min_w_0()
			.py(px(6.))
			.px(px(8.))
			.gap(px(12.))
			.corner(tokens.radius.row)
			.selected(picked)
			.when(held, |el| el.opacity(0.55))
			.children(check)
			.child(badge)
			.child(
				h_flex()
					.flex_1()
					.min_w_0()
					.gap(px(8.))
					.items_center()
					.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("{pfx}name-{}", file.id)).cut().tip_place(TipPlace::AboveWithin)))
					.children(tex_el)
					.children(new_el),
			)
			.child(div().w(px(40.)).flex_none().child(Words::new(kind_label, Role::Ui, tokens.text.two).upright().named(PAGE, &format!("{pfx}kind-{}", file.id))))
			.on_click(move |_, _, cx| p_pick.update(cx, |p, cx| p.toggle_file_pick(pick_id.clone(), held, cx)))
	};

	let topic_slot = ctx.show_topics.then(|| {
		let chip = top_topic.map(|topic| {
			let tokens = &cx.look().tokens;
			let p_topic = ctx.page.clone();
			let tid = topic.topic_id.clone();
			Key::new(ctl(PAGE, &format!("{pfx}topic-{}", file.id)), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.max_w(px(164.))
				.px(px(10.))
				.flex_none()
				.tip(format!("Open {} on Graph", topic.topic_name))
				.child(div().min_w_0().child(Words::new(topic.topic_name.clone(), Role::Ui, tokens.text.one).upright().named(PAGE, &format!("{pfx}topic-name-{}", file.id)).cut()))
				.on_click(move |_, _, cx| p_topic.update(cx, |p, cx| p.open_topic_on_graph(tid.clone(), cx)))
		});
		h_flex().w(px(164.)).flex_none().items_center().justify_start().children(chip)
	});

	let status_el = row_state_slot(ctx, file, &state, work, disabled, window, cx);
	let menu_el = row_more_menu(ctx.page, file, pfx, disabled, window, cx);
	let install_el = install_hint_row(ctx.page, file, pfx, &state, cx);
	let highlight_bg = cx.look().tokens.surface.highlight.opacity(flash_alpha * 0.55);
	let row_radius = cx.look().tokens.radius.row;
	v_flex()
		.w_full()
		.rounded(row_radius)
		.when(flash_alpha > 0.01, |el| el.bg(highlight_bg))
		.child(h_flex().w_full().min_w_0().items_center().gap(px(8.)).child(main_btn).children(topic_slot).child(status_el).child(menu_el))
		.children(install_el)
		.into_any_element()
}

fn install_hint_row(page: &Entity<FilesPage>, file: &SpaceFile, pfx: &str, state: &FileRowState, cx: &App) -> Option<AnyElement> {
	let FileRowState::Failed { install: Some(cmd), .. } = state else { return None };
	let tokens = &cx.look().tokens;
	let p_copy = page.clone();
	let cmd_str = (*cmd).to_owned();
	Some(
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.gap(px(8.))
			.pl(px(58.))
			.pb(px(6.))
			.child(Words::new("To turn recordings into text, run this in Terminal, then click Retry.", Role::Ui, tokens.text.two).named(PAGE, &format!("{pfx}inst-{}", file.id)).wraps())
			.child(
				keys::plain(PAGE, &format!("{pfx}copy-inst-{}", file.id), *cmd, cx).h(px(26.)).on_click(move |_, _, cx| {
					let frame = p_copy.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, cmd_str.clone(), "Copied install command", cx);
				}),
			)
			.into_any_element(),
	)
}

fn row_state_slot(ctx: RowContext<'_>, file: &SpaceFile, state: &FileRowState, work: Option<&FileWork>, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let pfx = ctx.id_prefix;
	let needs_learner = matches!(state, FileRowState::Failed { .. } | FileRowState::Building | FileRowState::Waiting(_));
	if let Some(work) = work
		&& !needs_learner
	{
		let text_two = cx.look().tokens.text.two;
		let label = format!("{} of {} problems done", work.problems.done, work.problems.total);
		// The problems as blocks in the width of the facts' bar, then the words (`Blocks`).
		let blocks = div().w(px(80.)).flex_none().child(step_blocks(work.problems.done, work.problems.total, cx));
		let words = Words::new(label, Role::Ui, text_two).upright().named(PAGE, &format!("{pfx}status-{}", file.id));
		if let Some(lesson_id) = &work.lesson_id {
			return Key::new(ctl(PAGE, &format!("{pfx}work-{}", file.id)), KeyKind::Flat)
				.w(px(236.))
				.h(px(28.))
				.gap(px(8.))
				.child(blocks)
				.child(words)
				.on_click(go_to(ctx.frame, Place::SavedLesson(lesson_id.clone()), window))
				.into_any_element();
		}
		return h_flex().w(px(236.)).flex_none().items_center().gap(px(8.)).child(blocks).child(words).into_any_element();
	}
	match state {
		FileRowState::Coverage { facts: 0, .. } => h_flex()
			.w(px(236.))
			.flex_none()
			.items_center()
			.justify_end()
			.child(Words::new("No facts yet", Role::Ui, cx.look().tokens.text.three).named(PAGE, &format!("{pfx}status-{}", file.id)))
			.into_any_element(),
		FileRowState::Coverage { facts, in_lessons } => {
			let fill = studied_fill(*facts, *in_lessons);
			let ink = cx.look().tokens.text.one;
			let bar = div().w(px(80.)).flex_none().child(meter(&format!("{pfx}file-cov-{}", file.id), &[(1.0, ink)], fill, None, window, cx));
			let label = format!("{in_lessons} of {facts} facts studied");
			let text_two = cx.look().tokens.text.two;
			h_flex()
				.w(px(236.))
				.flex_none()
				.items_center()
				.gap(px(8.))
				.child(bar)
				.child(Words::new(label, Role::Ui, text_two).upright().named(PAGE, &format!("{pfx}status-{}", file.id)))
				.into_any_element()
		}
		FileRowState::Building => h_flex()
			.w(px(236.))
			.flex_none()
			.items_center()
			.justify_end()
			.child(Words::new("Building facts", Role::Ui, cx.look().tokens.text.two).named(PAGE, &format!("{pfx}status-{}", file.id)))
			.into_any_element(),
		FileRowState::Waiting(label) | FileRowState::Transcript(label) => h_flex()
			.w(px(236.))
			.flex_none()
			.items_center()
			.justify_end()
			.child(Words::new(*label, Role::Ui, cx.look().tokens.text.three).named(PAGE, &format!("{pfx}status-{}", file.id)))
			.into_any_element(),
		FileRowState::Failed { label, .. } => {
			let p_retry = ctx.page.clone();
			let fid = file.id.clone();
			let mut retry = keys::plain(PAGE, &format!("{pfx}retry-{}", file.id), "Retry", cx).h(cx.look().tokens.size.bar_key);
			if !disabled {
				retry = retry.on_click(move |_, _, cx| p_retry.update(cx, |p, cx| p.retry_file(fid.clone(), cx)));
			}
			let wrong = cx.look().tokens.status.wrong;
			h_flex()
				.w(px(236.))
				.flex_none()
				.items_center()
				.justify_end()
				.gap(px(8.))
				.child(Words::new(*label, Role::Ui, wrong).named(PAGE, &format!("{pfx}status-{}", file.id)))
				.child(retry)
				.into_any_element()
		}
		FileRowState::None => div().w(px(236.)).flex_none().into_any_element(),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn cull_runs_preserves_total_height_covers_every_row_and_keeps_open_menus() {
		let heights: Vec<f32> = (0..100).map(|i| if i % 10 == 0 { 82.0 } else { 54.0 }).collect();
		let total: f32 = heights.iter().sum();
		let none_open = vec![false; heights.len()];
		let mut seen = vec![false; heights.len()];

		let mut scroll_y = 0.0f32;
		while scroll_y <= total + 200.0 {
			let win = CullWindow { vis_top: (scroll_y - 360.0).max(0.0), vis_bot: scroll_y + 900.0 + 360.0 };
			let plan = cull_runs(&heights, &none_open, 144.0, win);
			let mut rebuilt = 0.0f32;
			let mut prev_spacer = false;
			for entry in plan {
				match entry {
					CullEntry::Spacer(h) => {
						assert!(!prev_spacer, "adjacent spacers must coalesce");
						assert!(h > 0.0);
						rebuilt += h;
						prev_spacer = true;
					}
					CullEntry::Keep(idx) => {
						seen[idx] = true;
						rebuilt += heights[idx];
						prev_spacer = false;
					}
				}
			}
			assert!((rebuilt - total).abs() < 0.01, "scroll {scroll_y}: expected {total}, got {rebuilt}");
			scroll_y += 400.0;
		}
		assert!(seen.iter().all(|&hit| hit), "every item must be rendered during a full scroll");

		// An offscreen row with an open menu stays mounted between two spacers at exact height.
		let mut keep_open = vec![false; heights.len()];
		keep_open[80] = true;
		let plan = cull_runs(&heights, &keep_open, 0.0, CullWindow { vis_top: 0.0, vis_bot: 300.0 });
		assert!(plan.contains(&CullEntry::Keep(80)), "open-menu row must remain mounted");
		let rebuilt: f32 = plan
			.iter()
			.map(|e| match *e {
				CullEntry::Spacer(h) => h,
				CullEntry::Keep(i) => heights[i],
			})
			.sum();
		assert!((rebuilt - total).abs() < 0.01);
	}
}
