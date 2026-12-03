//! Layout gate and interactive checks for the Knowledge Graph page (`SpacePage::Graph` and
//! `Place::NoSpace(SpacePage::Graph)`): constellation canvas, Find highlight, Topic & Fact panels,
//! All-facts chain table, Delete fact confirmation, and No-space notes import empty state.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_core::study::progress::TopicStatus;

use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::graph::{GraphAnswer, GraphChainRecord, GraphData, GraphFactRecord, GraphProposition, GraphSnapshotView, GraphTopicLink, GraphTopicRecord};
use crate::records::space_study::Outcome;

const SPACE_ID: &str = "spc_prob";

fn ans(outcome: Outcome, at: Option<i64>, level: Option<u8>) -> GraphAnswer {
	GraphAnswer { outcome, answered_at: at, level }
}

fn fact(id: &str, topic: &str, name: &str, stmt: &str, born: &str, in_lessons: bool, answers: Vec<GraphAnswer>) -> GraphFactRecord {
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
		GraphTopicRecord { id: "t_basics".into(), name: "Probability Basics".into(), members: vec!["f_sample".into(), "f_axioms".into(), "f_union".into(), "f_indep".into()], ungrouped: false, column: 0, status: TopicStatus::Strong, rate: Some(0.95), right: 5, hinted: 0, answered: 5, sure_misses: 0 },
		GraphTopicRecord { id: "t_bayes".into(), name: "Conditional & Bayes".into(), members: vec!["f_cond".into(), "f_total".into(), "f_bayes".into(), "f_prior".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.67), right: 6, hinted: 1, answered: 9, sure_misses: 2 },
		GraphTopicRecord { id: "t_rv".into(), name: "Random Variables".into(), members: vec!["f_pmf".into(), "f_cdf".into(), "f_pdf".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.75), right: 1, hinted: 1, answered: 2, sure_misses: 0 },
		GraphTopicRecord { id: "t_exp".into(), name: "Expectation & Variance".into(), members: vec!["f_exp".into(), "f_var".into(), "f_cov".into()], ungrouped: false, column: 2, status: TopicStatus::Shaky, rate: Some(0.75), right: 3, hinted: 0, answered: 4, sure_misses: 1 },
		GraphTopicRecord { id: "t_clt".into(), name: "Limit Theorems".into(), members: vec!["f_lln".into(), "f_clt".into()], ungrouped: false, column: 3, status: TopicStatus::Untested, rate: None, right: 0, hinted: 0, answered: 0, sure_misses: 0 },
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
		GraphChainRecord { id: "arg_1".into(), premises: vec!["f_cond".into(), "f_total".into()], conclusion: "f_bayes".into() },
		GraphChainRecord { id: "arg_2".into(), premises: vec!["f_bayes".into()], conclusion: "f_prior".into() },
		GraphChainRecord { id: "arg_3".into(), premises: vec!["f_sample".into(), "f_axioms".into()], conclusion: "f_union".into() },
		GraphChainRecord { id: "arg_4".into(), premises: vec!["f_exp".into()], conclusion: "f_var".into() },
		GraphChainRecord { id: "arg_5".into(), premises: vec!["f_var".into(), "f_lln".into()], conclusion: "f_clt".into() },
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
	GraphData {
		scope: Some(SPACE_ID.into()),
		grouping: false,
		min_facts_for_topics: 10,
		topics,
		topic_links,
		facts,
		snapshot: Some(GraphSnapshotView { propositions, chains, sessions, file_sources }),
		topic_notes,
		vault_obsidian: true,
	}
}

/// Prepares the populated space Graph screen for `screens.rs`.
pub(super) fn prepare_space_graph(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), Read::Ready(populated_graph_fixture()), cx));
	});
	settle(cx, window);
}

/// Prepares the No-space Graph empty screen (showing Add files) for `screens.rs`.
pub(super) fn prepare_no_space_graph(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		let empty = GraphData {
			scope: None,
			grouping: false,
			min_facts_for_topics: 10,
			topics: Vec::new(),
			topic_links: Vec::new(),
			facts: Vec::new(),
			snapshot: Some(GraphSnapshotView::default()),
			topic_notes: HashMap::new(),
			vault_obsidian: false,
		};
		graph.update(cx, |g, cx| g.set_fixture(None, Read::Ready(empty), cx));
	});
	settle(cx, window);
}

fn check_settled(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, class: crate::look::compose::Width, label: &str) {
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(cx, window);
	let mut breaches = check_frame_rules(cx, window, class, false);
	breaches.extend(tab_order::check_reach(cx, window, frame));
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(cx, window);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	assert!(breaches.is_empty(), "{label} ({class:?}):\n{}", breaches.join("\n"));
}

#[test]
pub(super) fn graph_screens_and_interactions_pass_at_all_four_widths() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };

	// 1. Populated constellation + Topic panel + Fact panel across all 4 widths.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		check_settled(&mut cx, window, &frame, class, "graph-constellation");

		// Pick topic -> docked Topic pane (or full-room pane at narrow) with vault note button.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
		});
		check_settled(&mut cx, window, &frame, class, "graph-topic-pane");
		let note_id = ctl("graph", "topic-note-open");
		let has_note_btn = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().last() == Some(&note_id))).unwrap();
		assert!(has_note_btn, "topic pane with a vault note must render the topic-note-open button ({class:?})");

		// Open Fact pane from topic moon.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx));
		});
		check_settled(&mut cx, window, &frame, class, "graph-fact-pane");

		if (width - 1500.).abs() < 1. {
			let _ = headless::picture(&mut cx, window, "graph-constellation-detail-1500");
		}
	}

	// 2. Find highlight + All-facts chain table + Delete confirmation + Esc cascade at 1500x900.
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
	let _ = headless::picture(&mut cx, window, "graph-find-1500");

	// Close Find via Esc and open All-facts chain table.
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).graph().read(cx).find_open), "Esc did not close Find on Graph");
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| {
			g.toggle_cluster("chat_bayes".to_owned(), cx);
			g.toggle_chain("arg_1".to_owned(), cx);
			g.toggle_chain_nodes(vec!["f_cond".to_owned(), "f_total".to_owned(), "f_bayes".to_owned()], true, cx);
		});
	});
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-all-facts");
	let _ = headless::picture(&mut cx, window, "graph-all-facts-1500");

	// Open Delete confirmation dialog and confirm deletion of selected facts.
	click_and_settle(&mut cx, window, ctl("graph", "chains-delete"));
	settle(&mut cx, window);
	let remaining_before = cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().map_or(0, |d| d.facts.len()));
	assert_eq!(remaining_before, 16);
	click_and_settle(&mut cx, window, ctl("graph-delete", "confirm"));
	cx.background_executor.advance_clock(Duration::from_secs(1));
	cx.run_until_parked();
	settle(&mut cx, window);
	let remaining_after = cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().map_or(0, |d| d.facts.len()));
	assert_eq!(remaining_after, 13);

	// Closing chains while selection is populated leaves chains_open false and caches scene cleanly.
	cx.update_window(window, |_, window, cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| {
			g.chain_selection.insert("f_bayes".to_owned());
			g.close_chains(window, cx);
		});
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		!g.chains_open && g.scene_cache.borrow().is_some()
	}));

	// 3. No-space Graph empty state with Add files across narrow + wide.
	for (width, class) in [WIDTHS[0], WIDTHS[2]] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::NoSpace(SpacePage::Graph));
		prepare_no_space_graph(&mut cx, window, &frame);
		check_settled(&mut cx, window, &frame, class, "graph-no-space-empty");
	}
}

#[test]
fn tab_reaches_the_picture_the_arrows_move_between_topics_and_enter_opens_one() {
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
}
