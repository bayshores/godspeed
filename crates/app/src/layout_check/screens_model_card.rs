//! The model card's switch between agents: what the open card shows while the other agent's models
//! load, come, fail to come or cannot be had, how its height travels, and the switch against the
//! real services with a stand-in for each agent.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_services::app::agent_folder::{agent_folder_view, set_folder_agent};
use gs_services::app::agent_models::Model;
use gs_services::turns::lessons::create_chat;
use gs_services::workspace::set_chat_model;

use super::lesson_fixture::SPACE;
use super::looks_screens::press;
use super::reach::press_in_sight;
use super::screens_appearance::{settle_until, settle_until_listed, with_services};
use super::screens_ideas::side_at_key;
use super::screens_one_window::one_window_snapshot;
use super::{click_and_settle, frames_asked_at_rest, label_of, open_in, part_rules, read_frame, resize, rules, settle, step_frame, ticked};
use crate::frame::Frame;
use crate::frame::window::MIN_SIZE;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::os::menus::ZoomIn;
use crate::pages::ask::SetupCard;
use crate::pages::{Place, SpacePage};
use crate::records::agent_models::{AgentModels, ModelList};
use crate::records::feed::Feed;
use crate::records::feed::tests::Scratch;

/// `count` models, the first the agent's default. Only it takes an effort.
fn listed(agent: FolderAgent, count: usize) -> ModelList {
	let efforts = || ["low", "medium", "high", "xhigh"].map(str::to_owned).to_vec();
	let model = |at: usize| Model { id: format!("{}-{at}", agent.name()), name: format!("{} {at}", agent.label()), default: at == 0, efforts: if at == 0 { efforts() } else { Vec::new() }, default_effort: None };
	ModelList::Ready((0..count).map(model).collect())
}

fn show(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, agent: FolderAgent, list: ModelList, picked: Option<&str>) {
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	let models = AgentModels { agent: Some(agent), list, default_model: picked.map(|id| id.to_owned().into()), default_effort: None };
	cx.update(|cx| feed.update(cx, |feed, cx| feed.set_fixture_models(models, cx)));
}

/// The space's page at `shape` with the card open on four of Claude Code's models.
fn open_card(shape: (f32, f32), larger: usize) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(shape.0), px(shape.1)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	show(&mut cx, &frame, FolderAgent::Claude, listed(FolderAgent::Claude, 4), None);
	for _ in 0..larger {
		cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(ZoomIn), cx)).unwrap();
	}
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("study", "model"));
	(cx, window, frame)
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

fn card() -> ElementId {
	reg("menu:study-model")
}

/// A window on the real services at the page of a space just made, taught by Claude Code.
fn on_a_new_space() -> (Scratch, Arc<gs_services::App>, HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (scratch, app, mut cx, window, frame) = with_services();
	set_folder_agent(&app, FolderAgent::Claude).unwrap();
	let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Calculus" })).unwrap()["id"].as_str().unwrap().to_owned();
	settle_until_listed(&mut cx, window, &frame, &[&space]);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.into(), page: SpacePage::Progress }, cx)));
	settle_until(&mut cx, window, |cx| shows(cx, window, ctl("study", "model")));
	(scratch, app, cx, window, frame)
}

/// The models of `agent` once the app has them.
fn models_once_listed(cx: &mut HeadlessAppContext, window: AnyWindowHandle, feed: &Entity<Feed>, agent: FolderAgent) -> Vec<Model> {
	settle_until(cx, window, |cx| cx.update(|cx| matches!(&feed.read(cx).data().models, AgentModels { agent: Some(shown), list: ModelList::Ready(_), .. } if *shown == agent)));
	let models = cx.update(|cx| feed.read(cx).data().models.clone());
	assert!(models.agent == Some(agent) && matches!(models.list, ModelList::Ready(_)), "the models of {} never came: {models:?}", agent.label());
	models.list.models().to_vec()
}

fn check_card(cx: &mut HeadlessAppContext, window: AnyWindowHandle, what: &str) {
	headless::save_picture(cx, window, &format!("model-card-{what}"));
	let (found, _, viewport, least) = read_frame(cx, window);
	let off_its_key = [rules::hanging(&found, viewport), rules::key_in_sight(&found), rules::bars_in_sight(&found)].concat();
	let part = rules::within(found, "reg:menu:study-model");
	assert!(!part.is_empty(), "{what}: the card is not open");
	let breaches = [part_rules(&part, viewport, least), off_its_key].concat();
	assert!(breaches.is_empty(), "{what}:\n{}", breaches.join("\n"));
}

/// The smallest window, a tall narrow one, a laptop's and a very wide one.
const SHAPES: [(f32, f32); 4] = [(MIN_SIZE.0, MIN_SIZE.1), (760., 1300.), (1440., 800.), (2560., 1000.)];

#[test]
fn the_card_stays_open_and_whole_through_a_switch_at_each_window_shape_and_text_size() {
	for shape in SHAPES {
		for larger in [0, 3] {
			let at = format!("{}x{}-larger-{larger}", shape.0, shape.1);
			let (mut cx, window, frame) = open_card(shape, larger);
			check_card(&mut cx, window, &format!("ready-{at}"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{at}: the open card asks for frames at rest");

			show(&mut cx, &frame, FolderAgent::Codex, ModelList::Loading, None);
			settle(&mut cx, window);
			check_card(&mut cx, window, &format!("loading-{at}"));
			assert!(shows(&mut cx, window, reg("study:models-loading")) && !shows(&mut cx, window, ctl("menu", "study-model-0")), "{at}: Claude Code's models stayed while Codex's load");

			show(&mut cx, &frame, FolderAgent::Codex, ModelList::Failed, None);
			settle(&mut cx, window);
			check_card(&mut cx, window, &format!("failed-{at}"));
			assert!(shows(&mut cx, window, ctl("study", "models-retry")), "{at}: nothing to try again with");

			show(&mut cx, &frame, FolderAgent::Antigravity, listed(FolderAgent::Antigravity, 9), None);
			settle(&mut cx, window);
			check_card(&mut cx, window, &format!("long-{at}"));
			assert!(shows(&mut cx, window, ctl("menu", "study-effort-0")), "{at}: no Effort line");
			let (well, whole) = (bounds(&mut cx, window, reg("study:effort-well")), bounds(&mut cx, window, card()));
			assert!(well.bottom() <= whole.bottom(), "{at}: a long list pushed Effort out of the card: {well:?} in {whole:?}");

			cx.update(|cx| {
				let setup = SetupCard::of(frame.read(cx).ask_page().clone(), cx).setup;
				setup.update(cx, |setup, cx| {
					setup.error = Some("Couldn't save the agent, because the disk this Mac keeps godspeed's folder on is full.".into());
					cx.notify();
				});
			});
			settle(&mut cx, window);
			check_card(&mut cx, window, &format!("not-saved-{at}"));
			assert!(shows(&mut cx, window, ElementId::Name("cut:menu:study-agent-error".into())), "{at}: the card does not say that the switch was not saved");
			let (well, whole) = (bounds(&mut cx, window, reg("study:effort-well")), bounds(&mut cx, window, card()));
			assert!(well.bottom() <= whole.bottom(), "{at}: the words about the switch pushed Effort out of the card: {well:?} in {whole:?}");
		}
	}
}

/// The agent just picked cannot run: the card closes and its key goes, as the setup card takes over.
#[test]
fn the_card_closes_when_the_agent_picked_in_it_cannot_run() {
	let (mut cx, window, frame) = open_card((1440., 800.), 0);
	show(&mut cx, &frame, FolderAgent::Codex, ModelList::Off, None);
	step_frame(&mut cx, window);
	step_frame(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("menu", "study-model-0")), "the card emptied as it left");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, card()) && !shows(&mut cx, window, ctl("study", "model")), "the card or its key stayed for an agent that cannot run");
}

/// With no list to show, the card's keys pick nothing, so the saved model stays; once the list is
/// there, they start at its first row.
#[test]
fn the_cards_keys_pick_nothing_until_its_models_are_there() {
	for list in [ModelList::Loading, ModelList::Failed] {
		let (mut cx, window, frame) = open_card((1440., 800.), 0);
		let feed = cx.update(|cx| frame.read(cx).feed().clone());
		let saved = |cx: &mut HeadlessAppContext| cx.update(|cx| feed.read(cx).data().models.default_model.as_deref().map(str::to_owned));
		show(&mut cx, &frame, FolderAgent::Claude, list.clone(), Some("claude-1"));
		settle(&mut cx, window);
		press(&mut cx, window, "down");
		press(&mut cx, window, "enter");
		assert!(shows(&mut cx, window, card()), "{list:?}: the keys closed the card");
		assert_eq!(saved(&mut cx).as_deref(), Some("claude-1"), "{list:?}: the keys picked a model that was not shown");

		show(&mut cx, &frame, FolderAgent::Claude, listed(FolderAgent::Claude, 4), Some("claude-1"));
		settle(&mut cx, window);
		press(&mut cx, window, "down");
		press(&mut cx, window, "enter");
		assert!(!shows(&mut cx, window, card()), "{list:?}: Enter did not pick a row of the list that came");
		assert_eq!(saved(&mut cx), None, "{list:?}: Down did not start at the first row, Default");
	}
}

#[test]
fn a_long_list_opens_with_its_picked_model_in_sight() {
	let (mut cx, window, frame) = open_card((1440., 800.), 0);
	click_and_settle(&mut cx, window, ctl("study", "model"));
	show(&mut cx, &frame, FolderAgent::Codex, listed(FolderAgent::Codex, 12), Some("codex-11"));
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("study", "model"));
	let (row, list) = (bounds(&mut cx, window, ctl("menu", "study-model-11")), bounds(&mut cx, window, reg("scroll:study:model-list")));
	assert!(row.top() >= list.top() - px(0.5) && row.bottom() <= list.bottom() + px(0.5), "the picked row {row:?} is out of sight in {list:?}");
}

/// The card's height travels to a shorter list and the old rows fade: no frame jumps.
#[test]
fn the_cards_height_glides_to_another_agents_list() {
	let (mut cx, window, frame) = open_card((1440., 800.), 0);
	let from = f32::from(bounds(&mut cx, window, card()).size.height);
	let models = |count| {
		let ModelList::Ready(models) = listed(FolderAgent::Codex, count) else { unreachable!() };
		ModelList::Ready(models.iter().map(|model| Model { efforts: Vec::new(), ..model.clone() }).collect())
	};
	show(&mut cx, &frame, FolderAgent::Codex, models(2), None);
	let mut heights = vec![from];
	let mut both = false;
	for _ in 0..120 {
		step_frame(&mut cx, window);
		heights.push(f32::from(bounds(&mut cx, window, card()).size.height));
		both |= shows(&mut cx, window, ctl("menu", "study-model-0")) && shows(&mut cx, window, ctl("menu", "study-model-0-was0"));
	}
	let to = *heights.last().unwrap();
	assert!(from - to > 60., "the shorter list did not make the card shorter: {from} to {to}");
	let step = heights.windows(2).map(|pair| (pair[0] - pair[1]).abs()).fold(0., f32::max);
	assert!(step < (from - to) * 0.2, "the card's height jumped {step} points in one frame of {}: {heights:?}", from - to);
	assert!(both, "the old rows did not leave as the new ones came");
}

/// On a new space's page the card opens below its key in a laptop's window.
#[test]
fn the_card_drops_down_on_a_new_spaces_page() {
	let (_scratch, _app, mut cx, window, _) = on_a_new_space();
	resize(&mut cx, window, size(px(1440.), px(800.)));
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("study", "model"));
	check_card(&mut cx, window, "new-space-1440x800");
	assert!(side_at_key(&mut cx, window, &ctl("study", "model"), &card()).0, "the card opened above its key");
}

/// The switch in the card changes the saved agent and loads its models with the card still open;
/// going back shows the first agent's at once, without another load.
#[test]
fn the_switch_changes_the_agent_and_remembers_each_ones_models() {
	let (_scratch, app, mut cx, window, frame) = on_a_new_space();
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	let claude = models_once_listed(&mut cx, window, &feed, FolderAgent::Claude);
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("study", "model"));

	let seen = Rc::new(RefCell::new(Vec::new()));
	let watch = cx.update(|cx| {
		let seen = seen.clone();
		cx.observe(&feed, move |feed, cx| seen.borrow_mut().push(feed.read(cx).data().models.clone()))
	});
	let switch = |cx: &mut HeadlessAppContext, agent: FolderAgent| {
		seen.borrow_mut().clear();
		click_and_settle(cx, window, ctl("study", &format!("model-agent-{}", agent.name())));
		let models = models_once_listed(cx, window, &feed, agent);
		settle(cx, window);
		assert!(shows(cx, window, card()), "the card closed on the switch to {}", agent.label());
		assert_eq!(agent_folder_view(&app)["agent"].as_str(), Some(agent.name()), "the switch was not saved");
		assert_eq!(label_of(cx, window, ctl("menu", "study-model-0")).as_deref(), Some(Model::default_label(&models).as_str()));
		let loaded = seen.borrow().iter().any(|models| models.agent == Some(agent) && models.list == ModelList::Loading);
		(models, loaded)
	};
	let (codex, loaded) = switch(&mut cx, FolderAgent::Codex);
	assert!(loaded && codex != claude, "Codex's own models were not loaded");
	assert!(switch(&mut cx, FolderAgent::Antigravity).1);
	assert_eq!(switch(&mut cx, FolderAgent::Claude), (claude, false), "going back loaded the models again");
	let said = ["study-model-0", "study-model-1"].map(|row| ticked(&mut cx, window, ctl("menu", row)));
	assert_eq!(said, [Some(true), Some(false)], "the list does not say which model is picked");
	drop(watch);
}

/// "Try again" on a list that failed asks for it again, with the card still open.
#[test]
fn try_again_brings_the_models_after_a_failed_list() {
	let (_scratch, _app, mut cx, window, frame) = on_a_new_space();
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	models_once_listed(&mut cx, window, &feed, FolderAgent::Claude);
	show(&mut cx, &frame, FolderAgent::Claude, ModelList::Failed, None);
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("study", "model"));
	click_and_settle(&mut cx, window, ctl("study", "models-retry"));
	models_once_listed(&mut cx, window, &feed, FolderAgent::Claude);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("menu", "study-model-0")) && !shows(&mut cx, window, ctl("study", "models-retry")), "the card did not go from the failure to the models");
}

/// A switch made in a lesson leaves each agent its own pick there: the other agent does not take
/// the first one's model, and going back brings it back.
#[test]
fn a_lesson_keeps_each_agents_own_model_through_a_switch() {
	let (_scratch, app, mut cx, window, frame) = on_a_new_space();
	let Place::Space { id: space, .. } = cx.update(|cx| frame.read(cx).place()) else { panic!("not on the new space") };
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	let picked = models_once_listed(&mut cx, window, &feed, FolderAgent::Claude).last().unwrap().id.clone();
	let chat = create_chat(&app, "Limits", Some(space.as_ref())).unwrap().unwrap()["id"].as_str().unwrap().to_owned();
	set_chat_model(&app, &chat, Some(&picked)).unwrap();
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(chat.into()), cx)));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let model = |cx: &mut HeadlessAppContext| cx.update(|cx| lesson.read(cx).chat_model.as_deref().map(str::to_owned));
	settle_until(&mut cx, window, |cx| model(cx).as_ref() == Some(&picked) && shows(cx, window, ctl("lesson", "model")));
	assert_eq!(model(&mut cx).as_ref(), Some(&picked), "the lesson did not open on its own model");
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("lesson", "model"));

	for (agent, expected) in [(FolderAgent::Codex, None), (FolderAgent::Claude, Some(&picked))] {
		click_and_settle(&mut cx, window, ctl("lesson", &format!("model-agent-{}", agent.name())));
		models_once_listed(&mut cx, window, &feed, agent);
		settle_until(&mut cx, window, |cx| model(cx).as_ref() == expected);
		assert_eq!(model(&mut cx).as_ref(), expected, "the lesson's model on {}", agent.label());
		assert!(shows(&mut cx, window, reg("menu:lesson-model")), "the card closed on the switch to {}", agent.label());
	}
}
