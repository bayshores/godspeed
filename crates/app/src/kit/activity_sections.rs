//! Activity's lower sections (`Running in the background`, `Recent`, `Graph costs`), styled as
//! `v0.6.83` `.lh-popup` tile rows (`tokens.bar.*`) with `.lh-inner-title` section heads and
//! DotGothic16 timestamps and counts.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{Key, KeyKind};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::derive::activity::{
	ActivityBlob, ActivityProcess, GraphCostData, RecentRow, ago_label, blob_label, display_unpriced_runs, fmt_tokens, format_elapsed, plan_line, run_key, run_name,
};
use crate::derive::follow::safe_page;
use crate::frame::{Frame, go_to};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::Place;
use crate::pages::activity::ActivityPanelModel;

pub(super) fn section_head(title: impl Into<SharedString>, thing: &str, cx: &App) -> Words {
	Words::new(title, Role::Section, cx.look().tokens.bar.ink).named("activity", thing)
}

pub(super) fn bar_plain_key(thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("activity", thing), KeyKind::Bar)
		.fill(tokens.bar.hover)
		.border_1()
		.border_color(tokens.bar.edge)
		.h(tokens.size.small_key)
		.px(px(10.))
		.child(Words::new(words, Role::Key, tokens.bar.ink).named("activity", thing))
}

pub(super) fn bar_main_key(thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("activity", thing), KeyKind::Bar)
		.fill(tokens.bar.ink)
		.h(tokens.size.small_key)
		.px(px(12.))
		.child(Words::new(words, Role::Key, tokens.bar.fill).named("activity", thing))
}

pub(super) fn jobs_section(frame: &Entity<Frame>, teacher: &SharedString, live: &ActivityPanelModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if live.feed.failed.is_empty() && live.feed.blobs.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let failed: Vec<AnyElement> = live
		.feed
		.failed
		.iter()
		.enumerate()
		.map(|(i, f)| {
			v_flex()
				.w_full()
				.px(px(12.))
				.py(px(8.))
				.gap(px(2.))
				.rounded(tokens.radius.row)
				.bg(bar.card)
				.child(div().w_full().min_w_0().flex().child(Words::new(f.title.clone(), Role::Ui, bar.ink).named("activity", &format!("failed-{i}")).cut()))
				.child(Words::new(format!("Failed: {}", f.error), Role::Small, bar.wrong).named("activity", &format!("failed-err-{i}")).wraps())
				.into_any_element()
		})
		.collect();
	let blobs: Vec<AnyElement> = live.feed.blobs.iter().map(|blob| job_row(frame, teacher, live, blob, window, cx)).collect();
	Some(
		v_flex()
			.id(reg("activity:jobs"))
			.w_full()
			.gap(px(8.))
			.child(section_head("Running in the background", "jobs-head", cx))
			.child(v_flex().w_full().gap(px(4.)).children(failed).children(blobs))
			.test_support()
			.into_any_element(),
	)
}

fn job_row(frame: &Entity<Frame>, teacher: &SharedString, live: &ActivityPanelModel, blob: &ActivityBlob, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let label = blob_label(blob.process, blob.job_kind.as_deref(), teacher);
	let elapsed = format_elapsed(live.now_ms - blob.started_at);
	let open = live.open_blob.as_ref() == Some(&blob.id);
	let rkey = run_key(&blob.id, blob.started_at);
	let pending = live.abort_pending.contains(&rkey);
	let failed = live.abort_failed.contains(&rkey);
	let toggle_frame = frame.clone();
	let toggle_id = blob.id.clone();
	let head_btn = Key::new(ctl("activity", &format!("blob-{}", blob.id)), KeyKind::Bar)
		.flex_1()
		.min_w_0()
		.min_h(px(40.))
		.px(px(4.))
		.py(px(4.))
		.child(
			v_flex()
				.w_full()
				.min_w_0()
				.gap(px(2.))
				.child(div().w_full().min_w_0().flex().child(Words::new(blob.title.clone(), Role::Ui, bar.ink).named("activity", &format!("blob-title-{}", blob.id)).cut()))
				.child(
					h_flex()
						.w_full()
						.min_w_0()
						.gap(px(6.))
						.items_baseline()
						.child(Words::new(label, Role::Small, bar.muted).named("activity", &format!("label-{}", blob.id)).cut())
						.child(Words::new(elapsed, Role::Count, bar.muted).named("activity", &format!("elapsed-{}", blob.id))),
				),
		)
		.on_click(move |_, _, cx| toggle_frame.update(cx, |f, cx| f.toggle_activity_blob(toggle_id.clone(), cx)));
	let stop_btn = (blob.process != ActivityProcess::Request).then(|| {
		let f = frame.clone();
		let (process, id, chat_id, started) = (blob.process, blob.id.clone(), blob.chat_id.clone(), blob.started_at);
		let mut key = bar_plain_key(&format!("abort-{}", blob.id), "Stop", cx);
		if pending {
			key = key.opacity(0.45);
		} else {
			key = key.on_click(move |_, _, cx| f.update(cx, |f, cx| f.abort_activity_blob(process, id.clone(), chat_id.clone(), started, cx)));
		}
		key
	});
	let detail_body = if open {
		let doing = if !blob.activity.is_empty() { Some(blob.activity.clone()) } else { blob.phase.clone() };
		let ctx_line: SharedString = match blob.context {
			Some(c) => format!("{} / {}", fmt_tokens(c.used), fmt_tokens(c.limit)).into(),
			None => "–".into(),
		};
		let open_lesson = (blob.opens_lesson && !blob.chat_id.is_empty()).then(|| {
			Key::new(ctl("activity", &format!("blob-lesson-{}", blob.id)), KeyKind::Bar)
				.h(px(28.))
				.px(px(4.))
				.gap(px(6.))
				.child(Words::new("Open lesson", Role::Ui, bar.ink).named("activity", &format!("blob-open-{}", blob.id)))
				.child(PixelIcon::new(PixelGlyph::Chevron).color(bar.muted))
				.on_click(go_to(frame, Place::SavedLesson(blob.chat_id.clone()), window))
		});
		v_flex()
			.id(reg(&format!("activity:blob-detail-{}", blob.id)))
			.w_full()
			.px(px(6.))
			.pb(px(6.))
			.gap(px(4.))
			.children(doing.map(|d| Words::new(d, Role::Ui, bar.ink).named("activity", &format!("blob-doing-{}", blob.id)).wraps()))
			.child(detail_kv("Context", ctx_line, Role::Count, &format!("blob-ctx-{}", blob.id), cx))
			.children(blob.model.clone().map(|m| detail_kv("Model", m, Role::Ui, &format!("blob-model-{}", blob.id), cx)))
			.children(blob.steps.map(|s| detail_kv("Steps", s.to_string().into(), Role::Count, &format!("blob-steps-{}", blob.id), cx)))
			.children(open_lesson)
			.children(pending.then(|| Words::new("Stopping…", Role::Small, bar.muted).named("activity", &format!("blob-wait-{}", blob.id))))
			.test_support()
			.into_any_element()
	} else {
		v_flex().w_full().into_any_element()
	};
	let abort_err = failed.then(|| {
		div()
			.w_full()
			.px(px(6.))
			.pb(px(4.))
			.child(Words::new("Abort failed. Try again.", Role::Small, bar.wrong).named("activity", &format!("blob-fail-{}", blob.id)))
	});
	let motion_key = format!("activity-blob-{}", blob.id);
	v_flex()
		.w_full()
		.px(px(8.))
		.py(px(4.))
		.rounded(tokens.radius.row)
		.bg(bar.card)
		.child(h_flex().w_full().gap(px(8.)).items_center().child(head_btn).children(stop_btn))
		.children(abort_err)
		.child(glide(&motion_key, detail_body, window, cx))
		.into_any_element()
}

fn detail_kv(name: &str, value: SharedString, role: Role, thing: &str, cx: &App) -> AnyElement {
	let bar = &cx.look().tokens.bar;
	h_flex()
		.w_full()
		.gap(px(8.))
		.justify_between()
		.items_baseline()
		.child(Words::new(name, Role::Small, bar.muted).named("activity", &format!("{thing}-k")))
		.child(div().min_w_0().flex().child(Words::new(value, role, bar.ink).named("activity", thing).cut()))
		.into_any_element()
}

pub(super) fn recent_section(frame: &Entity<Frame>, rows: &[RecentRow], now_ms: i64, cx: &App) -> Option<AnyElement> {
	if rows.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let items: Vec<AnyElement> = rows
		.iter()
		.enumerate()
		.map(|(i, row)| {
			let ago = ago_label(row.at_ms, now_ms);
			let left = h_flex()
				.flex_1()
				.min_w_0()
				.gap(px(6.))
				.items_baseline()
				.child(div().flex_1().min_w_0().flex().child(Words::new(row.label.clone(), Role::Ui, bar.ink).named("activity", &format!("recent-label-{i}")).cut()))
				.children((row.times > 1).then(|| Words::new(format!("{} times", row.times), Role::Small, bar.muted).named("activity", &format!("recent-times-{i}"))))
				.children(row.space.clone().map(|sp| div().max_w(px(96.)).min_w_0().flex().child(Words::new(sp, Role::Small, bar.muted).named("activity", &format!("recent-space-{i}")).cut())));
			let time = Words::new(ago, Role::Count, bar.muted).named("activity", &format!("recent-time-{i}"));
			if safe_page(&row.action.page).is_some() {
				let f = frame.clone();
				let action = row.action.clone();
				let spot = if tokens.is_light { bar.ink } else { tokens.active_spot };
				Key::new(ctl("activity", &format!("recent-{i}")), KeyKind::Bar)
					.fill(bar.card)
					.w_full()
					.min_h(px(36.))
					.px(px(12.))
					.py(px(6.))
					.gap(px(10.))
					.row_accent(spot)
					.child(left)
					.child(time)
					.on_click(move |_, _, cx| f.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
					.into_any_element()
			} else {
				h_flex()
					.w_full()
					.min_h(px(36.))
					.px(px(12.))
					.py(px(6.))
					.gap(px(10.))
					.rounded(tokens.radius.row)
					.bg(bar.card)
					.items_center()
					.child(left)
					.child(time)
					.into_any_element()
			}
		})
		.collect();
	Some(
		v_flex()
			.id(reg("activity:recent"))
			.w_full()
			.gap(px(8.))
			.child(section_head("Recent", "recent-head", cx))
			.child(v_flex().w_full().gap(px(4.)).children(items))
			.test_support()
			.into_any_element(),
	)
}

pub(super) fn costs_section(costs: &GraphCostData, now_ms: i64, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let heading: SharedString = match &costs.space_name {
		Some(sp) => format!("Graph costs, {sp}").into(),
		None => "Graph costs".into(),
	};
	let unpriced = display_unpriced_runs(costs);
	let mut plan = plan_line(costs);
	if unpriced > 0 {
		plan.push_str(&format!(" {unpriced} {} unpriced.", if unpriced == 1 { "run" } else { "runs" }));
	}
	let stages = [
		("Building facts", &costs.extraction, "cost-extract"),
		("Checking facts", &costs.audit, "cost-audit"),
	]
	.into_iter()
	.map(|(label, stage, thing)| {
		h_flex()
			.w_full()
			.px(px(12.))
			.py(px(8.))
			.gap(px(8.))
			.rounded(tokens.radius.row)
			.bg(bar.card)
			.justify_between()
			.items_baseline()
			.child(Words::new(label, Role::Ui, bar.ink).named("activity", &format!("{thing}-k")))
			.child(Words::new(format!("{} in, {} out", fmt_tokens(stage.input_tokens), fmt_tokens(stage.output_tokens)), Role::Count, bar.muted).named("activity", thing))
	});
	let runs = costs.runs.iter().enumerate().map(|(i, run)| {
		let merged = run.merged_nodes.map(|n| Words::new(format!("{n} merged"), Role::Count, bar.muted).named("activity", &format!("cost-merged-{i}")));
		h_flex()
			.w_full()
			.px(px(12.))
			.py(px(8.))
			.gap(px(8.))
			.rounded(tokens.radius.row)
			.bg(bar.card)
			.items_baseline()
			.child(
				h_flex()
					.flex_1()
					.min_w_0()
					.gap(px(6.))
					.items_baseline()
					.child(div().min_w_0().flex_shrink(1.).flex().child(Words::new(run_name(&run.title).to_owned(), Role::Ui, bar.ink).named("activity", &format!("cost-run-{i}")).cut()))
					.children(merged),
			)
			.child(Words::new(ago_label(run.started_at, now_ms), Role::Count, bar.muted).named("activity", &format!("cost-time-{i}")))
	});
	v_flex()
		.id(reg("activity:costs"))
		.w_full()
		.gap(px(8.))
		.child(section_head(heading, "costs-head", cx))
		.child(Words::new(plan, Role::Ui, bar.muted).named("activity", "costs-plan").wraps())
		.child(v_flex().w_full().gap(px(4.)).children(stages).children(runs))
		.test_support()
		.into_any_element()
}
