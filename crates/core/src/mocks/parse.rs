//! Reading saved mock records (format 2, plus format 1 upgrade on read).

use gs_base::time;
use gs_json::{Json, Obj, json};

use super::mock::{MOCK_FORMAT_VERSION, MockLanguage, are_params, is_function_name, is_mock_id, parse_mock_code, strings};

fn parse_question(raw: &Json) -> Option<Json> {
	raw.as_obj()?;
	let (id, title, statement) = (raw["id"].as_str()?, raw["title"].as_str()?, raw["statement"].as_str()?);
	let mut q = Obj::new();
	q.insert("id", id);
	let facts = strings(&raw["factIds"]);
	if !facts.is_empty() {
		q.insert("factIds", facts);
	}
	q.insert("title", title);
	q.insert("statement", statement);
	match raw["kind"].as_str() {
		Some("text") => {
			q.insert("kind", "text");
			return Some(Json::Obj(q));
		}
		Some("code") => {}
		_ => return None,
	}
	let function = &raw["fn"];
	function.as_obj()?;
	let (name, params) = (function["name"].as_str()?, function["params"].as_arr()?);
	let examples = raw["examples"].as_arr()?;
	let params: Vec<&str> = params.iter().filter_map(Json::as_str).collect();
	// The name and params go into the program that runs the learner's code.
	if !is_function_name(name) || !are_params(&params) {
		return None;
	}
	let examples: Vec<Json> = examples
		.iter()
		.filter(|e| e.as_obj().is_some())
		.filter_map(|e| Some(json!({ "args": e["args"].as_str()?, "expected": e["expected"].as_str()? })))
		.collect();
	q.insert("kind", "code");
	q.insert("fn", json!({ "name": name, "params": params }));
	q.insert("examples", examples);
	Some(Json::Obj(q))
}

fn parse_answers(raw: &Json) -> Json {
	let mut out = Obj::new();
	for (id, a) in raw.as_obj().into_iter().flatten() {
		let Some(text) = a.as_obj().and(a["text"].as_str()) else { continue };
		let mut answer = Obj::new();
		answer.insert("text", text);
		if let Some(language) = MockLanguage::parse(&a["language"]) {
			answer.insert("language", language.as_str());
		}
		if a["code"].as_obj().is_some() {
			answer.insert("code", parse_mock_code(&a["code"]));
		}
		answer.insert("seconds", a["seconds"].as_f64().filter(|s| *s >= 0.0).unwrap_or(0.0));
		answer.insert("submitted", a["submitted"] == Json::Bool(true));
		out.insert(id.as_str(), answer);
	}
	Json::Obj(out)
}

fn parse_grades(raw: &Json) -> Option<Json> {
	let mut out = Obj::new();
	for (id, g) in raw.as_obj()? {
		let verdict = g["verdict"].as_str().filter(|v| matches!(*v, "right" | "partly" | "wrong"));
		let (Some(_), Some(feedback), Some(verdict)) = (g.as_obj(), g["feedback"].as_str(), verdict) else { continue };
		out.insert(id.as_str(), json!({ "verdict": verdict, "feedback": feedback }));
	}
	Some(Json::Obj(out))
}

/// What a saved mock file holds.
#[derive(Debug, PartialEq)]
pub enum ParsedMock {
	Mock(Json),
	/// A newer build saved it.
	Newer,
}

fn parse_pause(raw: &Json) -> Option<Json> {
	let (from, to) = (raw["from"].as_str()?, raw["to"].as_str()?);
	Some(json!({ "from": from, "to": to }))
}

/// A saved mock; None when it isn't one. A format 1 mock (always timed) reads as format 2: a
/// running one ends at its start plus its minutes, and its questions' prep topics are dropped.
pub fn parse_mock(raw: &Json) -> Option<ParsedMock> {
	raw.as_obj()?;
	let version = raw["version"].as_f64().unwrap_or(1.0);
	if version > f64::from(MOCK_FORMAT_VERSION) {
		return Some(ParsedMock::Newer);
	}
	let format = &raw["format"];
	let id = raw["id"].as_str().filter(|id| is_mock_id(id))?;
	let (n, created) = (raw["n"].as_f64()?, raw["createdAt"].as_str()?);
	format.as_obj()?;
	let questions = format["questions"].as_f64()?;
	let minutes = format["minutes"].as_f64();
	if version < 2.0 && minutes.is_none() {
		return None;
	}
	let mut mock = Obj::new();
	mock.insert("id", id);
	if let Some(deadline) = raw["deadlineId"].as_str() {
		mock.insert("deadlineId", deadline);
	}
	mock.insert("n", n);
	mock.insert("format", minutes.map_or_else(|| json!({ "questions": questions }), |minutes| json!({ "questions": questions, "minutes": minutes })));
	mock.insert("createdAt", created);
	if raw["fromAbout"] == Json::Bool(true) {
		mock.insert("fromAbout", true);
	}
	mock.insert("questions", raw["questions"].items().iter().filter_map(parse_question).collect::<Vec<_>>());
	mock.insert("answers", parse_answers(&raw["answers"]));
	let (started, ended) = (raw["startedAt"].as_str(), raw["endedAt"].as_str());
	if let Some(at) = started {
		mock.insert("startedAt", at);
	}
	if version < 2.0 {
		if let (Some(at), None, Some(minutes)) = (started.and_then(time::parse_date), ended, minutes) {
			mock.insert("endsAt", time::iso(at + (minutes * 60_000.0) as i64));
		}
	} else {
		if let Some(at) = raw["endsAt"].as_str() {
			mock.insert("endsAt", at);
		}
		if let (Some(at), Some(left)) = (raw["paused"]["at"].as_str(), raw["paused"]["left"].as_f64()) {
			mock.insert("paused", json!({ "at": at, "left": left.max(0.0) }));
		}
	}
	mock.insert("pauses", raw["pauses"].items().iter().filter_map(parse_pause).collect::<Vec<_>>());
	if let Some(at) = ended {
		mock.insert("endedAt", at);
	}
	if let Some(grades) = parse_grades(&raw["grades"]) {
		mock.insert("grades", grades);
	}
	Some(ParsedMock::Mock(Json::Obj(mock)))
}
