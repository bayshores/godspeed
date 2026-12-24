//! A list in a dialog, a pop-up, a floating panel or the Follow strip that holds more than it has
//! room for fades where it is cut, so it shows that it goes on: every such list, scrolled.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, ScrollDelta, SharedString, point, px, size};
use gs_base::clock;
use gs_json::json;

use super::chat_find::ink;
use super::reach::press_in_sight;
use super::screens_deadlines::{prepare_deadline_detail, sample_exam_detail};
use super::screens_graph::{populated_graph_fixture, prepare_space_graph};
use super::screens_graph_facts::many_facts;
use super::screens_held_short::fades_into_the_glass_around_it;
use super::screens_settings::prepare_settings;
use super::screens_teacher::{no_gaps_snapshot, rich_activity_snapshot};
use super::{open_in, open_whole_in, resize, settle, views};
use crate::derive::activity::TeacherStep;
use crate::frame::window::MIN_SIZE;
use crate::headless;
use crate::kit::pixel::DITHER_BAND;
use crate::kit::{ctl, reg};
use crate::pages::graph::AskedFrom;
use crate::pages::{Place, SpacePage};
use crate::records::files::parse_space_file;
use crate::view_state::TEXT_SIZES;

fn words(name: &str) -> ElementId {
	ElementId::Name(format!("txt:{name}").into())
}

/// Scrolls `list` down by one band of its fade at a time. What the band at its foot drew before a
/// step stands whole just above the band after it, so the foot must draw it paler. `first` is in
/// the list's first row, which shows how far a step went.
fn fades_at_its_foot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (list, first): (ElementId, ElementId), picture: &str) {
	let band = px(DITHER_BAND);
	let bounds = |cx: &mut HeadlessAppContext, id: &ElementId| cx.update_window(window, |_, window, _| window.find(id.clone()).bounds()).unwrap();
	let view = bounds(cx, &list);
	let foot = Bounds::from_corners(point(view.left(), view.bottom() - band), view.bottom_right());
	let above = Bounds::new(foot.origin - point(px(0.), band), foot.size);
	let (mut faded, mut whole, mut steps) = (0., 0., 0);
	let mut before = headless::picture(cx, window, picture);
	for _ in 0..6 {
		let from = bounds(cx, &first).top();
		cx.update_window(window, |_, window, cx| window.scroll(list.clone(), ScrollDelta::Pixels(point(px(0.), -band)), cx)).unwrap();
		settle(cx, window);
		if (from - bounds(cx, &first).top() - band).abs() > px(0.5) {
			break;
		}
		let after = headless::picture(cx, window, &format!("{picture}-scrolled"));
		faded += ink(&before, foot);
		whole += ink(&after, above);
		steps += 1;
		before = after;
	}
	assert!(steps > 0 && whole > 0., "{list:?} went {steps} steps and drew {whole}, so nothing here shows a cut");
	assert!(faded < whole * 0.85, "{list:?} is cut hard at its foot: it draws {faded} of {whole} there");
}

#[test]
fn the_names_in_the_delete_question_and_the_rows_of_all_facts_fade_where_they_are_cut() {
	let place = Place::Space { id: "spc_prob".into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_whole_in(size(px(1100.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |graph, cx| graph.land_fixture(many_facts(), Vec::new(), cx)));
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("graph", "all-facts"));
	press_in_sight(&mut cx, window, ctl("graph", "fold-group-0"));
	press_in_sight(&mut cx, window, ctl("graph", "pick-group-0"));
	fades_at_its_foot(&mut cx, window, (reg("scroll:graph:all-facts"), ctl("graph", "pick-group-0")), "fades-all-facts");
	let asked = (0..30).map(|n| (format!("f_{n}"), format!("Fact {n:03}"))).collect();
	cx.update(|cx| graph.update(cx, |graph, cx| graph.ask_delete(asked, AskedFrom::AllFacts, cx)));
	settle(&mut cx, window);
	fades_at_its_foot(&mut cx, window, (reg("scroll:graph:delete-names"), words("graph:delete-name-0")), "fades-delete-names");
}

#[test]
fn a_topics_panel_on_the_graph_fades_where_it_is_cut() {
	let place = Place::Space { id: "spc_prob".into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_whole_in(size(px(MIN_SIZE.0), px(MIN_SIZE.1)), |_| views::with_data(clock::now_ms()), place);
	let mut data = populated_graph_fixture();
	for topic in &mut data.topics {
		topic.name = format!("{} {}", topic.name, "and all that follows from it ".repeat(20)).into();
	}
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| {
		graph.update(cx, |graph, cx| {
			graph.set_fixture(Some("spc_prob".into()), data, cx);
			graph.pick_topic(Some("t_bayes".into()), cx);
		});
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	fades_at_its_foot(&mut cx, window, (reg("scroll:graph:topic-pane"), words("graph:topic-name")), "fades-topic");
}

#[test]
fn edit_deadlines_fields_and_its_files_fade_where_they_are_cut() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(MIN_SIZE.0), px(MIN_SIZE.1)), move |_| views::with_data(now), Place::Deadline("dl_mid".into()));
	prepare_deadline_detail(&mut cx, window, &frame);
	let mut detail = sample_exam_detail(now);
	detail.files = (1..=30).map(|n| parse_space_file(&json!({ "id": format!("f_{n}"), "name": format!("Lecture {n}.pdf"), "kind": "study" }))).collect();
	cx.update(|cx| frame.read(cx).deadline_detail().clone().update(cx, |page, cx| page.set_fixture(detail, cx)));
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("head", "edit-deadline"));
	fades_at_its_foot(&mut cx, window, (reg("scroll:deadline-dialog"), words("deadline-dialog:lbl-name")), "fades-deadline");
	// Room for every field, so the wheel turns the files alone.
	resize(&mut cx, window, size(px(1100.), px(1000.)));
	settle(&mut cx, window);
	fades_at_its_foot(&mut cx, window, (reg("scroll:deadline-dialog-files"), ctl("deadline-dialog", "file-f_1")), "fades-deadline-files");
	// The fade is the files' own tile again, not the dialog's glass.
	let files = cx.update_window(window, |_, window, _| window.find(reg("scroll:deadline-dialog-files")).bounds()).unwrap();
	fades_into_the_glass_around_it(&mut cx, window, files);
}

#[test]
fn the_font_list_fades_where_it_is_cut() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(1000.)), |_| views::with_data(clock::now_ms()), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	press_in_sight(&mut cx, window, ctl("settings", "nav-appearance"));
	press_in_sight(&mut cx, window, ctl("settings", "font-trigger"));
	fades_at_its_foot(&mut cx, window, (reg("scroll:settings:font-list"), ctl("settings", "font-opt-0")), "fades-fonts");
}

#[test]
fn the_shortcuts_and_whats_new_fade_where_they_are_cut() {
	let (mut cx, window, frame) = open_in(size(px(MIN_SIZE.0), px(MIN_SIZE.1)), |_| views::with_data(clock::now_ms()), Place::Settings);
	// The largest text, at which the shortcuts are higher than the smallest window.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(TEXT_SIZES[TEXT_SIZES.len() - 1], cx)));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("?", cx)).unwrap();
	settle(&mut cx, window);
	fades_at_its_foot(&mut cx, window, (reg("scroll:shortcuts"), words("shortcuts:open-settings")), "fades-shortcuts");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_whats_new(Some("0.6.0".to_owned()), window, cx))).unwrap();
	settle(&mut cx, window);
	fades_at_its_foot(&mut cx, window, (reg("scroll:whats-new:list"), words("whats-new:date-0")), "fades-whats-new");
}

/// The Follow strip lies on the window's own background with no panel between, so its fade draws
/// that background again with the strip's own black over it.
#[test]
fn the_follow_strips_steps_fade_where_they_are_cut() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1100.), px(900.)), |_| no_gaps_snapshot(now), Place::Settings);
	let mut snapshot = rich_activity_snapshot(now);
	snapshot.round.steps = (0..30).map(|n| TeacherStep { id: format!("step_{n}").into(), at_ms: now, text: SharedString::from(format!("Reading page {n}")), opens: None }).collect();
	cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			frame.set_follow(true, cx);
			frame.set_activity_fixture(snapshot, Vec::new(), Vec::new(), Vec::new(), cx);
			frame.set_follow_fixture(Some(Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }), None, false, cx);
		});
	});
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("follow-slip", "line"));
	let list = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.find(reg("scroll:follow-slip")).bounds()).unwrap();
	let first = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.find(ctl("follow-slip", "past-0")).bounds()).unwrap();
	let view = list(&mut cx);
	assert!(first(&mut cx).bottom() < view.top() - view.size.height, "the steps open away from the newest one");
	let middle = view.center();
	super::scroll_glides::wheel(&mut cx, window, middle, 5000.);
	settle(&mut cx, window);
	fades_at_its_foot(&mut cx, window, (reg("scroll:follow-slip"), ctl("follow-slip", "past-0")), "fades-follow");
}
