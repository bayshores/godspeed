//! A lesson record held in memory, for the tools that read it.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_json::{Json, json};
use parking_lot::Mutex;

use super::ports::{ChatPort, ProblemPages};
use super::plan::PlanContext;

struct Record(Mutex<Vec<Json>>, Mutex<Option<Json>>);

impl ChatPort for Record {
	fn get_chat(&self, _id: &str) -> Option<Json> {
		let mut chat = json!({ "id": "c", "messages": Json::Arr(self.0.lock().clone()) });
		if let (Some(o), Some(tree)) = (chat.as_obj_mut(), self.1.lock().clone()) {
			o.insert("tree", tree);
		}
		Some(chat)
	}
	fn save_tree(&self, _id: &str, tree: &Json) -> Result<(), String> {
		*self.1.lock() = Some(tree.clone());
		Ok(())
	}
}

/// The lesson "c" holding `messages`.
pub fn record(messages: Vec<Json>) -> PlanContext {
	PlanContext::new("c".to_owned(), Arc::new(Record(Mutex::new(messages), Mutex::new(None))))
}

/// The lesson "c" with the plan `tree`, holding `messages`.
pub fn planned_record(tree: Json, messages: Vec<Json>) -> PlanContext {
	PlanContext::new("c".to_owned(), Arc::new(Record(Mutex::new(messages), Mutex::new(Some(tree)))))
}

/// A learner message `minutes_ago` minutes before the app clock's now.
pub fn learner_at(minutes_ago: i64) -> Json {
	json!({ "role": "user", "content": "x", "timestamp": gs_base::clock::now_ms() - minutes_ago * 60_000 })
}

/// Pages that answer every ask with `answer` and remember what was asked; `changed` is why a posted
/// piece can't be shown any more.
pub struct FakePages {
	pub answer: Result<Json, String>,
	pub asked: Mutex<Vec<(Json, Option<String>)>>,
	pub changed: Mutex<Option<String>>,
}

impl FakePages {
	pub fn new(answer: Result<Json, String>) -> Arc<FakePages> {
		Arc::new(FakePages { answer, asked: Mutex::new(Vec::new()), changed: Mutex::new(None) })
	}
}

impl ProblemPages for FakePages {
	fn find<'a>(&'a self, source: &'a Json, typed: Option<&'a str>) -> BoxFuture<'a, Result<Json, String>> {
		self.asked.lock().push((source.clone(), typed.map(str::to_owned)));
		Box::pin(async move { self.answer.clone() })
	}
	fn changed<'a>(&'a self, _piece: &'a Json) -> BoxFuture<'a, Option<String>> {
		Box::pin(async move { self.changed.lock().clone() })
	}
}
