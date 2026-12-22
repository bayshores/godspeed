//! Chip groups for Graph Topic and Fact panels: linked space files, topic links and fact-to-fact
//! chain links.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, div, px};

use super::reveal::{CHIP_GAP_MS, PanelMotion, step_chip_opacity};
use super::{MoonInks, PAGE, TopicInks, moon_element, topic_mark};
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::graph::GraphModel;
use crate::records::graph::{GraphFactRecord, GraphTopicFile, GraphTopicRecord};

pub(super) fn topic_files_group(
	(topic_id, files): (&SharedString, &[GraphTopicFile]),
	shown: usize,
	(motion, started, offset): (PanelMotion, Option<Moment>, usize),
	model: &GraphModel,
	window: &mut Window,
	cx: &App,
) -> Option<AnyElement> {
	if files.is_empty() {
		return None;
	}
	let label_op = step_chip_opacity(started, motion, offset, CHIP_GAP_MS, window, cx);
	let tokens = &cx.look().tokens;
	let mut row = h_flex()
		.flex_wrap()
		.items_center()
		.gap(px(6.))
		.child(div().opacity(label_op).child(Words::new("Files", Role::Ui, tokens.text.two).named(PAGE, "topic-files-label")));
	for (i, f) in files.iter().take(shown).enumerate() {
		let op = step_chip_opacity(started, motion, offset + 1 + i, CHIP_GAP_MS, window, cx);
		let page = model.page.clone();
		let (tid, fid) = (topic_id.clone(), f.file_id.clone());
		let tip = if f.from_facts {
			format!("Open {}", f.file_name)
		} else {
			format!("Open {} (linked locally, searchable)", f.file_name)
		};
		row = row.child(
			Key::new(ctl(PAGE, &format!("topic-file-chip-{i}")), KeyKind::Tile)
				.h(tokens.size.key)
				.max_w(px(340.))
				.px(px(10.))
				.gap(px(6.))
				.opacity(op)
				.tip(tip)
				.child(PixelIcon::new(PixelGlyph::Pages).size(px(12.)).color(tokens.text.two))
				.child(div().min_w_0().child(Words::new(f.file_name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("topic-file-name-{i}")).cut()))
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.open_linked_file(&tid, fid.clone(), cx))),
		);
	}
	let more = files.len().saturating_sub(shown);
	if more > 0 {
		let op = step_chip_opacity(started, motion, offset + 1 + shown, CHIP_GAP_MS, window, cx);
		let expand_page = model.page.clone();
		row = row.child(
			Key::new(ctl(PAGE, "topic-files-more"), KeyKind::Tile)
				.h(tokens.size.key)
				.px(px(10.))
				.opacity(op)
				.child(Words::new(format!("{more} more"), Role::Ui, tokens.text.two).named(PAGE, "topic-files-more-label"))
				.on_click(move |_, _, cx| expand_page.update(cx, |g, cx| g.expand_links(cx))),
		);
	}
	Some(row.into_any_element())
}

pub(super) fn topic_link_group(
	(label, slug): (&str, &str),
	topics: &[&GraphTopicRecord],
	shown: usize,
	(motion, started, offset): (PanelMotion, Option<Moment>, usize),
	model: &GraphModel,
	window: &mut Window,
	cx: &App,
) -> Option<AnyElement> {
	if topics.is_empty() {
		return None;
	}
	let label_op = step_chip_opacity(started, motion, offset, CHIP_GAP_MS, window, cx);
	let tokens = &cx.look().tokens;
	let mut row = h_flex()
		.flex_wrap()
		.items_center()
		.gap(px(6.))
		.child(div().opacity(label_op).child(Words::new(label.to_owned(), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-label"))));
	let inks = TopicInks::new(cx);
	for (i, t) in topics.iter().take(shown).enumerate() {
		let op = step_chip_opacity(started, motion, offset + 1 + i, CHIP_GAP_MS, window, cx);
		let page = model.page.clone();
		let tid = t.id.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-chip-{i}")), KeyKind::Tile)
				.h(tokens.size.key)
				.px(px(10.))
				.gap(px(6.))
				.opacity(op)
				.child(topic_mark(t, &inks, cx))
				.child(Words::new(t.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("{slug}-chip-name-{i}")))
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_topic(Some(tid.clone()), cx))),
		);
	}
	let more = topics.len().saturating_sub(shown);
	if more > 0 {
		let op = step_chip_opacity(started, motion, offset + 1 + shown, CHIP_GAP_MS, window, cx);
		let expand_page = model.page.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-more")), KeyKind::Tile)
				.h(tokens.size.key)
				.px(px(10.))
				.opacity(op)
				.child(Words::new(format!("{more} more"), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-more-label")))
				.on_click(move |_, _, cx| expand_page.update(cx, |g, cx| g.expand_links(cx))),
		);
	}
	Some(row.into_any_element())
}

pub(super) fn fact_link_group(
	(label, slug): (&str, &str),
	facts: &[&GraphFactRecord],
	shown: usize,
	(motion, started, offset): (PanelMotion, Option<Moment>, usize),
	model: &GraphModel,
	window: &mut Window,
	cx: &App,
) -> Option<AnyElement> {
	if facts.is_empty() {
		return None;
	}
	let label_op = step_chip_opacity(started, motion, offset, CHIP_GAP_MS, window, cx);
	let tokens = &cx.look().tokens;
	let mut row = h_flex()
		.flex_wrap()
		.items_center()
		.gap(px(6.))
		.child(div().opacity(label_op).child(Words::new(label.to_owned(), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-label"))));
	let inks = MoonInks::new(cx);
	for (i, f) in facts.iter().take(shown).enumerate() {
		let op = step_chip_opacity(started, motion, offset + 1 + i, CHIP_GAP_MS, window, cx);
		let page = model.page.clone();
		let fid = f.id.clone();
		let tip = f.name.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-chip-{i}")), KeyKind::Tile)
				.h(tokens.size.key)
				.px(px(10.))
				.gap(px(6.))
				.opacity(op)
				.child(moon_element(f, 14., inks))
				.child(Words::new(f.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("{slug}-chip-name-{i}")))
				.tip(tip)
				.on_click(move |_, _, cx| page.update(cx, |g, cx| g.pick_fact(fid.clone(), cx))),
		);
	}
	let more = facts.len().saturating_sub(shown);
	if more > 0 {
		let op = step_chip_opacity(started, motion, offset + 1 + shown, CHIP_GAP_MS, window, cx);
		let expand_page = model.page.clone();
		row = row.child(
			Key::new(ctl(PAGE, &format!("{slug}-more")), KeyKind::Tile)
				.h(tokens.size.key)
				.px(px(10.))
				.opacity(op)
				.child(Words::new(format!("{more} more"), Role::Ui, tokens.text.two).named(PAGE, &format!("{slug}-more-label")))
				.on_click(move |_, _, cx| expand_page.update(cx, |g, cx| g.expand_links(cx))),
		);
	}
	Some(row.into_any_element())
}
