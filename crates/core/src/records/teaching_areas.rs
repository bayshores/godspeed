//! The area descriptions and part names the window shows stay in the TypeScript.

use std::sync::LazyLock;

use gs_base::re::{Re, collapse_spaces};
use gs_base::text;
use gs_json::{Json, Obj};

use crate::contracts::space::Replies;

/// Longest rule, in characters (code points).
pub const RULE_MAX_CHARS: usize = 200;
/// Most rules in one list.
pub const RULES_MAX: usize = 20;

/// One of the six areas the learner's rules are grouped under.
pub struct TeachingArea {
	pub id: &'static str,
	pub label: &'static str,
}

pub const TEACHING_AREAS: [TeachingArea; 6] = [
	TeachingArea { id: "voice", label: "Voice" },
	TeachingArea { id: "teaching", label: "Lesson flow" },
	TeachingArea { id: "questions", label: "Questions" },
	TeachingArea { id: "facts", label: "Facts and research" },
	TeachingArea { id: "demos", label: "Demos and figures" },
	TeachingArea { id: "files", label: "Your files and formatting" },
];

/// The area a rule joins when none is named: the teacher's own default, and a rule typed in Settings.
pub const DEFAULT_RULE_AREA: &str = "teaching";

/// One line of at most `max` code points: control, format and line-separator characters become
/// spaces, runs of whitespace one space, trimmed. A zero-width joiner or non-joiner stays inside
/// an emoji or a word, which would fall apart without it.
pub fn clean_line(raw: &str, max: usize) -> String {
	const JOINERS: [char; 2] = ['\u{200c}', '\u{200d}'];
	const IN_WORD: &str = r"[\p{L}\p{M}\p{N}\p{Extended_Pictographic}\p{Emoji_Modifier}]";
	static INVISIBLE: LazyLock<Re> = LazyLock::new(|| Re::new(&["(?!(?<=", IN_WORD, r")[\u200c\u200d]", IN_WORD, r")[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]"].concat(), "gu"));
	let line = collapse_spaces(&INVISIBLE.replace(raw, " "));
	let cut: String = gs_json::lone::pair_up(text::trim(&line)).chars().take(max).collect();
	// The cut can end right after a joiner, which then joins nothing.
	text::trim(&cut).trim_end_matches(JOINERS).to_owned()
}

/// What a rule of the wrong length is refused with, to the learner and the teacher alike.
pub fn rule_length_line() -> String {
	format!("A rule is one line of 1 to {RULE_MAX_CHARS} characters.")
}

/// `raw` as one clean line, or why a rule too long is refused: cutting it would drop its end unseen.
pub fn rule_line(raw: &str) -> Result<String, String> {
	let rule = clean_line(raw, usize::MAX);
	if rule.chars().count() > RULE_MAX_CHARS { Err(rule_length_line()) } else { Ok(rule) }
}

/// A rule list as stored: strings only, one line each, no repeats, at most RULES_MAX.
pub fn sanitize_rules(raw: &Json) -> Vec<String> {
	let mut out: Vec<String> = Vec::new();
	for entry in raw.items().iter() {
		let Some(entry) = entry.as_str() else { continue };
		let rule = clean_line(entry, RULE_MAX_CHARS);
		if !rule.is_empty() && !out.contains(&rule) {
			out.push(rule);
		}
	}
	out.truncate(RULES_MAX);
	out
}

/// Area rules made safe to store: known areas only, empty lists dropped.
pub fn sanitize_area_rules(raw: &Json) -> Json {
	let mut out = Obj::new();
	if raw.as_obj().is_none() {
		return Json::Obj(out);
	}
	for area in &TEACHING_AREAS {
		let rules = sanitize_rules(&raw[area.id]);
		if !rules.is_empty() {
			out.insert(area.id, rules);
		}
	}
	Json::Obj(out)
}

/// A title line, then one "- rule" line each.
fn block<'a>(title: &str, rules: impl Iterator<Item = &'a str>) -> String {
	std::iter::once(title.to_owned()).chain(rules.map(|r| format!("- {r}"))).collect::<Vec<_>>().join("\n")
}

/// The rules a lesson follows, each list under its title: every area that has rules, in area
/// order, then the lesson's space (its name and its rules) when it has some.
fn rule_lists<'a>(rules: &'a Json, lesson_space: Option<(&str, &'a [String])>) -> Vec<(String, Vec<&'a str>)> {
	let mut lists: Vec<(String, Vec<&str>)> = Vec::new();
	for area in &TEACHING_AREAS {
		if let Some(list) = rules[area.id].as_arr().filter(|l| !l.is_empty()) {
			lists.push((area.label.to_owned(), list.iter().map(|r| r.str_or_empty()).collect()));
		}
	}
	if let Some((name, space_rules)) = lesson_space.filter(|(_, r)| !r.is_empty()) {
		lists.push((format!("Rules for this space ({name})"), space_rules.iter().map(String::as_str).collect()));
	}
	lists
}

/// The section added after the instructions, or "" when there are no rules. Space rules only
/// come with a lesson in that space.
pub fn learner_rules_section(rules: &Json, lesson_space: Option<(&str, &[String])>) -> String {
	let blocks: Vec<String> = rule_lists(rules, lesson_space).into_iter().map(|(title, list)| block(&title, list.into_iter())).collect();
	if blocks.is_empty() {
		return String::new();
	}
	let intro = ["## The learner's rules", "The learner wrote these rules. Follow them. Where a rule conflicts with the instructions above, the rule wins."];
	intro.iter().map(|s| (*s).to_owned()).chain(blocks).collect::<Vec<_>>().join("\n\n")
}

/// The reply's length, said first in the shape; left out in a space whose replies are Longer.
const EVERY_TURN_LENGTH: &str = "One idea per reply, at most four short lines (under 120 words), then their move.";

/// The reply's shape, said again on every lesson item: a line read once in long instructions fades.
const EVERY_TURN_SHAPE: &str = "Never narrate setup or tool calls. After a wrong check, your first sentence names what their chosen answer got wrong. A worked example: one short line per step.";

/// Said with the shape while the lesson's teacher can draw: a teacher that read the figure
/// tool's description once draws once and then goes back to words.
const EVERY_TURN_FIGURE: &str = "Your answer has a layout (a grid, a graph, a curve, forces, a structure, a tree): this reply carries a `visual`. Never describe what a figure would show.";

/// The block a lesson's later turns repeat: the same rules as `learner_rules_section`, one
/// line each, then the reply's shape (its length only with Short `replies`) and, with `figures`,
/// the line on drawing; no rules, no rules head.
pub fn every_turn_rules(rules: &Json, lesson_space: Option<(&str, &[String])>, figures: bool, replies: Replies) -> String {
	let lines: Vec<&str> = rule_lists(rules, lesson_space).into_iter().flat_map(|(_, list)| list).collect();
	let shape = match replies {
		Replies::Short => format!("{EVERY_TURN_LENGTH} {EVERY_TURN_SHAPE}"),
		Replies::Longer => EVERY_TURN_SHAPE.to_owned(),
	};
	let shape = if figures { format!("{shape}\n{EVERY_TURN_FIGURE}") } else { shape };
	if lines.is_empty() {
		return shape;
	}
	format!("{}\n{shape}", block("Their rules, every turn (they win):", lines.into_iter()))
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn rules_are_cleaned_and_deduplicated() {
		assert_eq!(clean_line("a\u{200b}\tb\u{2028}c  ", 200), "a b c");
		assert_eq!(clean_line("😀😀😀", 2), "😀😀");
		assert_eq!(sanitize_rules(&json!(["x", 1, " x ", "y"])), ["x", "y"]);
		assert!(sanitize_rules(&json!("x")).is_empty());
	}

	#[test]
	fn a_rule_too_long_is_refused_whole_and_never_cut() {
		let longest = "a".repeat(RULE_MAX_CHARS);
		assert_eq!(rule_line(&longest), Ok(longest.clone()));
		assert_eq!(rule_line(&format!("{longest}b")), Err("A rule is one line of 1 to 200 characters.".to_owned()));
		assert_eq!(rule_line(&format!("  {}   b ", "a".repeat(RULE_MAX_CHARS - 2))), Ok(format!("{} b", "a".repeat(RULE_MAX_CHARS - 2))), "extra spaces counted");
		assert_eq!(rule_line("  "), Ok(String::new()));
	}

	#[test]
	fn a_joiner_stays_inside_an_emoji_or_a_word_and_nowhere_else() {
		for whole in ["\u{1f469}\u{200d}\u{1f4bb} Ada", "\u{1f469}\u{1f3fd}\u{200d}\u{1f4bb}", "\u{2764}\u{fe0f}\u{200d}\u{1f525}", "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}"] {
			assert_eq!(clean_line(whole, 200), whole);
		}
		assert_eq!(clean_line("\u{200d}a \u{200c}b\u{200d}", 200), "a b");
		assert_eq!(clean_line("a\u{200d}\u{200d}b", 200), "a b", "a run of joiners joins nothing");
		assert_eq!(clean_line("\u{200c}\u{200d}\u{200d}", 200), "");
		assert_eq!(clean_line("a\u{202e}b\u{2060}c", 200), "a b c", "marks that reverse or hide text still go");
		assert_eq!(clean_line("\u{1f469}\u{200d}\u{1f4bb}", 2), "\u{1f469}", "a cut leaves no joiner at the end");
	}

	#[test]
	fn area_rules_and_the_prompt_section() {
		let rules = sanitize_area_rules(&json!({ "voice": ["Short.", "Short."], "nope": ["x"], "facts": [] }));
		assert_eq!(gs_json::stringify(&rules), r#"{"voice":["Short."]}"#);
		assert_eq!(sanitize_area_rules(&json!([1])), json!({}));
		assert_eq!(learner_rules_section(&json!({}), None), "");
		let space_rules = ["Use Python.".to_owned()];
		assert_eq!(
			learner_rules_section(&rules, Some(("CSE 21", &space_rules))),
			"## The learner's rules\n\nThe learner wrote these rules. Follow them. Where a rule conflicts with the instructions above, the rule wins.\n\nVoice\n- Short.\n\nRules for this space (CSE 21)\n- Use Python."
		);
	}

	#[test]
	fn every_turn_repeats_the_same_rules_then_the_shape() {
		let rules = json!({ "voice": ["Short."], "files": ["No tables."] });
		let space_rules = ["Use Python.".to_owned()];
		assert_eq!(
			every_turn_rules(&rules, Some(("CSE 21", &space_rules)), false, Replies::Short),
			"Their rules, every turn (they win):\n- Short.\n- No tables.\n- Use Python.\nOne idea per reply, at most four short lines (under 120 words), then their move. Never narrate setup or tool calls. After a wrong check, your first sentence names what their chosen answer got wrong. A worked example: one short line per step."
		);
		assert_eq!(
			every_turn_rules(&json!({}), Some(("CSE 21", &[])), false, Replies::Short),
			"One idea per reply, at most four short lines (under 120 words), then their move. Never narrate setup or tool calls. After a wrong check, your first sentence names what their chosen answer got wrong. A worked example: one short line per step."
		);
		assert_eq!(
			every_turn_rules(&rules, None, true, Replies::Short).lines().last(),
			Some("Your answer has a layout (a grid, a graph, a curve, forces, a structure, a tree): this reply carries a `visual`. Never describe what a figure would show."),
			"a lesson whose teacher can draw is told so last"
		);
	}

	#[test]
	fn longer_replies_leave_out_the_length_and_keep_the_rest() {
		let rules = json!({ "voice": ["Short."] });
		assert_eq!(
			every_turn_rules(&rules, None, true, Replies::Longer),
			"Their rules, every turn (they win):\n- Short.\nNever narrate setup or tool calls. After a wrong check, your first sentence names what their chosen answer got wrong. A worked example: one short line per step.\nYour answer has a layout (a grid, a graph, a curve, forces, a structure, a tree): this reply carries a `visual`. Never describe what a figure would show."
		);
	}
}
