//! Layout gate and interactive checks for the Knowledge Graph page (`SpacePage::Graph` and
//! `Place::Graph`): constellation canvas, Find highlight, Topic & Fact panels, and the No-space
//! notes import empty state. All facts and deleting are checked in `screens_graph_facts.rs`.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px, size};
use gs_base::clock;
use gs_core::study::progress::TopicStatus;

use super::hover_contrast::hover_at;
use super::screens_graph_shapes::topic_on_screen;
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::pages::lesson_panels::LessonDialogKind;
use crate::pages::{Place, SpacePage};
use crate::records::graph::{GraphAnswer, GraphChainRecord, GraphData, GraphFactRecord, GraphProposition, GraphSnapshotView, GraphTopicFile, GraphTopicLink, GraphTopicRecord, NotesImportResult};
use crate::records::space_study::Outcome;

const SPACE_ID: &str = "spc_prob";

pub(super) fn ans(outcome: Outcome, at: Option<i64>, level: Option<u8>) -> GraphAnswer {
	GraphAnswer { outcome, answered_at: at, level }
}

pub(super) fn fact(id: &str, topic: &str, name: &str, stmt: &str, born: &str, in_lessons: bool, answers: Vec<GraphAnswer>) -> GraphFactRecord {
	let right = answers.iter().filter(|a| a.outcome == Outcome::Right).count();
	let hinted = answers.iter().filter(|a| a.outcome == Outcome::Hinted).count();
	let answered = answers.len();
	let rate = (answered > 0).then(|| (right as f64 + 0.5 * hinted as f64) / answered as f64);
	let latest = answers.last().map(|a| a.outcome);
	let tail = &answers[answers.len().saturating_sub(4)..];
	let moon_phase = tail.iter().filter(|a| a.outcome == Outcome::Right).count() as u8;
	GraphFactRecord {
		id: id.to_owned().into(),
		name: name.to_owned().into(),
		statement: stmt.to_owned().into(),
		topic_id: Some(topic.to_owned().into()),
		born: Some(born.to_owned().into()),
		in_lessons,
		answers,
		right,
		hinted,
		partial: 0,
		answered,
		rate,
		latest,
		moon_phase,
	}
}

fn prop(f: &GraphFactRecord, created_at: &str) -> GraphProposition {
	GraphProposition {
		id: f.id.clone(),
		name: f.name.clone(),
		statement: f.statement.clone(),
		aliases: Vec::new(),
		created_at: created_at.to_owned().into(),
		born: f.born.clone(),
	}
}

pub(super) fn populated_graph_fixture() -> GraphData {
	let now = clock::now_ms();
	let facts = vec![
		fact("f_sample", "t_basics", "Sample space", "The set $\\Omega$ of all possible outcomes of an experiment.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(5))]),
		fact("f_axioms", "t_basics", "Kolmogorov axioms", "Probability is non-negative, normalized to 1, and countably additive.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_union", "t_basics", "Inclusion-exclusion", "For two events, $P(A \\cup B) = P(A) + P(B) - P(A \\cap B)$.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(3))]),
		fact("f_indep", "t_basics", "Independence", "Events $A$ and $B$ are independent when $P(A \\cap B) = P(A)P(B)$.", "src_notes", false, vec![]),
		fact("f_cond", "t_bayes", "Conditional probability", "Defined as $P(A \\mid B) = \\frac{P(A \\cap B)}{P(B)}$ for $P(B) > 0$.", "chat_bayes", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(5)), ans(Outcome::Right, Some(now), Some(5))]),
		fact("f_total", "t_bayes", "Law of total probability", "Partitions $P(A) = \\sum_i P(A \\mid B_i) P(B_i)$ across disjoint $B_i$.", "chat_bayes", true, vec![ans(Outcome::Hinted, Some(now), Some(3)), ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_bayes", "t_bayes", "Bayes' theorem", "Inverts conditioning: $P(A \\mid B) = \\frac{P(B \\mid A)P(A)}{P(B)}$.", "chat_bayes", true, vec![ans(Outcome::Wrong, Some(now), Some(5)), ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_prior", "t_bayes", "Prior and posterior", "The prior $P(H)$ updates to posterior $P(H \\mid E)$ after observing evidence $E$.", "chat_bayes", true, vec![ans(Outcome::Wrong, Some(now), Some(4))]),
		fact("f_pmf", "t_rv", "Probability mass function", "Assigns $p_X(x) = P(X = x)$ for discrete random variables.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_cdf", "t_rv", "Cumulative distribution", "Defined as $F_X(x) = P(X \\le x)$, non-decreasing and right-continuous.", "src_notes", true, vec![ans(Outcome::Hinted, Some(now), Some(3))]),
		fact("f_pdf", "t_rv", "Probability density", "Integrates over intervals to give $P(a \\le X \\le b) = \\int_a^b f_X(x)\\,dx$.", "src_notes", false, vec![]),
		fact("f_exp", "t_exp", "Linearity of expectation", "$E[aX + bY] = aE[X] + bE[Y]$ holds even without independence.", "chat_exp", true, vec![ans(Outcome::Right, Some(now), Some(5)), ans(Outcome::Right, Some(now), Some(5))]),
		fact("f_var", "t_exp", "Variance identity", "$\\mathrm{Var}(X) = E[X^2] - (E[X])^2$.", "chat_exp", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Wrong, Some(now), Some(4))]),
		fact("f_cov", "t_exp", "Covariance", "Measures joint variability: $\\mathrm{Cov}(X, Y) = E[(X - \\mu_X)(Y - \\mu_Y)]$.", "chat_exp", true, vec![]),
		fact("f_lln", "t_clt", "Law of large numbers", "Sample averages converge to the expected value as $n \\to \\infty$.", "src_ch4", false, vec![]),
		fact("f_clt", "t_clt", "Central limit theorem", "Normalized sums of i.i.d. finite-variance variables converge to $\\mathcal{N}(0, 1)$.", "src_ch4", false, vec![]),
	];
	let topics = vec![
		GraphTopicRecord { id: "t_basics".into(), name: "Probability Basics".into(), members: vec!["f_sample".into(), "f_axioms".into(), "f_union".into(), "f_indep".into()], ungrouped: false, column: 0, status: TopicStatus::Strong, rate: Some(0.95), right: 5, hinted: 0, partial: 0, answered: 5, sure_misses: 0 },
		GraphTopicRecord { id: "t_bayes".into(), name: "Conditional & Bayes".into(), members: vec!["f_cond".into(), "f_total".into(), "f_bayes".into(), "f_prior".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.67), right: 6, hinted: 1, partial: 0, answered: 9, sure_misses: 2 },
		GraphTopicRecord { id: "t_rv".into(), name: "Random Variables".into(), members: vec!["f_pmf".into(), "f_cdf".into(), "f_pdf".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.75), right: 1, hinted: 1, partial: 0, answered: 2, sure_misses: 0 },
		GraphTopicRecord { id: "t_exp".into(), name: "Expectation & Variance".into(), members: vec!["f_exp".into(), "f_var".into(), "f_cov".into()], ungrouped: false, column: 2, status: TopicStatus::Shaky, rate: Some(0.75), right: 3, hinted: 0, partial: 0, answered: 4, sure_misses: 1 },
		GraphTopicRecord { id: "t_clt".into(), name: "Limit Theorems".into(), members: vec!["f_lln".into(), "f_clt".into()], ungrouped: false, column: 3, status: TopicStatus::Untested, rate: None, right: 0, hinted: 0, partial: 0, answered: 0, sure_misses: 0 },
	];
	let topic_links = vec![
		GraphTopicLink { from: "t_basics".into(), to: "t_bayes".into(), weight: 3 },
		GraphTopicLink { from: "t_basics".into(), to: "t_rv".into(), weight: 2 },
		GraphTopicLink { from: "t_rv".into(), to: "t_exp".into(), weight: 3 },
		GraphTopicLink { from: "t_bayes".into(), to: "t_exp".into(), weight: 1 },
		GraphTopicLink { from: "t_exp".into(), to: "t_clt".into(), weight: 2 },
	];
	let propositions: Vec<GraphProposition> = facts.iter().enumerate().map(|(i, f)| prop(f, &format!("2026-11-{:02}T10:00:00Z", 10 + (i % 15)))).collect();
	let chains = vec![
		GraphChainRecord { premises: vec!["f_cond".into(), "f_total".into()], conclusion: "f_bayes".into() },
		GraphChainRecord { premises: vec!["f_bayes".into()], conclusion: "f_prior".into() },
		GraphChainRecord { premises: vec!["f_sample".into(), "f_axioms".into()], conclusion: "f_union".into() },
		GraphChainRecord { premises: vec!["f_exp".into()], conclusion: "f_var".into() },
		GraphChainRecord { premises: vec!["f_var".into(), "f_lln".into()], conclusion: "f_clt".into() },
	];
	let sessions = HashMap::from([
		("chat_bayes".to_owned(), "Conditional probability & Bayes".to_owned()),
		("chat_exp".to_owned(), "Expectation and variance drills".to_owned()),
	]);
	let file_sources = HashMap::from([
		("src_notes".to_owned(), "/notes/lecture-01-probability.pdf".to_owned()),
		("src_ch4".to_owned(), "/notes/chapter-04-limits.md".to_owned()),
	]);
	let topic_notes = HashMap::from([("t_bayes".into(), "/notes/Probability/Bayes' theorem.md".into())]);
	let topic_files = HashMap::from([(
		"t_bayes".into(),
		vec![
			GraphTopicFile { file_id: "f_lec1".into(), file_name: "Lecture 1 - Bayes Rule.pdf".into(), from_facts: true, can_build_facts: false },
			GraphTopicFile { file_id: "f_lec2".into(), file_name: "Lecture 2 - Conditional Independence.md".into(), from_facts: false, can_build_facts: true },
		],
	)]);
	GraphData {
		scope: Some(SPACE_ID.into()),
		grouping: false,
		min_facts_for_topics: 10,
		topics,
		topic_links,
		facts,
		snapshot: Some(GraphSnapshotView { propositions, chains, sessions, file_sources }),
		topic_notes,
		topic_files,
		vault_obsidian: true,
		..GraphData::default()
	}
}

/// Prepares the populated space Graph screen for `screens.rs`.
pub(super) fn prepare_space_graph(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), populated_graph_fixture(), cx));
	});
	settle(cx, window);
}

/// Prepares the No-space Graph empty screen (showing Add files) for `screens.rs`.
pub(super) fn prepare_no_space_graph(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	prepare_empty_graph(cx, window, frame, None);
}

/// Prepares an empty graph in the space `scope`, or the Unsorted one.
pub(super) fn prepare_empty_graph(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, scope: Option<&str>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		let empty = GraphData {
			scope: scope.map(Into::into),
			grouping: false,
			min_facts_for_topics: 10,
			topics: Vec::new(),
			topic_links: Vec::new(),
			facts: Vec::new(),
			snapshot: Some(GraphSnapshotView::default()),
			topic_notes: HashMap::new(),
			topic_files: HashMap::new(),
			vault_obsidian: false,
			..GraphData::default()
		};
		graph.update(cx, |g, cx| g.set_fixture(scope.map(Into::into), empty, cx));
	});
	settle(cx, window);
}

pub(super) fn check_settled(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, class: crate::look::compose::Width, label: &str) {
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(cx, window);
	let mut breaches = check_frame_rules(cx, window, class);
	breaches.extend(tab_order::check_reach(cx, window, frame));
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(cx, window);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	assert!(breaches.is_empty(), "{label} ({class:?}):\n{}", breaches.join("\n"));
	// `frames_asked_at_rest` clears the drawn frame; render once so hitboxes stay ready for clicks.
	settle(cx, window);
}

#[test]
pub(super) fn graph_screens_and_interactions_pass_at_all_four_widths() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };

	// 1. Populated constellation + Topic panel + Fact panel across all 4 widths.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		check_settled(&mut cx, window, &frame, class, "graph-constellation");

		// Pick topic -> its panel, beside the picture or under it, with the vault note button.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
		});
		check_settled(&mut cx, window, &frame, class, "graph-topic-pane");
		let note_id = ctl("graph", "topic-note-open");
		let has_note_btn = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().last() == Some(&note_id))).unwrap();
		assert!(has_note_btn, "topic pane with a vault note must render the topic-note-open button ({class:?})");
		let file_chip_id = ctl("graph", "topic-file-chip-0");
		let build_btn_id = ctl("graph", "topic-build-facts");
		let (has_file_chip, has_build_btn) = cx
			.update_window(window, |_, window, _| {
				let els = window.elements();
				(els.iter().any(|el| el.path().last() == Some(&file_chip_id)), els.iter().any(|el| el.path().last() == Some(&build_btn_id)))
			})
			.unwrap();
		assert!(has_file_chip, "topic pane with linked files must render topic-file-chip-0 ({class:?})");
		assert!(has_build_btn, "topic pane with searchable linked files must render topic-build-facts ({class:?})");
		if (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "graph-topic-pane-1500");
			assert_picked_topic_framed(&mut cx, &frame, "t_bayes", "small-graph-1500");
		}
		if (width - 720.).abs() < 1. {
			headless::save_picture(&mut cx, window, "graph-topic-pane-narrow-720");
		}

		// Open Fact pane from topic moon.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx));
		});
		check_settled(&mut cx, window, &frame, class, "graph-fact-pane");

		if (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "graph-constellation-detail-1500");
		}
	}

	// 2. Find highlight and Esc at 1500x900.
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);

	// Open Find via ⌘F, type "Bayes", capture screenshot, verify Esc closes Find.
	cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).find_open), "⌘F did not open Find on Graph");
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-find-bayes");
	let find_query = cx.update(|cx| frame.read(cx).graph().read(cx).find_query.clone());
	assert_eq!(find_query, "Bayes", "typing in Find did not update find_query");
	headless::save_picture(&mut cx, window, "graph-find-1500");

	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).graph().read(cx).find_open), "Esc did not close Find on Graph");

	// 3. No-space Graph empty state with Add files across narrow + wide.
	for (width, class) in [WIDTHS[0], WIDTHS[2]] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Graph);
		prepare_no_space_graph(&mut cx, window, &frame);
		check_settled(&mut cx, window, &frame, class, "graph-no-space-empty");
	}
}

/// A lesson needs a space, so the Graph's Unsorted group starts none: its topic and fact panels
/// have no Study key.
#[test]
fn the_unsorted_groups_panels_have_no_study_key() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Graph);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(None, GraphData { scope: None, ..populated_graph_fixture() }, cx)));
	settle(&mut cx, window);
	let shows = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("graph", thing)).is_some()).unwrap();
	cx.update(|cx| graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, "topic-close"), "the Unsorted topic's panel did not open");
	assert!(!shows(&mut cx, "study-topic"), "a topic in Unsorted offers Study");
	cx.update(|cx| graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, "close-fact"), "the Unsorted fact's panel did not open");
	assert!(!shows(&mut cx, "study-fact"), "a fact in Unsorted offers Study");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "the Unsorted fact's panel: {breaches:?}");
}

#[test]
fn tab_reaches_the_picture_the_arrows_move_between_topics_and_enter_or_space_opens_one() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let keys = cx.update(|cx| graph.read(cx).keys.clone());
	let press = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(cx, window);
	};
	for _ in 0..60 {
		if cx.update_window(window, |_, window, _| keys.is_focused(window)).unwrap() {
			break;
		}
		press(&mut cx, "tab");
	}
	assert!(cx.update_window(window, |_, window, _| keys.is_focused(window)).unwrap(), "Tab did not reach the picture");
	let lit = cx.update(|cx| graph.read(cx).keyed_topic.clone());
	let moved = ["right", "down", "left", "up"].into_iter().find_map(|key| {
		press(&mut cx, key);
		cx.update(|cx| graph.read(cx).keyed_topic.clone()).filter(|now| Some(now) != lit.as_ref())
	});
	assert!(moved.is_some(), "no arrow moved to another topic");
	press(&mut cx, "enter");
	assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()), moved, "Enter did not open the lit topic");
	press(&mut cx, "space");
	assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()), None, "Space did not close the open topic");
	press(&mut cx, "space");
	assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()), moved, "Space did not open the lit topic");
}

/// Where the middle of the topic at `index` is drawn, from the picture's corner, and its id.
fn topic_place(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, index: usize) -> (String, (f32, f32)) {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow().as_ref().expect("the picture is drawn").clone();
		let cam = g.cam.unwrap_or_else(|| crate::derive::graph::home_cam(scene.frame));
		let topic = &scene.sky.clusters[index];
		(topic.topic_id.clone(), crate::derive::graph::project(cam, scene.frame).screen(topic.cx, topic.cy))
	})
}

#[test]
fn a_release_over_the_picture_whose_press_began_on_a_key_picks_and_closes_nothing() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx)));
	settle_flight(&mut cx, window);
	let open = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| {
			let g = graph.read(cx);
			(g.selected_topic.clone(), g.selected_fact.clone())
		})
	};
	let before = open(&mut cx);
	assert_eq!(before.1.as_deref(), Some("f_bayes"));

	cx.update_window(window, |_, window, cx| {
		let key = window.find(ctl("graph", "delete-fact")).bounds().center();
		window.pointer_move(key, None, cx);
		window.pointer_down(key, MouseButton::Left, cx);
	})
	.unwrap();
	assert!(cx.update(|cx| graph.read(cx).drag.is_none()), "the key's press reached the picture");
	let (_, over_topic) = topic_place(&mut cx, &frame, 0);
	for (what, (x, y)) in [("empty sky", (-1000., -1000.)), ("a topic", over_topic)] {
		cx.update(|cx| graph.update(cx, |g, cx| g.pointer_up(x, y, 1, cx)));
		assert_eq!(open(&mut cx), before, "letting go over {what} changed the open panel");
	}
}

/// A second press on a picked topic closes it, but not the second press of the double-click that
/// picked it.
#[test]
fn a_double_click_on_a_topic_leaves_it_open() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let (topic, _) = topic_place(&mut cx, &frame, 0);
	let (position, _) = topic_on_screen(&mut cx, &frame, &topic);
	for click_count in [1, 2] {
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count, ..Default::default() }), cx);
			window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count, ..Default::default() }), cx);
		})
		.unwrap();
		let open = cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone());
		assert_eq!(open.as_deref(), Some(topic.as_str()), "press {click_count} of a double-click did not leave the topic open");
	}
}

/// The fixture grouped again: the facts of `t_bayes` moved into `t_rv`. That topic is gone, or when
/// `kept` it stays with its last fact.
pub(super) fn regrouped(kept: bool) -> GraphData {
	let mut data = populated_graph_fixture();
	let moves = |id: &str| matches!(id, "f_cond" | "f_total" | "f_bayes") || (id == "f_prior" && !kept);
	for fact in data.facts.iter_mut().filter(|fact| moves(&fact.id)) {
		fact.topic_id = Some("t_rv".into());
	}
	for topic in &mut data.topics {
		topic.members = data.facts.iter().filter(|fact| fact.topic_id.as_ref() == Some(&topic.id)).map(|fact| fact.id.clone()).collect();
	}
	data.topics.retain(|topic| !topic.members.is_empty());
	data.topic_links.retain(|link| kept || (link.from.as_ref() != "t_bayes" && link.to.as_ref() != "t_bayes"));
	data
}

/// A grouping that lands while a fact's panel is open keeps the panel, and the camera on its topic,
/// with the fact, and the view to go back to stays known.
#[test]
fn an_open_fact_follows_its_topic_through_a_new_grouping() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for kept in [true, false] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		let graph = cx.update(|cx| frame.read(cx).graph().clone());
		cx.update(|cx| graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx)));
		settle_flight(&mut cx, window);
		cx.update(|cx| graph.update(cx, |g, cx| g.land_fixture(regrouped(kept), Vec::new(), cx)));
		settle_flight(&mut cx, window);
		cx.update(|cx| {
			let g = graph.read(cx);
			assert_eq!(g.selected_fact.as_deref(), Some("f_bayes"), "the fact's panel closed (old topic kept: {kept})");
			assert_eq!(g.selected_topic.as_deref(), Some("t_rv"), "the panel is under the old topic (old topic kept: {kept})");
			assert_eq!(g.cam_topic.as_deref(), Some("t_rv"), "the camera stayed on the old topic (old topic kept: {kept})");
			assert_eq!(g.keyed_topic.as_deref(), Some("t_rv"), "the keys stayed on the old topic (old topic kept: {kept})");
			assert!(g.saved_back.is_some(), "the view to go back to is lost (old topic kept: {kept})");
		});
	}
}

/// A first grouping that lands while a fact is open gives its panel a topic, and closing the panel
/// goes back to the view the learner had zoomed to.
#[test]
fn a_first_grouping_under_an_open_fact_keeps_the_learners_view() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), ungrouped(), cx)));
	settle_flight(&mut cx, window);
	cx.update(|cx| graph.update(cx, |g, cx| g.zoom_in(cx)));
	settle_flight(&mut cx, window);
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			g.pick_fact("f_bayes".into(), cx);
			g.land_fixture(populated_graph_fixture(), Vec::new(), cx);
		});
	});
	settle_flight(&mut cx, window);
	let view = cx.update(|cx| graph.read(cx).cam.expect("the learner zoomed"));
	assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()).as_deref(), Some("t_bayes"));
	cx.update(|cx| graph.update(cx, |g, cx| g.close_panel(cx)));
	settle_flight(&mut cx, window);
	let after = cx.update(|cx| graph.read(cx).cam.expect("the view is kept"));
	assert!((after.z - view.z).abs() < 0.01, "closing the panel zoomed from {} to {}", view.z, after.z);
}

/// The sample graph before its first grouping: every fact under Ungrouped.
pub(super) fn ungrouped() -> GraphData {
	let mut data = populated_graph_fixture();
	data.topic_links.clear();
	data.topics.truncate(1);
	data.topics[0].ungrouped = true;
	data.topics[0].members = data.facts.iter().map(|f| f.id.clone()).collect();
	data.facts.iter_mut().for_each(|f| f.topic_id = Some("t_basics".into()));
	data
}

/// While only Ungrouped is there no topic opens, so the panel keeps the tab it was picked with, or none.
#[test]
fn an_open_fact_keeps_its_tab_while_nothing_is_grouped() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	for tab in [None, Some("t_basics")] {
		cx.update(|cx| {
			graph.update(cx, |g, cx| {
				g.set_fixture(Some(SPACE_ID.into()), ungrouped(), cx);
				g.pick_topic(tab.map(Into::into), cx);
				g.pick_fact("f_bayes".into(), cx);
				g.land_fixture(ungrouped(), Vec::new(), cx);
			});
		});
		settle(&mut cx, window);
		cx.update(|cx| {
			let g = graph.read(cx);
			assert_eq!((g.selected_topic.as_deref(), g.selected_fact.as_deref()), (tab, Some("f_bayes")));
		});
	}
}

#[test]
fn a_layout_read_that_an_edit_overtook_does_not_move_topics_back() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), large_space_graph_fixture(), cx)));
	settle(&mut cx, window);
	let (dragged, (x, y)) = topic_place(&mut cx, &frame, 0);
	let old = HashMap::from([(dragged.clone(), [0.5, 0.5])]);
	let topics = cx.update(|cx| graph.read(cx).data.ready().expect("the fixture is read").topics.clone());
	let places = |cx: &mut HeadlessAppContext| cx.update(|cx| graph.read(cx).custom_positions.clone());

	// The topic is dropped in a new place while a read of the old layout is still out.
	let before_drop = cx.update(|cx| graph.read(cx).layout_read_at());
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			g.pointer_down(x, y, cx);
			g.pointer_move(x + 24., y + 6., cx);
			g.pointer_up(x + 24., y + 6., 1, cx);
		});
	});
	let dropped = places(&mut cx);
	assert!(dropped.contains_key(&dragged), "the drop did not move the topic");
	cx.update(|cx| graph.update(cx, |g, _| g.land_layout(before_drop, old.clone(), &topics)));
	assert_eq!(places(&mut cx), dropped, "a read from before the drop moved the topic back");

	// A read that begins while the drop is still being written may read the old layout too.
	cx.update(|cx| {
		graph.update(cx, |g, _| {
			g.layout_saving = true;
			let while_saving = g.layout_read_at();
			g.layout_saving = false;
			g.land_layout(while_saving, old.clone(), &topics);
		});
	});
	assert_eq!(places(&mut cx), dropped, "a read from before the drop was written moved the topic back");

	let before_reset = cx.update(|cx| graph.read(cx).layout_read_at());
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			g.reset_layout(cx);
			g.land_layout(before_reset, old.clone(), &topics);
		});
	});
	assert!(places(&mut cx).is_empty(), "a read from before the reset brought the old layout back");

	cx.update(|cx| {
		graph.update(cx, |g, _| {
			let now = g.layout_read_at();
			g.land_layout(now, old.clone(), &topics);
		});
	});
	assert_eq!(places(&mut cx), old, "a read that nothing overtook is shown");
}

/// A saved place knows nothing of the topics a later layout puts there. The one it finds there
/// stands aside, and stays where it stood once the saved topic is dragged away.
#[test]
fn a_topic_that_stood_aside_for_a_saved_one_stays_when_that_one_is_dragged_away() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let scene = |cx: &mut HeadlessAppContext| cx.update(|cx| graph.read(cx).last_scene.borrow().as_ref().expect("the picture is drawn").clone());
	let center = |cx: &mut HeadlessAppContext, id: &str| {
		let scene = scene(cx);
		let topic = scene.sky.cluster(id).expect("the topic is in the picture");
		(topic.cx, topic.cy, topic.r)
	};
	let gap = |a: (f32, f32, f32), b: (f32, f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);

	let (home, covered) = (center(&mut cx, "t_basics"), center(&mut cx, "t_bayes"));
	let sky = scene(&mut cx).sky.clone();
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			let topics = g.data.ready().expect("the fixture is read").topics.clone();
			g.land_layout(g.layout_read_at(), HashMap::from([("t_basics".to_owned(), [covered.0 / sky.width, covered.1 / sky.height])]), &topics);
			cx.notify();
		});
	});
	settle(&mut cx, window);
	let (saved, aside) = (center(&mut cx, "t_basics"), center(&mut cx, "t_bayes"));
	assert!(gap(saved, covered) < 1., "the saved topic is not at its place");
	assert!(gap(saved, aside) >= saved.2 + aside.2, "the two topics lie over each other");

	let screen = |cx: &mut HeadlessAppContext, at: (f32, f32, f32)| {
		let scene = scene(cx);
		let cam = cx.update(|cx| graph.read(cx).cam).unwrap_or_else(|| crate::derive::graph::home_cam(scene.frame));
		crate::derive::graph::project(cam, scene.frame).screen(at.0, at.1)
	};
	let (from, to) = (screen(&mut cx, saved), screen(&mut cx, home));
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			g.pointer_down(from.0, from.1, cx);
			g.pointer_move(to.0, to.1, cx);
			g.pointer_up(to.0, to.1, 1, cx);
		});
	});
	settle_flight(&mut cx, window);
	settle_flight(&mut cx, window);
	assert!(gap(center(&mut cx, "t_basics"), home) < 2., "the drag did not take the saved topic home");
	let after = center(&mut cx, "t_bayes");
	assert!(gap(after, aside) < 2., "the topic that stood aside jumped {:.0} units", gap(after, aside));
}

const LARGE_TOPIC_NAMES: [&str; 45] = [
	"C Fundamentals", "Pointers & Addresses", "Arrays & Strings", "Memory Layout", "Dynamic Allocation",
	"Structs & Unions", "Linked Lists", "Binary Trees", "Hash Tables", "Stack Frames",
	"x86-64 Assembly", "CPU Caching", "Virtual Memory", "Processes & Fork", "Signals & Handlers",
	"Pipes & Redirection", "Network Sockets", "Concurrency & Locks", "Binary Representation", "Two's Complement",
	"Bitwise Operations", "Floating Point", "Endianness", "ASCII & Unicode", "UTF-8 Encoding",
	"Shell & Bash", "Makefiles", "Preprocessing", "Compilation Stages", "Static & Dynamic Linking",
	"GDB Debugging", "Valgrind & Leaks", "File Descriptors", "Buffered I/O", "HTTP Basics",
	"DNS Resolution", "Heap Allocators", "Fragmentation", "Signal Safety", "Git Workflows",
	"POSIX Permissions", "Regular Expressions", "Unit Testing", "Profiling Tools", "C Preprocessor Macros",
];
const LARGE_TOPIC_COUNTS: [usize; 45] = [
	16, 14, 18, 12, 11, 15, 13, 9, 10, 14, 17, 12, 8, 11, 15, 13, 10, 9, 12, 16, 11, 8, 14, 10, 12,
	13, 9, 11, 15, 12, 10, 8, 13, 14, 11, 9, 12, 10, 11, 8, 14, 10, 12, 9, 17,
];

/// 45 topics and 538 facts, born in 15 chats, for the large picture and the long All facts list.
pub(super) fn large_space_graph_fixture() -> GraphData {
	let now = clock::now_ms();
	let mut topics = Vec::with_capacity(LARGE_TOPIC_NAMES.len());
	let mut facts = Vec::with_capacity(538);
	for (i, (&name, &count)) in LARGE_TOPIC_NAMES.iter().zip(LARGE_TOPIC_COUNTS.iter()).enumerate() {
		let tid = format!("t_{i:02}");
		let mut members = Vec::with_capacity(count);
		let status = match i % 5 {
			0 => TopicStatus::Strong,
			1 | 2 => TopicStatus::Shaky,
			3 => TopicStatus::Weak,
			_ => TopicStatus::Untested,
		};
		for m in 0..count {
			let fid = format!("f_{i:02}_{m:02}");
			members.push(fid.clone().into());
			let answers = match status {
				TopicStatus::Strong => vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(5))],
				TopicStatus::Shaky if m % 2 == 0 => vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Wrong, Some(now), Some(4))],
				TopicStatus::Shaky => vec![ans(Outcome::Hinted, Some(now), Some(3))],
				TopicStatus::Weak => vec![ans(Outcome::Wrong, Some(now), Some(4)), ans(Outcome::Wrong, Some(now), Some(3))],
				TopicStatus::Untested => Vec::new(),
			};
			facts.push(fact(&fid, &tid, &format!("{name} fact {}", m + 1), "Core systems concept.", &format!("chat_{:02}", i % 15), status != TopicStatus::Untested, answers));
		}
		let (rate, right, answered) = match status {
			TopicStatus::Strong => (Some(0.92), count, count),
			TopicStatus::Shaky => (Some(0.65), count / 2, count),
			TopicStatus::Weak => (Some(0.25), count / 4, count),
			TopicStatus::Untested => (None, 0, 0),
		};
		topics.push(GraphTopicRecord {
			id: tid.into(),
			name: name.into(),
			members,
			ungrouped: false,
			column: (i % 5) as i32,
			status,
			rate,
			right,
			hinted: 0,
			partial: 0,
			answered,
			sure_misses: 0,
		});
	}
	let link = |a: usize, b: usize, w: u32| GraphTopicLink { from: format!("t_{a:02}").into(), to: format!("t_{b:02}").into(), weight: w };
	let topic_links = vec![
		// Main systems component (0..18)
		link(0, 1, 3), link(1, 2, 3), link(1, 3, 2), link(3, 4, 3), link(1, 5, 2), link(4, 6, 2), link(6, 7, 2), link(5, 8, 2),
		link(3, 9, 3), link(9, 10, 3), link(3, 11, 2), link(11, 12, 3), link(12, 13, 2), link(13, 14, 2), link(13, 15, 2), link(15, 16, 2), link(13, 17, 2),
		// Data representation component (18..25)
		link(18, 19, 3), link(18, 20, 3), link(19, 21, 2), link(18, 22, 2), link(22, 23, 2), link(23, 24, 3),
		// Build & tooling component (25..32)
		link(25, 26, 2), link(26, 27, 2), link(27, 28, 3), link(28, 29, 3), link(28, 30, 2), link(30, 31, 2),
		// Disconnected pairs (32..39)
		link(32, 33, 2), link(34, 35, 2), link(36, 37, 2), link(37, 38, 1),
	];
	let propositions = facts.iter().map(|f| prop(f, "2026-11-20T10:00:00Z")).collect();
	let sessions = (0..15).map(|c| (format!("chat_{c:02}"), format!("Systems chat {}", c + 1))).collect();
	GraphData {
		scope: Some(SPACE_ID.into()),
		grouping: false,
		min_facts_for_topics: 10,
		topics,
		topic_links,
		facts,
		snapshot: Some(GraphSnapshotView { propositions, sessions, ..GraphSnapshotView::default() }),
		topic_notes: HashMap::new(),
		topic_files: HashMap::new(),
		vault_obsidian: false,
		..GraphData::default()
	}
}

fn zoom_is_disabled(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) -> bool {
	let id = ctl("graph", thing);
	cx.update_window(window, |_, window, _| window.elements().iter().find(|el| el.path().last() == Some(&id)).and_then(|el| el.disabled()) == Some(true)).unwrap()
}

fn settle_flight(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(Duration::from_secs(1));
	cx.run_until_parked();
	settle(cx, window);
}

#[test]
fn graph_zoom_controls_step_and_reset_cleanly() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-zoom-load");

	assert!(zoom_is_disabled(&mut cx, window, "zoom-out"), "zoom-out must be disabled at 100%");
	assert!(zoom_is_disabled(&mut cx, window, "zoom-reset"), "zoom-reset must be disabled at 100%");
	assert!(!zoom_is_disabled(&mut cx, window, "zoom-in"), "zoom-in must be enabled at 100%");
	if pictures {
		headless::save_picture(&mut cx, window, "graph-small-load-1500");
	}

	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	let z1 = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z1 > 1.2, "zoom-in did not zoom camera in: z={z1}");
	assert!(!zoom_is_disabled(&mut cx, window, "zoom-out"), "zoom-out must enable after zooming in");
	assert!(!zoom_is_disabled(&mut cx, window, "zoom-reset"), "zoom-reset must enable after zooming in");
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-zoom-step-1");

	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	let z2 = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z2 > z1 + 0.1, "second zoom-in did not increase zoom: z1={z1}, z2={z2}");
	if pictures {
		headless::save_picture(&mut cx, window, "graph-small-zoomed-1500");
	}

	// The key's tip stands clear of the key, so its sign can still be read.
	let key = cx.update_window(window, |_, window, _| window.find(ctl("graph", "zoom-in")).bounds()).unwrap();
	hover_at(&mut cx, window, point(px(700.), px(300.)));
	hover_at(&mut cx, window, key.center());
	settle_flight(&mut cx, window);
	let tip = cx.update_window(window, |_, window, _| window.find(ElementId::Name("cut-tip:card".into())).bounds()).unwrap();
	assert!(!tip.intersects(&key), "the tip {tip:?} covers its key {key:?}");

	click_and_settle(&mut cx, window, ctl("graph", "zoom-out"));
	settle_flight(&mut cx, window);
	let z3 = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z3 < z2 - 0.1 && z3 >= 1., "zoom-out did not step camera back out: z2={z2}, z3={z3}");

	click_and_settle(&mut cx, window, ctl("graph", "zoom-reset"));
	settle_flight(&mut cx, window);
	let z_reset = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z_reset <= 1.001, "zoom-reset did not return to 100%: z={z_reset}");
	assert!(zoom_is_disabled(&mut cx, window, "zoom-out"), "zoom-out must disable again after reset");
	assert!(zoom_is_disabled(&mut cx, window, "zoom-reset"), "zoom-reset must disable again after reset");
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-zoom-reset");

	// Bare +, =, -, 0 keys work immediately on the Graph page without Tabbing into the canvas.
	cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.take_keys(window, cx))).unwrap();
	let press_and_fly = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle_flight(cx, window);
		cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z))
	};
	let zk1 = press_and_fly(&mut cx, "+");
	assert!(zk1 > 1.2, "bare '+' did not zoom in without canvas focus: z={zk1}");
	let zk2 = press_and_fly(&mut cx, "=");
	assert!(zk2 > zk1 + 0.1, "bare '=' did not zoom in further: zk1={zk1}, zk2={zk2}");
	let zk3 = press_and_fly(&mut cx, "-");
	assert!(zk3 < zk2 - 0.1 && zk3 >= 1., "bare '-' did not zoom out: zk2={zk2}, zk3={zk3}");
	let zk0 = press_and_fly(&mut cx, "0");
	assert!(zk0 <= 1.001, "bare '0' did not reset to 100%: z={zk0}");

	// While Find input has focus, typing '+', '-', '0' goes to the input instead of zooming.
	cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
	settle(&mut cx, window);
	let z_find = press_and_fly(&mut cx, "+");
	assert!(z_find <= 1.001, "typing '+' while Find is open must not zoom the graph: z={z_find}");
}

/// A dialog left open on another page is not drawn on the Graph, so the Graph's bare keys work.
#[test]
fn a_dialog_left_open_on_another_page_takes_no_graph_keys() {
	let space = |page| Place::Space { id: SPACE_ID.into(), page };
	for from in [Place::SavedLesson(super::lesson_fixture::CHAT_ID.into()), space(SpacePage::Progress)] {
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), from.clone());
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| {
			let (lesson, progress) = (frame.read(cx).lesson().clone(), frame.read(cx).progress().clone());
			if matches!(from, Place::SavedLesson(_)) {
				lesson.update(cx, |page, cx| page.open_dialog(LessonDialogKind::DeleteLesson, window, cx));
			} else {
				progress.update(cx, |page, cx| page.open_take_mock(window, cx));
			}
			assert!(lesson.read(cx).has_open_modal() || progress.read(cx).has_open_modal(), "no dialog opened on {from:?}");
		})
		.unwrap();
		settle(&mut cx, window);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space(SpacePage::Graph), cx)));
		prepare_space_graph(&mut cx, window, &frame);
		cx.update_window(window, |_, window, cx| window.press("+", cx)).unwrap();
		settle_flight(&mut cx, window);
		let zoom = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
		assert!(zoom > 1.2, "a dialog left open on {from:?} took the Graph's + key: z={zoom}");
	}
}

#[test]
fn graph_large_space_is_compact_and_renders_cleanly() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();
	let fixture = large_space_graph_fixture();
	assert_eq!(fixture.topics.len(), 45);
	assert_eq!(fixture.facts.len(), 538);

	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place.clone());
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), fixture.clone(), cx));
	});
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-large-45-load");

	let (scale, avg_diam) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("large graph rendered a cached scene");
		let avg_d = s.sky.clusters.iter().map(|k| 2. * k.r * s.frame.scale).sum::<f32>() / s.sky.clusters.len().max(1) as f32;
		(s.frame.scale, avg_d)
	});
	assert!(scale >= 0.45, "45-topic graph initial scale {scale:.3} is too small");
	assert!(avg_diam >= 22., "45-topic graph average cluster diameter {avg_diam:.1}px is too small");
	if pictures {
		headless::save_picture(&mut cx, window, "graph-large-45-load-1500");
	}

	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-large-45-zoomed");
	if pictures {
		headless::save_picture(&mut cx, window, "graph-large-45-zoomed-1500");
	}

	// Picking a topic on the 45-topic graph must frame that cluster in the room beside the floating
	// panel, never flying off into empty void with 0 topics / 0 facts in view.
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some("t_03".into()), cx));
	});
	settle_flight(&mut cx, window);
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-large-45-pick-topic");
	assert_picked_topic_framed(&mut cx, &frame, "t_03", "large-45-graph-1500");
	headless::save_picture(&mut cx, window, "graph-large-45-pick-topic-1500");

	// Narrow 640px check ensures foot bar counts and zoom controls never overlap or clip.
	let (mut cx_n, window_n, frame_n) = open_in(size(px(640.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	cx_n.update(|cx| {
		let graph = frame_n.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), fixture, cx));
	});
	check_settled(&mut cx_n, window_n, &frame_n, crate::look::compose::Width::Narrow, "graph-large-45-narrow");
	if pictures {
		headless::save_picture(&mut cx_n, window_n, "graph-large-45-narrow-640");
	}
}

/// The picked topic's cluster sits inside the room the panel leaves free.
pub(super) fn assert_picked_cluster_in_room(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, topic_id: &str, label: &str) {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let cam = g.cam.expect("graph camera settled");
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("graph rendered a scene");
		let cluster = s.sky.clusters.iter().find(|c| c.topic_id.as_str() == topic_id).expect("picked cluster exists");
		let proj = crate::derive::graph::project(cam, s.frame);
		let (sx, sy) = proj.screen(cluster.cx, cluster.cy);
		let room = s.frame.room;
		assert!(
			sx > room.x0 + 20. && sx < room.x1 - 20. && sy > room.y0 + 20. && sy < room.y1 - 20.,
			"{label}: picked cluster {topic_id} landed outside the room the panel leaves free: ({sx:.1}, {sy:.1}) in {room:?} (cam={cam:?})",
		);
	});
}

/// The picked topic sits in the free room, and the foot counts it as in view.
fn assert_picked_topic_framed(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, topic_id: &str, label: &str) {
	assert_picked_cluster_in_room(cx, frame, topic_id, label);
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let cam = g.cam.expect("graph camera settled");
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("graph rendered a scene");
		let facts = g.data.ready().expect("graph data ready");
		let by_id: HashMap<&str, &GraphFactRecord> = facts.facts.iter().map(|f| (f.id.as_ref(), f)).collect();
		let fig_places = Some(&s.figures.places);
		let in_view = crate::derive::graph_figures::count_in_view(&s.sky, crate::derive::graph::view_rect(cam, s.frame, 0.), &by_id, fig_places);
		assert!(in_view.topics >= 1 && in_view.facts >= 1, "{label}: picked cluster {topic_id} had empty in_view {in_view:?}");
	});
}

/// Top bar controls `(name, bounds)` on `window`.
fn bar_controls(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, gpui_kit::Bounds<gpui_kit::Pixels>)> {
	let found = super::screens_tab_row::found(cx, window);
	let mut controls: Vec<_> = super::rules::within(found, "reg:top-bar")
		.into_iter()
		.filter(|el| el.name.starts_with("ctl:"))
		.map(|el| (el.name.clone(), el.shown()))
		.filter(|(_, b)| b.size.width > px(0.5) && b.size.height > px(0.5))
		.collect();
	controls.sort_by(|a, b| a.0.cmp(&b.0));
	controls
}

/// Visible controls inside `reg:graph:foot` as `(name, shown_bounds)`.
fn foot_controls(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, gpui_kit::Bounds<gpui_kit::Pixels>)> {
	let found = super::screens_tab_row::found(cx, window);
	super::rules::within(found, "reg:graph:foot")
		.into_iter()
		.filter(|el| el.name.starts_with("ctl:"))
		.map(|el| (el.name.clone(), el.shown()))
		.filter(|(_, b)| b.size.width > px(0.5) && b.size.height > px(0.5))
		.collect()
}

/// At 720 and 1264 points, the Graph's top bar keys match the space page's in place and size, and
/// ⌘F opens the field in the foot row rather than the top bar.
#[test]
fn graph_bar_matches_space_page_and_find_lives_in_the_foot() {
	let now = clock::now_ms();
	let _held = clock::hold_on_this_thread(now);
	for width in [720., 1264.] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: SPACE_ID.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		let on_space = bar_controls(&mut cx, window);

		cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph }, cx)));
		prepare_space_graph(&mut cx, window, &frame);
		let on_graph = bar_controls(&mut cx, window);

		assert!(!on_graph.iter().any(|(name, _)| name == "ctl:head:find"), "{width} pt: Find still sits in the Graph's top bar");
		let names = |list: &[(String, gpui_kit::Bounds<gpui_kit::Pixels>)]| -> Vec<String> { list.iter().map(|(n, _)| n.clone()).collect() };
		assert_eq!(names(&on_graph), names(&on_space), "{width} pt: Graph bar keys differ from the space page's");
		for ((name, g), (_, s)) in on_graph.iter().zip(&on_space) {
			assert!(
				(g.left() - s.left()).abs() <= px(0.5)
					&& (g.top() - s.top()).abs() <= px(0.5)
					&& (g.size.width - s.size.width).abs() <= px(0.5)
					&& (g.size.height - s.size.height).abs() <= px(0.5),
				"{width} pt: bar key {name} moved from {s:?} on space page to {g:?} on Graph"
			);
		}

		// Closed Find sits in the foot row right after All facts and before All spaces.
		let foot = cx.update_window(window, |_, window, _| window.find(crate::kit::reg("graph:foot")).bounds()).unwrap();
		let all_facts = cx.update_window(window, |_, window, _| window.find(ctl("graph", "all-facts")).bounds()).unwrap();
		let find_key = cx.update_window(window, |_, window, _| window.find(ctl("graph", "find")).bounds()).unwrap();
		let all_spaces = cx.update_window(window, |_, window, _| window.find(ctl("graph", "all-spaces")).bounds()).unwrap();
		assert!(foot.contains(&find_key.center()), "{width} pt: Find key is not in the foot");
		assert!(find_key.left() >= all_facts.right() - px(0.5), "{width} pt: Find must sit after All facts ({all_facts:?} vs {find_key:?})");
		if (find_key.top() - all_spaces.top()).abs() <= px(1.) {
			assert!(all_spaces.left() >= find_key.right() - px(0.5), "{width} pt: All spaces must sit after Find");
		}

		// ⌘F opens the field in the foot row, leaving the top bar unchanged.
		cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
		settle(&mut cx, window);
		let field = cx.update_window(window, |_, window, _| window.find(ctl("graph", "find-field")).bounds()).unwrap();
		assert!(foot.contains(&field.center()), "{width} pt: ⌘F did not open the field in the foot ({field:?} vs {foot:?})");
		let on_graph_finding = bar_controls(&mut cx, window);
		assert_eq!(names(&on_graph_finding), names(&on_space), "{width} pt: opening Find changed the Graph's top bar");
	}
}

/// Steps `frames` at 120 Hz, checking that `reg:graph:foot` keeps `rest_foot_h` and no two foot
/// controls overlap on any frame; optionally captures pictures and tests that leaving `All facts`
/// takes no clicks. Returns `(leaving_or_returning_frames)`.
fn film_foot_transition(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	frame: &Entity<Frame>,
	(width, phase, rest_foot_h, test_inert, pictures): (f32, &str, gpui_kit::Pixels, bool, bool),
) -> usize {
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let mut overlap_frames = 0usize;
	let mut tested_inert = false;
	for frame_idx in 0..=90 {
		if frame_idx > 0 {
			cx.background_executor.advance_clock(Duration::from_micros(8_333));
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		let foot_h = cx.update_window(window, |_, window, _| window.find(crate::kit::reg("graph:foot")).bounds().size.height).unwrap();
		assert!((foot_h - rest_foot_h).abs() <= px(0.5), "{width} pt {phase} frame {frame_idx}: foot height changed from {rest_foot_h:?} to {foot_h:?}");
		let parts = foot_controls(cx, window);
		for (i, (a, ab)) in parts.iter().enumerate() {
			for (b, bb) in &parts[i + 1..] {
				let hit = ab.intersect(bb);
				assert!(hit.size.width <= px(0.5) || hit.size.height <= px(0.5), "{width} pt {phase} frame {frame_idx}: {a} ({ab:?}) overlaps {b} ({bb:?})");
			}
		}
		if test_inert {
			if let Some((_, af)) = parts.iter().find(|(n, _)| n == "ctl:graph:all-facts") {
				overlap_frames += 1;
				if !tested_inert && frame_idx >= 2 && af.size.width > px(8.) {
					tested_inert = true;
					cx.update_window(window, |_, window, cx| {
						let position = af.center();
						window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
						window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
						window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
					})
					.unwrap();
					assert!(cx.update(|cx| !frame.read(cx).graph().read(cx).all_facts_open()), "{width} pt: leaving All facts took a click");
				}
			}
		} else if parts.iter().any(|(n, _)| n == "ctl:graph:all-facts") && parts.iter().any(|(n, _)| n == "ctl:graph:find-field") {
			overlap_frames += 1;
		}
		if pictures && [0, 6, 13].contains(&frame_idx) {
			headless::save_picture(cx, window, &format!("graph-foot-find-{phase}-{width}-{}ms", frame_idx * 25 / 3));
		}
	}
	overlap_frames
}

/// Checks Graph foot Find at one `width`: height stays fixed, action keys glide out inert and back
/// without overlap, counts stay while empty, and Escape / Close return focus to the Find key.
fn check_graph_foot_find_at_width(width: f32, index: usize, now: i64, fixture: &GraphData) {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let pictures = [720., 1440.].contains(&width);
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), place);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), fixture.clone(), cx));
	});
	settle(&mut cx, window);
	if pictures {
		headless::save_picture(&mut cx, window, &format!("graph-foot-find-closed-{width}"));
	}
	let rest_foot_h = cx.update_window(window, |_, window, _| window.find(crate::kit::reg("graph:foot")).bounds().size.height).unwrap();
	let rest_canvas_h = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get().size.height);

	if index.is_multiple_of(2) {
		cx.update_window(window, |_, window, cx| window.click(ctl("graph", "find"), cx)).unwrap();
	} else {
		cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
	}
	let leaving = film_foot_transition(&mut cx, window, &frame, (width, "open", rest_foot_h, true, pictures));
	assert!(leaving > 1, "{width} pt: leaving keys vanished in {leaving} frame");
	settle(&mut cx, window);

	let open_foot_h = cx.update_window(window, |_, window, _| window.find(crate::kit::reg("graph:foot")).bounds().size.height).unwrap();
	let open_canvas_h = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get().size.height);
	assert!((open_foot_h - rest_foot_h).abs() <= px(0.5), "{width} pt open: foot height drifted ({rest_foot_h:?} -> {open_foot_h:?})");
	assert!((open_canvas_h - rest_canvas_h).abs() <= px(0.5), "{width} pt open: canvas height drifted ({rest_canvas_h:?} -> {open_canvas_h:?})");
	let field_w = f32::from(cx.update_window(window, |_, window, _| window.find(ctl("graph", "find-field")).bounds().size.width).unwrap());
	assert!((150. ..=320.).contains(&field_w), "{width} pt: Find field width {field_w} outside 150..=320");
	let has_counts = cx.update_window(window, |_, window, _| window.try_find(gpui_kit::ElementId::Name("txt:graph:facts-count-n".into())).is_some()).unwrap();
	assert!(has_counts, "{width} pt: counts disappeared while Find is open with nothing typed");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("graph", "all-facts")).is_none()).unwrap(), "{width} pt: All facts still drawn while Find is open");
	if pictures {
		headless::save_picture(&mut cx, window, &format!("graph-foot-find-open-{width}"));
	}
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::of(px(width)), &format!("graph-foot-find-open-{width}"));

	cx.update_window(window, |_, window, cx| {
		window.click(ctl("graph", "find-field"), cx);
		window.input("Pointers", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).find_query.clone()), "Pointers", "{width} pt: Find field did not receive typed text");
	let typed_foot_h = cx.update_window(window, |_, window, _| window.find(crate::kit::reg("graph:foot")).bounds().size.height).unwrap();
	assert!((typed_foot_h - rest_foot_h).abs() <= px(0.5), "{width} pt typed: foot height drifted");
	if pictures {
		headless::save_picture(&mut cx, window, &format!("graph-foot-find-typed-{width}"));
	}
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::of(px(width)), &format!("graph-foot-find-typed-{width}"));

	if index.is_multiple_of(2) {
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	} else {
		cx.update_window(window, |_, window, cx| window.click(ctl("graph", "find-close"), cx)).unwrap();
	}
	let returning = film_foot_transition(&mut cx, window, &frame, (width, "close", rest_foot_h, false, pictures));
	assert!(returning > 1, "{width} pt: keys snapped back without gliding ({returning} frames)");
	settle(&mut cx, window);
	let focused = cx.update_window(window, |_, window, cx| frame.read(cx).graph().read(cx).find_key_focus.is_focused(window)).unwrap();
	assert!(focused, "{width} pt: closing Find did not focus the Find key");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{width} pt: foot still asked frames at rest after closing Find");
}

/// Across 640, 720, 1100, 1264, 1440 and 2200 points, opening Find in the Graph's foot keeps the
/// foot's height unchanged (closed, open and typed in), hides the other keys smoothly without
/// overlap or letting leaving keys take clicks, keeps counts while empty, sizes the field within
/// 150..=320, and returns keys and focus to Find on Escape and Close.
#[test]
fn graph_foot_find_keeps_height_glides_without_overlap_and_returns_focus() {
	let now = clock::now_ms();
	let fixture = large_space_graph_fixture();
	for (index, width) in [640., 720., 1100., 1264., 1440., 2200.].into_iter().enumerate() {
		check_graph_foot_find_at_width(width, index, now, &fixture);
	}
}

/// Dragging a topic across a neighboring topic in a 45-topic graph keeps the dragged cluster locked
/// to the cursor, glides neighbors smoothly without single-frame teleports, keeps edge curve signs
/// steady, and asks for zero frames once springs settle.
#[test]
fn graph_cluster_drag_glides_neighbors_without_jumps_and_settles_at_rest() {
	let now = clock::now_ms();
	let fixture = large_space_graph_fixture();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph });
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), fixture, cx));
	});
	settle(&mut cx, window);

	let (bounds, dragged_id, start_screen, target_screen, base_signs) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let b = g.last_canvas_bounds.get();
		let scene = g.last_scene.borrow().as_ref().unwrap().clone();
		let cam = g.cam.unwrap_or_else(|| crate::derive::graph::home_cam(scene.frame));
		let proj = crate::derive::graph::project(cam, scene.frame);
		let dragged = &scene.sky.clusters[0];
		let neighbor = &scene.sky.clusters[1];
		let (sx0, sy0) = proj.screen(dragged.cx, dragged.cy);
		let (sx1, sy1) = proj.screen(neighbor.cx + 24., neighbor.cy + 6.);
		let signs: HashMap<(String, String), f32> = scene.rest_edges.iter().map(|e| ((e.from.clone(), e.to.clone()), e.bow_sign)).collect();
		(b, dragged.topic_id.clone(), (sx0, sy0), (sx1, sy1), signs)
	});

	let to_win = |sx: f32, sy: f32| gpui_kit::point(bounds.origin.x + px(sx), bounds.origin.y + px(sy));
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: to_win(start_screen.0, start_screen.1), click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();

	let mut prev_pos: HashMap<String, (f32, f32)> = cx.update(|cx| {
		frame.read(cx).graph().read(cx).last_scene.borrow().as_ref().unwrap().sky.clusters.iter().map(|k| (k.topic_id.clone(), (k.cx, k.cy))).collect()
	});
	let steps = 24;
	let mut worst_neighbor_step = 0.0f32;

	for step in 1..=steps {
		let t = step as f32 / steps as f32;
		let sx = start_screen.0 + (target_screen.0 - start_screen.0) * t;
		let sy = start_screen.1 + (target_screen.1 - start_screen.1) * t;
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: to_win(sx, sy), pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
		})
		.unwrap();
		cx.background_executor().advance_clock(Duration::from_micros(8_333));
		cx.update_window(window, |_, window, cx| {
			window.simulate_next_frame(cx);
			window.draw(cx).clear(cx);
		})
		.unwrap();

		let (cur_pos, cur_signs, cursor_layout) = cx.update(|cx| {
			let g = frame.read(cx).graph().read(cx);
			let scene = g.last_scene.borrow().as_ref().unwrap().clone();
			let cam = g.cam.unwrap_or_else(|| crate::derive::graph::home_cam(scene.frame));
			let pos: HashMap<String, (f32, f32)> = scene.sky.clusters.iter().map(|k| (k.topic_id.clone(), (k.cx, k.cy))).collect();
			let signs: HashMap<(String, String), f32> = scene.rest_edges.iter().map(|e| ((e.from.clone(), e.to.clone()), e.bow_sign)).collect();
			(pos, signs, crate::derive::graph::project(cam, scene.frame).layout(sx, sy))
		});
		let &(dx, dy) = cur_pos.get(&dragged_id).unwrap();
		if (sx - start_screen.0).hypot(sy - start_screen.1) >= 4. {
			assert!((dx - cursor_layout.0).hypot(dy - cursor_layout.1) < 2.0, "step {step}: dragged cluster lagged cursor");
		}
		for (pair, &sign) in &cur_signs {
			assert_eq!(base_signs.get(pair).copied(), Some(sign), "step {step}: rest edge {pair:?} changed bow_sign");
		}
		for (id, &(nx, ny)) in &cur_pos {
			if id != &dragged_id {
				let &(px_old, py_old) = prev_pos.get(id).unwrap();
				worst_neighbor_step = worst_neighbor_step.max((nx - px_old).hypot(ny - py_old));
			}
		}
		prev_pos = cur_pos;
	}

	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to_win(target_screen.0, target_screen.1), click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(worst_neighbor_step > 0.5, "expected neighbors to glide aside, got {worst_neighbor_step:.2}");
	assert!(worst_neighbor_step < 18., "neighbor jumped {worst_neighbor_step:.1} layout units in one 120 Hz drag frame");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "graph still asked frames at rest after drag settled");
}

const CALC_SPACE_ID: &str = "spc_calc";

/// A realistic 0-file Calculus 1 space with a 16-topic teacher-sketched map.
fn calc_sketched_path() -> crate::records::space_study::Path {
	use crate::records::space_study::{Path, PathTopic};

	let topic = |id: &str, name: &str, covers: &str, after: &[&str]| PathTopic {
		id: id.to_owned().into(),
		name: name.to_owned().into(),
		covers: covers.to_owned().into(),
		status: TopicStatus::Untested,
		rate: None,
		right: 0,
		hinted: 0,
		partial: 0,
		answered: 0,
		after: after.iter().map(|s| (*s).to_owned().into()).collect(),
		graph_topic: None,
	};
	Path {
		goal: "Master Calculus 1".into(),
		next_id: Some("pth_limits".into()),
		topics: vec![
			topic("pth_limits", "Limits and limit laws", "Evaluating finite limits algebraically and graphically.", &[]),
			topic("pth_cont", "Continuity", "One-sided limits, removable discontinuities, and continuous functions.", &["pth_limits"]),
			topic("pth_ivt", "Intermediate value theorem", "Using continuity to prove roots exist on closed intervals.", &["pth_cont"]),
			topic("pth_def", "Definition of the derivative", "Instantaneous rate of change as the limit of difference quotients.", &["pth_limits"]),
			topic("pth_power", "Power and sum rules", "Fast differentiation of polynomials and linear combinations.", &["pth_def"]),
			topic("pth_prod", "Product and quotient rules", "Differentiating products and ratios of functions cleanly.", &["pth_power"]),
			topic("pth_chain", "Chain rule", "Differentiating composite functions layer by layer.", &["pth_prod"]),
			topic("pth_impl", "Implicit differentiation", "Finding slopes on curves not solved explicitly for y.", &["pth_chain"]),
			topic("pth_rates", "Related rates", "Linking changing geometric quantities over time.", &["pth_impl"]),
			topic("pth_lin", "Linear approximation", "Estimating nearby function values with tangent lines.", &["pth_def"]),
			topic("pth_ext", "Extreme values", "Critical points and finding absolute extrema on closed intervals.", &["pth_power"]),
			topic("pth_mvt", "Mean value theorem", "Connecting average and instantaneous rates of change.", &["pth_ext"]),
			topic("pth_curve", "Curve sketching", "First and second derivative tests for shape and inflection.", &["pth_mvt"]),
			topic("pth_opt", "Optimization", "Setting up and solving applied max and min problems.", &["pth_curve"]),
			topic("pth_anti", "Antiderivatives", "Reversing differentiation rules and initial value problems.", &["pth_chain"]),
			topic("pth_ftc", "Fundamental theorem of calculus", "Connecting definite integrals with antiderivatives and net area.", &["pth_anti"]),
		],
	}
}

fn sketched_calc_graph_fixture() -> GraphData {
	let path = calc_sketched_path();
	let merged = crate::derive::space_sky::graph_topics(Some(&path), crate::records::graph::TopicGraph::default());
	GraphData {
		scope: Some(CALC_SPACE_ID.into()),
		grouping: false,
		min_facts_for_topics: 10,
		topics: merged.graph.topics,
		topic_links: merged.graph.links,
		facts: merged.graph.facts,
		snapshot: Some(GraphSnapshotView::default()),
		path_topics: merged.path_topics,
		..GraphData::default()
	}
}

fn calc_snapshot(now: i64) -> crate::records::feed::Snapshot {
	let mut data = views::with_data(now);
	if let crate::records::Read::Ready(spaces) = &mut data.spaces {
		let calc = crate::records::spaces::Space::from_summary(&gs_json::json!({
			"id": CALC_SPACE_ID,
			"name": "Calculus 1",
			"color": 4
		}));
		spaces.insert(0, calc);
	}
	data.progress.insert(CALC_SPACE_ID.into(), crate::records::Read::Ready(crate::records::progress::SpaceProgress::default()));
	data
}

#[test]
fn sketched_path_graph_renders_teaches_finds_and_never_leaks_fake_facts() {
	let place = Place::Space { id: CALC_SPACE_ID.into(), page: SpacePage::Graph };
	let fixture = sketched_calc_graph_fixture();
	let shows = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId| {
		cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
	};

	// 1. Wide (1440x900) and narrow (720x900): 0-file Calc 1 space opens directly to the
	//    constellation (never the empty "add files" state), renders all 16 sketched topics,
	//    shows topic count without fake fact counts, and hides All facts.
	for (width, class) in [(1440., crate::look::compose::Width::Wide), (720., crate::look::compose::Width::Narrow)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| calc_snapshot(clock::now_ms()), place.clone());
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.set_fixture(Some(CALC_SPACE_ID.into()), fixture.clone(), cx));
		});
		check_settled(&mut cx, window, &frame, class, "graph-sketched-calc-rest");

		assert!(!shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:empty-message".into())), "sketched map must not show empty state");
		assert!(!shows(&mut cx, window, ctl("graph", "all-facts")), "All facts must stay hidden when a sketched space has 0 real facts");
		assert!(shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:topics-count-n".into())), "foot bar must show sketched topic count");
		assert!(!shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:facts-count-n".into())), "foot bar must not show fake fact counts");

		if (width - 1440.).abs() < 1. {
			headless::save_picture(&mut cx, window, "graph-sketched-calc-rest-1440");
		}

		// 2. Selecting a sketched topic opens its clean detail panel with covers + Teach me,
		//    zero fake moons, and zero fake fact counts.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_topic(Some("pth_chain".into()), cx));
		});
		settle_flight(&mut cx, window);
		check_settled(&mut cx, window, &frame, class, "graph-sketched-calc-selected");

		assert!(shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:topic-name".into())), "selected sketched topic must show its title");
		assert!(shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:topic-covers".into())), "selected sketched topic must show its covers description");
		assert!(shows(&mut cx, window, ctl("graph", "study-topic")), "selected sketched topic must show Teach me button");
		assert!(!shows(&mut cx, window, ctl("graph", "topic-moon-0")), "sketched topic must not show fake fact moons");
		assert!(!shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:topic-score".into())), "untested sketched topic must not show fake 5-fact score line");
		assert!(!shows(&mut cx, window, ctl("graph", "delete-fact")), "sketched topic must never show Delete fact");

		if (width - 1440.).abs() < 1. {
			headless::save_picture(&mut cx, window, "graph-sketched-calc-selected-1440");
		}

		// Attempting to pick a synthetic path star redirects to its topic and never opens fact-pane.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_fact("pth_limits#0".into(), cx));
		});
		settle_flight(&mut cx, window);
		let (sel_topic, sel_fact) = cx.update(|cx| {
			let g = frame.read(cx).graph().read(cx);
			(g.selected_topic.clone(), g.selected_fact.clone())
		});
		assert_eq!(sel_topic.as_deref(), Some("pth_limits"), "synthetic star click should open its topic");
		assert_eq!(sel_fact, None, "synthetic star must never open a fact panel");
		assert!(!shows(&mut cx, window, ctl("graph", "delete-fact")), "synthetic star must never reveal Delete fact");
	}

	// 3. Teach me launches a PathTopic lesson, Find matches cleanly without fake fact counts,
	//    and zooming in stays clean.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| calc_snapshot(clock::now_ms()), place.clone());
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(CALC_SPACE_ID.into()), fixture.clone(), cx));
	});
	settle(&mut cx, window);

	// Zoom in twice and verify clean render.
	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-sketched-calc-zoomed");
	headless::save_picture(&mut cx, window, "graph-sketched-calc-zoomed-1440");

	// Open Find via ⌘F, search "derivative", verify clean match count (no fake fact count).
	cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("derivative", cx)).unwrap();
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-sketched-calc-find");
	assert!(shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:match-topics-n".into())), "Find must show matched topic count");
	assert!(!shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:match-facts-n".into())), "Find must not show fake fact counts on sketched-only space");
	headless::save_picture(&mut cx, window, "graph-sketched-calc-find-1440");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);

	// Pick Chain rule and click Teach me -> launches a PathTopic lesson on "pth_chain".
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some("pth_chain".into()), cx));
	});
	settle_flight(&mut cx, window);
	Frame::take_fixed_starts();
	click_and_settle(&mut cx, window, ctl("graph", "study-topic"));
	assert_eq!(Frame::take_fixed_starts(), [gpui_kit::SharedString::from("pth_chain")], "Teach me did not start PathTopic lesson on pth_chain");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_new".into()), "Teach me did not open the new lesson");
}

#[test]
fn mixed_sketched_path_keeps_real_facts_and_empty_space_stays_empty() {
	let place = Place::Space { id: CALC_SPACE_ID.into(), page: SpacePage::Graph };
	let shows = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId| {
		cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
	};

	// Space with neither path nor files still shows the empty state.
	let (mut cx_e, window_e, frame_e) = open_in(size(px(1440.), px(HEIGHT)), |_| calc_snapshot(clock::now_ms()), place.clone());
	prepare_empty_graph(&mut cx_e, window_e, &frame_e, Some(CALC_SPACE_ID));
	check_settled(&mut cx_e, window_e, &frame_e, crate::look::compose::Width::Wide, "graph-empty-no-path");
	assert!(shows(&mut cx_e, window_e, gpui_kit::ElementId::Name("txt:graph:empty-message".into())), "space without path or files must still show empty state");
	assert!(shows(&mut cx_e, window_e, ctl("graph", "empty-new-chat")));
	assert!(shows(&mut cx_e, window_e, ctl("graph", "empty-add-files")));

	// Mixed space (sketched path + real studied facts + extra real topic outside path):
	// real facts light up, All facts lists ONLY real propositions, and Teach me dispatches
	// Teach::Topic on matched topics and Teach::PathTopic on sketched-only topics.
	let now = clock::now_ms();
	let mut mixed_path = calc_sketched_path();
	mixed_path.topics[0].graph_topic = Some("t_lim_real".into());
	mixed_path.topics[0].status = TopicStatus::Strong;
	mixed_path.topics[0].rate = Some(0.9);
	mixed_path.topics[0].right = 2;
	mixed_path.topics[0].answered = 2;
	let real_facts = vec![
		fact("f_eps", "t_lim_real", "Epsilon-delta limit", "Formal limit definition.", "chat_calc", true, vec![ans(Outcome::Right, Some(now), Some(5))]),
		fact("f_squeeze", "t_lim_real", "Squeeze theorem", "Bounds a function between two sharing a limit.", "chat_calc", true, vec![ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_taylor", "t_extra_taylor", "Taylor polynomial", "Local polynomial approximation from derivatives.", "chat_calc", true, vec![ans(Outcome::Hinted, Some(now), Some(3))]),
	];
	let real_topics = vec![
		GraphTopicRecord { id: "t_lim_real".into(), name: "Limits and limit laws".into(), members: vec!["f_eps".into(), "f_squeeze".into()], ungrouped: false, column: 0, status: TopicStatus::Strong, rate: Some(0.9), right: 2, hinted: 0, partial: 0, answered: 2, sure_misses: 0 },
		GraphTopicRecord { id: "t_extra_taylor".into(), name: "Taylor Series".into(), members: vec!["f_taylor".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.5), right: 0, hinted: 1, partial: 0, answered: 1, sure_misses: 0 },
	];
	let merged = crate::derive::space_sky::graph_topics(
		Some(&mixed_path),
		crate::records::graph::TopicGraph { topics: real_topics, links: Vec::new(), facts: real_facts.clone() },
	);
	let propositions: Vec<GraphProposition> = real_facts.iter().map(|f| prop(f, "2026-12-01T10:00:00Z")).collect();
	let mixed_fixture = GraphData {
		scope: Some(CALC_SPACE_ID.into()),
		grouping: false,
		min_facts_for_topics: 10,
		topics: merged.graph.topics,
		topic_links: merged.graph.links,
		facts: merged.graph.facts,
		snapshot: Some(GraphSnapshotView { propositions, sessions: HashMap::from([("chat_calc".to_owned(), "Calc 1 chat".to_owned())]), ..GraphSnapshotView::default() }),
		path_topics: merged.path_topics,
		..GraphData::default()
	};
	let (mut cx_m, window_m, frame_m) = open_in(size(px(1440.), px(HEIGHT)), |_| calc_snapshot(clock::now_ms()), place);
	cx_m.update(|cx| {
		let graph = frame_m.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(CALC_SPACE_ID.into()), mixed_fixture, cx));
	});
	check_settled(&mut cx_m, window_m, &frame_m, crate::look::compose::Width::Wide, "graph-mixed-calc");
	assert!(shows(&mut cx_m, window_m, ctl("graph", "all-facts")), "mixed space with real facts must show All facts");
	// Extra real topic outside the sketched path is present and pickable.
	cx_m.update(|cx| frame_m.read(cx).graph().clone().update(cx, |g, cx| g.pick_topic(Some("t_extra_taylor".into()), cx)));
	settle_flight(&mut cx_m, window_m);
	assert!(shows(&mut cx_m, window_m, ctl("graph", "topic-moon-0")), "real extra topic keeps its clickable fact moon");
	// Matched path topic (pth_limits -> t_lim_real) shows real moons and starts Teach::Topic("t_lim_real").
	cx_m.update(|cx| frame_m.read(cx).graph().clone().update(cx, |g, cx| g.pick_topic(Some("pth_limits".into()), cx)));
	settle_flight(&mut cx_m, window_m);
	assert!(shows(&mut cx_m, window_m, ctl("graph", "topic-moon-0")), "matched path topic keeps its real fact moons");
	Frame::take_fixed_starts();
	click_and_settle(&mut cx_m, window_m, ctl("graph", "study-topic"));
	assert_eq!(Frame::take_fixed_starts(), [gpui_kit::SharedString::from("t_lim_real")], "Study on matched path topic must start its Graph topic lesson");
}

#[test]
fn sketched_path_graph_passes_narrow_and_short_alone_rooms() {
	let place = Place::Space { id: CALC_SPACE_ID.into(), page: SpacePage::Graph };
	let fixture = sketched_calc_graph_fixture();
	let shows = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId| {
		cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
	};

	for (width, height, label) in [(640., HEIGHT, "graph-sketched-640x900"), (640., 440., "graph-sketched-640x440-alone")] {
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| calc_snapshot(clock::now_ms()), place.clone());
		cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.set_fixture(Some(CALC_SPACE_ID.into()), fixture.clone(), cx)));
		check_settled(&mut cx, window, &frame, crate::look::compose::Width::Narrow, label);
		cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.pick_topic(Some("pth_chain".into()), cx)));
		settle_flight(&mut cx, window);
		check_settled(&mut cx, window, &frame, crate::look::compose::Width::Narrow, &format!("{label}-selected"));
		assert!(shows(&mut cx, window, ctl("graph", "study-topic")), "{label}: Teach me missing");
		assert!(!shows(&mut cx, window, ctl("graph", "topic-moon-0")), "{label}: fake moon rendered");
	}
}

#[test]
fn sketched_path_graph_deep_zoom_and_drag_reset() {
	let place = Place::Space { id: CALC_SPACE_ID.into(), page: SpacePage::Graph };
	let fixture = sketched_calc_graph_fixture();
	let shows = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: gpui_kit::ElementId| {
		cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
	};

	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| calc_snapshot(clock::now_ms()), place);
	cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.set_fixture(Some(CALC_SPACE_ID.into()), fixture, cx)));
	settle(&mut cx, window);

	for _ in 0..8 {
		click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
		settle_flight(&mut cx, window);
		let near = cx.update(|cx| {
			let g = frame.read(cx).graph().read(cx);
			let s = g.last_scene.borrow();
			s.as_ref().zip(g.cam).is_some_and(|(s, c)| crate::derive::graph::is_near(crate::derive::graph::pitch_of(c, s.frame, s.nn), c.z))
		});
		if near {
			break;
		}
	}
	let (is_near_now, star_pt, star_topic) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let b = g.last_canvas_bounds.get();
		let s = g.last_scene.borrow().as_ref().unwrap().clone();
		let c = g.cam.unwrap();
		let proj = crate::derive::graph::project(c, s.frame);
		let in_view_star = s
			.sky
			.clusters
			.iter()
			.flat_map(|k| k.stars.iter())
			.find_map(|st| {
				let (sx, sy) = proj.screen(st.cx, st.cy);
				(sx > 40. && sx < f32::from(b.size.width) - 40. && sy > 40. && sy < f32::from(b.size.height) - 40.)
					.then(|| (gpui_kit::point(b.origin.x + px(sx), b.origin.y + px(sy)), st.topic_id.clone()))
			})
			.expect("a sketched star is visible in near view");
		(crate::derive::graph::is_near(crate::derive::graph::pitch_of(c, s.frame, s.nn), c.z), in_view_star.0, in_view_star.1)
	});
	assert!(is_near_now, "zoom-in did not reach near view on sketched space");
	assert!(!shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:in-view-lit".into())), "near view must not show 0 of 0 lit");
	assert!(!shows(&mut cx, window, gpui_kit::ElementId::Name("txt:graph:in-view-facts-n".into())), "near view must not show fake fact count");

	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: star_pt, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	let (hov_t, hov_f) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		(g.hovered_topic.clone(), g.hovered_fact.clone())
	});
	assert_eq!(hov_t.as_deref(), Some(star_topic.as_str()), "hovering a sketched star in near view must hover its topic");
	assert_eq!(hov_f, None, "hovering a sketched star in near view must not hover a fake fact");

	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: star_pt, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: star_pt, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle_flight(&mut cx, window);
	let (sel_t, sel_f) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		(g.selected_topic.clone(), g.selected_fact.clone())
	});
	assert_eq!(sel_t.as_deref(), Some(star_topic.as_str()), "clicking a sketched star in near view must select its topic");
	assert_eq!(sel_f, None, "clicking a sketched star in near view must never open a fact panel");

	// Close panel, fly to whole space, drag a sketched topic cluster, and click Reset layout.
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle_flight(&mut cx, window);
	cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.fly_whole(cx)));
	settle_flight(&mut cx, window);
	let (from, to) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let b = g.last_canvas_bounds.get();
		let s = g.last_scene.borrow().as_ref().unwrap().clone();
		let c = g.cam.unwrap_or_else(|| crate::derive::graph::home_cam(s.frame));
		let proj = crate::derive::graph::project(c, s.frame);
		let (sx, sy) = proj.screen(s.sky.clusters[0].cx, s.sky.clusters[0].cy);
		(gpui_kit::point(b.origin.x + px(sx), b.origin.y + px(sy)), gpui_kit::point(b.origin.x + px(sx + 60.), b.origin.y + px(sy + 24.)))
	});
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle_flight(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("graph", "reset-layout")), "dragging a sketched cluster must enable Reset layout");
	click_and_settle(&mut cx, window, ctl("graph", "reset-layout"));
	settle_flight(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).custom_positions.is_empty()), "Reset layout must clear custom positions");
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-sketched-after-reset");
}

/// Notes picked for Unsorted are read to the end wherever the learner goes: a file that fails is
/// named over Unsorted's Graph while it shows, else in a notice.
#[test]
fn an_import_outlives_a_visit_to_a_space_and_says_what_failed() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Graph);
	prepare_no_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let failed = |name: &str| Ok(vec![NotesImportResult { file_name: name.to_owned(), error: Some("Couldn't read it. It isn't plain text.".to_owned()) }]);
	cx.update(|cx| {
		graph.update(cx, |g, _| g.importing = true);
		frame.update(cx, |f, cx| f.open_at(Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph }, cx));
	});
	settle(&mut cx, window);
	assert!(cx.update(|cx| graph.read(cx).importing), "opening a space forgot the import still running");

	cx.update(|cx| graph.update(cx, |g, cx| g.import_notes_paths(vec!["late.md".into()], cx)));
	let said = cx.update(|cx| frame.read(cx).notice_words());
	assert!(said.iter().any(|words| words == "Wait for the last notes to finish, then add the files again."), "notes picked during an import were left out without a word: {said:?}");

	cx.update(|cx| graph.update(cx, |g, cx| g.finish_import(failed("scan.md"), cx)));
	let (said, lines, importing) = cx.update(|cx| (frame.read(cx).notice_words(), graph.read(cx).import_errors.clone(), graph.read(cx).importing));
	assert!(said.iter().any(|words| words.contains("scan.md: Couldn't read it.")), "nothing says the import failed: {said:?}");
	assert!(lines.is_empty(), "a space's Graph shows Unsorted's import: {lines:?}");
	assert!(!importing, "the import never ended");

	cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Graph, cx)));
	settle(&mut cx, window);
	cx.update(|cx| graph.update(cx, |g, cx| g.finish_import(failed("photo.md"), cx)));
	let (said, lines) = cx.update(|cx| (frame.read(cx).notice_words(), graph.read(cx).import_errors.clone()));
	assert!(lines.iter().any(|line| line.contains("photo.md")), "Unsorted's Graph does not name the file: {lines:?}");
	assert!(!said.iter().any(|words| words.contains("photo.md")), "the file is named twice: {said:?}");
}
