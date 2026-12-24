//! Headless Mac layout, rendering, and interaction checks for native Mermaid diagrams (`merman` +
//! `resvg`) inside `TeacherText`: inline flowchart & sequence diagrams across all four widths,
//! click-to-enlarge focus dialog with Esc close, error fallback with raw source toggle & Retry,
//! and incomplete streaming fence placeholder.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, Keystroke, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, views};
use crate::headless;
use crate::kit::pan_zoom::view_id;
use crate::pages::Place;
use crate::reading::TeacherText;
use crate::records::lesson_items::RecordItem;

pub(super) const DIAGRAM_PASSAGE: &str = concat!(
	"Let's trace how Bayes' rule updates our belief step by step.\n\n",
	"```mermaid\n",
	"flowchart LR\n",
	"  Prior[\"Prior P(A)\"] --> Update[\"Bayes' Rule\"]\n",
	"  Like[\"Likelihood P(B|A)\"] --> Update\n",
	"  Update --> Post[\"Posterior P(A|B)\"]\n",
	"```\n\n",
	"And in a two-step medical screening check, the sequence of events flows like this:\n\n",
	"```mermaid\n",
	"sequenceDiagram\n",
	"  participant Patient\n",
	"  participant Lab\n",
	"  Patient->>Lab: Submit screening sample\n",
	"  Lab-->>Patient: Positive result (+)\n",
	"  Note over Patient,Lab: Apply base rate before concluding\n",
	"```"
);

const BROKEN_PASSAGE: &str = concat!(
	"Here is a diagram with invalid syntax so we can inspect the fallback card:\n\n",
	"```mermaid\n",
	"notADiagramType\n",
	"  A -/-> ???\n",
	"```"
);

#[test]
pub(super) fn mermaid_diagrams_enlarge_and_error_fallback_pass_at_all_four_widths() {
	check_inline_diagrams_and_enlarge();
	check_error_fallback_and_source_toggle();
	check_streaming_incomplete_fence();
	check_quoted_fence_draws_once_closed();
}

pub(super) fn open_lesson_with_passage(width: f32, passage: &str) -> (HeadlessAppContext, AnyWindowHandle, gpui_kit::Entity<crate::frame::Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	show_passage(&mut cx, window, &frame, passage);
	(cx, window, frame)
}

/// The open lesson with the teacher's `passage` as its one item, its diagrams drawn.
pub(super) fn show_passage(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<crate::frame::Frame>, passage: &str) {
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let mut record = lesson_fixture::arrival_record();
	record.items = vec![RecordItem::Teacher(SharedString::from(passage.to_owned()))];
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(cx, window);
	// Second settle ensures TextView's async markdown parse + MermaidDiagram plugin render land.
	cx.background_executor.advance_clock(Duration::from_millis(200));
	cx.run_until_parked();
	settle(cx, window);
}

pub(super) fn find_by_prefix(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> Vec<ElementId> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.filter_map(|el| match el.path().last() {
				Some(id @ ElementId::Name(name)) if name.starts_with(prefix) => Some(id.clone()),
				_ => None,
			})
			.collect()
	})
	.unwrap()
}

fn check_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, region);
	assert!(!part.is_empty(), "{label}: region {region} not drawn");
	let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

fn check_inline_diagrams_and_enlarge() {
	for (width, class) in WIDTHS {
		let (mut cx, window, _frame) = open_lesson_with_passage(width, DIAGRAM_PASSAGE);
		let diagrams = find_by_prefix(&mut cx, window, "reg:reading:mermaid-");
		assert_eq!(diagrams.len(), 2, "expected flowchart + sequence diagrams at {width}, got {diagrams:?}");

		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "diagram lesson breaches at {width}:\n{}", breaches.join("\n"));

		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "diagram lesson asks frames at rest ({width})");

		if width == 1500. {
			for (idx, id) in diagrams.iter().enumerate() {
				let viewport = cx.update_window(window, |_, window, _| window.find(crate::kit::reg("scroll:lesson:column")).bounds()).unwrap();
				let mut bounds = cx.update_window(window, |_, window, _| window.find(id.clone()).bounds()).unwrap();
				if bounds.intersect(&viewport).size.height < px(40.) {
					let dy = f32::from(viewport.center().y - bounds.center().y);
					cx.update_window(window, |_, window, cx| {
						window.scroll(crate::kit::reg("scroll:lesson:column"), gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy))), cx);
						window.render_frame(cx);
						window.render_frame(cx);
					})
					.unwrap();
					bounds = cx.update_window(window, |_, window, _| window.find(id.clone()).bounds()).unwrap();
				}
				let pic = headless::picture(&mut cx, window, &format!("diagrams-lesson-1500-{idx}"));
				assert!(headless::ink_in(&pic, bounds.intersect(&viewport)) > 200, "diagram {id:?} painted no visible ink");
			}
		}
	}

	// The enlarged diagram covers the lesson, survives a RecordChanged reload, and Esc closes it.
	let (mut cx, window, frame) = open_lesson_with_passage(1500., DIAGRAM_PASSAGE);
	let expand_keys = find_by_prefix(&mut cx, window, "ctl:reading:mermaid-expand-");
	assert_eq!(expand_keys.len(), 2, "expected two Enlarge controls");
	click_in_sight(&mut cx, window, expand_keys[0].clone());
	settle(&mut cx, window);
	cx.run_until_parked();
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).lesson().read(cx).has_open_modal()), "enlarged diagram must report as open lesson modal");
	check_overlay(&mut cx, window, "reg:focus:mermaid-focus", "Enlarged Mermaid diagram dialog");

	// Simulating a RecordChanged reload must not dismiss the enlarged diagram modal.
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let mut reloaded = lesson_fixture::arrival_record();
	reloaded.items = vec![RecordItem::Teacher(SharedString::from(DIAGRAM_PASSAGE))];
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(reloaded, false, cx)));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(view_id("mermaid-focus")).is_some()).unwrap(), "reload must not dismiss enlarged diagram");

	let pic = headless::picture(&mut cx, window, "diagrams-enlarged-1500");
	let focus_bounds = cx.update_window(window, |_, window, _| window.find(view_id("mermaid-focus")).bounds()).unwrap();
	assert!(headless::ink_in(&pic, focus_bounds) > 300, "enlarged diagram painted no visible ink");
	// It covers the lesson area, wider than the 1080 point pop-up it used to sit in.
	assert!(focus_bounds.size.width > px(1100.), "the enlarged diagram is {:?} wide, not the lesson's width", focus_bounds.size.width);

	let esc = Keystroke::parse("escape").unwrap();
	cx.update_window(window, |_, window, cx| window.dispatch_keystroke(esc, cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(view_id("mermaid-focus")).is_none()).unwrap(), "Esc did not close Mermaid focus dialog");

	// Clicking the diagram figure itself also opens the focus view, and Close closes it.
	let open_keys = find_by_prefix(&mut cx, window, "ctl:reading:mermaid-open-");
	assert_eq!(open_keys.len(), 2, "expected two clickable diagram figures");
	click_in_sight(&mut cx, window, open_keys[1].clone());
	settle(&mut cx, window);
	cx.run_until_parked();
	settle(&mut cx, window);
	check_overlay(&mut cx, window, "reg:focus:mermaid-focus", "Click-to-enlarge sequence diagram dialog");
	click_and_settle(&mut cx, window, ElementId::Name("ctl:mermaid-focus:close".into()));
	assert!(cx.update_window(window, |_, window, _| window.try_find(view_id("mermaid-focus")).is_none()).unwrap(), "Close did not close the Mermaid focus view");
}

fn check_error_fallback_and_source_toggle() {
	for (width, class) in [(720., crate::look::compose::Width::Narrow), (1500., crate::look::compose::Width::Wide)] {
		let (mut cx, window, _frame) = open_lesson_with_passage(width, BROKEN_PASSAGE);
		let cards = find_by_prefix(&mut cx, window, "reg:reading:mermaid-error-");
		assert_eq!(cards.len(), 1, "expected 1 Mermaid error fallback card at {width}");

		let toggle_keys = find_by_prefix(&mut cx, window, "ctl:reading:mermaid-src-");
		assert_eq!(toggle_keys.len(), 1);
		assert!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-raw-").is_empty(), "raw source should start collapsed");

		click_in_sight(&mut cx, window, toggle_keys[0].clone());
		settle(&mut cx, window);
		assert_eq!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-raw-").len(), 1, "raw source did not expand");

		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "mermaid error fallback breaches at {width}:\n{}", breaches.join("\n"));

		if width == 1500. {
			headless::save_picture(&mut cx, window, "diagrams-error-1500");
		}

		let retry_keys = find_by_prefix(&mut cx, window, "ctl:reading:mermaid-retry-");
		assert_eq!(retry_keys.len(), 1);
		click_in_sight(&mut cx, window, retry_keys[0].clone());
		settle(&mut cx, window);
		cx.run_until_parked();
		settle(&mut cx, window);
		assert_eq!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-error-").len(), 1, "Retry should keep error card for invalid syntax");
	}
}

/// A lesson whose one passage is `text`, still being written.
fn open_streaming(text: &str) -> (HeadlessAppContext, AnyWindowHandle, Entity<TeacherText>) {
	let (mut cx, window, frame) = open_in(size(px(1100.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let passage = cx.update(|cx| {
		page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).clear();
			let text = page.new_streaming_passage(text, cx);
			std::rc::Rc::make_mut(&mut page.blocks).push(crate::pages::lesson::Block::Passage { label: None, text: text.clone() });
			cx.notify();
			text
		})
	});
	settle(&mut cx, window);
	cx.background_executor.advance_clock(Duration::from_millis(200));
	cx.run_until_parked();
	settle(&mut cx, window);
	(cx, window, passage)
}

/// A diagram in a quote draws when its fence closes, not when the whole reply is done.
fn check_quoted_fence_draws_once_closed() {
	let (mut cx, window, _passage) = open_streaming("> [!IMPORTANT]\n> ```mermaid\n> graph TD\n> A-->B\n> ```\n\nMore words");
	assert!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-loading-").is_empty(), "a closed fence in a quote still shows its placeholder");
	assert_eq!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-").len(), 1, "a closed fence in a quote draws its diagram");
}

fn check_streaming_incomplete_fence() {
	let (mut cx, window, passage) = open_streaming("Streaming a chart:\n\n```mermaid\nflowchart LR\n  A --> B");
	assert_eq!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-loading-").len(), 1, "unclosed streaming mermaid fence should show placeholder");
	assert!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-error-").is_empty(), "streaming fence must not flash an error");

	// Once streaming finishes, even an unclosed fence renders instead of staying stuck as a placeholder.
	cx.update(|cx| passage.update(cx, TeacherText::finish));
	settle(&mut cx, window);
	cx.run_until_parked();
	settle(&mut cx, window);
	assert!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-loading-").is_empty(), "finished unclosed fence must not stay stuck loading");
	assert_eq!(find_by_prefix(&mut cx, window, "reg:reading:mermaid-").len(), 1, "finished unclosed mermaid fence should render");
}
