//! Grouped file sections and individual file rows (with tick box, type badge, status/coverage
//! meter or problem-list link, speech-tool install line, and More menu) for the Space Files tab.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::spaces::today_note::day_label;

use super::model::{
	EntryRow, FileConfirm, FileRowState, RowPick, ShownGroup, ShownItem, can_build_facts, can_remove, can_retry, file_browser_name, file_state, kind_title, pick_of, studied_fill,
};
use crate::kit::marks::check_box;
use crate::frame::{Frame, go_to};
use crate::kit::fold::{self, FoldSpec};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::marks::step_blocks;
use crate::kit::meters::meter;
use crate::kit::pixel;
use crate::kit::pixel_icon::PixelGlyph;
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::files::FilesPage;
use crate::records::files::{FileCoverage, FileOrigin, FileWork, SpaceFile, SpaceFilesData};

pub(crate) const PAGE: &str = "files";

/// Exact layout heights used for viewport culling on large file lists.
const FILE_ROW_HEIGHT: f32 = 44.0;
const INSTALL_EXTRA_HEIGHT: f32 = 38.0;
const LABELED_ITEM_PAD: f32 = 10.0;
/// Group card top padding (20) + fold head min height (40) + fold gap (6).
pub(crate) const GROUP_HEAD_HEIGHT: f32 = 66.0;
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

fn item_height(item: &ShownItem) -> f32 {
	let rows_h: f32 = item.rows.iter().map(|r| file_row_height(&r.file)).sum();
	if item.label.is_some() { rows_h + LABELED_ITEM_PAD } else { rows_h }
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
}

/// Per-row status and selection state bundled for `file_row`.
#[derive(Clone, Copy)]
pub(crate) struct RowMeta<'a> {
	pub(crate) coverage: Option<FileCoverage>,
	pub(crate) work: Option<&'a FileWork>,
	pub(crate) pick: RowPick,
	pub(crate) boxes: bool,
	pub(crate) disabled: bool,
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
	} else if let Some((cull_win, body_top)) = cull {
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
							let keep = !cull_win.intersects(ry, rh) && row_menu_shown(&mut menu_buf, &r.file.id, cx);
							row_open.push(keep);
							ry += rh;
						}
						cull_runs(&row_heights, &row_open, item_top, cull_win)
							.into_iter()
							.map(|e| match e {
								CullEntry::Spacer(h) => div().w_full().h(px(h)).flex_none().into_any_element(),
								CullEntry::Keep(ri) => {
									let r = &item.rows[ri];
									let meta = RowMeta { coverage: record.coverage.get(&r.file.id).copied(), work: record.work.get(&r.file.id), pick: pick_of(&picked, &r.file.id), boxes, disabled };
									file_row(ctx, r, meta, window, cx)
								}
							})
							.collect()
					} else {
						item.rows
							.iter()
							.map(|r| {
								let meta = RowMeta { coverage: record.coverage.get(&r.file.id).copied(), work: record.work.get(&r.file.id), pick: pick_of(&picked, &r.file.id), boxes, disabled };
								file_row(ctx, r, meta, window, cx)
							})
							.collect()
					};
					items.push(render_shown_item(item, rows, cx));
				}
			}
		}
		v_flex().w_full().children(items).into_any_element()
	} else {
		let items: Vec<AnyElement> = group
			.items
			.iter()
			.map(|item| {
				let rows: Vec<AnyElement> = item
					.rows
					.iter()
					.map(|entry| {
						let meta = RowMeta { coverage: record.coverage.get(&entry.file.id).copied(), work: record.work.get(&entry.file.id), pick: pick_of(&picked, &entry.file.id), boxes, disabled };
						file_row(ctx, entry, meta, window, cx)
					})
					.collect();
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
		let date_el = item.date.as_ref().map(|d| Words::new(day_label(d), Role::Count, tokens.text.two).named(PAGE, &format!("item-date-{}", item.key)));
		h_flex()
			.w_full()
			.items_start()
			.gap(px(12.))
			.py(px(5.))
			.child(v_flex().w(px(110.)).flex_none().pt(px(6.)).child(Words::new(label.clone(), Role::Ui, tokens.text.one).medium().named(PAGE, &format!("item-{}", item.key)).cut().tip_place(TipPlace::AboveWithin)).children(date_el))
			.child(v_flex().flex_1().min_w_0().children(rows))
			.into_any_element()
	} else {
		v_flex().w_full().children(rows).into_any_element()
	}
}

/// One file row: optional tick box, extension badge, file name + `.tex` + `New` chip, Study/Info
/// tag, status/coverage/problem-blocks slot, and More menu.
pub(crate) fn file_row(ctx: RowContext<'_>, entry: &EntryRow, meta: RowMeta<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let RowMeta { coverage, work, pick, boxes, disabled } = meta;
	let file = &entry.file;
	let state = file_state(file, coverage);
	let picked = pick == RowPick::Picked;
	let held = pick == RowPick::Held;
	let main_btn = {
		let tokens = &cx.look().tokens;
		let check = boxes.then(|| check_box(picked, (tokens.spaces[ctx.color_index % tokens.spaces.len()].fill, tokens.surface.track, tokens.text.on_space), cx));
		// Study material, which makes the facts, is the dark tile.
		let (badge_bg, badge_fg) = if file.kind == FileKind::Study { (tokens.text.one, tokens.surface.page) } else { (tokens.surface.well, tokens.text.two) };
		let badge = div()
			.relative()
			.h(px(32.))
			.w(px(48.))
			.flex_none()
			.flex()
			.items_center()
			.justify_center()
			.child(pixel::notched_backdrop(badge_bg, None))
			.child(Words::new(entry.ext.clone(), Role::Count, badge_fg).upright().named(PAGE, &format!("ext-{}", file.id)));
		let tex_el = entry.has_tex_source.then(|| Words::new(".tex", Role::Small, tokens.text.three).named(PAGE, &format!("tex-{}", file.id)));
		let new_el = (!ctx.new_ids.is_empty() && ctx.new_ids.contains(&file.id)).then(|| {
			div()
				.h(tokens.size.chip)
				.px(px(6.))
				.flex()
				.items_center()
				.rounded(tokens.radius.block)
				.bg(tokens.surface.highlight)
				.child(Words::new("New", Role::Small, tokens.text.one).named(PAGE, &format!("new-{}", file.id)))
		});
		let kind_label = if file.kind == FileKind::Study { "Study" } else { "Info" };
		let p_pick = ctx.page.clone();
		let pick_id = file.id.clone();
		let spot = tokens.spaces[ctx.color_index % tokens.spaces.len()].spot;
		Key::new(ctl(PAGE, &format!("pick-{}", file.id)), KeyKind::Flat)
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
					.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("name-{}", file.id)).cut().tip_place(TipPlace::AboveWithin)))
					.children(tex_el)
					.children(new_el),
			)
			.child(div().w(px(40.)).flex_none().child(Words::new(kind_label, Role::Ui, tokens.text.two).upright().named(PAGE, &format!("kind-{}", file.id))))
			.on_click(move |_, _, cx| p_pick.update(cx, |p, cx| p.toggle_file_pick(pick_id.clone(), held, cx)))
	};

	let status_el = row_state_slot(ctx, file, &state, work, disabled, window, cx);
	let menu_el = row_more_menu(ctx.page, file, disabled, window, cx);
	let install_el = match &state {
		FileRowState::Failed { install: Some(cmd), .. } => {
			let tokens = &cx.look().tokens;
			let p_copy = ctx.page.clone();
			let cmd_str = (*cmd).to_owned();
			Some(
				h_flex()
					.w_full()
					.flex_wrap()
					.items_center()
					.gap(px(8.))
					.pl(px(58.))
					.pb(px(6.))
					.child(Words::new("To turn recordings into text, run this in Terminal, then click Retry.", Role::Ui, tokens.text.two).named(PAGE, &format!("inst-{}", file.id)).wraps())
					.child(
						keys::plain(PAGE, &format!("copy-inst-{}", file.id), *cmd, cx).h(px(26.)).on_click(move |_, _, cx| {
							let frame = p_copy.read(cx).frame.clone();
							crate::pages::files_state::copy_with_notice(&frame, cmd_str.clone(), "Copied install command", cx);
						}),
					),
			)
		}
		_ => None,
	};
	v_flex()
		.w_full()
		.child(h_flex().w_full().min_w_0().items_center().gap(px(8.)).child(main_btn).child(status_el).child(menu_el))
		.children(install_el)
		.into_any_element()
}

fn row_state_slot(ctx: RowContext<'_>, file: &SpaceFile, state: &FileRowState, work: Option<&FileWork>, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let needs_learner = matches!(state, FileRowState::Failed { .. } | FileRowState::Building | FileRowState::Waiting(_));
	if let Some(work) = work
		&& !needs_learner
	{
		let text_two = cx.look().tokens.text.two;
		let label = format!("{} of {} problems done", work.problems.done, work.problems.total);
		// The problems as blocks in the width of the facts' bar, then the words (`Blocks`).
		let blocks = div().w(px(80.)).flex_none().child(step_blocks(work.problems.done, work.problems.total, cx));
		let words = Words::new(label, Role::Ui, text_two).upright().named(PAGE, &format!("status-{}", file.id));
		if let Some(lesson_id) = &work.lesson_id {
			return Key::new(ctl(PAGE, &format!("work-{}", file.id)), KeyKind::Flat)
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
		FileRowState::Coverage { facts: 0, .. } => Words::new("No facts yet", Role::Ui, cx.look().tokens.text.three).named(PAGE, &format!("status-{}", file.id)).into_any_element(),
		FileRowState::Coverage { facts, in_lessons } => {
			let fill = studied_fill(*facts, *in_lessons);
			let ink = cx.look().tokens.text.one;
			let bar = div().w(px(80.)).flex_none().child(meter(&format!("file-cov-{}", file.id), &[(1.0, ink)], fill, None, window, cx));
			let label = format!("{in_lessons} of {facts} facts studied");
			let text_two = cx.look().tokens.text.two;
			// Inside the row's key, so upright, in a slot as wide in every row (`SLOT`).
			h_flex()
				.w(px(236.))
				.flex_none()
				.items_center()
				.gap(px(8.))
				.child(bar)
				.child(Words::new(label, Role::Ui, text_two).upright().named(PAGE, &format!("status-{}", file.id)))
				.into_any_element()
		}
		FileRowState::Building => Words::new("Building facts", Role::Ui, cx.look().tokens.text.two).named(PAGE, &format!("status-{}", file.id)).into_any_element(),
		FileRowState::Waiting(label) | FileRowState::Transcript(label) => Words::new(*label, Role::Ui, cx.look().tokens.text.three).named(PAGE, &format!("status-{}", file.id)).into_any_element(),
		FileRowState::Failed { label, .. } => {
			let p_retry = ctx.page.clone();
			let fid = file.id.clone();
			let mut retry = keys::plain(PAGE, &format!("retry-{}", file.id), "Retry", cx).h(px(26.));
			if !disabled {
				retry = retry.on_click(move |_, _, cx| p_retry.update(cx, |p, cx| p.retry_file(fid.clone(), cx)));
			}
			let wrong = cx.look().tokens.status.wrong;
			h_flex()
				.flex_none()
				.items_center()
				.gap(px(8.))
				.child(Words::new(*label, Role::Ui, wrong).named(PAGE, &format!("status-{}", file.id)))
				.child(retry)
				.into_any_element()
		}
		FileRowState::None => div().flex_none().into_any_element(),
	}
}

fn row_menu_item(id: String, label: impl Into<SharedString>, danger: bool, on_pick: impl Fn(&mut Window, &mut App) + 'static) -> MenuItem {
	MenuItem { id: id.into(), square: None, label: label.into(), end: None, danger, on_pick: Rc::new(on_pick) }
}

fn row_more_menu(page: &Entity<FilesPage>, file: &SpaceFile, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::icon(PAGE, &format!("more-{}", file.id), PixelGlyph::More, "More", cx).when(disabled, |el| el.opacity(0.4));
	let other = if file.kind == FileKind::Study { FileKind::Info } else { FileKind::Study };
	let show_build = can_build_facts(file);
	let show_retry = can_retry(file);
	let show_remove = can_remove(file);
	let page = page.clone();
	let file_id = file.id.clone();
	let file_name = file.name.clone();
	let mention_rel = if file.origin == FileOrigin::Linked { file.path.clone() } else { file.name.clone() };
	menu::menu_lazy(
		SharedString::from(format!("file-row:{}", file.id)),
		trigger,
		Anchor::TopRight,
		move || {
			let mut items = Vec::with_capacity(8);
			if show_build {
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("build-{file_id}"), "Build facts", false, move |_, cx| p.update(cx, |p, cx| p.build_facts(id.clone(), cx))));
			}
			{
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("move-{file_id}"), format!("Move to {}", kind_title(other)), false, move |window, cx| {
					if let Some(f) = p.read(cx).file_by_id(&id) {
						p.update(cx, |p, cx| p.set_kind(f, other, window, cx));
					}
				}));
			}
			if show_retry {
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("retry-{file_id}"), "Retry", false, move |_, cx| p.update(cx, |p, cx| p.retry_file(id.clone(), cx))));
			}
			{
				let (p, name) = (page.clone(), file_name.to_string());
				items.push(row_menu_item(format!("copy-name-{file_id}"), "Copy file name", false, move |_, cx| {
					let frame = p.read(cx).frame.clone();
					crate::pages::files_state::copy_with_notice(&frame, name.clone(), "Copied file name", cx);
				}));
			}
			{
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("copy-path-{file_id}"), "Copy path", false, move |_, cx| {
					if let Some(f) = p.read(cx).file_by_id(&id) {
						p.update(cx, |p, cx| p.copy_file_path(&f, cx));
					}
				}));
			}
			{
				let (p, rel) = (page.clone(), mention_rel.to_string());
				items.push(row_menu_item(format!("mention-{file_id}"), "Mention in chat", false, move |_, cx| {
					let frame = p.read(cx).frame.clone();
					crate::pages::files_state::mention_in_chat(&frame, &rel, cx);
				}));
			}
			{
				let (p, id) = (page.clone(), file_id.clone());
				items.push(row_menu_item(format!("show-{file_id}"), format!("Show in {}", file_browser_name()), false, move |_, cx| {
					p.update(cx, |p, cx| p.reveal_space_file(&id, cx));
				}));
			}
			if show_remove {
				let (p, id) = (page, file_id.clone());
				items.push(row_menu_item(format!("remove-{file_id}"), "Remove", true, move |window, cx| {
					if let Some(f) = p.read(cx).file_by_id(&id) {
						p.update(cx, |p, cx| p.ask_confirm(FileConfirm::Remove(f), window, cx));
					}
				}));
			}
			items
		},
		window,
		cx,
	)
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
