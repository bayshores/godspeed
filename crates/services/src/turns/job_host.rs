//! The lesson's job runner: every job runs on the learner's agent, asks the lesson that started it
//! to allow what it needs, and its finished steer goes to the wake pipeline.

use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::task::Context;

use futures_util::future::BoxFuture;
use futures_util::task::noop_waker_ref;
use gs_base::tasks::detach;
use gs_agent::fs_tools::protected::Protected;
use gs_agent::subagents::aborts::JobAborts;
use gs_agent::subagents::headless::{HeadlessApi, get_headless};
use gs_agent::subagents::job_agent::JobAgent;
use gs_agent::subagents::runner::{JobHost, KeptPages, create_job_runner};
use gs_engine::turn::job_session::Approve;
use gs_json::Json;
use gs_pdf::Pdf;
use gs_store::chats::ChatStore;
use gs_store::jobs::JobStore;

use super::active_turns::running_turn;
use super::approvals::approve_job;
use super::turn_work;
use crate::App;
use crate::jobs::deliver_job_result;
use crate::jobs::job_agent::job_agent;
use crate::spaces::{keep_page, kept_pages_at};
use crate::workspace::tools::own_space;

struct AppJobs(Arc<App>);

impl JobHost for AppJobs {
	fn job_store(&self) -> &JobStore {
		&self.0.stores.jobs
	}

	fn chat_store(&self) -> &ChatStore {
		&self.0.stores.chats
	}

	fn job_agent(&self) -> Arc<dyn JobAgent> {
		job_agent(&self.0)
	}

	fn approve(&self, chat_id: &str) -> Approve {
		approve_job(&self.0, chat_id.to_owned())
	}

	fn pdf(&self) -> &Pdf {
		&self.0.pdf
	}

	fn protected(&self) -> &Protected {
		&self.0.protected
	}

	fn job_aborts(&self) -> &JobAborts {
		&self.0.jobs.aborts
	}

	fn tmp_dir(&self) -> &Path {
		&self.0.paths.tmp
	}

	fn headless(&self) -> Arc<dyn HeadlessApi> {
		get_headless(&self.0.pdf, self.0.shell.as_ref())
	}

	fn search_key(&self) -> Option<String> {
		self.0.stores.search_key.read_search_key()
	}

	fn deliver(&self, steer: Json) -> BoxFuture<'static, Result<(), String>> {
		deliver_job_result(&self.0, steer);
		Box::pin(async { Ok(()) })
	}

	fn kept_pages(&self, chat_id: &str, path: &Path) -> BoxFuture<'static, Option<KeptPages>> {
		let (app, space_id, path) = (self.0.clone(), own_space(&self.0, chat_id), path.to_owned());
		Box::pin(async move { kept_pages_at(&app, space_id.as_deref(), &path).await })
	}

	fn keep_page(&self, file: &KeptPages, page: u32, markdown: &str) -> Result<(), String> {
		keep_page(&self.0, file, page, markdown)
	}

	fn job_activity(&self, job_id: &str, line: &str) {
		turn_work::job_activity(&self.0, job_id, line);
	}
}

/// Runs a job's agent in the background. `input` rides along when the spawn happens
/// before the tool call is saved. Like Node's `void runJob()`, the job runs here up to its first
/// wait (a job that fails its checks has failed when this returns), then goes on in the
/// background once its lesson's running turn has called the model again.
pub(crate) fn run_job(app: &Arc<App>, job_id: &str, input: Option<Json>) {
	let runner = create_job_runner(Arc::new(AppJobs(app.clone())));
	let mut job = Box::pin(runner.run_job(job_id.to_owned(), input));
	if job.as_mut().poll(&mut Context::from_waker(noop_waker_ref())).is_pending() {
		let turn = app.stores.jobs.get_job(job_id).and_then(|j| running_turn(app, j["chatId"].as_str()?)).filter(|h| h.turn().is_running()).map(|h| h.turn().next_model_call());
		detach("job", async move {
			if let Some(turn) = turn {
				turn.await;
			}
			job.await;
		});
	}
}

#[cfg(test)]
mod tests {
	use gs_base::config::Paths;
	use gs_base::fsx;
	use gs_json::json;
	use gs_store::jobs::CreateJobInit;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[tokio::test]
	async fn a_pdf_in_two_spaces_is_the_file_of_the_space_that_asked() {
		let root = scratch_dir("job-host-two-spaces");
		let app = test_app(&root);
		let pdf = root.join("Math/Week 2/Worksheet.pdf");
		std::fs::create_dir_all(pdf.parent().unwrap()).unwrap();
		gs_base::fsx::write_text_atomic(&pdf, "%PDF-1.4").unwrap();
		let now = gs_files::fingerprint::fingerprint_file(&pdf).await.unwrap();
		let spaces = &app.stores.spaces;
		let [own, other] = ["Algebra", "Calculus"].map(|name| spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned());
		// Lists the worksheet in a space as last read with the content `fp`.
		let list = |id: &str, file_id: &str, fp: &str, updated: &str| {
			let file = json!({ "id": file_id, "origin": "linked", "name": "Worksheet.pdf", "path": "Week 2/Worksheet.pdf", "kind": "study", "contentFp": fp, "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
			spaces
				.rewrite_space(id, |record| {
					let mut next = record.clone();
					let fields = next.as_obj_mut().unwrap();
					fields.insert("linkedFolder", root.join("Math").to_string_lossy().into_owned());
					fields.insert("files", vec![file]);
					fields.insert("updatedAt", updated);
					next
				})
				.unwrap();
		};
		let (own_file, other_file) = ("f_a00000000001", "f_b00000000001");
		let chat = |space: Option<&str>| app.stores.chats.create_chat("Worksheet", None, space, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let (in_own, in_none) = (chat(Some(&own)), chat(None));
		let found = async |chat_id: &str| AppJobs(app.clone()).kept_pages(chat_id, &pdf).await.map(|kept| (kept.space_id, kept.file_id));
		let (in_own_space, in_other_space) = (Some((own.clone(), own_file.to_owned())), Some((other.clone(), other_file.to_owned())));

		// The other space changed last, so it is the first one listed.
		list(&own, own_file, &now, "2030-01-01T00:00:00.000Z");
		list(&other, other_file, &now, "2030-01-02T00:00:00.000Z");
		assert_eq!(found(&in_own).await, in_own_space);
		assert_eq!(found(&in_none).await, in_other_space);

		// A space that has not read the new version does not hide one that has.
		list(&other, other_file, "old", "2030-01-02T00:00:00.000Z");
		assert_eq!(found(&in_own).await, in_own_space);
		assert_eq!(found(&in_none).await, in_own_space);

		// While the asking space has not read it, the other space's file never stands in.
		list(&other, other_file, &now, "2030-01-02T00:00:00.000Z");
		for unread in ["old", ""] {
			list(&own, own_file, unread, "2030-01-01T00:00:00.000Z");
			assert_eq!(found(&in_own).await, None);
		}
	}

	#[tokio::test]
	async fn pdf_job_blocks_custom_app_data_secrets_created_after_startup() {
		let root = scratch_dir("job-host-custom-data-protected");
		let custom_data = root.join("Application Support/godspeed/data");
		let home = root.join("home");
		let tmp = root.join("tmp");
		let res = root.join("res");
		for dir in [&custom_data, &home, &tmp, &res] {
			std::fs::create_dir_all(dir).unwrap();
		}
		// Packaged-app layout: custom OS data folder that is not `<cwd>/data` and not `LH_DATA_DIR`.
		assert_ne!(custom_data, std::env::current_dir().unwrap().join("data"));
		assert_ne!(std::env::var_os("LH_DATA_DIR").as_deref(), Some(custom_data.as_os_str()));
		let app = App::new(Paths::new(custom_data.clone(), home, tmp, res), None);
		assert!(!custom_data.join("search-key").exists());

		// Write both secret files AFTER `App::new`.
		fsx::write_text_atomic(&custom_data.join("search-key"), "%PDF-1.4\ntvly-secret").unwrap();
		fsx::write_text_atomic(&custom_data.join("settings.json"), "%PDF-1.4\n{}").unwrap();

		let chat = app.stores.chats.create_chat("PDF check", Some("study"), None, None, &[]).unwrap();
		let chat_id = chat["id"].str_or_empty().to_owned();
		let runner = create_job_runner(Arc::new(AppJobs(app.clone())));

		for (i, secret) in ["search-key", "settings.json"].iter().enumerate() {
			let secret_path = custom_data.join(secret).to_string_lossy().into_owned();
			let input = json!({ "path": secret_path, "question": "What is in this file?" });
			let init = CreateJobInit { kind: "pdf", chat_id: &chat_id, tool_call_id: &format!("call_{i}"), activity: None, input: Some(input.clone()) };
			let job_id = app.stores.jobs.create_job(&init).unwrap()["id"].str_or_empty().to_owned();
			runner.clone().run_job(job_id.clone(), Some(input)).await;
			let finished = app.stores.jobs.get_job(&job_id).unwrap();
			assert_eq!(finished["status"], Json::from("error"), "{secret}: {finished:?}");
			assert_eq!(finished["result"]["brief"], Json::from(format!("PDF failed: Access denied: {secret_path} is a protected location.")), "{secret}");
		}
	}
}
