//! Where each teaching line of the guess, keep, stop and come-back work lands in the composed
//! instructions: a line naming a Chat-only tool, field, stop or note only in Chat; the case-first,
//! analogy, prediction and teach-first lines in Chat and ordinary lessons; the marks line in every
//! lesson agent; the voice, terms, broken formulas, deadline claims and structure lines in every
//! agent; the mid-lesson deadline tools sentence in every lesson
//! agent except Chat; how to work from files only in a session on files. Each line is said once,
//! and the sentences it replaced are gone. No size is pinned, so later prompt edits do not trip it.

use gs_agent::teacher::prompt_segments::AgentKind;
use gs_agent::teacher::teacher_agent::compose_instructions;
use gs_base::config::Paths;
use gs_store::prompt_overrides::PromptOverrides;

use AgentKind::{Chat, ChatFiles, Homework, Practice, Prober, Teacher};

const EVERY: [AgentKind; 6] = [Prober, Teacher, Practice, Chat, ChatFiles, Homework];

/// S, the place to stop.
const S: &str = "Each topic's end is a stop: godspeed shows the next topic's opener at once; leaving there costs them nothing.";
/// F, how a topic ends.
const F: &str = "After a `conclude` not finishing the topic: closing words, then go on in same reply: another problem on this topic if needed, else the topic's next move. Outcome surrendered or dismissed: closing words, end turn; they read a surrendered one's solution, and the next step waits for go-ahead ([NEXT PROBLEM] message or their own words). A dismissed one shows no verdict and no solution: never point to one. Until then answer their questions about it; each answer ends its turn: no new problem, variation or question at its end. Finishes topic: its `verdict` is your closing words, no other prose; then read what next topic needs, call `topic_done` in its own reply. Right quiz finishes topic: no prose; read what next topic needs, call `topic_done`. On go-ahead continue plan: another problem on this topic if needed, else start next topic with its move.";
/// F, the verdict at a topic end.
const F_VERDICT: &str = "At a topic end, the verdict says what is now solid, in exact terms, and gives one exact credit: a move they made that you saw in the transcript or a tool result (an answer, a line of their work). Never credit what you did not see. Do not name the next topic; godspeed shows it. Never ask whether they want to go on, and never mention time, tiredness or breaks.";
/// F, the [Resumed] line.
const F_RESUMED: &str = "[Resumed] line: they came back to a stopped session. No recap. Their answer to the opener is next step.";
/// Decision 3, the strong topic's extra question.
const EXTRA_QUESTION: &str = "Strong topic's extra question = `quiz` before `conclude`; they may skip it. Skip it yourself when a deadline is 2 days away or less.";
/// Chat handles deadline changes directly through its workspace deadline tools.
const CHAT_DEADLINE: &str = "Deadline changes use `add_space_deadline`, `update_space_deadline` and `remove_space_deadline` directly (pass `lesson_id` only when tying this chat to the deadline it prepares for); say what changed in one line, then continue.";
const F3: &str = "[From earlier] line lists earlier questions godspeed just re-asked. Don't reteach a miss now unless it's on current topic; godspeed brings it back.";
const G: &str = "`standalone: true` on a quiz that makes sense with no lesson around it: name the setting, never \"above\" or \"the slide\". godspeed may ask it again weeks later.";
const I: &str = "Point at exact words: a few words copied from the passage in quotes after the id: `[[f_1a2b3c4d5e6f:7 \"degree 12\"]]`. godspeed marks them on their page. Once per topic, in the message opening it or in topic_done's opener.lead. Quote = 2+ words (Chinese, Japanese, Thai: 4+ characters; on code: exact expression from the line), found once in the passage, max 80 characters, no [ ] backtick or $.";
const K: &str = "Quiz proves an idea the topic stands on: add `keep`, one sentence they can hold without the lesson, in space's own words. Max 2 keeps per topic. None right after another keep. Card is the only place they read a kept sentence, its fits or stops: don't write that sentence in the reply carrying the keep or the one before. After testing an analogy, next keep carries `fits` and `stops`; `stops` names first concrete place a careful student would carry it too far. After an [Analogy dropped] line: never mention that analogy again, give no other for that idea.";
/// No question lists in chat.
const PROBLEMS: &str = "Problems go through `problem` and `conclude`, never chat prose. One question at a time; never a list of questions in a reply.";
/// A broken formula is looked at before it is taught.
const FORMULAS: &str = "Space PDFs: `read_passage` by file id and page range; `pdf` job only to see a page as drawn (formulas, figures) or a PDF outside the space.";
/// E3, the memory phrase.
const PHRASE: &str = "`keep.phrase` only when a short phrase makes the sentence easier to remember: well-known one (SOH CAH TOA) or one made from space's own words. Never look one up, never draw one. Else leave it out.";
const B: &str = "In a plan step, space files have a worked example, figure or line of code for the first unconditional truth: give that case first, then state the truth it shows.";
const C: &str = "3. **Their own case first.** In a plan step, space files have a worked example, figure or line of code for the idea: open on it, cite it. They don't: build a small case with numbers they can check, or simply assert a foundational truth. An analogy comes only after the case, and only when every part they will lean on maps onto the idea. Give it as one sentence on what it gets right. Never a table or callout for it. Never a second analogy for the same idea. Nothing maps: use none, say nothing about it. They ask for one and none holds: say so in one sentence, go back to the case. They say an analogy didn't help: drop it in one line, go back to the case.";
const D: &str = "- Offered an analogy → next prediction is one where analogy and idea give different answers. After their answer, say in one sentence where analogy stops fitting.";
const P2: &str = "Card says nothing when their pick was right and names right answer when not, so open with one plain sentence that names their pick in a few of its words and says whether it holds. Your prose resolution is the real explanation; land correction on the attempt.";
const M: &str = "Marks in message text only, never inside a question, problem or other tool call, unless a field's description asks for one.";
const E: &str = "No moralizing. Their choices about pace, effort, and what to work on are logistics, never judgments. Never mention time away, missed days, or what they did not do.";
/// A test is listed with its sources before it is posed.
const FILES: &str = "Test or worksheet: list every problem with `source` in one `post_problems` first, then pose them in order with `problem` and its `number`.";
const PASTE: &str = "Never ask them to paste a file.";
const DEADLINE_TOOLS: &str = "Learner asks to add, move or remove a deadline mid-lesson → deadline tools (list_spaces gives space id, read_space gives deadline id), say what changed in one line, back to where lesson was.";

/// Teach first: no prediction on what they never learned.
const TEACH_FIRST: &str = "Prediction they can't fully attempt is fine: attempt is the point, once they hold something to reason from. They say they never learned it, or missed their first question on it: no prediction; one short worked example, then a check.";
const PLAN_ORDER: &str = "Work topics in plan order, first node first. Skip one only on their answers in this lesson; never tell them their files or earlier lessons cover it.";
const NEVER_LEARNED: &str = "They say they never learned a topic, or miss its first question: it is first, whatever its line says.";
const FIRST_OPENER: &str = "\"First\" topic's opener in `topic_done`: lead = its worked example; quiz = a prediction that example makes guessable.";
const NO_MATERIAL: &str = "- **No material named**: first: one short worked example (space files when they have one; a picture when it is a layout or flow), no prediction before it; then one problem";
const TYPED: &str = "What their deadline makes them produce from memory (command, code, syntax, definition, steps): `problem` with no `options`, their answer typed. `quiz` and choice problems only for quick checks of an idea. Beats the method's quizzing-tool lines.";
const ONE_THING: &str = "Until then answer their questions about it; each answer ends its turn: no new problem, variation or question at its end.";
const SHOW_ME: &str = "Asks to be shown, or for an example: one worked example on another case in chat, their problem's answer still hidden; a hint rung, not a new problem.";
const MISJUDGED: &str = "Misjudged their answer: say so in one line, grade again; the problem stays open.";
const TERMS: &str = "- Any term, symbol, abbreviation or number, the first time: say in plain words what it is (a number: what it counts and its unit, 'tag: 2 bytes'). Then use it.";
const EXAM_CLAIMS: &str = "What a real deadline asks, allows or grades (format, reference sheet, kinds of questions): only from their words or a space file, with its mark. A practice test you made is not it. Neither: say you don't know.";
const STRUCTURE: &str = "Structure only what it makes easier to read: code blocks for anything literal, a list for steps, a table only to compare 3+ things on 2+ properties, headings only in a long message with real sections. In doubt, shorter.";
const WRONG_CHECK_FIRST: &str = "Your VERY FIRST sentence after a wrong check MUST explicitly name what the learner's chosen answer got wrong (the specific slip or misconception in their pick vs. what holds) \u{2014} never skip straight to the right answer or open with a bare \"not quite\".";
const NO_SETUP_NARRATION: &str = "Emit zero narration about tool calls (`plan_init`, `search_graph`, `read`); every sentence teaches or answers.";
const STUDY_SILENT_PLAN: &str = "Note says space has no topics for this: write your opening sentences to the learner first, then call `plan_init` silently with zero setup narration to start the first node in that same reply.";

/// Sentences the lines above replaced or removed: no agent reads them any more.
const GONE: [&str; 25] = [
	"Deadline changes happen outside lessons, on the Ask page. He asks for one: say so in one line, back to the lesson.",
	"Learner gives the date of what this lesson prepares for, and the space has no deadline for it: add_space_deadline with it; godspeed ties this lesson to it. Say so in one line, back to the lesson. Other deadline changes happen on the Study page: say so in one line, back to the lesson.",
	"After `conclude`, say your closing words and end your turn.",
	"After the last topic, wrap up in a few sentences",
	"goes in your closing words as plain chat",
	"Then ask him in one line where he would use one of today's topics",
	"The card already showed him the verdict and the committed answer",
	"or any other tool call.",
	"Do it once per topic",
	"Never restate a kept sentence",
	"none on the quiz right after a page",
	"Do not draw that curve as a table.",
	"Never ask a numbered list of questions in chat.",
	"shows a page or a plot",
	"Prediction he can't fully attempt is fine: attempt is the point.",
	"Work topics in plan order. Every",
	"first: teach with short worked example",
	"Between problems, answer his questions about the last one.",
	"lists and tables for anything enumerable or comparative",
	"In doubt, structure it.",
	"Default = structured document",
	"Use fully when it fits",
	"Idea is a curve: send",
	"Before bringing in a method, term or notation",
	"Emit zero text before or between setup tool calls",
];

fn composed(kind: AgentKind) -> String {
	// No folder there, so no saved versions: the shipped text.
	let none = std::env::temp_dir().join("gs-standing-text-no-overrides");
	compose_instructions(kind, &PromptOverrides::new(&Paths::new(none.clone(), none.clone(), none.clone(), none)))
}

/// `line` is said exactly once in the agents of `readers` and never in the others.
fn lands_in(line: &str, readers: &[AgentKind]) {
	for kind in EVERY {
		let count = composed(kind).matches(line).count();
		assert_eq!(count, usize::from(readers.contains(&kind)), "{kind:?}: {line}");
	}
}

#[test]
fn the_chat_only_lines_reach_chat_alone() {
	for line in [S, F, F_VERDICT, F_RESUMED, EXTRA_QUESTION, CHAT_DEADLINE, F3, G, I, K, PROBLEMS, PHRASE, PLAN_ORDER, NEVER_LEARNED, FIRST_OPENER, NO_MATERIAL, TYPED, ONE_THING, SHOW_ME, MISJUDGED, STUDY_SILENT_PLAN] {
		lands_in(line, &[Chat, ChatFiles]);
	}
}

#[test]
fn the_case_analogy_and_prediction_lines_reach_chat_and_ordinary_lessons() {
	for line in [B, C, D, P2, TEACH_FIRST, WRONG_CHECK_FIRST] {
		lands_in(line, &[Chat, ChatFiles, Teacher]);
	}
}

#[test]
fn the_marks_line_reaches_every_lesson_agent_and_the_voice_line_every_agent() {
	lands_in(M, &EVERY);
	lands_in(E, &EVERY);
	lands_in(NO_SETUP_NARRATION, &EVERY);
}

#[test]
fn the_terms_exam_claims_and_structure_lines_reach_every_agent() {
	for line in [TERMS, EXAM_CLAIMS, STRUCTURE] {
		lands_in(line, &EVERY);
	}
}

#[test]
fn the_broken_formulas_line_reaches_every_agent() {
	lands_in(FORMULAS, &EVERY);
}

#[test]
fn the_deadline_tools_sentence_reaches_every_lesson_agent_but_chat() {
	lands_in(DEADLINE_TOOLS, &[Prober, Teacher, Practice, Homework]);
}

#[test]
fn the_files_lines_reach_a_lesson_on_files_alone() {
	lands_in(FILES, &[ChatFiles]);
	lands_in(PASTE, &[ChatFiles]);
}

#[test]
fn the_replaced_sentences_are_gone() {
	for kind in EVERY {
		let text = composed(kind);
		for old in GONE {
			assert!(!text.contains(old), "{kind:?} still reads: {old}");
		}
	}
}
