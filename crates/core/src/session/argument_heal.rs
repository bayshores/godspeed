//! The weak-model argument heal.
//!
//! Weak models send JSON-string-encoded values (`"mode": "\"recall\""`), and the schema error for
//! a literal never names the expected values, so they re-send the same payload in a loop. A
//! string where the schema expects a literal union, boolean, null, number or array is parsed
//! and kept when the parsed value fits. Well-formed arguments come back as they were; what
//! cannot be healed stays for validation to reject honestly.
//!
//! A saved call holds healed arguments. Lessons saved by an older build hold them as the model
//! sent them, so `heal_saved_call` heals those when the lesson is read.

use std::sync::LazyLock;

use gs_json::{Json, js_number, json, parse};

use super::question_core::{ask_input_schema, problem_choice_fields, study_quiz_input_object};
use super::schema::object;
use crate::contracts::chat::TOPIC_DONE_TOOL;
use crate::messages::native_messages::{HOMEWORK_PART_TOOL, PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL};
use crate::messages::pending::is_graded_tool;

static QUIZ: LazyLock<Json> = LazyLock::new(study_quiz_input_object);
static ASK: LazyLock<Json> = LazyLock::new(ask_input_schema);
/// The fields of `problem` that are not plain text.
static PROBLEM: LazyLock<Json> = LazyLock::new(|| {
	let mut fields = problem_choice_fields();
	fields.push(("target", json!({ "type": "array" })));
	object(&[], fields)
});

/// The literal values a property accepts (none when it is not a literal union or a literal).
fn literals_of(prop: &Json) -> Vec<&Json> {
	if let Some(members) = prop["anyOf"].as_arr() {
		return members.iter().flat_map(literals_of).collect();
	}
	prop.get("const").into_iter().collect()
}

/// Whether the property accepts null, alone or as a union member.
fn accepts_null(prop: &Json) -> bool {
	prop["type"].as_str() == Some("null") || prop["anyOf"].as_arr().is_some_and(|ms| ms.iter().any(|m| m["type"].as_str() == Some("null")))
}

/// `includes` over literals: only scalars can match, since a parsed object is never a literal.
fn includes(literals: &[&Json], value: &Json) -> bool {
	matches!(value, Json::Null | Json::Bool(_) | Json::Num(_) | Json::Str(_)) && literals.contains(&value)
}

/// The parsed value when it fits what the property expects.
fn fixed_value(prop: &Json, raw: &str, parsed: Option<&Json>) -> Option<Json> {
	let literals = literals_of(prop);
	if !literals.is_empty() {
		if literals.iter().any(|l| l.as_str() == Some(raw)) {
			return None;
		}
		if let Some(p) = parsed.filter(|p| includes(&literals, p)) {
			return Some(p.clone());
		}
	}
	let parsed = parsed?;
	// Type.Null carries no const, so a union of literals and null must also accept "null".
	let fits = match (parsed, prop["type"].as_str()) {
		(Json::Null, _) => accepts_null(prop),
		(Json::Bool(_), Some("boolean")) => true,
		(Json::Num(_), Some("number" | "integer")) => true,
		(Json::Arr(_), Some("array")) => true,
		_ => false,
	};
	fits.then(|| parsed.clone())
}

/// Heals string-encoded values in `args` against the properties of `schema`.
pub fn heal_encoded_arguments(args: &Json, schema: &Json) -> Json {
	let (Some(object), Some(properties)) = (args.as_obj(), schema["properties"].as_obj()) else { return args.clone() };
	let mut healed = args.clone();
	for (key, prop) in properties.iter() {
		let Some(raw) = object.get(key).and_then(Json::as_str) else { continue };
		if let Some(fixed) = fixed_value(prop, raw, parse(raw).ok().as_ref())
			&& let Some(target) = healed.as_obj_mut()
		{
			target.insert(key.clone(), fixed);
		}
	}
	healed
}

/// `key` of a saved call healed against the quiz schema, when it holds a quiz.
fn heal_quiz_at(parent: &mut Json, key: &str) {
	if let Some(quiz) = parent.get_mut(key) {
		*quiz = heal_encoded_arguments(quiz, &QUIZ);
	}
}

/// A number sent bare becomes the text its field holds.
fn number_as_text(args: &mut Json, key: &str) {
	if let Some(value) = args.get_mut(key)
		&& let Json::Num(number) = *value
	{
		*value = Json::from(js_number(number));
	}
}

/// A word sent with its quotes, or null sent as a word, becomes the bare value.
fn unquote(args: &mut Json, key: &str) {
	if let Some(value) = args.get_mut(key)
		&& let Some(bare @ (Json::Str(_) | Json::Null)) = value.as_str().and_then(|raw| parse(raw).ok())
	{
		*value = bare;
	}
}

/// Heals the arguments of a saved call of `tool` in place, for the fields the app reads.
pub(crate) fn heal_saved_call(tool: &str, args: &mut Json) {
	match tool {
		graded if is_graded_tool(graded) => *args = heal_encoded_arguments(args, &QUIZ),
		"ask_user_question" => *args = heal_encoded_arguments(args, &ASK),
		PRACTICE_PROBLEM_TOOL => {
			*args = heal_encoded_arguments(args, &PROBLEM);
			number_as_text(args, "number");
		}
		HOMEWORK_PART_TOOL => number_as_text(args, "part"),
		PRACTICE_CONCLUDE_TOOL => {
			for field in ["outcome", "rung", "missClass"] {
				unquote(args, field);
			}
		}
		TOPIC_DONE_TOOL => {
			heal_quiz_at(args, "review");
			if let Some(opener) = args.get_mut("opener") {
				heal_quiz_at(opener, "quiz");
			}
		}
		_ => {}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;

	fn schema() -> Json {
		json!({ "properties": {
			"mode": { "anyOf": [{ "type": "string", "const": "recall" }, { "type": "string", "const": "teach" }] },
			"nothing": { "anyOf": [{ "type": "string", "const": "x" }, { "type": "null" }] },
			"flag": { "type": "boolean" },
			"count": { "type": "integer" },
			"list": { "type": "array" },
			"name": { "type": "string" }
		} })
	}

	#[test]
	fn encoded_values_are_parsed_when_they_fit() {
		let args = json!({ "mode": "\"recall\"", "nothing": "null", "flag": "true", "count": "3", "list": "[1,2]", "name": "\"keep\"", "other": "1" });
		let healed = heal_encoded_arguments(&args, &schema());
		assert_eq!(stringify(&healed), r#"{"mode":"recall","nothing":null,"flag":true,"count":3,"list":[1,2],"name":"\"keep\"","other":"1"}"#);
	}

	#[test]
	fn good_and_unhealable_values_stay() {
		let args = json!({ "mode": "recall", "flag": "maybe", "count": "[1]", "list": "{}" });
		assert_eq!(heal_encoded_arguments(&args, &schema()), args);
		assert_eq!(heal_encoded_arguments(&json!([1]), &schema()), json!([1]));
		assert_eq!(heal_encoded_arguments(&args, &json!({})), args);
	}

	#[test]
	fn a_saved_call_reads_as_its_tool_read_it() {
		let healed = |tool: &str, mut args: Json| {
			heal_saved_call(tool, &mut args);
			args
		};
		let options = json!([{ "label": "Yes" }, { "label": "No" }]);
		let encoded = stringify(&options);
		let quiz = healed("quiz", json!({ "question": "Q?", "type": "\"check\"", "options": encoded, "multiSelect": "false" }));
		assert_eq!(quiz, json!({ "question": "Q?", "type": "check", "options": options, "multiSelect": false }));
		let ask = healed("ask_user_question", json!({ "question": "Q?", "options": encoded, "multiSelect": "true" }));
		assert_eq!(ask, json!({ "question": "Q?", "options": options, "multiSelect": true }));
		let problem = healed("problem", json!({ "number": 3, "statement": "4", "options": encoded, "multiSelect": "false", "target": "[\"rec\"]" }));
		assert_eq!(problem, json!({ "number": "3", "statement": "4", "options": options, "multiSelect": false, "target": ["rec"] }));
		assert_eq!(healed("part", json!({ "part": 2 })), json!({ "part": "2" }));
		let conclude = healed("conclude", json!({ "outcome": "\"solved\"", "rung": "null", "missClass": "\"cue\"", "verdict": "\"Good\"" }));
		assert_eq!(conclude, json!({ "outcome": "solved", "rung": null, "missClass": "cue", "verdict": "\"Good\"" }));
		let done = healed("topic_done", json!({ "nodeId": "n1", "review": { "multiSelect": "false" }, "opener": { "lead": "Next.", "quiz": { "options": encoded } } }));
		assert_eq!(done, json!({ "nodeId": "n1", "review": { "multiSelect": false }, "opener": { "lead": "Next.", "quiz": { "options": options } } }));
	}

	#[test]
	fn a_saved_call_sent_right_stays_as_it_is() {
		let calls = [
			("quiz", json!({ "question": "Q?", "options": [{ "label": "\"a\"" }], "multiSelect": true, "keep": "{\"text\":\"t\"}" })),
			("problem", json!({ "number": "3b", "statement": "[1, 2]", "target": ["rec"] })),
			("conclude", json!({ "outcome": "movedOn", "rung": "R1", "missClass": null })),
			("topic_done", json!({ "nodeId": "n1" })),
			("grade_answer", json!({ "outcome": "\"right\"" })),
			("quiz", Json::Null),
		];
		for (tool, args) in calls {
			let mut read = args.clone();
			heal_saved_call(tool, &mut read);
			assert_eq!(read, args, "{tool}");
		}
	}
}
