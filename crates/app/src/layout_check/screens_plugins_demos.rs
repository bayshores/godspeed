//! Headless Mac layout, interaction, and screenshot checks for plugins and demos:
//! - Lesson bar plugin words (`LessonBar`) + inline `DemoCard` (ready, failed, stopped, and runtime error
//!   with `"Send to teacher"`) in the lesson column.
//! - A space plugin's word on the space's page, and its own page with its tabs (`Place::Plugin`).
//!
//! Runs windowless (`LessonBar::fixed`, zero native OS windows opened) across all four widths.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_json::json;

use super::lesson_fixture::{self, CHAT_ID};
use super::{HEIGHT, WIDTHS, check_frame_rules, check_overlay, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::lesson_bar::{LessonBar, PluginWindowStatus};
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::lesson_items::{AnsweredRecord, RecordItem};
use crate::records::plugins_runtime::{DemoArtifact, DemoOutcome, PluginSlot, build_lesson_context, plugins_at};

fn sample_plugins_json() -> gs_json::Json {
	json!([
		{
			"id": "flashcards",
			"enabled": true,
			"manifest": {
				"id": "flashcards",
				"name": "Flashcards",
				"summary": "Build and review spaced-repetition cards from this space's facts and lessons.",
				"uses": ["space", "agent"],
				"entry": "index.html",
				"lesson": { "label": "Flashcards" },
				"space": { "label": "Flashcards" }
			},
			"values": {}
		},
		{
			"id": "formulas",
			"enabled": true,
			"manifest": {
				"id": "formulas",
				"name": "Formula Sheet",
				"summary": "Quick reference sheet for equations seen in this lesson.",
				"uses": [],
				"entry": "index.html",
				"lesson": { "label": "Formulas" }
			},
			"values": {}
		}
	])
}

pub(super) fn seed_fixture_bar(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> Entity<LessonBar> {
	let listed = sample_plugins_json();
	let lesson_views = listed.items().to_vec();
	let space_plugins = plugins_at(&listed, PluginSlot::Space);
	let bar = cx.update(|cx| cx.new(|_| LessonBar::fixed(lesson_views, space_plugins)));
	cx.update_window(window, |_, _, cx| {
		frame.update(cx, |f, cx| f.set_fixture_bar(bar.clone(), cx));
	})
	.unwrap();
	settle(cx, window);
	bar
}

/// Prepares `Place::Plugin` for `screens.rs` with a windowless fixture Space plugin.
pub(super) fn prepare_space_plugin(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let bar = seed_fixture_bar(cx, window, frame);
	cx.update(|cx| bar.update(cx, |b, cx| b.set_fixture_space_status(Some(PluginWindowStatus::Open), cx)));
	settle(cx, window);
}

pub(super) fn lesson_record_with_demos() -> crate::records::lesson::LessonRecord {
	let mut record = lesson_fixture::after_choice_record();
	record.items.push(RecordItem::Demo(DemoArtifact {
		id: SharedString::from("steer_wave_1"),
		title: SharedString::from("Bayes base-rate simulator"),
		html: SharedString::from("<!doctype html><html><body><h1>Bayes</h1></body></html>"),
		notes: Some(SharedString::from("Drag the prevalence and false-positive sliders to see P(D | +) move.")),
		outcome: DemoOutcome::Ready,
	}));
	record.items.push(RecordItem::Demo(DemoArtifact {
		id: SharedString::from("steer_fail_1"),
		title: SharedString::from("What a positive test tells you when the illness is rare"),
		html: SharedString::default(),
		notes: None,
		outcome: DemoOutcome::Failed,
	}));
	record.items.push(RecordItem::Demo(DemoArtifact {
		id: SharedString::from("steer_stop_1"),
		title: SharedString::from("Damped oscillator"),
		html: SharedString::default(),
		notes: None,
		outcome: DemoOutcome::Stopped,
	}));
	record
}

/// At the largest text a long space name gives way in the plugin page's tabs, so the open plugin's own
/// tab stays whole in the window.
#[test]
fn a_long_space_name_leaves_the_plugins_tab_in_sight_at_the_largest_text() {
	let now_ms = clock::now_ms();
	let place = Place::Plugin { space: "spc_prob".into(), plugin: "flashcards".into() };
	let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| views::with_data(now_ms), place);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(2., cx)));
	prepare_space_plugin(&mut cx, window, &frame);
	cx.update_window(window, |_, window, _| {
		let bounds = |id: ElementId| window.find(id).bounds();
		let (space, plugin) = (bounds(ctl("head", "tab-space")), bounds(ctl("head", "tab-plugin")));
		let words = bounds(ElementId::Name("cut:head:tab-plugin".into()));
		assert!(space.right() <= plugin.left(), "the space's tab lies over the plugin's: {space:?}, {plugin:?}");
		assert!(plugin.right() <= window.viewport_size().width, "the plugin's tab leaves the window: {plugin:?}");
		assert!((plugin.size.width - words.size.width - px(28.)).abs() <= px(1.), "the plugin's tab is cut: {plugin:?}, its name {words:?}");
	})
	.unwrap();
}

/// A plugin made for a space has a word on the space's page, which opens the plugin's own page.
/// Several share one word with a menu of them all, so any number fits the smallest window.
#[test]
fn a_spaces_page_opens_each_plugin_made_for_a_space() {
	let now_ms = clock::now_ms();
	let page = Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
	for (width, text_size) in [(720., 1.), (720., 2.), (1100., 1.), (1500., 1.)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), page.clone());
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(text_size, cx)));
		let bar = seed_fixture_bar(&mut cx, window, &frame);
		let place = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).place());
		// Only the one made for a space, of the two there are.
		click_and_settle(&mut cx, window, ctl("head", "space-plugin-flashcards"));
		assert_eq!(place(&mut cx), Place::Plugin { space: "spc_prob".into(), plugin: "flashcards".into() });
		click_and_settle(&mut cx, window, ctl("head", "tab-space"));

		let named = |(id, label): (&str, &str)| json!({ "id": id, "enabled": true, "manifest": { "id": id, "name": label, "uses": [], "entry": "index.html", "space": { "label": label } }, "values": {} });
		let listed: Vec<gs_json::Json> = [("flashcards", "Flashcards"), ("formulas", "Every formula of a class"), ("groups", "Study group planner"), ("words", "Vocabulary trainer")].map(named).into();
		cx.update(|cx| bar.update(cx, |bar, cx| bar.apply_listed(&gs_json::Json::from(listed), cx)));
		settle(&mut cx, window);
		let breaches = check_frame_rules(&mut cx, window, Width::of(px(width)));
		assert!(breaches.is_empty(), "four space plugins at {width}, text {text_size}:\n{}", breaches.join("\n"));
		click_and_settle(&mut cx, window, ctl("head", "space-plugins"));
		check_overlay(&mut cx, window, "reg:menu:space-plugins", &format!("the menu of four space plugins at {width}, text {text_size}"));
		headless::save_picture(&mut cx, window, &format!("space-plugins-{width}-{text_size}"));
		click_and_settle(&mut cx, window, ctl("menu", "space-plugin-words"));
		assert_eq!(place(&mut cx), Place::Plugin { space: "spc_prob".into(), plugin: "words".into() });
		// One plugin's page leads to another's and back to the space.
		let breaches = check_frame_rules(&mut cx, window, Width::of(px(width)));
		assert!(breaches.is_empty(), "the page of one of four space plugins at {width}, text {text_size}:\n{}", breaches.join("\n"));
		headless::save_picture(&mut cx, window, &format!("space-plugins-page-{width}-{text_size}"));
		click_and_settle(&mut cx, window, ctl("head", "space-plugins"));
		click_and_settle(&mut cx, window, ctl("menu", "space-plugin-formulas"));
		assert_eq!(place(&mut cx), Place::Plugin { space: "spc_prob".into(), plugin: "formulas".into() });
		click_and_settle(&mut cx, window, ctl("head", "tab-space"));
		assert_eq!(place(&mut cx), page);
	}
}

/// A plugin's long name is shown whole at the top of its page, on as many lines as it needs.
#[test]
fn a_long_plugin_name_wraps_on_its_page() {
	let now_ms = clock::now_ms();
	let place = Place::Plugin { space: "spc_prob".into(), plugin: "flashcards".into() };
	let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| views::with_data(now_ms), place);
	let bar = seed_fixture_bar(&mut cx, window, &frame);
	let mut long = sample_plugins_json()[0].clone();
	long.get_mut("manifest").unwrap().try_set("name", "Flashcards with spaced repetition, image occlusion and shared decks for study groups").unwrap();
	cx.update(|cx| bar.update(cx, |bar, cx| bar.apply_listed(&json!([long]), cx)));
	settle(&mut cx, window);
	let (name, card) = cx.update_window(window, |_, window, _| (window.find(ElementId::Name("txt:plugin-tab:name".into())).bounds(), window.find(reg("plugin-tab:card")).bounds())).unwrap();
	assert!(name.right() <= card.right() && name.size.height > px(40.), "the name {name:?} is not wrapped in its card {card:?}");
	let breaches = check_frame_rules(&mut cx, window, Width::of(px(720.)));
	assert!(breaches.is_empty(), "a long plugin name:\n{}", breaches.join("\n"));
}

/// Verifies lesson bar plugin words, inline DemoCards (ready, failed, stopped, error), and Space plugin
/// tab host view across all four widths without opening any native OS window.
#[test]
pub(super) fn plugins_and_demos_pass_at_all_four_widths() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	for (width, class) in WIDTHS {
		// 1. Lesson with plugin words in the head + ready, failed & stopped DemoCards in the column.
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
		let bar = seed_fixture_bar(&mut cx, window, &frame);
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| {
			lesson.update(cx, |page, cx| {
				page.apply_record(lesson_record_with_demos(), false, cx);
				page.following = false;
				page.column.scroll_to_top_of_item(4);
			});
		});
		settle(&mut cx, window);

		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "lesson-plugins")).is_some()).unwrap(), "the lesson plugins' word is missing at {width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:demo-4")).is_some()).unwrap(), "ready DemoCard missing at {width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:lesson:demo-title-5".into())).is_some()).unwrap(), "the failed demo's name is missing at {width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:lesson:demo-ended-6".into())).is_some()).unwrap(), "the stopped demo's card is missing at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("lesson plugins/demo asked for {asked} frames at rest"));
		}
		assert!(breaches.is_empty(), "lesson plugins/demo at {width}:\n{}", breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "lesson-plugins-demo-1500");
		}

		// Windowless open/close clicks on the DemoCard (never pops an OS window).
		click_and_settle(&mut cx, window, ctl("lesson", "demo-open-4"));
		assert_eq!(cx.update(|cx| bar.read(cx).open_demo_id().cloned()), Some(SharedString::from("steer_wave_1")), "demo open click failed at {width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "demo-close-4")).is_some()).unwrap(), "demo close button missing when open at {width}");
		click_and_settle(&mut cx, window, ctl("lesson", "demo-close-4"));
		assert_eq!(cx.update(|cx| bar.read(cx).open_demo_id().cloned()), None, "demo close click failed at {width}");

		// 2. DemoCard runtime error chip + "Send to teacher" button.
		cx.update(|cx| bar.update(cx, |b, cx| b.set_fixture_demo_error("steer_wave_1", "ReferenceError: canvas is not defined", cx)));
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "demo-err-send-4")).is_some()).unwrap(), "demo error send button missing at {width}");
		let err_breaches = check_frame_rules(&mut cx, window, class);
		assert!(err_breaches.is_empty(), "lesson demo error at {width}:\n{}", err_breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "lesson-demo-error-1500");
		}

		// 3. A space plugin's page (`Place::Plugin`), with its own tab picked.
		let (mut cx_sp, window_sp, frame_sp) = open_in(
			size(px(width), px(HEIGHT)),
			move |_| views::with_data(now_ms),
			Place::Plugin { space: "spc_prob".into(), plugin: "flashcards".into() },
		);
		prepare_space_plugin(&mut cx_sp, window_sp, &frame_sp);
		assert!(cx_sp.update_window(window_sp, |_, window, _| window.try_find(reg("plugin-tab:card")).is_some()).unwrap(), "plugin tab card missing at {width}");
		assert!(cx_sp.update_window(window_sp, |_, window, _| window.try_find(ctl("head", "tab-plugin")).is_some()).unwrap(), "space header plugin tab missing at {width}");
		// What it uses is a sentence after what it does, never a tile that looks like a key.
		cx_sp.update_window(window_sp, |_, window, _| {
			assert!(window.try_find(ElementId::Name("txt:plugin-tab:summary".into())).is_some(), "what the plugin does is missing at {width}");
			assert!(window.try_find(ElementId::Name("txt:plugin-tab:use-0".into())).is_none(), "a tile names what the plugin uses at {width}");
		})
		.unwrap();
		let mut sp_breaches = check_frame_rules(&mut cx_sp, window_sp, class);
		let asked_sp = frames_asked_at_rest(&mut cx_sp, window_sp);
		if asked_sp > 0 {
			sp_breaches.push(format!("space plugin tab asked for {asked_sp} frames at rest"));
		}
		sp_breaches.extend(tab_order::check_reach(&mut cx_sp, window_sp, &frame_sp));
		assert!(sp_breaches.is_empty(), "space plugin tab at {width}:\n{}", sp_breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx_sp, window_sp, "space-plugin-tab-1500");
		}

		// Windowless Close/Open clicks on the Space plugin host card.
		click_and_settle(&mut cx_sp, window_sp, ctl("plugin-tab", "close"));
		let sp_bar = cx_sp.update(|cx| frame_sp.read(cx).bar().cloned()).unwrap();
		assert_eq!(
			cx_sp.update(|cx| sp_bar.read(cx).space_plugin_status("flashcards", "spc_prob")),
			PluginWindowStatus::Closed,
			"space plugin close click failed at {width}"
		);
		click_and_settle(&mut cx_sp, window_sp, ctl("plugin-tab", "open"));
		assert_eq!(
			cx_sp.update(|cx| sp_bar.read(cx).space_plugin_status("flashcards", "spc_prob")),
			PluginWindowStatus::Open,
			"space plugin open click failed at {width}"
		);
	}
}

/// The one plugin made for lessons is a word of its own, which opens and closes its window. Several
/// are under one word, and Find stays in the window beside it.
#[test]
fn a_lessons_bar_opens_and_closes_each_plugin_made_for_lessons() {
	let now_ms = clock::now_ms();
	let names = ["Flashcards", "Formula sheet", "Unit converter", "Practice timer"];
	for (many, width, text_size) in [(1, 720., 1.), (4, 720., 1.), (4, 720., 2.), (4, 1500., 1.)] {
		let place = format!("{many} plugins at {width}, text {text_size}");
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(text_size, cx)));
		let views = names[..many].iter().enumerate().map(|(at, name)| json!({ "id": format!("p{at}"), "manifest": { "lesson": { "label": *name } } })).collect();
		let bar = cx.update(|cx| cx.new(|_| LessonBar::fixed(views, Vec::new())));
		cx.update_window(window, |_, _, cx| frame.update(cx, |frame, cx| frame.set_fixture_bar(bar.clone(), cx))).unwrap();
		settle(&mut cx, window);
		let breaches = check_frame_rules(&mut cx, window, Width::of(px(width)));
		assert!(breaches.is_empty(), "{place}:\n{}", breaches.join("\n"));
		let last = many - 1;
		for open in [Some(last), None] {
			if many == 1 {
				click_and_settle(&mut cx, window, ctl("head", "lesson-plugin-p0"));
			} else {
				click_and_settle(&mut cx, window, ctl("head", "lesson-plugins"));
				check_overlay(&mut cx, window, "reg:menu:lesson-plugins", &place);
				click_and_settle(&mut cx, window, ctl("menu", &format!("lesson-plugin-p{last}")));
			}
			assert_eq!(cx.update(|cx| bar.read(cx).open_plugin()), open, "{place}");
		}
	}
}

/// A space renamed while a plugin's window is open gives the plugin its new name. A space that is no
/// longer listed keeps its last one.
#[test]
fn a_renamed_space_gives_an_open_plugin_its_new_name() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let bar = seed_fixture_bar(&mut cx, window, &frame);
	let mut name_after_rename = |id: &str, new_name: &'static str| {
		cx.update(|cx| {
			frame.update(cx, |frame, cx| frame.sync_lesson_plugin_context(build_lesson_context(Some((id, "Old name")), "Bayes", None, None, None), cx));
			let feed = frame.read(cx).feed().clone();
			feed.update(cx, |feed, cx| {
				feed.change(
					|data| {
						let Read::Ready(spaces) = &mut data.spaces else { panic!("the spaces are not read") };
						spaces.iter_mut().filter(|space| *space.id == *id).for_each(|space| space.name = new_name.into());
					},
					cx,
				)
			});
		});
		settle(&mut cx, window);
		cx.update(|cx| bar.read(cx).lesson_context()["space"]["name"].str_or_empty().to_owned())
	};
	assert_eq!(name_after_rename("spc_prob", "Statistics"), "Statistics", "the open plugin keeps the space's old name");
	assert_eq!(name_after_rename("spc_deleted", "Statistics"), "Old name", "a space that is not listed lost its name");
}

/// A plugin hears right or wrong of a pick the quiz judged, and never of a written answer, which has
/// the teacher's grade.
#[test]
fn a_plugin_hears_right_or_wrong_only_of_a_pick() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
	let bar = seed_fixture_bar(&mut cx, window, &frame);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let mut correct_after = |id: &'static str, is_choice: bool, verdict: Verdict| {
		let pick = lesson_fixture::answered_choice(id);
		let options = if is_choice { pick.options.clone() } else { Vec::new() };
		let mut record = lesson_fixture::arrival_record();
		record.items.push(RecordItem::Answered(AnsweredRecord { options, is_choice, verdict: Some(verdict), ..pick }));
		cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		let answered = cx.update(|cx| bar.read(cx).lesson_context()["lastAnswered"].clone());
		assert_eq!(answered["id"].as_str(), Some(id));
		answered.get("correct").and_then(gs_json::Json::as_bool)
	};
	assert_eq!(correct_after("q_pick", true, Verdict::Right), Some(true));
	assert_eq!(correct_after("q_miss", true, Verdict::Wrong), Some(false));
	assert_eq!(correct_after("q_partial", false, Verdict::Partial), None, "a partly right answer was told as wrong");
	assert_eq!(correct_after("q_written", false, Verdict::Right), None, "a written answer was told as a quiz");
}

/// A reload keeps the lesson's open plugin through a shift of the list, and closes one that is
/// gone. Closing all windows closes every plugin and demo.
#[test]
fn a_plugin_reload_keeps_the_open_plugin_and_closes_one_that_is_gone() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
	let bar = seed_fixture_bar(&mut cx, window, &frame);
	cx.update(|cx| bar.update(cx, |b, cx| { b.toggle_plugin(1, true, cx); }));
	assert_eq!(cx.update(|cx| bar.read(cx).open_plugin()), Some(1));
	// Remove the earlier plugin ("flashcards") so "formulas" moves from index 1 -> 0.
	let only_formulas = json!([sample_plugins_json().items()[1].clone()]);
	cx.update(|cx| bar.update(cx, |b, cx| b.apply_listed(&only_formulas, cx)));
	assert_eq!(cx.update(|cx| bar.read(cx).open_plugin()), Some(0), "open lesson plugin should follow stable id across reload");
	// Disable all plugins -> open lesson plugin must close.
	cx.update(|cx| bar.update(cx, |b, cx| b.apply_listed(&json!([]), cx)));
	assert_eq!(cx.update(|cx| bar.read(cx).open_plugin()), None, "disabling open lesson plugin must close it");
	// Restore and verify close_all_windows closes lesson plugin, demo, and space plugin together.
	cx.update(|cx| {
		bar.update(cx, |b, cx| {
			b.apply_listed(&sample_plugins_json(), cx);
			b.toggle_plugin(0, true, cx);
			b.open_lesson_demo("steer_wave_1", "Bayes", "<p/>", true, cx);
			b.open_space_plugin("flashcards", "spc_prob", "Prob", true, cx);
			b.close_all_windows(cx);
		});
	});
	assert_eq!(cx.update(|cx| bar.read(cx).open_plugin()), None);
	assert_eq!(cx.update(|cx| bar.read(cx).open_demo_id().cloned()), None);
	assert_eq!(cx.update(|cx| bar.read(cx).space_plugin_status("flashcards", "spc_prob")), PluginWindowStatus::Closed);
}
