//! Chat workspace composer for a chat in a space: `quiet::lesson_middle_sheet` at reading width,
//! centered with the space's right column as one pair in a page `>= 960 pt` wide, its mode switcher
//! (`Plan / File / Deadlines`), enlarged overlays, and plan-start auto-reveal. A chat in no space
//! is drawn alone, at every width.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::Frame;
use crate::derive::ideas::{FileFact, IdeaFacts};
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY};
use crate::derive::plan_window::PlanCardSize;
use crate::kit::lesson::problem::{problem_card, problem_over};
use crate::kit::one_window::right_plan::{RightHomeworkItem, RightPlanData, RightPlanStep};
use crate::kit::one_window::right_plan_resize::{OnPlanSize, cancel_plan_drag, plan_drag_active};
use crate::kit::one_window::right_switcher::{RightWorkspaceModel, resolve_right_tab, right_cards_bottom_pad, right_switcher_height, right_workspace_column};
use crate::kit::one_window::{ChatColumns, RightHeight, RightRoom, chat_columns, fits_two_columns, page_pad, pair_tall};
use crate::kit::reg_fills;
use crate::kit::writing_row::OnPress;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::quiet;
use crate::motion::scroll::Glide;
use crate::motion::travel::PageRenderer;
use crate::pages::Place;
use crate::pages::lesson::{Enlarged, LessonModel, LessonPage, LessonPlanSnapshot};
use crate::pages::progress::ProgressModel;
use crate::view_state::RightTab;

impl Frame {
	/// Readies `space` for the chat shown, whose space it is: the window starts there next, and the
	/// file left open in its right column is read. Gives that file.
	pub(super) fn enter_chat_space(&mut self, space: &SharedString, cx: &mut Context<Self>) -> Option<SharedString> {
		self.set_active_space(Some(space.clone()), cx);
		self.progress.update(cx, |progress, _| progress.open(space));
		let open = self.view_state.state().open_right_file(space).cloned()?;
		let file_id = open.file_id.clone();
		self.files.update(cx, |files, cx| files.preview_space_file_at(space, open.file_id, open.page, cx));
		Some(file_id)
	}

	/// Picks the right column's `RightTab::Plan` when an open chat transitions from having no active
	/// plan to having one (or moves into a new workspace with an active plan), and switches back to
	/// `File` or `Deadlines` when `End plan` closes it while its tab is the one picked. Never
	/// overrides the learner's manual tab change mid-plan. A chat that was moved while it is shown,
	/// here or by the agent in a terminal, takes the window along into its new space.
	pub(super) fn sync_lesson_plan_right_column(&mut self, cx: &mut Context<Self>) {
		let Place::SavedLesson(place_chat_id) = self.place.shown().clone() else {
			self.lesson_plan_active = (None, None, false);
			return;
		};
		let (chat_id, has_active_plan) = {
			let page = self.lesson.read(cx);
			(page.chat_id.clone(), page.has_active_plan())
		};
		// A chat in no space has no right column to show its plan in.
		let Some(ws_key) = self.lesson_space_id(&place_chat_id, cx) else {
			self.lesson_plan_active = (chat_id, None, false);
			return;
		};
		self.progress.update(cx, |progress, _| progress.open(&ws_key));
		let (prev_chat, prev_ws, prev_active) = std::mem::replace(&mut self.lesson_plan_active, (chat_id.clone(), Some(ws_key.clone()), has_active_plan));
		let same_chat = prev_chat == chat_id;
		let same_ws = prev_ws.as_ref() == Some(&ws_key);
		if same_chat && !same_ws && chat_id.as_ref() == Some(&place_chat_id) {
			let file_id = self.enter_chat_space(&ws_key, cx);
			// Words quoted from the old space's file are not in this one.
			self.lesson.update(cx, |lesson, cx| lesson.file_shown(file_id.as_ref(), cx));
		}
		if has_active_plan && (!same_chat || !same_ws || !prev_active) {
			self.view_state.set_right_tab(&ws_key, RightTab::Plan);
			self.changes.progress += 1;
			self.changes.lesson += 1;
			cx.notify();
		} else if !has_active_plan && same_chat && same_ws && prev_active && self.view_state.state().right_tab(&ws_key) == RightTab::Plan {
			let fallback = if self.view_state.state().open_right_file(&ws_key).is_some() {
				RightTab::File
			} else {
				RightTab::Deadlines
			};
			self.view_state.set_right_tab(&ws_key, fallback);
			self.changes.progress += 1;
			self.changes.lesson += 1;
			cx.notify();
		}
	}

	/// Builds the renderer closure for `Place::SavedLesson(id)`: a chat in a space, its page
	/// `>= TWO_COL_AT` wide, uses `chat_columns` with the space's right column; a narrower page, once
	/// the right column has glided out, or a chat in no space, has the standalone fixed-height flex
	/// chat sheet with the compact top plan bar, which in a space stands at reading width too.
	pub(super) fn lesson_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let space = self.lesson_space_id(id, cx);
		let lesson_model = {
			let (feed, changes) = (self.feed.read(cx), self.changes);
			let fv = changes.feed;
			let space_teacher = (fv.spaces, fv.teacher);
			let lesson = self.lesson.clone();
			let dock_width = self.view_state.state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, 1200.);
			let dock_key = dock_width.map(|w| w.round() as i32);
			let frame_ref = frame.clone();
			let file_id = space.as_ref().and_then(|space| Some(self.view_state.state().open_right_file(space)?.file_id.clone()));
			let ideas_key = (fv.deadlines, fv.progress, file_id.clone());
			self.models.lesson.of((space_teacher, fv.models, changes.lesson, space.clone(), dock_key, ideas_key), || {
				let file = space.as_ref().zip(file_id).and_then(|(space, id)| Some(FileFact { name: feed.data().space_file_name(space, &id)?, id }));
				let ideas = IdeaFacts::of_space(feed.data(), space.as_ref(), file);
				LessonModel::new(feed.data(), space.as_ref(), frame_ref, lesson, dock_width, ideas)
			})
		};

		let Some(sp_id) = space else {
			return Rc::new(move |room, _, window, cx| quiet::lesson(&lesson_model, room, window, cx));
		};
		let progress_model = self.build_progress_model(&sp_id, frame, cx);
		let ns = ElementId::Name(format!("space:{sp_id}").into());
		// Both of a space chat's layouts keep what they hold from frame to frame in its space's name,
		// so its parts carry on as the page crosses `TWO_COL_AT`.
		Rc::new(move |room, outgoing, window, cx| window.with_element_namespace(ns.clone(), |window| render_space_chat(&lesson_model, &progress_model, room, outgoing, window, cx)))
	}
}

fn render_space_chat(
	lesson_model: &LessonModel,
	progress_model: &ProgressModel,
	room: Room,
	outgoing: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let kept_items = lesson_model.kept_items(cx);
	let (has_active_plan, problem_id, over_chat, chat, open_chat) = {
		let page = lesson_model.page.read(cx);
		// What the column keeps from frame to frame is its chat's own, so another chat's plan never moves into this one's.
		let chat = ElementId::Name(format!("chat:{}", page.chat_id.as_deref().unwrap_or_default()).into());
		(
			page.has_active_plan(),
			page.homework.open_problem.as_ref().map(|p| p.tool_call_id.clone()),
			matches!(page.enlarged, Some((Enlarged::Problem, ..))),
			chat,
			page.chat_id.clone(),
		)
	};
	// The column shows only while it has something: a plan or problem, an open file, a deadline or
	// the teacher's question, or kept takeaways.
	let shown = progress_model.shown.ready();
	let live_file = shown.and_then(|shown| quiet::open_right_file(progress_model, shown));
	// Kept takeaways stand at the top of Deadlines once a plan ends, so they give it something too.
	let has_deadlines = progress_model.deadlines_have_something() || (!has_active_plan && !kept_items.is_empty());
	let has_something = has_active_plan || live_file.is_some() || has_deadlines;
	// Under `TWO_COL_AT` the column glides out, and the chat stands alone once it has gone, so the
	// chat's width and place glide across the line.
	let wide = fits_two_columns(room.size.width, cx);
	let right_room = RightRoom::of(has_something && wide, window, cx);
	if !wide && !right_room.shows() {
		return quiet::lesson(lesson_model, room, window, cx);
	}
	let plan_data = lesson_model.plan_for_right(cx).map(|snap| build_right_plan(snap, &lesson_model.page, cx));
	let accent = cx.look().tokens.spot(Some(progress_model.space.color_index));
	// The problem's card is built only for the Plan tab, and never while it shows over the chat.
	let card = |plan_tab: bool, window: &mut Window, cx: &mut App| (plan_tab && !over_chat).then(|| problem_card(&lesson_model.page, accent, window, cx)).flatten();
	glide_plan_to_new_problem(problem_id, &progress_model.side_scroll, window, cx);

	// What it showed last frame stays drawn while its room glides shut: the file closed as it went
	// here, and the ended plan in `right_workspace_column`.
	let last_file = window.use_keyed_state("ow-right:last-file", cx, |_, _| None);
	let shown_file = if has_something { live_file } else { last_file.read(cx).clone() };
	last_file.update(cx, |last, _| *last = if right_room.shows() { shown_file.clone() } else { None });
	let open_file = shown_file.as_ref().map(|(open, name)| {
		let hovered_page = lesson_model.hovered_citation_page(Some(&open.file_id), cx);
		let quoted = lesson_model.page.read(cx).panels.quoted.as_ref().and_then(|quoted| quoted.on_file(&open.file_id));
		quiet::space_right_file_data(progress_model, (open, name.clone()), has_active_plan, (hovered_page, quoted))
	});
	let tab = resolve_right_tab(progress_model.right_tab, has_active_plan, open_file.is_some(), has_deadlines);
	if !outgoing && right_room.open() {
		progress_model.page.update(cx, |page, _| page.side_shown(&chat, tab));
	}
	let pad = page_pad(room.size.width, window.viewport_size().width - room.size.width, window, cx);
	let widths = right_room.pair(room, pad, wide, window, cx);
	let room_h = f32::from(room.size.height) - 2. * pad;
	let chat_scroll = lesson_model.page.read(cx).column.clone();
	let switcher_h = right_switcher_height(has_active_plan || !right_room.open(), open_file.is_some(), has_deadlines, cx);
	let bottom_pad = right_cards_bottom_pad(true, cx);
	let (tall, right) = window.with_element_namespace(chat.clone(), |window| {
		// Chat-scoped height of non-map cards in the Plan tab (never includes the inline plan map).
		let non_map_h = window.use_keyed_state("ow-right:non-map-h", cx, |_, _| Rc::new(Cell::new(None::<f32>))).read(cx).clone();
		if tab != RightTab::Plan {
			cancel_plan_drag(window, cx);
		}
		let is_plan_dragging = plan_drag_active(window, cx);
		let right_height = match tab {
			RightTab::File => RightHeight::Whole,
			RightTab::Plan => RightHeight::PlanNeeded(if is_plan_dragging { None } else { non_map_h.get().map(|h| switcher_h + h + bottom_pad) }),
			RightTab::Deadlines => RightHeight::Scroll(&progress_model.side_scroll),
		};
		// Compute `tall` before building `right` so the inline plan map sees this frame's exact room.
		let tall = pair_tall(&chat_scroll, right_height, right_room, room_h, window, cx);
		let plan_viewport_h = tall.map(|t| (t - switcher_h).max(0.));
		let plan_size = progress_model.frame.read(cx).plan_card_size();
		let right = right_room.shows().then(|| {
			let problem = card(tab == RightTab::Plan, window, cx);
			let deadlines_body = shown.map_or_else(|| div().into_any_element(), |shown| quiet::space_right_deadlines_body(progress_model, shown, open_chat.as_ref(), window, cx));
			let (tab_frame, tab_space) = (progress_model.frame.clone(), progress_model.space.id.clone());
			let on_select_tab = Rc::new(move |tab: RightTab, _: &mut Window, cx: &mut App| tab_frame.update(cx, |f, cx| f.select_right_tab(tab_space.clone(), tab, cx)));
			let size_frame = progress_model.frame.clone();
			let on_plan_size: OnPlanSize = Rc::new(move |size: PlanCardSize, _: &mut Window, cx: &mut App| size_frame.update(cx, |f, cx| f.set_plan_card_size(size, cx)));
			let model = RightWorkspaceModel {
				workspace_key: progress_model.space.id.clone(),
				space_color: Some(progress_model.space.color_index),
				active_tab: progress_model.right_tab,
				plan: plan_data,
				has_plan: has_active_plan,
				problem,
				kept: &kept_items,
				open_file,
				deadlines_body,
				has_deadlines,
				leaving: !right_room.open(),
				urgent_deadline_badge: shown.and_then(|shown| shown.urgent_deadline_badge.clone()),
				on_select_tab,
				scroll: &progress_model.side_scroll,
				scrollable: true,
				plan_viewport_h,
				non_map_h: Some(&non_map_h),
				plan_size,
				on_plan_size,
			};
			right_workspace_column(model, window, cx)
		});
		(tall, right)
	});

	let middle = middle_chat_for_shell(lesson_model, room, widths.chat, right_room.open(), wide, window, cx);
	let shell = chat_columns(ChatColumns { room, pad, widths, tall, middle, right_room, right }, window, cx);
	let lesson_over = (!outgoing).then(|| lesson_model.page.update(cx, |page, cx| page.enlarged_over(room.size.height, window, cx))).flatten();
	let lesson_over = lesson_over.or_else(|| (!outgoing).then(|| problem_over(&lesson_model.page, accent, room.size.height, window, cx)).flatten());
	let over = if !outgoing { quiet::progress_overlays(progress_model, room.size.height, window, cx) } else { Vec::new() };
	wrap_lesson_workspace(room, shell, lesson_over, over)
}

/// A new problem brings the Plan tab back to its top, where its card stands: the tab glides there.
fn glide_plan_to_new_problem(problem_id: Option<SharedString>, side_scroll: &gpui_kit::ScrollHandle, window: &mut Window, cx: &mut App) {
	let to_top = window.use_keyed_state("lesson:plan-to-top", cx, |_, _| Glide::default()).read(cx).clone();
	let seen_problem = window.use_keyed_state("lesson:plan-problem", cx, |_, _| problem_id.clone());
	if *seen_problem.read(cx) != problem_id {
		if problem_id.is_some() {
			to_top.to(px(0.));
		}
		seen_problem.update(cx, |seen, _| *seen = problem_id);
	}
	to_top.drive(side_scroll, window, cx);
}

/// The chat's sheet, `chat` wide as its column stands in the pair this frame.
fn middle_chat_for_shell(lesson_model: &LessonModel, room: Room, chat: f32, right_has_something: bool, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let mut middle_size = room.size;
	middle_size.width = px(chat);
	quiet::lesson_middle_sheet(lesson_model, Room::of(middle_size), right_has_something, wide, window, cx)
}

/// The page: the chat's `shell`, and what stands over it.
fn wrap_lesson_workspace(room: Room, shell: AnyElement, lesson_over: Option<AnyElement>, extra_over: Vec<AnyElement>) -> AnyElement {
	div()
		.id(reg_fills(&format!("lesson:{}", room.width.name()), "fills the page area for the chat workspace"))
		.relative()
		.size_full()
		.child(shell)
		.children(lesson_over)
		.children(extra_over)
		.test_support()
		.into_any_element()
}

fn build_right_plan(snap: LessonPlanSnapshot, lesson_page: &Entity<LessonPage>, cx: &App) -> RightPlanData {
	let steps: Vec<RightPlanStep> = snap
		.steps
		.iter()
		.enumerate()
		.map(|(idx, title)| {
			let current = snap.current == Some(idx);
			let done = !current && snap.visited.get(idx).copied().unwrap_or(false);
			let jump = snap.jumps.get(idx).and_then(|j| j.as_ref());
			RightPlanStep {
				id: SharedString::from(format!("step-{idx}")),
				title: title.clone(),
				done,
				current,
				jump_to: jump.map(|j| j.to.clone()),
				graded_right: jump.and_then(|j| j.right),
			}
		})
		.collect();

	let problems: Vec<RightHomeworkItem> = snap
		.problems
		.iter()
		.map(|item| RightHomeworkItem {
			number: item.number.clone(),
			title: item.title.clone(),
			done: item.done,
			open: snap.open_problem_number.as_ref() == Some(&item.number),
		})
		.collect();

	let map_page = lesson_page.clone();
	let on_map: Option<OnPress> = Some(Rc::new(move |window: &mut Window, cx: &mut App| {
		map_page.update(cx, |page, cx| page.enlarge(Enlarged::Plan, window, cx));
	}));
	let jump_page = lesson_page.clone();
	let on_jump_step = Some(Rc::new(move |to: SharedString, _: &mut Window, cx: &mut App| {
		jump_page.update(cx, |page, cx| page.reveal_answer(to, cx));
	}) as crate::kit::one_window::files_column::KeyCallback);
	let pick_page = lesson_page.clone();
	let on_pick_problem = Some(Rc::new(move |number: SharedString, window: &mut Window, cx: &mut App| {
		pick_page.update(cx, |page, cx| page.pick_problem(number, window, cx));
	}) as crate::kit::one_window::files_column::KeyCallback);

	RightPlanData {
		steps,
		links: snap.links,
		done: snap.done,
		total: snap.steps.len(),
		current: snap.current,
		is_homework: snap.is_homework,
		problems,
		problems_blocked: lesson_page.read(cx).problem_blocked(),
		on_map,
		on_jump_step,
		on_pick_problem,
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::collections::HashMap;
	use std::time::Duration;

	use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
	use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Entity, HeadlessAppContext, Pixels, SharedString, px, size};
	use gs_base::clock;
	use gs_base::time::{DAY_MS, HOUR_MS, iso};
	use gs_core::contracts::chat::ChatKind;
	use gs_core::spaces::today_note::local_day;
	use gs_json::json;

	use super::{LessonPage, LessonPlanSnapshot, build_right_plan};
	use crate::derive::search::LessonSummary;
	use crate::frame::Frame;
	use crate::headless;
	use crate::kit::one_window::{COL_GAP, RIGHT_COL_W, SHELL_PAD};
	use crate::look::quiet::chat_widest;
	use crate::kit::{ctl, reg};
	use crate::pages::lesson::CitationOpened;
	use crate::pages::Place;
	use crate::records::Read;
	use crate::records::agent_models::AgentModels;
	use crate::records::deadlines::Deadlines;
	use crate::records::feed::Snapshot;
	use crate::records::files::{FilePreviewData, parse_space_file};
	use crate::records::lesson::{KeptItem, LessonPlan, LessonRecord, PlanStep};
	use crate::records::lesson_items::RecordItem;
	use crate::records::progress::{SpaceProgress, SpaceProgressExtras};
	use crate::records::spaces::Space;
	use crate::sound::SoundSettings;
	use crate::view_state::{OpenRightFile, RightTab};

	fn sample_snapshot() -> Snapshot {
		let now = clock::now_ms();
		let day = |offset: i64| local_day(now + offset * DAY_MS);
		let spaces = vec![
			Space::from_summary(&json!({ "id": "spc_prob", "name": "Probability", "color": 3, "linkedFolder": "/tmp/prob" })),
			Space::from_summary(&json!({ "id": "spc_os", "name": "Operating Systems", "color": 1 })),
		];
		let open_dl = [json!({ "id": "dl_mid", "spaceId": "spc_prob", "spaceName": "Probability", "name": "Midterm 2", "kind": "exam", "date": day(3) })];
		let files = vec![parse_space_file(&json!({
			"id": "f_l1", "name": "Lecture 04: Bayes Rule.pdf", "relPath": "Lecture 04: Bayes Rule.pdf",
			"kind": "lecture", "origin": "folder", "status": "ready", "addedAt": iso(now - HOUR_MS)
		}))];
		let prog = SpaceProgress::from_payload(&json!({
			"overall": { "counts": { "strong": 4, "shaky": 2, "weak": 1, "untested": 1 } },
			"files": [{}],
			"deadlines": [{ "id": "dl_mid", "date": day(3), "daysUntil": 3, "ready": 0.65 }]
		}))
		.with_record(None, None, SpaceProgressExtras { space_files: files, ..Default::default() });
		let mut progress = HashMap::new();
		progress.insert(SharedString::from("spc_prob"), Read::Ready(prog));
		progress.insert(SharedString::from("spc_os"), Read::Ready(SpaceProgress::default()));
		let lessons = vec![
			LessonSummary { id: "chat_sp".into(), title: "Bayes rule check".into(), space_id: Some("spc_prob".into()), updated_at: iso(now - HOUR_MS).into(), folder: None },
			LessonSummary { id: "chat_os".into(), title: "Paging".into(), space_id: Some("spc_os".into()), updated_at: iso(now - 3 * HOUR_MS).into(), folder: None },
			LessonSummary { id: "chat_loose".into(), title: "General study plan".into(), space_id: None, updated_at: iso(now - 2 * HOUR_MS).into(), folder: None },
		];
		Snapshot {
			spaces: Read::Ready(spaces),
			deadlines: Read::Ready(Deadlines::from_lists(&open_dl, &[], &[])),
			progress,
			teacher: Read::Ready("Quigley".into()),
			sounds: SoundSettings::default(),
			lessons: Read::Ready(lessons),
			models: AgentModels::default(),
		}
	}

	fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		for _ in 0..8 {
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			cx.background_executor.advance_clock(Duration::from_millis(80));
		}
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}

	fn open_frame(w: f32, h: f32, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
		open_showing(sample_snapshot(), w, h, place)
	}

	fn open_showing(snapshot: Snapshot, w: f32, h: f32, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(w), px(h)), |window, cx| cx.new(|cx| Frame::fixed(snapshot, window, cx)));
		cx.update(|cx| frame.update(cx, |f, cx| f.open_at(place, cx)));
		settle(&mut cx, window);
		(cx, window, frame)
	}

	fn region_w(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> Option<f32> {
		cx.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.find(|el| matches!(el.path().last(), Some(gpui_kit::ElementId::Name(name)) if name.starts_with(prefix)))
				.map(|el| f32::from(el.bounds().size.width))
		})
		.unwrap()
	}

	fn chat_record(id: &str, title: &str, space_id: Option<&str>, plan_running: bool) -> LessonRecord {
		let plan = if plan_running {
			LessonPlan {
				steps: vec![
					PlanStep { id: "s1".into(), title: "Prior and likelihood".into(), jump: None, visited: true },
					PlanStep { id: "s2".into(), title: "Bayes inversion".into(), jump: None, visited: false },
					PlanStep { id: "s3".into(), title: "Base rate traps".into(), jump: None, visited: false },
				],
				done: 1,
				current: Some(1),
				links: Vec::new(),
			}
		} else {
			LessonPlan::default()
		};
		LessonRecord {
			id: SharedString::from(id.to_owned()),
			title: SharedString::from(title.to_owned()),
			space_id: space_id.map(|s| SharedString::from(s.to_owned())),
			deadline_id: None,
			kind: ChatKind::Chat,
			plan_running,
			must_answer_first: false,
			plan,
			items: vec![
				RecordItem::Learner("Walk me through Bayes rule.".into(), Vec::new()),
				RecordItem::Teacher("Start with the joint probability P(A and B) = P(A|B) P(B).".into()),
			],
			kept: if plan_running {
				vec![KeptItem {
					tool_call_id: "k1".into(),
					node_id: "n1".into(),
					phrase: Some("Bayes rule".into()),
					text: "Posterior is proportional to prior times likelihood.".into(),
					analogy: None,
					source: None,
				}]
			} else {
				Vec::new()
			},
			pending: None,
			at_end: false,
			unstarted: false,
			teacher_spoke: true,
			after_give_up: false,
			open_problem: false,
			sheet_labels: HashMap::new(),
		}
	}

	/// Shows the space's chat as saved, with its plan running or not.
	fn show_space_chat(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, plan_running: bool) {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), plan_running), false, cx);
				cx.notify();
			});
		});
		settle(cx, window);
	}

	/// The page of a lesson that stands at its third step, whose teacher passed over the first.
	fn skipping_lesson(running: bool) -> (HeadlessAppContext, Entity<LessonPage>) {
		let (mut cx, _, frame) = open_frame(1440., 900., Place::SavedLesson("chat_sp".into()));
		let mut record = chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), true);
		(record.plan.current, record.plan_running, record.at_end) = (Some(2), running, !running);
		for (at, step) in record.plan.steps.iter_mut().enumerate() {
			step.visited = at == 1;
		}
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
		(cx, page)
	}

	fn titles(steps: &[SharedString]) -> Vec<String> {
		steps.iter().map(ToString::to_string).collect()
	}

	#[test]
	fn a_step_the_teacher_passed_over_is_not_marked_done() {
		let (mut cx, page) = skipping_lesson(true);
		let (done, focus) = cx.update(|cx| {
			let lesson = page.read(cx);
			let snap = LessonPlanSnapshot {
				steps: lesson.plan_steps.clone(),
				jumps: lesson.plan_jumps.clone(),
				links: Vec::new(),
				visited: lesson.plan_visited.clone(),
				done: lesson.done,
				current: lesson.current,
				is_homework: false,
				problems: Vec::new(),
				open_problem_number: None,
			};
			let done: Vec<bool> = build_right_plan(snap, &page, cx).steps.iter().map(|step| step.done).collect();
			(done, lesson.sky_focus())
		});
		assert_eq!(done, [false, true, false]);
		assert_eq!(titles(&focus.done_steps), ["Bayes inversion"]);
		assert_eq!(focus.active_step.as_deref(), Some("Base rate traps"));
	}

	#[test]
	fn a_finished_lesson_keeps_its_last_topic_lit_on_the_graph() {
		let (mut cx, page) = skipping_lesson(false);
		let focus = cx.update(|cx| page.read(cx).sky_focus());
		assert_eq!(titles(&focus.done_steps), ["Bayes inversion", "Base rate traps"]);
		assert!(focus.active_step.is_none());
	}

	#[test]
	fn a_passed_exam_beside_the_chat_offers_no_study_key() {
		// The teacher refuses to study for a deadline whose moment has passed. Homework goes on past it.
		for (kind, day_offset, studied) in [("exam", 3, true), ("exam", -1, false), ("homework", -1, true)] {
			let mut cx = headless::context();
			let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
				let date = local_day(clock::now_ms() + day_offset * DAY_MS);
				let deadline = json!({ "id": "dl_mid", "spaceId": "spc_prob", "spaceName": "Probability", "name": "Midterm 2", "kind": kind, "date": date });
				let snapshot = Snapshot { deadlines: Read::Ready(Deadlines::from_lists(&[deadline], &[], &[])), ..sample_snapshot() };
				cx.new(|cx| Frame::fixed(snapshot, window, cx))
			});
			cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::SavedLesson("chat_sp".into()), cx)));
			settle(&mut cx, window);
			let page = cx.update(|cx| frame.read(cx).lesson().clone());
			cx.update(|cx| page.update(cx, |page, cx| page.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false), false, cx)));
			settle(&mut cx, window);
			let shows = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("progress", thing)).is_some()).unwrap();
			assert!(shows(&mut cx, "featured-deadline"), "{kind} {day_offset} days away is missing beside the chat");
			assert_eq!(shows(&mut cx, "featured-study"), studied, "{kind} {day_offset} days away");
		}
	}

	#[test]
	fn the_study_key_stands_away_beside_the_chat_it_would_go_on_with() {
		// "chat_sp" is the chat on screen.
		for (kind, field, going_on, offered) in [
			("exam", "continueStudy", json!({ "chatId": "chat_sp" }), false),
			("exam", "continueStudy", json!({ "chatId": "chat_other" }), true),
			("homework", "continueHomework", json!("chat_sp"), false),
			("homework", "continueHomework", json!("chat_other"), true),
		] {
			let mut cx = headless::context();
			let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
				let date = local_day(clock::now_ms() + 3 * DAY_MS);
				let deadline = json!({ "id": "dl_mid", "spaceId": "spc_prob", "spaceName": "Probability", "name": "Midterm 2", "kind": kind, "date": date });
				let mut row = json!({ "id": "dl_mid", "date": date, "daysUntil": 3 });
				row.try_set(field, going_on.clone()).unwrap();
				let mut snapshot = Snapshot { deadlines: Read::Ready(Deadlines::from_lists(&[deadline], &[], &[])), ..sample_snapshot() };
				snapshot.progress.insert("spc_prob".into(), Read::Ready(SpaceProgress::from_payload(&json!({ "deadlines": [row] }))));
				cx.new(|cx| Frame::fixed(snapshot, window, cx))
			});
			cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::SavedLesson("chat_sp".into()), cx)));
			settle(&mut cx, window);
			let page = cx.update(|cx| frame.read(cx).lesson().clone());
			cx.update(|cx| page.update(cx, |page, cx| page.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false), false, cx)));
			settle(&mut cx, window);
			let shows = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("progress", thing)).is_some()).unwrap();
			assert!(shows(&mut cx, "featured-deadline"), "{kind} is missing beside the chat");
			assert_eq!(shows(&mut cx, "featured-study"), offered, "{kind} going on with {going_on:?}");
		}
	}

	#[test]
	fn chat_workspace_wires_plan_auto_reveal_citation_open_end_plan_and_no_space_and_narrow_layouts() {
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_sp".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false), false, cx));
		});
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Deadlines);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_some(), "the space's deadline brings the right column");

		// Start a plan: its Plan tab is picked.
		show_space_chat(&mut cx, window, &frame, true);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Plan);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:switcher")).is_some()).unwrap());
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:plan")).is_some()).unwrap());
		headless::save_picture(&mut cx, window, "p3-w2-space-chat-plan-1440");

		// Manually switch to Deadlines while plan runs; next turn must NOT fight the user.
		cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab("spc_prob".into(), RightTab::Deadlines, cx)));
		settle(&mut cx, window);
		show_space_chat(&mut cx, window, &frame, true);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Deadlines, "manual tab choice is respected mid-plan");

		// Seed PDF preview and emit CitationOpened from LessonPage -> opens File tab at page 4.
		cx.update(|cx| {
			let files = frame.read(cx).files().clone();
			let mut pages = HashMap::new();
			pages.insert(("f_l1".into(), 4), std::sync::Arc::from(&include_bytes!("../layout_check/fixtures/page-12.png")[..]));
			files.update(cx, |f, cx| {
				f.set_preview_fixture(
					"spc_prob".into(),
					"f_l1".into(),
					FilePreviewData::Pdf { name: "Lecture 04: Bayes Rule.pdf".into(), page_count: 10, aspect: 1.33 },
					4,
					pages,
					cx,
				);
			});
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |_, cx| {
				cx.emit(CitationOpened {
					workspace_key: "spc_prob".into(),
					file: OpenRightFile { file_id: "f_l1".into(), page: 4, opened_from_chat: true },
				});
			});
		});
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::File);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().open_right_file("spc_prob").map(|f| f.page)), Some(4));
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-file:view")).is_some()).unwrap());
		headless::save_picture(&mut cx, window, "p3-w2-space-chat-file-1440");

		// A plan that ends while the learner reads Deadlines leaves them there, though a file is open.
		cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab("spc_prob".into(), RightTab::Deadlines, cx)));
		for plan_running in [false, true] {
			show_space_chat(&mut cx, window, &frame, plan_running);
			let kept_or_brought = if plan_running { RightTab::Plan } else { RightTab::Deadlines };
			assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), kept_or_brought, "plan running: {plan_running}");
		}

		// End plan with open file -> switches to File; closing file returns to Deadlines.
		cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab("spc_prob".into(), RightTab::Plan, cx)));
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.open_dialog(crate::pages::lesson_panels::LessonDialogKind::EndPlan, window, cx);
				p.confirm_dialog(window, cx);
			});
		})
		.unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::File, "End plan falls back to File when open");
		cx.update(|cx| frame.update(cx, |f, cx| f.close_right_file("spc_prob".into(), false, cx)));
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Deadlines);

		// A chat in no space with a plan at 1440 is drawn alone: no side columns, its plan in the bar
		// over the chat.
		let (mut cx_h, win_h, frame_h) = open_frame(1440., 900., Place::SavedLesson("chat_loose".into()));
		cx_h.update(|cx| {
			let lesson = frame_h.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_loose", "General study plan", None, true), false, cx);
				cx.notify();
			});
		});
		settle(&mut cx_h, win_h);
		assert!(cx_h.update_window(win_h, |_, window, _| window.try_find(reg("lesson:narrow-plan-bar")).is_some()).unwrap());
		assert!(region_w(&mut cx_h, win_h, "reg:sidebar|").is_none());
		assert!(region_w(&mut cx_h, win_h, "reg:ow:lesson:right|").is_none());
		assert!(!cx_h.update_window(win_h, |_, window, cx| frame_h.read(cx).has_right_column(window, cx)).unwrap());
		headless::save_picture(&mut cx_h, win_h, "p3-w2-unsorted-chat-plan-1440");

		// Narrow (< 960) chat renders standalone sheet with narrow_plan_bar and no right column.
		let (mut cx_n, win_n, frame_n) = open_frame(720., 800., Place::SavedLesson("chat_sp".into()));
		cx_n.update(|cx| {
			let lesson = frame_n.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), true), false, cx);
				cx.notify();
			});
		});
		settle(&mut cx_n, win_n);
		assert!(cx_n.update_window(win_n, |_, window, _| window.try_find(reg("lesson:narrow-plan-bar")).is_some()).unwrap());
		assert!(region_w(&mut cx_n, win_n, "reg:ow:lesson:right|").is_none());
		headless::save_picture(&mut cx_n, win_n, "p3-w2-space-chat-narrow-720");
	}

	#[test]
	fn the_right_column_shows_only_while_it_has_something() {
		// A space with no deadline, file or plan: the chat stands alone.
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_os".into()));
		let apply = |cx: &mut HeadlessAppContext, plan: bool| {
			cx.update(|cx| {
				let lesson = frame.read(cx).lesson().clone();
				// With no takeaway kept, which would keep the column once the plan ends.
				let record = LessonRecord { kept: Vec::new(), ..chat_record("chat_os", "Paging", Some("spc_os"), plan) };
				lesson.update(cx, |p, cx| {
					p.apply_record(record, false, cx);
					cx.notify();
				});
			});
		};
		apply(&mut cx, false);
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_none(), "a right column with nothing in it shows");
		headless::save_picture(&mut cx, window, "space-chat-alone-1440");

		// A plan brings it, gliding in on frames it asks for itself, halfway there in the middle.
		apply(&mut cx, true);
		let (frames, mid) = glide(&mut cx, window, "in");
		assert!(frames > 0 && frames < 45, "the right column's glide in did not wake its own frames, or never came to rest: {frames}");
		assert!(mid > 15. && mid < RIGHT_COL_W - 15., "the right column did not glide in: {mid} wide in the middle");
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_some(), "a plan did not bring the right column");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:switcher")).is_none()).unwrap(), "a column with only its plan shows a tab switcher");

		// Ending the plan takes it away again: it glides shut with the ended plan still drawn in it.
		cx.update_window(window, |_, window, cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.open_dialog(crate::pages::lesson_panels::LessonDialogKind::EndPlan, window, cx);
				p.confirm_dialog(window, cx);
			});
		})
		.unwrap();
		apply(&mut cx, false);
		let (frames, mid) = glide(&mut cx, window, "out");
		assert!(frames > 0 && frames < 45, "the right column's glide out did not wake its own frames, or never came to rest: {frames}");
		assert!(mid > 15. && mid < RIGHT_COL_W - 15., "the right column did not glide out: {mid} wide in the middle");
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_none(), "the right column stayed with nothing left in it");
	}

	#[test]
	fn an_interview_with_no_date_shows_in_the_right_column() {
		let mut snapshot = sample_snapshot();
		let extras = SpaceProgressExtras { waiting_interview: Some("Larkspur onsite".into()), ..Default::default() };
		snapshot.progress.insert("spc_os".into(), Read::Ready(SpaceProgress::default().with_record(None, None, extras)));
		let (mut cx, window, frame) = open_showing(snapshot, 1440., 900., Place::SavedLesson("chat_os".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(chat_record("chat_os", "Paging", Some("spc_os"), false), false, cx));
		});
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_some(), "the interview did not bring the right column");
		let card = region(&mut cx, window, "reg:progress:deadlines-card");
		let row = region(&mut cx, window, "reg:progress:waiting-interview");
		assert!(card.contains(&row.origin) && card.contains(&row.bottom_right()), "the interview's row is not inside its card: {row:?} in {card:?}");
		let name = region(&mut cx, window, "txt:progress:waiting-interview-name");
		let date = region(&mut cx, window, "txt:progress:waiting-interview-date");
		let how = region(&mut cx, window, "txt:progress:waiting-interview-how");
		assert!(name.right() <= date.left() && date.right() <= row.right(), "the name and its date lie over each other: {name:?} and {date:?}");
		assert!(how.top() >= name.bottom() && how.bottom() <= row.bottom(), "how to give the date is not under the name: {how:?} and {name:?}");
		headless::save_picture(&mut cx, window, "space-chat-waiting-interview-1440");
	}

	fn region(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> Bounds<Pixels> {
		cx.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.find(|el| matches!(el.path().last(), Some(gpui_kit::ElementId::Name(name)) if name.starts_with(prefix)))
				.map(|el| el.bounds())
		})
		.unwrap()
		.unwrap_or_else(|| panic!("{prefix} is not drawn"))
	}

	fn near(a: Pixels, b: Pixels) -> bool {
		(f32::from(a) - f32::from(b)).abs() < 1.
	}

	#[test]
	fn a_chat_in_a_space_stands_centered_alone_and_beside_its_right_column() {
		// Alone, the chat is one column at reading width in the middle of its page, the page's height.
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_os".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			let record = LessonRecord { kept: Vec::new(), ..chat_record("chat_os", "Paging", Some("spc_os"), false) };
			lesson.update(cx, |p, cx| p.apply_record(record, false, cx));
		});
		settle(&mut cx, window);
		let page = region(&mut cx, window, "reg:ow:lesson:wide|");
		let chat = region(&mut cx, window, "reg:ow:lesson:middle|");
		let widest = cx.update(|cx| chat_widest(cx));
		let pad = px(2. * SHELL_PAD);
		assert!(near(chat.size.width, px(widest)), "the chat stands {:?} wide, not its reading width {widest}", chat.size.width);
		assert!(near(chat.left() - page.left(), page.right() - chat.right()), "the chat is off the middle of its page: {chat:?} in {page:?}");
		assert!(near(chat.size.height, page.size.height - pad), "a chat alone is not the page's height: {chat:?} in {page:?}");
		headless::save_picture(&mut cx, window, "space-chat-centered-1440");

		// With its right column, the two stand in the middle together, as tall as they need.
		let (mut cx, window, frame) = open_frame(2200., 1300., Place::SavedLesson("chat_sp".into()));
		let apply = |cx: &mut HeadlessAppContext, items: Vec<RecordItem>| {
			cx.update(|cx| {
				let lesson = frame.read(cx).lesson().clone();
				let record = LessonRecord { items, ..chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false) };
				lesson.update(cx, |p, cx| p.apply_record(record, false, cx));
			});
		};
		apply(&mut cx, chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false).items);
		settle(&mut cx, window);
		let page = region(&mut cx, window, "reg:ow:lesson:very-wide|");
		let chat = region(&mut cx, window, "reg:ow:lesson:middle|");
		let right = region(&mut cx, window, "reg:ow:lesson:right|");
		assert!(near(chat.size.width, px(widest)) && near(right.size.width, px(RIGHT_COL_W)), "the pair's columns are {chat:?} and {right:?}");
		assert!(near(right.left() - chat.right(), px(COL_GAP)), "the right column stands {:?} from the chat", right.left() - chat.right());
		assert!(near(chat.left() - page.left(), page.right() - right.right()), "the pair is off the middle of its page: {chat:?} and {right:?} in {page:?}");
		// The right column's glass is its deadlines card, which stands inside the pair, level with the chat's top.
		let card = cx.update_window(window, |_, window, _| window.find(reg("progress:deadlines-card")).bounds()).unwrap();
		assert!(near(card.top(), chat.top()) && card.bottom() <= chat.bottom() + px(0.5), "the right column's glass is not inside the pair: {card:?} beside {chat:?}");
		assert!(chat.size.height < page.size.height - pad - px(40.) && chat.size.height >= px(959.), "a short pair is not as tall as its least: {chat:?} in {page:?}");
		assert!(near(chat.top() - page.top(), page.bottom() - chat.bottom()), "a short pair is off the middle of the page's height: {chat:?} in {page:?}");
		let plate = cx.update_window(window, |_, window, _| window.find(reg("lesson:plate-0")).bounds()).unwrap();
		assert!(plate.size.width > px(160.), "the learner's words are squeezed to {:?}", plate.size.width);
		headless::save_picture(&mut cx, window, "space-chat-pair-2200");

		// A long chat takes the page's whole height.
		let long = (0..40).map(|at| RecordItem::Teacher(format!("Step {at}: the posterior is the prior times the likelihood, over the evidence.").into())).collect();
		apply(&mut cx, long);
		settle(&mut cx, window);
		let chat = region(&mut cx, window, "reg:ow:lesson:middle|");
		assert!(near(chat.size.height, page.size.height - pad), "a long chat does not take the page's height: {chat:?} in {page:?}");

		// Under 960 wide it stands alone, at reading width in the middle of its page too.
		let (mut cx, window, frame) = open_frame(900., 800., Place::SavedLesson("chat_sp".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false), false, cx));
		});
		settle(&mut cx, window);
		let page = region(&mut cx, window, "reg:lesson:medium|");
		let sheet = region(&mut cx, window, "reg:lesson:sheet|");
		let plate = cx.update_window(window, |_, window, _| window.find(reg("lesson:plate-0")).bounds()).unwrap();
		assert!(near(sheet.size.width, px(widest)), "a narrow chat stands {:?} wide, not its reading width {widest}", sheet.size.width);
		assert!(near(sheet.left() - page.left(), page.right() - sheet.right()), "a narrow chat is off the middle of its page: {sheet:?} in {page:?}");
		assert!(plate.size.width > px(160.), "the learner's words are squeezed to {:?} under 960", plate.size.width);
	}

	/// Draws the next frame, 16 ms after the last.
	fn next_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(16));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
	}

	/// How many quads with some color the last frame painted wholly inside `bounds`.
	fn painted_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, bounds: Bounds<Pixels>) -> usize {
		cx.update_window(window, |_, window, _| {
			let inside = bounds.scale(window.scale_factor());
			let (left, top, right, bottom) = (inside.origin.x.0, inside.origin.y.0, inside.origin.x.0 + inside.size.width.0, inside.origin.y.0 + inside.size.height.0);
			window
				.painted_quads()
				.into_iter()
				.filter(|quad| {
					let b = quad.bounds;
					!quad.background.is_transparent() && b.origin.x.0 >= left && b.origin.y.0 >= top && b.origin.x.0 + b.size.width.0 <= right && b.origin.y.0 + b.size.height.0 <= bottom
				})
				.count()
		})
		.unwrap()
	}

	#[test]
	fn a_chat_opening_beside_its_right_column_never_jumps_to_its_height() {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(2200.), px(1300.)), |window, cx| cx.new(|cx| Frame::fixed(sample_snapshot(), window, cx)));
		// From a chat in another space, so this one's pair is drawn for the first time.
		cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::SavedLesson("chat_os".into()), cx)));
		settle(&mut cx, window);
		// The update draws the window as it ends: the chat's first frame, drawn unseen to measure it.
		cx.update(|cx| {
			frame.update(cx, |f, cx| {
				f.view_state.set_sidebar_open("spc_prob", false);
				f.open_at(Place::SavedLesson("chat_sp".into()), cx);
			});
		});
		let first = region(&mut cx, window, "reg:ow:lesson:middle|");
		assert_eq!(painted_in(&mut cx, window, first), 0, "the pair showed before it was measured: {first:?}");
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false), false, cx));
		});
		// Every frame it shows, the pair stands at most a glide's step from where it stood last.
		let mut last_seen: Option<Pixels> = None;
		for at in 0..40 {
			let chat = region(&mut cx, window, "reg:ow:lesson:middle|");
			if painted_in(&mut cx, window, chat) > 0 {
				if let Some(last) = last_seen {
					assert!((chat.size.height - last).abs() < px(120.), "frame {at}: the pair jumped from {last:?} to {:?} tall", chat.size.height);
				}
				last_seen = Some(chat.size.height);
			}
			next_frame(&mut cx, window);
		}
		settle(&mut cx, window);
		let page = region(&mut cx, window, "reg:ow:lesson:very-wide|");
		let chat = region(&mut cx, window, "reg:ow:lesson:middle|");
		assert!(chat.size.height < page.size.height - px(2. * SHELL_PAD + 40.), "the short pair did not come to stand in the middle: {chat:?} in {page:?}");
		assert!(last_seen.is_some_and(|last| near(last, chat.size.height)), "the pair still moved after 40 frames: {last_seen:?}, then {chat:?}");
	}

	#[test]
	fn a_chat_with_its_right_column_glides_across_the_two_column_line() {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(980.), px(800.)), |window, cx| cx.new(|cx| Frame::fixed(sample_snapshot(), window, cx)));
		cx.update(|cx| {
			frame.update(cx, |f, cx| {
				f.view_state.set_sidebar_open("spc_prob", false);
				f.open_at(Place::SavedLesson("chat_sp".into()), cx);
			});
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false), false, cx));
		});
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_some(), "980 wide, the chat has no right column to glide out");
		let resize = |cx: &mut HeadlessAppContext, w: f32| {
			let scale = cx
				.update_window(window, |_, window, _| {
					window.resize(size(px(w), px(800.)));
					window.scale_factor()
				})
				.unwrap();
			cx.simulate_window_scale_factor_change(window, scale);
		};
		// Each way across the line, the chat's sheet glides to its new place and width: over several
		// frames, none of which takes it most of its way there.
		for (w, way) in [(950., "under"), (980., "over")] {
			let mut sheets = vec![region(&mut cx, window, "reg:lesson:sheet|")];
			resize(&mut cx, w);
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
			for _ in 0..30 {
				sheets.push(region(&mut cx, window, "reg:lesson:sheet|"));
				next_frame(&mut cx, window);
			}
			let (first, last) = (sheets[0], sheets[sheets.len() - 1]);
			let (left_way, width_way) = ((last.left() - first.left()).abs(), (last.size.width - first.size.width).abs());
			assert!(left_way > px(60.), "going {way} 960 the chat did not move to its new place: {first:?} to {last:?}");
			let mut moving = 0;
			for (at, pair) in sheets.windows(2).enumerate() {
				let (left, width) = ((pair[1].left() - pair[0].left()).abs(), (pair[1].size.width - pair[0].size.width).abs());
				assert!(left < left_way * 0.6 && width < width_way * 0.6 + px(1.), "frame {at} going {way} 960: the chat jumped from {:?} to {:?}", pair[0], pair[1]);
				moving += usize::from(left > px(1.));
			}
			assert!(moving >= 4, "going {way} 960 the chat moved on only {moving} frames");
		}
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_some(), "back over 960 the right column did not come back");
	}

	/// Draws the frames the window asks for itself, 16 ms apart, until it rests: how many it drew,
	/// and the right column's width 112 ms in, with the column's plan drawn in it then.
	fn glide(cx: &mut HeadlessAppContext, window: AnyWindowHandle, way: &str) -> (usize, f32) {
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
		let (mut frames, mut mid) = (0, 0.);
		while frames < 45 && cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap() > 0 {
			frames += 1;
			cx.background_executor.advance_clock(Duration::from_millis(16));
			cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
			if frames == 7 {
				mid = region_w(cx, window, "reg:ow:lesson:right|").unwrap_or(0.);
				assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:plan")).is_some()).unwrap(), "the column's plan was not drawn in the middle of its glide {way}");
			}
		}
		(frames, mid)
	}

	/// The open file moved to the Trash closes, and a learner who reads Deadlines beside a running
	/// plan stays there; one who reads the file goes to the plan.
	#[test]
	fn a_file_that_leaves_its_space_moves_only_the_learner_who_reads_it() {
		for (picked, after) in [(RightTab::Deadlines, RightTab::Deadlines), (RightTab::File, RightTab::Plan)] {
			let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_sp".into()));
			show_space_chat(&mut cx, window, &frame, true);
			cx.update(|cx| {
				frame.update(cx, |f, cx| {
					f.open_right_file("spc_prob".into(), "f_l1".into(), 1, false, cx);
					f.select_right_tab("spc_prob".into(), picked, cx);
				});
			});
			settle(&mut cx, window);
			let no_files = |data: &mut Snapshot| {
				let Some(Read::Ready(progress)) = data.progress.get_mut(&SharedString::from("spc_prob")) else { panic!("the space's progress is read") };
				progress.space_files.clear();
			};
			cx.update(|cx| {
				let feed = frame.read(cx).feed().clone();
				feed.update(cx, |feed, cx| feed.change(no_files, cx));
			});
			settle(&mut cx, window);
			let (open, tab) = cx.update(|cx| {
				let view = frame.read(cx).view_state();
				(view.open_right_file("spc_prob").is_some(), view.right_tab("spc_prob"))
			});
			assert!(!open, "the file that left the space stayed open, with {picked:?} picked");
			assert_eq!(tab, after, "with {picked:?} picked");
		}
	}

	#[test]
	fn moving_an_open_planned_chat_in_no_space_into_a_space_reveals_its_plan_tab() {
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_move".into()));
		// Pre-set target space's right column on Deadlines so only Move-to-space triggers Plan.
		cx.update(|cx| {
			frame.update(cx, |f, cx| {
				f.view_state.set_right_tab("spc_prob", RightTab::Deadlines);
				cx.notify();
			});
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_move", "Moved plan chat", None, true), false, cx);
				cx.notify();
			});
		});
		settle(&mut cx, window);

		// Move the open planned chat from no space into `spc_prob`.
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_move", "Moved plan chat", Some("spc_prob"), true), false, cx);
				cx.notify();
			});
			frame.update(cx, |f, cx| f.sync_lesson_plan_right_column(cx));
		});
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Plan, "moving planned chat to Space must select Plan tab");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:plan")).is_some()).unwrap());
	}
}
