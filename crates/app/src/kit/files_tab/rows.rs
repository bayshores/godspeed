//! Grouped file sections and individual file rows (with tick box, type badge, status/coverage
//! meter or problem-list link, speech-tool install line, and More menu) for the Space Files tab.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::today_note::day_label;

use super::model::{
	EntryRow, FileConfirm, FileRowState, RowPick, ShownGroup, can_build_facts, can_remove, can_retry, file_browser_name, file_state, file_type, is_new_folder_file, kind_title, studied_fill,
};
use crate::frame::{Frame, go_to};
use crate::kit::fold::{self, FoldSpec};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::marks::step_blocks;
use crate::kit::meters::meter;
use crate::kit::pixel;
use crate::kit::pixel_icon::PixelGlyph;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::files::FilesPage;
use crate::records::files::{FileCoverage, FileOrigin, FileWork, SpaceFile, SpaceFilesData};

pub(crate) const PAGE: &str = "files";

/// Shared rendering context passed to group and row helpers.
#[derive(Clone, Copy)]
pub(crate) struct RowContext<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) page: &'a Entity<FilesPage>,
	pub(crate) now_ms: i64,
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
	collapsed: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (boxes, disabled) = {
		let state = ctx.page.read(cx);
		(state.boxes_shown(), state.busy)
	};
	let body = if collapsed {
		v_flex().w_full().into_any_element()
	} else {
		let items: Vec<AnyElement> = group
			.items
			.iter()
			.map(|item| {
				let rows: Vec<AnyElement> = item
					.rows
					.iter()
					.map(|entry| {
						let pick = ctx.page.read(cx).pick_state(&entry.file.id);
						let meta = RowMeta { coverage: record.coverage.get(&entry.file.id).copied(), work: record.work.get(&entry.file.id), pick, boxes, disabled };
						file_row(ctx, entry, meta, window, cx)
					})
					.collect();
				if let Some(label) = &item.label {
					// An entry's name and day stand in a column beside its files (`files-sections.tsx`).
					let tokens = &cx.look().tokens;
					let date_el = item.date.as_ref().map(|d| Words::new(day_label(d), Role::Count, tokens.text.two).named(PAGE, &format!("item-date-{}", item.key)));
					h_flex()
						.w_full()
						.items_start()
						.gap(px(12.))
						.py(px(5.))
						.child(v_flex().w(px(110.)).flex_none().pt(px(6.)).child(Words::new(label.clone(), Role::Ui, tokens.text.one).medium().named(PAGE, &format!("item-{}", item.key)).cut()).children(date_el))
						.child(v_flex().flex_1().min_w_0().children(rows))
						.into_any_element()
				} else {
					v_flex().w_full().children(rows).into_any_element()
				}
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
		let check = boxes.then(|| {
			let box_bg = if picked { tokens.spaces[ctx.color_index % tokens.spaces.len()].fill } else { tokens.surface.track };
			let mark = picked.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(tokens.text.on_space));
			div().size(px(16.)).flex_none().rounded(tokens.radius.block).bg(box_bg).flex().items_center().justify_center().children(mark)
		});
		let ext_text = file_type(&file.name);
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
			.child(Words::new(if ext_text.is_empty() { "FILE".to_owned() } else { ext_text }, Role::Count, badge_fg).upright().named(PAGE, &format!("ext-{}", file.id)));
		let tex_el = entry.has_tex_source.then(|| Words::new(".tex", Role::Small, tokens.text.three).named(PAGE, &format!("tex-{}", file.id)));
		let new_el = is_new_folder_file(file, ctx.now_ms).then(|| {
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
					.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("name-{}", file.id)).cut()))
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

fn row_menu_item(id: String, icon: IconName, label: impl Into<SharedString>, danger: bool, on_pick: impl Fn(&mut Window, &mut App) + 'static) -> MenuItem {
	MenuItem { id: id.into(), lead: MenuLead::Icon(icon), label: label.into(), hint: None, tip: None, danger, on_pick: Rc::new(on_pick) }
}

fn row_more_menu(page: &Entity<FilesPage>, file: &SpaceFile, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::icon(PAGE, &format!("more-{}", file.id), PixelGlyph::More, "More", cx).when(disabled, |el| el.opacity(0.4));
	let other = if file.kind == FileKind::Study { FileKind::Info } else { FileKind::Study };
	let mut items = Vec::new();
	if can_build_facts(file) {
		let (p, id) = (page.clone(), file.id.clone());
		items.push(row_menu_item(format!("build-{}", file.id), IconName::Check, "Build facts", false, move |_, cx| p.update(cx, |p, cx| p.build_facts(id.clone(), cx))));
	}
	{
		let (p, f) = (page.clone(), file.clone());
		items.push(row_menu_item(format!("move-{}", file.id), IconName::ArrowRight, format!("Move to {}", kind_title(other)), false, move |window, cx| {
			p.update(cx, |p, cx| p.set_kind(f.clone(), other, window, cx));
		}));
	}
	if can_retry(file) {
		let (p, id) = (page.clone(), file.id.clone());
		items.push(row_menu_item(format!("retry-{}", file.id), IconName::Undo2, "Retry", false, move |_, cx| p.update(cx, |p, cx| p.retry_file(id.clone(), cx))));
	}
	{
		let (p, name) = (page.clone(), file.name.to_string());
		items.push(row_menu_item(format!("copy-name-{}", file.id), IconName::Copy, "Copy file name", false, move |_, cx| {
			let frame = p.read(cx).frame.clone();
			crate::pages::files_state::copy_with_notice(&frame, name.clone(), "Copied file name", cx);
		}));
	}
	{
		let (p, f) = (page.clone(), file.clone());
		items.push(row_menu_item(format!("copy-path-{}", file.id), IconName::Copy, "Copy path", false, move |_, cx| p.update(cx, |p, cx| p.copy_file_path(&f, cx))));
	}
	{
		let (p, rel) = (page.clone(), if file.origin == FileOrigin::Linked { file.path.to_string() } else { file.name.to_string() });
		items.push(row_menu_item(format!("mention-{}", file.id), IconName::MessageCircle, "Mention in chat", false, move |_, cx| {
			let frame = p.read(cx).frame.clone();
			crate::pages::files_state::mention_in_chat(&frame, &rel, cx);
		}));
	}
	{
		let (p, id) = (page.clone(), file.id.clone());
		items.push(row_menu_item(format!("show-{}", file.id), IconName::FolderOpen, format!("Show in {}", file_browser_name()), false, move |_, cx| {
			p.update(cx, |p, cx| p.reveal_space_file(&id, cx));
		}));
	}
	if can_remove(file) {
		let (p, f) = (page.clone(), file.clone());
		items.push(row_menu_item(format!("remove-{}", file.id), IconName::Trash, "Remove", true, move |window, cx| {
			p.update(cx, |p, cx| p.ask_confirm(FileConfirm::Remove(f.clone()), window, cx));
		}));
	}
	menu::menu(SharedString::from(format!("file-row:{}", file.id)), trigger, Anchor::TopRight, items, window, cx)
}
