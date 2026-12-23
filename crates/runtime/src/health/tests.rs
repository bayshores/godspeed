//! The setup card's checks on stand-in programs that print what the real ones print: versions,
//! `claude auth status` for each kind of account, and Codex's `account/read` through a stand-in
//! app-server. No test starts a real agent.

use super::*;

#[test]
fn the_version_is_read_from_each_programs_own_line() {
	assert_eq!(version("2.1.331 (Claude Code)\n"), Some("2.1.331".into()));
	assert_eq!(version("codex-cli 0.169.0\n"), Some("0.169.0".into()));
	assert_eq!(version("codex-cli 0.42.0-alpha.3"), Some("0.42.0".into()));
	assert_eq!(version("v26.9.0\n"), Some("26.9.0".into()), "Node's");
	assert_eq!(version("command not found"), None);
	assert_eq!(version("v2.1"), None);
}

#[test]
fn versions_compare_by_number_not_by_text() {
	assert!(at_least("2.1.331", CLAUDE_FLOOR));
	assert!(at_least("2.2.0", CLAUDE_FLOOR));
	assert!(!at_least("2.1.327", CLAUDE_FLOOR), "the Windows PC's Claude Code");
	assert!(at_least("0.169.0", CODEX_FLOOR));
	assert!(at_least("0.1000.0", CODEX_FLOOR));
	assert!(!at_least("0.42.0", CODEX_FLOOR), "the Windows PC's Codex");
	assert!(at_least("18.0.0", NODE_FLOOR));
	assert!(!at_least("16.20.2", NODE_FLOOR));
}

/// What `claude auth status` prints (`JSON.stringify(status, null, 2)`) for each kind of account.
mod status {
	pub const MAX: &str = r#"{
  "loggedIn": true,
  "authMethod": "claude.ai",
  "apiProvider": "firstParty",
  "analyticsDisabled": false,
  "projectsDirectory": "/Users/learner/.claude/projects",
  "configDirectory": "/Users/learner/.claude",
  "loginExpiresAt": "2026-12-14T03:52:02.805Z",
  "email": "learner@example.com",
  "orgId": "00000000-0000-0000-0000-000000000000",
  "orgName": "learner@example.com's Organization",
  "subscriptionType": "max",
  "storedClaudeAiLogin": true,
  "planTier": "max_20x"
}"#;
	pub const PRO: &str = r#"{ "loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty", "email": "learner@example.com", "subscriptionType": "pro", "storedClaudeAiLogin": true, "planTier": "pro" }"#;
	pub const FREE: &str = r#"{ "loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty", "email": "learner@example.com", "subscriptionType": null, "storedClaudeAiLogin": true, "planTier": "other" }"#;
	pub const CONSOLE: &str = r#"{ "loggedIn": true, "authMethod": "api_key", "apiProvider": "firstParty", "loginExpiresAt": null, "apiKeySource": "/login managed key", "email": "learner@example.com", "orgId": "o", "orgName": "Lab" }"#;
	pub const BEDROCK: &str = r#"{ "loggedIn": true, "authMethod": "third_party", "apiProvider": "bedrock", "loginExpiresAt": null }"#;
	pub const TOKEN: &str = r#"{ "loggedIn": true, "authMethod": "oauth_token", "apiProvider": "firstParty", "loginExpiresAt": null }"#;
	pub const SIGNED_OUT: &str = r#"{
  "loggedIn": false,
  "authMethod": "none",
  "apiProvider": "firstParty",
  "analyticsDisabled": false,
  "loginExpiresAt": null
}"#;
}

#[test]
fn the_claude_login_is_read_from_auth_status() {
	assert_eq!(claude_login(status::MAX), Ok(Some("Ultra plan".into())), "Max 20x is called Ultra");
	assert_eq!(claude_login(status::PRO), Ok(Some("Pro plan".into())));
	let plan = |subscription: &str, tier: &str| claude_login(&format!(r#"{{ "loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "{subscription}", "planTier": "{tier}" }}"#));
	assert_eq!(plan("max", "max_5x"), Ok(Some("Max plan".into())));
	assert_eq!(plan("max", "other"), Ok(Some("Max plan".into())), "a tier no table names leaves the plan's own words");
	assert_eq!(claude_login(status::FREE), Err(Problem::FreeAccount));
	assert_eq!(claude_login(status::CONSOLE), Err(Problem::BillsByUse));
	assert_eq!(claude_login(status::BEDROCK), Err(Problem::BillsByUse));
	assert_eq!(claude_login(status::TOKEN), Ok(None), "a plan's long-lived token names no plan");
	assert_eq!(claude_login(status::SIGNED_OUT), Err(Problem::SignedOut));
	assert_eq!(claude_login("Not logged in. Run claude auth login to authenticate."), Err(Problem::Failed("claude auth status printed no JSON".into())));
}

#[test]
fn a_problem_says_what_it_needs_and_where_to_fix_it() {
	assert_eq!(Problem::TooOld.needs(FolderAgent::Claude), Some(CLAUDE_FLOOR));
	assert_eq!(Problem::TooOld.needs(FolderAgent::Codex), Some(CODEX_FLOOR));
	assert_eq!(Problem::TooOld.needs(FolderAgent::Antigravity), Some(ANTIGRAVITY_FLOOR));
	assert_eq!(Problem::NoNode.needs(FolderAgent::Claude), Some("18"));
	assert_eq!(Problem::SignedOut.needs(FolderAgent::Claude), None);
	assert_eq!(Problem::NotInstalled.link(FolderAgent::Codex), Some(CODEX_INSTALL));
	assert_eq!(Problem::NotInstalled.link(FolderAgent::Antigravity), Some(ANTIGRAVITY_INSTALL));
	assert_eq!(Problem::FreeAccount.link(FolderAgent::Claude), Some(CLAUDE_PLANS));
	assert_eq!(Problem::TooOld.link(FolderAgent::Claude), None, "Update fixes it in godspeed");
}

#[test]
fn a_plan_gets_its_words_and_an_unknown_one_none() {
	assert_eq!(plan_words("plus").as_deref(), Some("Plus plan"));
	assert_eq!(plan_words("max").as_deref(), Some("Max plan"));
	assert_eq!(plan_words("max_20x").as_deref(), Some("Ultra plan"));
	assert_eq!(plan_words("self_serve_business_usage_based"), None);
}

#[tokio::test]
async fn a_fake_agent_is_always_ready() {
	let health = crate::fake::FakeAgent::new(Vec::new()).runtime().health().await;
	assert!(health.rows.iter().all(|row| row.outcome == Outcome::Passed));
	assert_eq!(health.failing(), None);
}

#[cfg(unix)]
mod stand_ins {
	use super::*;
	use crate::stand_ins::Programs;

	fn rows(health: &AgentHealth) -> Vec<(&'static str, Outcome, Option<&str>)> {
		health.rows.iter().map(|row| (row.check.name(), row.outcome.clone(), row.fact.as_deref())).collect()
	}

	const PASSED: Outcome = Outcome::Passed;
	const UNCHECKED: Outcome = Outcome::Unchecked;

	fn failed(problem: Problem) -> Outcome {
		Outcome::Failed(problem)
	}

	#[tokio::test]
	async fn claude_code_on_a_plan_passes_every_check_with_its_version_and_plan() {
		let programs = Programs::new("claude-max").node("v26.9.0").claude("2.1.332", status::MAX);
		let health = programs.claude_runtime(None).health().await;
		assert_eq!(rows(&health), [("installed", PASSED, Some("2.1.332")), ("node", PASSED, Some("26.9.0")), ("upToDate", PASSED, None), ("loggedIn", PASSED, Some("Ultra plan"))]);
		assert_eq!((health.failing(), health.own_command), (None, false));
		let pro = Programs::new("claude-pro").node("v22.1.0").claude("2.1.332", status::PRO);
		assert_eq!(rows(&pro.claude_runtime(None).health().await)[3], ("loggedIn", PASSED, Some("Pro plan")));
	}

	#[tokio::test]
	async fn each_claude_account_that_cant_run_says_why() {
		for (name, status, problem) in [("signed-out", status::SIGNED_OUT, Problem::SignedOut), ("free", status::FREE, Problem::FreeAccount), ("console", status::CONSOLE, Problem::BillsByUse)] {
			let programs = Programs::new(name).node("v26.9.0").claude("2.1.332", status);
			let health = programs.claude_runtime(None).health().await;
			assert_eq!(rows(&health)[3], ("loggedIn", failed(problem.clone()), None), "{name}");
			assert_eq!(health.failing(), Some((Check::LoggedIn, problem)), "{name}");
		}
	}

	#[tokio::test]
	async fn an_old_claude_code_is_too_old_and_its_login_still_read() {
		let programs = Programs::new("claude-old").node("v26.9.0").claude("2.1.327", status::MAX);
		let health = programs.claude_runtime(None).health().await;
		assert_eq!(rows(&health), [("installed", PASSED, Some("2.1.327")), ("node", PASSED, Some("26.9.0")), ("upToDate", failed(Problem::TooOld), Some("2.1.327")), ("loggedIn", PASSED, Some("Ultra plan"))]);
		assert_eq!(health.failing(), Some((Check::UpToDate, Problem::TooOld)));
	}

	#[tokio::test]
	async fn claude_code_not_installed_leaves_the_checks_after_it_unasked() {
		let programs = Programs::new("claude-none").node("v26.9.0");
		let health = programs.claude_runtime(None).health().await;
		assert_eq!(rows(&health), [("installed", failed(Problem::NotInstalled), None), ("node", PASSED, Some("26.9.0")), ("upToDate", UNCHECKED, None), ("loggedIn", UNCHECKED, None)]);
		assert_eq!(health.failing(), Some((Check::Installed, Problem::NotInstalled)));
	}

	#[tokio::test]
	async fn a_program_installed_in_a_folder_new_to_the_path_is_found_without_a_restart() {
		let bare = Programs::new("path-bare").node("v26.9.0");
		let old = Programs::new("path-old").node("v16.20.2").claude("2.1.327", status::MAX);
		let new = Programs::new("path-new").node("v26.9.0").claude("2.1.332", status::MAX);
		let path = |programs: &Programs| format!("{}:/usr/bin:/bin", programs.0.display());
		for (before, problem) in [(&bare, Problem::NotInstalled), (&old, Problem::NoNode)] {
			let shell = Programs::new("path-shell");
			let runtime = Runtime::claude(shell.login_shell(&path(before)), shell.helper(), None);
			let asked = || std::fs::read_to_string(shell.0.join("asked")).unwrap().lines().count();
			assert_eq!(runtime.health().await.failing().map(|(_, problem)| problem), Some(problem.clone()));
			assert_eq!(asked(), 1, "an answer the check itself just got is not asked for again");
			assert_eq!(runtime.health().await.failing().map(|(_, problem)| problem), Some(problem));

			// The learner installs what is missing in a terminal, which puts its folder on the PATH.
			shell.login_shell(&path(&new));
			assert_eq!(runtime.health().await.failing(), None);
			let asked_by_then = asked();
			assert_eq!(runtime.health().await.failing(), None);
			assert_eq!(asked(), asked_by_then, "a check that passes asks no shell");
		}
	}

	#[tokio::test]
	async fn an_old_node_is_the_first_failure_after_an_installed_claude_code() {
		let programs = Programs::new("claude-node").node("v16.20.2").claude("2.1.332", status::MAX);
		let health = programs.claude_runtime(None).health().await;
		assert_eq!(rows(&health)[1], ("node", failed(Problem::NoNode), Some("16.20.2")));
		assert_eq!(health.failing(), Some((Check::Node, Problem::NoNode)));
	}

	#[tokio::test]
	async fn a_missing_helper_comes_after_every_row() {
		let programs = Programs::new("claude-helper").node("v26.9.0").claude("2.1.332", status::MAX);
		let runtime = Runtime::claude(programs.env(), programs.0.join("no-such-helper.mjs"), None);
		let health = runtime.health().await;
		assert!(health.rows.iter().all(|row| row.outcome == PASSED));
		assert_eq!(health.failing(), Some((Check::Helper, Problem::NoHelper)));
	}

	#[tokio::test]
	async fn standalone_claude_helper_passes_without_node() {
		// No `node` on PATH, only a packaged standalone `claude-helper` binary beside `claude-helper.mjs`.
		let programs = Programs::new("claude-standalone").claude("2.1.332", status::MAX);
		gs_base::fsx::write_text_atomic(&programs.0.join(crate::session::HELPER_BINARY), "#!/bin/sh\n").unwrap();
		let runtime = Runtime::claude(programs.env(), programs.0.join("claude-helper.mjs"), None);
		assert_eq!(rows(&runtime.unchecked_health()), [("installed", UNCHECKED, None), ("upToDate", UNCHECKED, None), ("loggedIn", UNCHECKED, None)]);
		let health = runtime.health().await;
		assert_eq!(rows(&health), [("installed", PASSED, Some("2.1.332")), ("upToDate", PASSED, None), ("loggedIn", PASSED, Some("Ultra plan"))]);
		assert_eq!(health.failing(), None);

		let own = Runtime::claude(programs.env(), programs.0.join("claude-helper.mjs"), Some("false".to_owned()));
		let own_health = own.health().await;
		assert_eq!((own_health.own_command, own_health.rows.len(), own_health.failing()), (true, 0, None));
	}

	#[tokio::test]
	async fn a_check_that_cannot_read_its_answer_fails_with_the_reason() {
		let programs = Programs::new("claude-garbled").node("v26.9.0").claude("2.1.332", "Not logged in. Run claude auth login to authenticate.");
		let health = programs.claude_runtime(None).health().await;
		assert_eq!(health.failing(), Some((Check::LoggedIn, Problem::Failed("claude auth status printed no JSON".into()))));
		let silent = Programs::new("claude-silent").node("v26.9.0").add("claude", "exit 0\n");
		assert_eq!(silent.claude_runtime(None).health().await.failing(), Some((Check::Installed, Problem::Failed("claude --version printed no version".into()))));
	}

	#[tokio::test]
	async fn the_learners_own_command_is_asked_nothing() {
		// The command would fail every check; it is never run.
		let programs = Programs::new("own").node("v26.9.0");
		let claude = programs.claude_runtime(Some("false")).health().await;
		assert_eq!((claude.own_command, rows(&claude)), (true, vec![("node", PASSED, Some("26.9.0"))]), "the helper still runs on Node");
		let codex = programs.codex_runtime(Some("false")).health().await;
		assert_eq!((codex.own_command, codex.rows.len(), codex.failing()), (true, 0, None));
	}

	#[tokio::test]
	async fn codex_reads_its_plan_from_godspeeds_own_folder() {
		let plus = r#"{"account":{"type":"chatgpt","email":"learner@example.com","planType":"plus","workspaceName":null},"userId":"u","requiresOpenaiAuth":true,"workspaceRouting":null}"#;
		let programs = Programs::new("codex-plus").codex("0.169.0", plus);
		let health = programs.codex_runtime(None).health().await;
		assert_eq!(rows(&health), [("installed", PASSED, Some("0.169.0")), ("upToDate", PASSED, None), ("loggedIn", PASSED, Some("Plus plan"))]);
	}

	#[tokio::test]
	async fn each_codex_account_that_cant_run_says_why() {
		let signed_out = r#"{"account":null,"userId":null,"requiresOpenaiAuth":true,"workspaceRouting":null}"#;
		let api_key = r#"{"account":{"type":"apiKey"},"userId":null,"requiresOpenaiAuth":true,"workspaceRouting":null}"#;
		for (name, account, problem) in [("codex-out", signed_out, Problem::SignedOut), ("codex-key", api_key, Problem::BillsByUse)] {
			let programs = Programs::new(name).codex("0.169.0", account);
			assert_eq!(programs.codex_runtime(None).health().await.failing(), Some((Check::LoggedIn, problem)), "{name}");
		}
	}

	#[tokio::test]
	async fn an_old_codex_is_not_asked_who_is_signed_in() {
		let programs = Programs::new("codex-old").codex("0.42.0", "{}");
		let health = programs.codex_runtime(None).health().await;
		assert_eq!(rows(&health), [("installed", PASSED, Some("0.42.0")), ("upToDate", failed(Problem::TooOld), Some("0.42.0")), ("loggedIn", UNCHECKED, None)]);
		let none = Programs::new("codex-none");
		assert_eq!(none.codex_runtime(None).health().await.failing(), Some((Check::Installed, Problem::NotInstalled)));
	}

	#[tokio::test]
	async fn antigravity_checks_version_oauth_and_rejects_api_key_mode() {
		// Signed-in Google OAuth account passes (including transient offline usage exit 1).
		let ok = Programs::new("agy-ok").antigravity("1.6.1", 0, 0);
		let health = ok.antigravity_runtime(None).health().await;
		assert_eq!(rows(&health), [("installed", PASSED, Some("1.6.1")), ("upToDate", PASSED, None), ("loggedIn", PASSED, Some("Google account"))]);
		assert_eq!(health.failing(), None);

		let offline = Programs::new("agy-offline").antigravity("1.6.1", 0, 1);
		assert_eq!(offline.antigravity_runtime(None).health().await.failing(), None, "transient usage error still passes when OAuth status succeeded");

		// Signed out -> SignedOut.
		let signed_out = Programs::new("agy-out").antigravity("1.6.1", 1, 0);
		assert_eq!(signed_out.antigravity_runtime(None).health().await.failing(), Some((Check::LoggedIn, Problem::SignedOut)));

		// `agy usage --json` exiting 2 -> BillsByUse.
		let api_usage = Programs::new("agy-api-usage").antigravity("1.6.1", 0, 2);
		assert_eq!(api_usage.antigravity_runtime(None).health().await.failing(), Some((Check::LoggedIn, Problem::BillsByUse)));

		// `~/.gemini/antigravity-cli/settings.json` with `"modelProvider": "gemini"` -> BillsByUse.
		let api_settings = Programs::new("agy-api-settings").antigravity("1.6.1", 0, 0);
		let settings_dir = api_settings.0.join(".gemini").join("antigravity-cli");
		std::fs::create_dir_all(&settings_dir).unwrap();
		gs_base::fsx::write_text_atomic(&settings_dir.join("settings.json"), r#"{"modelProvider":"gemini"}"#).unwrap();
		assert_eq!(api_settings.antigravity_runtime(None).health().await.failing(), Some((Check::LoggedIn, Problem::BillsByUse)));

		// Outdated version (< 1.5.30) -> TooOld and LoggedIn stays unchecked even if `login --status` fails.
		let old = Programs::new("agy-old").antigravity("1.5.20", 1, 0);
		let old_health = old.antigravity_runtime(None).health().await;
		assert_eq!(rows(&old_health), [("installed", PASSED, Some("1.5.20")), ("upToDate", failed(Problem::TooOld), Some("1.5.20")), ("loggedIn", UNCHECKED, None)]);
		assert_eq!(old_health.failing(), Some((Check::UpToDate, Problem::TooOld)));

		// Missing binary -> NotInstalled.
		let none = Programs::new("agy-none");
		assert_eq!(none.antigravity_runtime(None).health().await.failing(), Some((Check::Installed, Problem::NotInstalled)));

		// Own start command -> skips all checks.
		let own = none.antigravity_runtime(Some("false")).health().await;
		assert_eq!((own.own_command, own.rows.len(), own.failing()), (true, 0, None));
	}

	#[tokio::test]
	async fn a_refused_sign_in_counts_over_the_account_the_agent_still_names() {
		let plus = r#"{"account":{"type":"chatgpt","email":"learner@example.com","planType":"plus"},"requiresOpenaiAuth":true}"#;
		let codex = Programs::new("codex-refused").codex("0.169.0", plus);
		let refused = codex.codex_runtime(None);
		refused.trouble.refuse();
		assert_eq!(rows(&refused.health().await), [("installed", PASSED, Some("0.169.0")), ("upToDate", PASSED, None), ("loggedIn", failed(Problem::SignedOut), None)]);
		assert_eq!(codex.codex_runtime(None).health().await.failing(), None, "a new runtime starts with no refusal");
	}

	#[tokio::test]
	async fn a_sign_in_from_the_learners_own_terminal_ends_a_refusal() {
		let refused = Programs::new("agy-refused").antigravity("1.6.1", 0, 0);
		let runtime = refused.antigravity_runtime(None);
		runtime.trouble.refuse();
		assert_eq!(runtime.health().await.failing(), Some((Check::LoggedIn, Problem::SignedOut)));
		let signed_out = refused.antigravity("1.6.1", 1, 0);
		assert_eq!(runtime.health().await.failing(), Some((Check::LoggedIn, Problem::SignedOut)));
		let _signed_in = signed_out.antigravity("1.6.1", 0, 0);
		assert_eq!(runtime.health().await.failing(), None);
	}
}
