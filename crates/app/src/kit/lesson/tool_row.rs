//! Inline collapsible glass tool rows rendered right where tools ran in chat.
//! Collapsed: full-width subtle top-lit glass row (`tokens.glass.card`, 1 quad, 40 pt min height),
//! still 14 pt Lucide icon, 15 pt `Role::Ui` label (shimmering while running, static when paused
//! for approval or settled, `tokens.error_ink` on error), and a rotating right chevron.
//! Unfolded: expands smoothly straight down in place via `glide_open_held` (zero layout/quad cost
//! while collapsed) into recessed dark glass wells (`tokens.glass.well`, 10 px radius) with
//! pre-formatted bounded input/output and a 40 pt Copy key for commands.

use gpui_kit::assets::IconName;
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, ElementId, Entity, Hsla, SharedString, Task, TestSupportExt as _, Window, div, px};
use gs_core::session::tool_activity::{ToolCategory, format_group_summary};

use super::wait::SWEEP;
use crate::kit::fold::chevron_degrees;
use crate::kit::glass;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::motion::glide::glide_open_held;
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_homework::OpenPart;
use crate::reading::COPIED_FOR;
use crate::records::lesson_items::{ToolCallItem, ToolGroupRecord};

struct CopyConfirm {
	copied: bool,
	_reset: Task<()>,
}

fn category_icon(category: ToolCategory) -> IconName {
	match category {
		ToolCategory::Search => IconName::Search,
		ToolCategory::File => IconName::FileText,
		ToolCategory::Command => IconName::Code,
		ToolCategory::Edit => IconName::Pencil,
		ToolCategory::Web => IconName::Globe,
		ToolCategory::Space => IconName::Route,
		ToolCategory::Note => IconName::BookOpen,
		ToolCategory::Agent | ToolCategory::Other => IconName::Cpu,
	}
}

/// Renders one collapsible `Block::ToolGroup` row at index `at` in the reading column.
pub(crate) fn tool_group_row(
	page: &Entity<LessonPage>,
	group: &ToolGroupRecord,
	at: usize,
	paused_for_approval: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let open = page.read(cx).homework.open_parts.contains(&OpenPart::Tools(group.first_call_id.clone()));

	let any_running = group.items.iter().any(|item| item.running);
	let any_error = group.items.iter().any(|item| item.is_error);
	let active_category = group.items.iter().rev().find(|item| item.running).or_else(|| group.items.first()).map_or(ToolCategory::Other, |item| item.category);
	let summary_inputs: Vec<(&str, &str, bool, ToolCategory)> = group
		.items
		.iter()
		.map(|item| (item.running_label.as_ref(), item.settled_label.as_ref(), item.running, item.category))
		.collect();
	let summary = format_group_summary(&summary_inputs, paused_for_approval);
	let degrees = chevron_degrees(&format!("tool-group:{}", group.first_call_id), open, window, cx);

	let (card_glass, text_one, text_two, text_three, error_ink) = {
		let t = &cx.look().tokens;
		(t.glass.card, t.text.one, t.text.two, t.text.three, t.error_ink())
	};
	let label_ink = if !any_running && any_error { error_ink } else { text_two };
	let icon_ink = if !any_running && any_error { error_ink } else { text_two };

	let icon_el = div()
		.w(px(16.))
		.h(px(16.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(Icon::new(category_icon(active_category)).size(px(14.)).text_color(icon_ink));

	let name = summary.clone();
	let label_el: AnyElement = if any_running && !paused_for_approval && !cx.reduce_motion() {
		in_role(Role::Ui, text_two, cx)
			.id(ElementId::Name(format!("txt:lesson:tool-group-{at}").into()))
			.role(gpui_kit::Role::Label)
			.aria_value(name.clone())
			.w_full()
			.min_w_0()
			.child(ShimmerText::new(summary).duration(SWEEP).highlight_color(text_one))
			.test_support()
			.into_any_element()
	} else {
		Words::new(summary, Role::Ui, label_ink).named("lesson", &format!("tool-group-{at}")).cut().into_any_element()
	};

	let chevron = div()
		.w(px(16.))
		.h(px(16.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(degrees).color(text_three));

	let toggle_page = page.clone();
	let toggle_id = group.first_call_id.clone();
	let header = Key::new(ctl("lesson", &format!("tool-group-{at}")), KeyKind::Row)
		.list_row()
		.w_full()
		.min_h(px(40.))
		.px(px(14.))
		.py(px(8.))
		.gap(px(10.))
		.items_center()
		// Words that shimmer give the row no name of their own.
		.aria_label(name)
		.aria_expanded(open)
		.child(icon_el)
		.child(div().flex_1().min_w_0().child(label_el))
		.child(chevron)
		.on_click(move |_, _, cx| toggle_page.update(cx, |page, cx| page.toggle_tool_row(toggle_id.clone(), cx)));

	let body_key = format!("tool-group-body:{}", group.first_call_id);
	let drawer = glide_open_held(
		&body_key,
		open.then(|| group.items.clone()),
		move |items, window, cx| tool_group_body(&items, at, window, cx),
		window,
		cx,
	);

	v_flex()
		.id(reg(&format!("lesson:tool-group-{at}")))
		.relative()
		.w_full()
		.child(glass::backdrop(card_glass))
		.child(header)
		.child(drawer)
		.test_support()
		.into_any_element()
}

fn tool_group_body(items: &[ToolCallItem], at: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let mut content = v_flex().w_full().px(px(14.)).pb(px(12.)).pt(px(2.)).gap(px(10.));
	if items.len() == 1 {
		// Single tool unfolded: never repeat the header label ("Say it once").
		content = content.child(tool_detail_well(&items[0], at, 0, true, window, cx));
	} else {
		for (idx, item) in items.iter().enumerate() {
			content = content.child(burst_item_row(item, at, idx, window, cx));
		}
	}
	content.into_any_element()
}

fn burst_item_row(item: &ToolCallItem, at: usize, idx: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let (text_one, text_two, error_ink) = {
		let t = &cx.look().tokens;
		(t.text.one, t.text.two, t.error_ink())
	};
	let label = if item.running { &item.running_label } else { &item.settled_label };
	let ink = if !item.running && item.is_error { error_ink } else { text_one };
	let icon_ink = if !item.running && item.is_error { error_ink } else { text_two };
	let head = h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(10.))
		.child(div().w(px(16.)).h(px(16.)).flex_none().flex().items_center().justify_center().child(Icon::new(category_icon(item.category)).size(px(14.)).text_color(icon_ink)))
		.child(div().flex_1().min_w_0().child(Words::new(label.clone(), Role::Ui, ink).named("lesson", &format!("tool-item-{at}-{idx}")).wraps()));
	let has_detail = item.input_preview.is_some() || item.output_preview.is_some();
	v_flex()
		.w_full()
		.gap(px(6.))
		.child(head)
		.children(has_detail.then(|| tool_detail_well(item, at, idx, false, window, cx)))
		.into_any_element()
}

fn tool_detail_well(item: &ToolCallItem, at: usize, idx: usize, show_empty_fallback: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (well_glass, text_one, text_two, text_three, error_ink) = {
		let t = &cx.look().tokens;
		(Glass { radius: px(10.), ..t.glass.well }, t.text.one, t.text.two, t.text.three, t.error_ink())
	};
	let mut well = v_flex()
		.relative()
		.w_full()
		.px(px(12.))
		.py(px(10.))
		.gap(px(8.))
		.child(glass::backdrop(well_glass));

	if let Some(input) = &item.input_preview {
		let role = if item.input_is_code { Role::Code } else { Role::Ui };
		let words = Words::new(input.clone(), role, text_one).named("lesson", &format!("tool-in-{at}-{idx}")).wraps().selectable();
		if let Some(copy_raw) = &item.copy_text {
			let copy_btn = copy_command_key(&item.call_id, at, idx, copy_raw.clone(), window, cx);
			let row = h_flex().w_full().min_w_0().gap(px(8.));
			let row = if input.contains('\n') { row.items_start() } else { row.items_center() };
			well = well.child(row.child(div().flex_1().min_w_0().child(words)).child(copy_btn));
		} else {
			well = well.child(div().w_full().min_w_0().child(words));
		}
	}

	if let Some(output) = &item.output_preview {
		let out_ink: Hsla = if item.is_error { error_ink } else { text_two };
		well = well.child(div().w_full().min_w_0().child(Words::new(output.clone(), Role::Code, out_ink).named("lesson", &format!("tool-out-{at}-{idx}")).wraps().selectable()));
		if item.output_trimmed {
			well = well.child(Words::new("Trimmed", Role::Ui, text_three).named("lesson", &format!("tool-trim-{at}-{idx}")));
		}
	}

	if show_empty_fallback && item.input_preview.is_none() && item.output_preview.is_none() {
		let fallback = if item.running { "Running…" } else { "No extra details" };
		well = well.child(Words::new(fallback, Role::Ui, text_three).named("lesson", &format!("tool-empty-{at}-{idx}")));
	}

	well.into_any_element()
}

fn copy_command_key(call_id: &SharedString, at: usize, idx: usize, raw: SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = window.use_keyed_state(ElementId::Name(format!("tool-copy:{call_id}").into()), cx, |_, _| CopyConfirm { copied: false, _reset: Task::ready(()) });
	let copied = state.read(cx).copied;
	let (glyph, ink, tip) = {
		let t = &cx.look().tokens;
		if copied {
			(PixelGlyph::Check, t.status.right, "Copied")
		} else {
			(PixelGlyph::Copy, t.text.two, "Copy command")
		}
	};
	let label = if copied { tip.to_owned() } else { format!("{tip}: {raw}") };
	let click_state = state.clone();
	Key::new(ctl("lesson", &format!("tool-copy-{at}-{idx}")), KeyKind::Tile)
		.h(cx.look().tokens.size.key)
		.w(cx.look().tokens.size.key)
		.flex_none()
		.justify_center()
		.tip(tip)
		.aria_label(label)
		.child(PixelIcon::new(glyph).color(ink))
		.on_click(move |_, _, cx| {
			cx.write_to_clipboard(ClipboardItem::new_string(raw.to_string()));
			click_state.update(cx, |this, cx| {
				this.copied = true;
				this._reset = cx.spawn(async move |this, cx| {
					cx.background_executor().timer(COPIED_FOR).await;
					let _ = this.update(cx, |this, cx| {
						this.copied = false;
						cx.notify();
					});
				});
				cx.notify();
			});
		})
		.into_any_element()
}
