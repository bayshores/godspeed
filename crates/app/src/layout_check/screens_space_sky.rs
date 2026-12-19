//! The sky behind a chat in a space: its stars stand only in the fog beside the glass, on both
//! sides, and stay still once they have arrived; a window with no room beside the glass draws
//! none; and a topic not yet learned shows its name and `Teach me` under the pointer, which go
//! when the pointer leaves, and `Teach me` starts a lesson.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, Entity, HeadlessAppContext, Pixels, SharedString, point, px, size};
use gs_base::clock;
use gs_json::{Json, json};

use super::lesson_fixture::{CHAT_ID, SPACE, plain_chat_record};
use super::{HEIGHT, frames_asked_at_rest, open_in, resize, settle, views};
use crate::derive::graph_layout::StarTone;
use crate::frame::Frame;
use crate::headless;
use crate::kit::graph::star_hsla;
use crate::kit::marks::{Noted, take_noted};
use crate::kit::ctl;
use crate::pages::Place;
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::progress::SpaceProgress;

/// The probability space with twelve topics, each linked to the next: the first six answered, the
/// rest only read from its files. With `path`, the space is on that path.
pub(super) fn sky_data(now: i64, path: Option<Json>) -> Snapshot {
	let mut data = views::with_data(now);
	let names = [
		"Sample spaces", "Counting rules", "Conditional probability", "Independence", "Bayes' rule", "Random variables",
		"Expectation", "Variance", "Binomial", "Poisson", "Normal", "Central limit theorem",
	];
	let (mut topics, mut facts) = (Vec::new(), Vec::new());
	for (at, name) in names.iter().enumerate() {
		let learned = at < 6;
		let members: Vec<String> = (0..5).map(|fact| format!("f_{at}_{fact}")).collect();
		for id in &members {
			let answers: Vec<Json> = if learned { vec![json!({ "outcome": "right" }), json!({ "outcome": "wrong" })] } else { Vec::new() };
			facts.push(json!({ "id": id, "name": "A fact", "statement": "It holds.", "topicId": format!("t_{at}"), "inLessons": learned, "answers": answers }));
		}
		let status = if learned { "shaky" } else { "untested" };
		topics.push(json!({ "id": format!("t_{at}"), "name": name, "members": members, "column": at, "status": status, "rate": if learned { json!(0.6) } else { Json::Null } }));
	}
	let links: Vec<Json> = (0..names.len() - 1).map(|at| json!({ "from": format!("t_{at}"), "to": format!("t_{}", at + 1), "weight": 1 })).collect();
	let mut payload = json!({ "overall": { "counts": { "shaky": 6, "untested": 6 } }, "topics": topics, "topicLinks": links, "facts": facts });
	if let (Some(path), Some(progress)) = (path, payload.as_obj_mut()) {
		progress.insert("path", path);
	}
	data.progress.insert(SPACE.into(), Read::Ready(SpaceProgress::from_payload(&payload)));
	data
}

/// The map the teacher sketched for the same space: eight topics, each building on the one
/// before. The first has the name of the first Graph topic, the second was answered on the path.
fn sketched_path() -> Json {
	let topics: Vec<Json> = (0..8)
		.map(|at| match at {
			0 => json!({ "id": "pth_0", "name": "Sample spaces", "covers": "Outcomes.", "graphTopicId": "t_0" }),
			1 => json!({ "id": "pth_1", "name": "Step 1", "covers": "What it covers.", "rate": 0.6, "after": ["pth_0"] }),
			_ => json!({ "id": format!("pth_{at}"), "name": format!("Step {at}"), "covers": "What it covers.", "after": [format!("pth_{}", at - 1)] }),
		})
		.collect();
	json!({ "goal": "probability", "topics": topics, "nextId": "pth_1" })
}

/// A path of two topics: the first lit by the Graph topic of its name, then `dim`, not yet learned.
fn path_with_dim(dim: Json) -> Json {
	json!({ "goal": "probability", "topics": [{ "id": "pth_0", "name": "Sample spaces", "covers": "Outcomes.", "graphTopicId": "t_0" }, dim], "nextId": "pth_1" })
}

/// The chat open in a window `width` wide, its sky drawn and at rest.
fn open_sky(width: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_sky_of(width, None)
}

/// The same with the space on `path`.
fn open_sky_of(width: f32, path: Option<Json>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| sky_data(clock::now_ms(), path), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(plain_chat_record(CHAT_ID, "Bayes' rule with a medical test", Some(SPACE), false), false, cx)));
	settle(&mut cx, window);
	(cx, window, frame)
}

/// The stars the next frame paints, where they show.
fn stars(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Noted> {
	take_noted();
	cx.update_window(window, |_, window, cx| {
		window.refresh();
		window.draw(cx).clear(cx);
	})
	.unwrap();
	take_noted().into_iter().filter(|mark| mark.name == "star" && mark.shown.size.width > px(0.) && mark.shown.size.height > px(0.)).collect()
}

fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.find(|el| matches!(el.path().last(), Some(gpui_kit::ElementId::Name(name)) if name.starts_with(prefix)))
			.map(|el| el.bounds())
	})
	.unwrap()
}

#[test]
fn the_sky_stands_in_the_fog_beside_the_glass_and_rests() {
	let (mut cx, window, _frame) = open_sky(1800.);
	let chat = drawn(&mut cx, window, "reg:ow:lesson:middle|").expect("the chat's column is drawn");
	let glass = [Some(chat), drawn(&mut cx, window, "reg:ow:lesson:right|")];
	let shown = stars(&mut cx, window);
	assert!(shown.iter().any(|star| star.shown.right() <= chat.left()), "no star stands left of the chat");
	let right_edge = glass.iter().flatten().map(|glass| glass.right()).fold(chat.right(), Pixels::max);
	assert!(shown.iter().any(|star| star.shown.left() >= right_edge), "no star stands right of the glass");
	for star in &shown {
		for glass in glass.iter().flatten() {
			assert!(!star.shown.intersects(glass), "a star at {:?} is drawn under the glass at {glass:?}", star.shown);
		}
	}
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sky at rest still asks for frames");
	headless::save_picture(&mut cx, window, "space-sky-1800");

	// Narrowed until the chat and its right column leave too little room beside them, the sky fades
	// out, while the two still stand side by side.
	resize(&mut cx, window, size(px(1400.), px(HEIGHT)));
	settle(&mut cx, window);
	assert!(drawn(&mut cx, window, "reg:ow:lesson:right|").is_some(), "the right column left the chat's side at 1400");
	assert!(stars(&mut cx, window).is_empty(), "a sky is drawn with no room beside the chat and its right column");

	// A window too narrow for the right column beside the chat draws no sky either.
	let (mut cx, window, _frame) = open_sky(1100.);
	assert!(stars(&mut cx, window).is_empty(), "a sky is drawn with no room beside the glass");
}

#[test]
fn a_topic_not_yet_learned_shows_its_name_and_teach_me_under_the_pointer() {
	let (mut cx, window, frame) = open_sky(1800.);
	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	let star = stars(&mut cx, window).into_iter().find(|star| star.ink == dim).expect("a topic not yet learned is drawn");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("sky", "teach")).is_none()).unwrap(), "Teach me shows with no pointer on a star");
	cx.update_window(window, |_, window, cx| window.pointer_move(star.shown.center(), None, cx)).unwrap();
	settle(&mut cx, window);
	let card = cx.update_window(window, |_, window, _| window.try_find(ctl("sky", "teach")).map(|key| key.bounds())).unwrap().expect("Teach me shows under the pointer");
	headless::save_picture(&mut cx, window, "space-sky-teach-me");
	assert!(card.bottom() <= star.shown.top() || card.top() >= star.shown.bottom(), "the card covers its star: {card:?} over {:?}", star.shown);
	// Leaving for the window's top bar takes the card away.
	cx.update_window(window, |_, window, cx| window.pointer_move(point(px(900.), px(4.)), None, cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("sky", "teach")).is_none()).unwrap(), "Teach me stayed after the pointer left");

	// Teach me starts a lesson on the topic, which opens the new chat.
	cx.update_window(window, |_, window, cx| window.pointer_move(star.shown.center(), None, cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("sky", "teach"), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_new".into()), "Teach me started no lesson");
}

/// A space on a path draws the path's topics, not its Graph topics: the one the Graph topic of its
/// name lights with that topic's five facts, the one answered on the path with five stars of its
/// own, and the six not yet learned with two small stars each.
#[test]
fn a_space_on_a_path_draws_the_map_the_teacher_sketched() {
	let (mut cx, window, _frame) = open_sky_of(1800., Some(sketched_path()));
	let shown = stars(&mut cx, window);
	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	assert_eq!(shown.len(), 5 + 5 + 6 * 2, "the sky does not draw the path's eight topics");
	assert_eq!(shown.iter().filter(|star| star.ink == dim).count(), 6 * 2, "the path's topics not yet learned are not two dim stars each");
	headless::save_picture(&mut cx, window, "space-sky-path");
}

/// Teach me on a path topic not yet learned starts a lesson on the Graph topic of its name, and a
/// lesson on the path only for a topic with none.
#[test]
fn teach_me_on_a_path_topic_starts_on_its_graph_topic_or_else_on_the_path() {
	let on_graph = json!({ "id": "pth_1", "name": "Expectation", "covers": "Means.", "graphTopicId": "t_6", "after": ["pth_0"] });
	let on_path = json!({ "id": "pth_1", "name": "Step 1", "covers": "What it covers.", "after": ["pth_0"] });
	for (dim, starts) in [(on_graph, "t_6"), (on_path, "pth_1")] {
		let (mut cx, window, _frame) = open_sky_of(1800., Some(path_with_dim(dim)));
		let dim_ink = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
		let star = stars(&mut cx, window).into_iter().find(|star| star.ink == dim_ink).expect("the path topic not yet learned is drawn");
		Frame::take_fixed_starts();
		cx.update_window(window, |_, window, cx| window.pointer_move(star.shown.center(), None, cx)).unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.click(ctl("sky", "teach"), cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(Frame::take_fixed_starts(), [SharedString::from(starts)], "Teach me started the wrong lesson");
	}
}
