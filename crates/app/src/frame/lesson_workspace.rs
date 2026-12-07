//! Wide (`>= 960 pt`) 3-column chat workspace composer for `Place::SavedLesson(_)`, combining
//! `quiet::lesson_middle_sheet` with Space or Home left/right workspace columns, a right-column
//! mode switcher (`Plan / File / Deadlines`), enlarged overlays, and plan-start auto-reveal.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::Frame;
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY};
use crate::derive::plan_map::plan_branches;
use crate::kit::one_window::right_plan::{RightHomeworkItem, RightPlanData, RightPlanStep};
use crate::kit::one_window::right_switcher::{RightWorkspaceModel, right_workspace_column};
use crate::kit::one_window::{INLINE_BODY_PAD_X, TWO_COL_AT, ThreeColSpec, fits_three_columns, middle_inner_width, three_column_shell};
use crate::kit::reg_fills;
use crate::kit::writing_row::OnPress;
use crate::look::compose::Room;
use crate::look::quiet;
use crate::motion::travel::PageRenderer;
use crate::pages::Place;
use crate::pages::home::HomeModel;
use crate::pages::lesson::{Enlarged, LessonModel, LessonPage, LessonPlanSnapshot};
use crate::pages::progress::ProgressModel;
use crate::records::Read;
use crate::view_state::{HOME_WORKSPACE_KEY, RightTab, workspace_key};

impl Frame {
	/// Auto-reveals the right column on `RightTab::Plan` when an open chat transitions from having
	/// no active plan to having one (or moves into a new workspace with an active plan), and
	/// switches back to `File` or `Deadlines` when `End plan` closes it. Never overrides the
	/// learner's manual tab or visibility changes mid-plan.
	pub(super) fn sync_lesson_plan_right_column(&mut self, cx: &mut Context<Self>) {
		let Place::SavedLesson(place_chat_id) = self.place.shown().clone() else {
			self.lesson_plan_active = (None, None, false);
			return;
		};
		let (chat_id, has_active_plan) = {
			let page = self.lesson.read(cx);
			(page.chat_id.clone(), page.has_active_plan())
		};
		let space_id = self.lesson_space_id(&place_chat_id, cx);
		if let Some(sp_id) = &space_id {
			self.progress.update(cx, |progress, _| progress.open(sp_id));
		}
		let ws_key = SharedString::from(workspace_key(space_id.as_deref()).to_owned());
		let (prev_chat, prev_ws, prev_active) = &self.lesson_plan_active;
		let same_chat = prev_chat.as_ref() == chat_id.as_ref();
		let same_ws = prev_ws.as_ref() == Some(&ws_key);
		if has_active_plan && (!same_chat || !same_ws || !*prev_active) {
			self.view_state.set_right_open(&ws_key, true);
			self.view_state.set_right_tab(&ws_key, RightTab::Plan);
			self.changes.home += 1;
			self.changes.progress += 1;
			self.changes.lesson += 1;
			cx.notify();
		} else if !has_active_plan && same_chat && same_ws && *prev_active {
			let fallback = if self.view_state.state().open_right_file(&ws_key).is_some() {
				RightTab::File
			} else {
				RightTab::Deadlines
			};
			self.view_state.set_right_tab(&ws_key, fallback);
			self.changes.home += 1;
			self.changes.progress += 1;
			self.changes.lesson += 1;
			cx.notify();
		}
		self.lesson_plan_active = (chat_id, Some(ws_key), has_active_plan);
	}

	/// Builds the renderer closure for `Place::SavedLesson(id)`: wide (`>= TWO_COL_AT`) uses
	/// `three_column_shell` with the owning Space or Home side columns; narrow (`< TWO_COL_AT`)
	/// falls back to the standalone fixed-height flex chat sheet with the compact top plan bar.
	pub(super) fn lesson_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let space = self.lesson_space_id(id, cx);
		let lesson_model = {
			let (feed, changes) = (self.feed.read(cx), self.changes);
			let fv = changes.feed;
			let space_teacher = (fv.spaces, fv.teacher);
			let (lesson, open) = (self.lesson.clone(), self.activity.is_open());
			let dock_width = self.view_state.state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, 1200.);
			let dock_key = dock_width.map(|w| w.round() as i32);
			let frame_ref = frame.clone();
			self.models.lesson.of((space_teacher, fv.models, changes.lesson, space.clone(), open, dock_key), || {
				LessonModel::new(feed.data(), space.as_ref(), frame_ref, lesson, open, dock_width)
			})
		};

		if let Some(sp_id) = space {
			let progress_model = self.build_progress_model(&sp_id, frame, cx);
			let ns = ElementId::Name(format!("space:{sp_id}").into());
			return Rc::new(move |room, window, cx| {
				if room.size.width < px(TWO_COL_AT) {
					return quiet::lesson(&lesson_model, room, window, cx);
				}
				window.with_element_namespace(ns.clone(), |window| render_space_chat(&lesson_model, &progress_model, room, window, cx))
			});
		}

		let home_model = self.build_home_model(frame, cx);
		let home_right_tab = self.view_state.state().right_tab(HOME_WORKSPACE_KEY);
		Rc::new(move |room, window, cx| {
			if room.size.width < px(TWO_COL_AT) {
				return quiet::lesson(&lesson_model, room, window, cx);
			}
			render_home_chat(&lesson_model, &home_model, home_right_tab, room, window, cx)
		})
	}
}

fn render_space_chat(
	lesson_model: &LessonModel,
	progress_model: &ProgressModel,
	room: Room,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let three_col = fits_three_columns(room.size.width);
	let chat_id = lesson_model.chat_id(cx);
	let reading_file_id = lesson_model.reading_file_id(cx);
	let kept_items = lesson_model.kept_items(cx);
	let plan_data = lesson_model.plan_for_right(cx).map(|snap| build_right_plan(snap, &lesson_model.page, cx));
	let has_active_plan = plan_data.is_some();

	let (left, right) = match progress_model.shown.ready() {
		Some(shown) => {
			let left = three_col.then(|| {
				quiet::space_left_from_progress(progress_model, shown, chat_id.as_ref(), reading_file_id.as_ref(), true, window, cx)
			});
			let open_file_id = progress_model.open_right_file.as_ref().map(|f| &f.file_id);
			let hovered_page = lesson_model.hovered_citation_page(open_file_id, cx);
			let open_file = quiet::space_right_file_data(progress_model, shown, has_active_plan, hovered_page);
			let deadlines_body = quiet::space_right_deadlines_body(progress_model, shown, false, window, cx);
			let tab_frame = progress_model.frame.clone();
			let tab_space = progress_model.space.id.clone();
			let on_select_tab = Rc::new(move |tab: RightTab, _: &mut Window, cx: &mut App| {
				tab_frame.update(cx, |f, cx| f.select_right_tab(tab_space.clone(), tab, cx));
			});
			let right = right_workspace_column(
				RightWorkspaceModel {
					workspace_key: progress_model.space.id.clone(),
					space_color: Some(progress_model.space.color_index),
					active_tab: progress_model.right_tab,
					plan: plan_data,
					kept: &kept_items,
					open_file,
					deadlines_body,
					urgent_deadline_badge: shown.urgent_deadline_badge.clone(),
					on_select_tab,
					scroll: &progress_model.side_scroll,
					scrollable: true,
				},
				window,
				cx,
			);
			(left, Some(right))
		}
		None => {
			let right = plan_data.map(|plan| {
				let tab_frame = progress_model.frame.clone();
				let tab_space = progress_model.space.id.clone();
				let on_select_tab = Rc::new(move |tab: RightTab, _: &mut Window, cx: &mut App| {
					tab_frame.update(cx, |f, cx| f.select_right_tab(tab_space.clone(), tab, cx));
				});
				right_workspace_column(
					RightWorkspaceModel {
						workspace_key: progress_model.space.id.clone(),
						space_color: Some(progress_model.space.color_index),
						active_tab: RightTab::Plan,
						plan: Some(plan),
						kept: &kept_items,
						open_file: None,
						deadlines_body: div().into_any_element(),
						urgent_deadline_badge: None,
						on_select_tab,
						scroll: &progress_model.side_scroll,
						scrollable: true,
					},
					window,
					cx,
				)
			});
			(None, right)
		}
	};

	let middle = middle_chat_for_shell(lesson_model, room, progress_model.left_open && left.is_some(), progress_model.right_open && right.is_some(), window, cx);
	let shell = three_column_shell(
		ThreeColSpec {
			id: "lesson",
			room,
			max_w: None,
			left_open: progress_model.left_open,
			right_open: progress_model.right_open,
			left,
			middle,
			right,
		},
		window,
		cx,
	);
	let lesson_over = lesson_model.page.update(cx, |page, cx| page.enlarged_over(room.size.height, window, cx));
	let progress_over = quiet::progress_overlays(progress_model, room.size.height, window, cx);
	wrap_lesson_workspace(room, shell, lesson_over, progress_over)
}

fn render_home_chat(
	lesson_model: &LessonModel,
	home_model: &HomeModel,
	active_tab: RightTab,
	room: Room,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let three_col = fits_three_columns(room.size.width);
	let chat_id = lesson_model.chat_id(cx);
	let kept_items = lesson_model.kept_items(cx);
	let plan_data = lesson_model.plan_for_right(cx).map(|snap| build_right_plan(snap, &lesson_model.page, cx));

	let ready = matches!(home_model.ready, Read::Ready(()));
	let left = (three_col && ready && home_model.has_left).then(|| quiet::home_left_column(home_model, chat_id.as_ref(), window, cx));

	let show_right = plan_data.is_some() || !kept_items.is_empty() || (ready && home_model.has_right);

	let right = show_right.then(|| {
		let deadlines_body = if ready {
			quiet::home_right_deadlines_body(home_model, window, cx)
		} else {
			div().into_any_element()
		};
		let urgent_deadline_badge = ready.then(|| home_model.urgent_deadline_badge.clone()).flatten();
		let tab_frame = home_model.frame.clone();
		let on_select_tab = Rc::new(move |tab: RightTab, _: &mut Window, cx: &mut App| {
			tab_frame.update(cx, |f, cx| f.select_right_tab(SharedString::from(HOME_WORKSPACE_KEY), tab, cx));
		});
		right_workspace_column(
			RightWorkspaceModel {
				workspace_key: SharedString::from(HOME_WORKSPACE_KEY),
				space_color: None,
				active_tab,
				plan: plan_data,
				kept: &kept_items,
				open_file: None,
				deadlines_body,
				urgent_deadline_badge,
				on_select_tab,
				scroll: &home_model.right_scroll,
				scrollable: true,
			},
			window,
			cx,
		)
	});

	let middle = middle_chat_for_shell(lesson_model, room, home_model.left_open && left.is_some(), home_model.right_open && right.is_some(), window, cx);
	let shell = three_column_shell(
		ThreeColSpec {
			id: "lesson",
			room,
			max_w: None,
			left_open: home_model.left_open,
			right_open: home_model.right_open,
			left,
			middle,
			right,
		},
		window,
		cx,
	);
	let lesson_over = lesson_model.page.update(cx, |page, cx| page.enlarged_over(room.size.height, window, cx));
	wrap_lesson_workspace(room, shell, lesson_over, Vec::new())
}

fn middle_chat_for_shell(
	lesson_model: &LessonModel,
	room: Room,
	left_open: bool,
	right_open: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let mut middle_size = room.size;
	middle_size.width = px(middle_inner_width(room, left_open, right_open) + INLINE_BODY_PAD_X);
	quiet::lesson_middle_sheet(lesson_model, Room::of(middle_size), window, cx)
}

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
	let next_up_idx = snap
		.checkpoint
		.then(|| {
			snap.next_title
				.as_ref()
				.and_then(|nt| snap.steps.iter().position(|t| t == nt))
				.or_else(|| {
					(0..snap.steps.len()).find(|&i| {
						snap.current != Some(i) && !snap.visited.get(i).copied().unwrap_or(false) && i >= snap.done
					})
				})
		})
		.flatten();

	let steps: Vec<RightPlanStep> = snap
		.steps
		.iter()
		.enumerate()
		.map(|(idx, title)| {
			let next_up = next_up_idx == Some(idx);
			let current = snap.current == Some(idx) && !next_up;
			let done = !current && !next_up && (snap.visited.get(idx).copied().unwrap_or(false) || idx < snap.done);
			let jump = snap.jumps.get(idx).and_then(|j| j.as_ref());
			RightPlanStep {
				id: SharedString::from(format!("step-{idx}")),
				title: title.clone(),
				done,
				current,
				next_up,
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

	let show_map = plan_branches(snap.steps.len(), &snap.links);
	let map_page = lesson_page.clone();
	let on_map: Option<OnPress> = Some(Rc::new(move |window: &mut Window, cx: &mut App| {
		map_page.update(cx, |page, cx| page.enlarge(Enlarged::Plan, window, cx));
	}));
	let on_end_plan: Option<OnPress> = (!snap.is_homework).then(|| {
		let end_page = lesson_page.clone();
		Rc::new(move |_: &mut Window, cx: &mut App| {
			end_page.update(cx, LessonPage::end_plan);
		}) as OnPress
	});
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
		done: snap.done,
		total: snap.steps.len(),
		current: snap.current,
		at_checkpoint: snap.checkpoint,
		is_homework: snap.is_homework,
		problems,
		problems_blocked: lesson_page.read(cx).problem_blocked(),
		show_map,
		busy: snap.busy,
		on_map,
		on_end_plan,
		on_jump_step,
		on_pick_problem,
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::collections::HashMap;
	use std::time::Duration;

	use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
	use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, Focusable as _, HeadlessAppContext, SharedString, px, size};
	use gs_base::clock;
	use gs_base::time::{DAY_MS, HOUR_MS, iso};
	use gs_core::contracts::chat::ChatKind;
	use gs_core::spaces::today_note::local_day;
	use gs_json::json;

	use crate::derive::search::LessonSummary;
	use crate::frame::Frame;
	use crate::headless;
	use crate::kit::one_window::{LEFT_COL_W, RIGHT_COL_W};
	use crate::kit::{ctl, reg};
	use crate::pages::lesson::CitationOpened;
	use crate::pages::{Place, SpacePage};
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
	use crate::view_state::{HOME_WORKSPACE_KEY, OpenRightFile, RightTab};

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
			LessonSummary { id: "chat_sp".into(), title: "Bayes rule check".into(), space_id: Some("spc_prob".into()), updated_at: iso(now - HOUR_MS).into() },
			LessonSummary { id: "chat_home".into(), title: "General study plan".into(), space_id: None, updated_at: iso(now - 2 * HOUR_MS).into() },
		];
		Snapshot {
			spaces: Read::Ready(spaces),
			deadlines: Read::Ready(Deadlines::from_lists(&open_dl, &[], &[])),
			progress,
			no_space: Read::Ready(SpaceProgress::default()),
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
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(w), px(h)), |window, cx| cx.new(|cx| Frame::fixed(sample_snapshot(), window, cx)));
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
					source: None,
				}]
			} else {
				Vec::new()
			},
			pending: None,
			stop: None,
			unstarted: false,
			teacher_spoke: true,
			posed_problem: false,
			open_problem: false,
			sheet_labels: HashMap::new(),
		}
	}

	#[test]
	fn home_defaults_to_no_space_focuses_find_chats_and_folderless_space_uses_three_columns() {
		let (mut cx, window, frame) = open_frame(1440., 900., Place::Space { id: "spc_os".into(), page: SpacePage::Progress });
		let lw = region_w(&mut cx, window, "reg:ow:progress:left|").expect("folderless Space mounts left column");
		let rw = region_w(&mut cx, window, "reg:ow:progress:right|").expect("folderless Space mounts right column");
		assert!((lw - LEFT_COL_W).abs() < 1.5);
		assert!((rw - RIGHT_COL_W).abs() < 1.5);

		// Navigate Home after visiting a Space: the composer space must reset to No space.
		cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Home, cx)));
		settle(&mut cx, window);
		let ask_space = cx.update(|cx| frame.read(cx).ask_page().read(cx).space.clone());
		assert_eq!(ask_space, None, "Home arrival clears prior Space scope");
		assert_eq!(cx.update(|cx| frame.read(cx).new_chat_space_id(None, cx)), None, "Home defaults to No space");

		// Cmd+F on Home opens left column and focuses Home's inline Find chats input.
		cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_home_find(window, cx))).unwrap();
		settle(&mut cx, window);
		let filter_focused = cx.update_window(window, |_, window, cx| frame.read(cx).home.read(cx).chat_filter.read(cx).focus_handle(cx).is_focused(window)).unwrap();
		assert!(filter_focused, "open_home_find focuses Home's inline Find chats field");
	}

	#[test]
	fn chat_workspace_wires_plan_auto_reveal_citation_open_end_plan_and_home_and_narrow_layouts() {
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_sp".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), false), false, cx));
		});
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Deadlines);

		// Hide right column, then start a plan: must auto-reveal and select Plan.
		cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.toggle_right_column(window, cx))).unwrap();
		settle(&mut cx, window);
		assert!(!cx.update(|cx| frame.read(cx).view_state().right_open("spc_prob")));

		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), true), false, cx);
				cx.notify();
			});
		});
		settle(&mut cx, window);
		assert!(cx.update(|cx| frame.read(cx).view_state().right_open("spc_prob")), "starting a plan auto-reveals right column");
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Plan);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:switcher")).is_some()).unwrap());
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:plan")).is_some()).unwrap());
		headless::picture(&mut cx, window, "p3-w2-space-chat-plan-1440");

		// Manually switch to Deadlines while plan runs; next turn must NOT fight the user.
		cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab("spc_prob".into(), RightTab::Deadlines, cx)));
		settle(&mut cx, window);
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_sp", "Bayes rule check", Some("spc_prob"), true), false, cx);
				cx.notify();
			});
		});
		settle(&mut cx, window);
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
		headless::picture(&mut cx, window, "p3-w2-space-chat-file-1440");

		// End plan with open file -> switches to File; closing file returns to Deadlines.
		cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab("spc_prob".into(), RightTab::Plan, cx)));
		settle(&mut cx, window);
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.end_plan(cx));
		});
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::File, "End plan falls back to File when open");
		cx.update(|cx| frame.update(cx, |f, cx| f.close_right_file("spc_prob".into(), false, cx)));
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Deadlines);

		// Unspaced Home chat with active plan at 1440 uses Home left rail + right Plan switcher.
		let (mut cx_h, win_h, frame_h) = open_frame(1440., 900., Place::SavedLesson("chat_home".into()));
		cx_h.update(|cx| {
			let lesson = frame_h.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_home", "General study plan", None, true), false, cx);
				cx.notify();
			});
		});
		settle(&mut cx_h, win_h);
		assert_eq!(cx_h.update(|cx| frame_h.read(cx).view_state().right_tab(HOME_WORKSPACE_KEY)), RightTab::Plan);
		assert!(cx_h.update_window(win_h, |_, window, _| window.try_find(reg("ow-right:plan")).is_some()).unwrap());
		assert!(cx_h.update_window(win_h, |_, window, _| window.try_find(ctl("home", "new-chat")).is_some()).unwrap());
		headless::picture(&mut cx_h, win_h, "p3-w2-home-chat-plan-1440");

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
		headless::picture(&mut cx_n, win_n, "p3-w2-space-chat-narrow-720");
	}

	#[test]
	fn moving_open_planned_home_chat_to_space_reveals_target_plan_tab() {
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_move".into()));
		// Pre-set target space's right column closed on Deadlines so only Move-to-space triggers Plan.
		cx.update(|cx| {
			frame.update(cx, |f, cx| {
				f.view_state.set_right_open("spc_prob", false);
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
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab(HOME_WORKSPACE_KEY)), RightTab::Plan);
		assert!(!cx.update(|cx| frame.read(cx).view_state().right_open("spc_prob")));

		// Move the open planned chat from Home to Space `spc_prob`.
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| {
				p.apply_record(chat_record("chat_move", "Moved plan chat", Some("spc_prob"), true), false, cx);
				cx.notify();
			});
			frame.update(cx, |f, cx| f.sync_lesson_plan_right_column(cx));
		});
		settle(&mut cx, window);
		assert!(cx.update(|cx| frame.read(cx).view_state().right_open("spc_prob")), "moving planned chat to Space must auto-reveal right column");
		assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::Plan, "moving planned chat to Space must select Plan tab");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:plan")).is_some()).unwrap());
	}
}
