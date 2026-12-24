//! Updating on stand-in programs: a `claude` that updates itself, and a `codex` in npm's global
//! folder, in Homebrew's, or elsewhere, beside stand-in `npm` and `brew`. Each stand-in keeps its
//! version in a file the update rewrites. No test starts a real agent, npm or Homebrew.

use super::*;
use crate::stand_ins::Programs;

/// The command, each line it printed, and how it ended.
async fn ran(update: Result<Update, String>) -> (&'static str, Vec<String>, Result<(), String>) {
	match update.unwrap() {
		Update::Running { command, mut lines, ended } => {
			let mut told = Vec::new();
			while let Some(line) = lines.recv().await {
				told.push(line);
			}
			(command, told, ended.await.unwrap())
		}
		Update::Unknown { command } => panic!("no way to update was found; it offered {command}"),
		Update::Missing { reason, .. } => panic!("nothing could install it: {reason}"),
	}
}

/// `claude` saying the version in its folder's `version` file, and running `update` as `script`.
fn claude(name: &str, script: &str) -> Programs {
	let programs = Programs::new(name);
	let dir = programs.0.display().to_string();
	gs_base::fsx::write_text_atomic(&programs.0.join("version"), "2.1.327\n").unwrap();
	programs.add("claude", &format!("dir='{dir}'\ncase \"$1\" in\n--version) echo \"$(cat \"$dir/version\") (Claude Code)\" ;;\nupdate) {script} ;;\nesac\n"))
}

#[tokio::test]
async fn claude_code_updates_itself_and_each_line_it_prints_is_told() {
	let script = "echo 'Current version: 2.1.327'; echo 'Checking for updates...' >&2; printf 'Downloading 10%%\\rDownloading 100%%\\r\\n'; echo; echo 2.1.340 > \"$dir/version\"; echo 'Successfully updated from 2.1.327 to version 2.1.340'";
	let programs = claude("update-claude", script);
	let (command, mut lines, ended) = ran(programs.claude_runtime(None).update().await).await;
	assert_eq!((command, ended), ("claude update", Ok(())));
	lines.sort();
	assert_eq!(lines, ["Checking for updates...", "Current version: 2.1.327", "Downloading 100%", "Successfully updated from 2.1.327 to version 2.1.340"], "both outputs, a redrawn line as it ends, no blank line");
}

#[tokio::test]
async fn an_update_that_moves_the_program_is_checked_where_it_is_now() {
	let programs = claude("update-moved", "mkdir -p \"$HOME/.local/bin\"; sed 's/2.1.327/2.1.340/' \"$dir/claude\" > \"$HOME/.local/bin/claude\"; chmod +x \"$HOME/.local/bin/claude\"; echo 2.1.340 > \"$dir/version\"; rm \"$dir/claude\"; echo 'Successfully updated'");
	let (_, _, ended) = ran(programs.claude_runtime(None).update().await).await;
	assert_eq!(ended, Ok(()));
}

#[tokio::test]
async fn an_update_that_fails_or_leaves_the_agent_old_says_its_last_line_of_errors_or_else_of_output() {
	for (name, script, why) in [
		("update-refused", "echo 'Error: EACCES: permission denied' >&2; echo 'Updating...'; exit 1", "Error: EACCES: permission denied"),
		("update-managed", "echo 'Claude Code is managed by Homebrew.'", "Claude Code is managed by Homebrew."),
		("update-silent", "exit 0", "claude is still 2.1.327"),
		("update-silent-fail", "exit 3", "the update ended with exit status: 3"),
	] {
		let programs = claude(name, script);
		let (command, _, ended) = ran(programs.claude_runtime(None).update().await).await;
		assert_eq!((command, ended), ("claude update", Err(why.to_owned())), "{name}");
	}
}

#[tokio::test]
async fn a_line_that_is_not_utf8_is_told_and_the_reading_goes_on() {
	let programs = claude("update-accents", "printf 'n\\352a pas pu\\n' >&2; echo 'second line' >&2; exit 1");
	let (_, lines, ended) = ran(programs.claude_runtime(None).update().await).await;
	assert_eq!(lines, ["n\u{FFFD}a pas pu", "second line"]);
	assert_eq!(ended, Err("second line".to_owned()));
}

#[test]
fn the_reason_is_the_line_that_names_what_went_wrong() {
	let log = "npm error A complete log of this run can be found in: /x/_logs/1-debug-0.log";
	let denied = "npm error Error: EACCES: permission denied, mkdir '/usr/local/lib/node_modules/@openai'";
	let offline = "npm error network request to https://registry.npmjs.org/@openai%2fcodex failed, reason: getaddrinfo ENOTFOUND registry.npmjs.org";
	let refused = "irm : The remote name could not be resolved: 'claude.ai'";
	for (lines, expected) in [
		(vec!["npm error code EACCES", "npm error syscall mkdir", "npm error errno -13", denied, "npm error", "npm error The operation was rejected by your operating system.", log], Some(denied)),
		(vec!["npm warn old lockfile", "npm error code ENOTFOUND", "npm error errno ENOTFOUND", offline, "npm error network If you are behind a proxy, set it.", log], Some(offline)),
		(vec!["npm ERR! code E404", "npm ERR! 404 Not Found", "npm ERR! Log files were not written due to the config logs-max=0"], Some("npm ERR! 404 Not Found")),
		(vec!["npm error code EUNKNOWN", log], Some("npm error code EUNKNOWN")),
		(vec!["npm notice", "npm notice New major version of npm available!"], None),
		(vec![refused, "At line:1 char:1", "+ irm https://claude.ai/install.ps1 | iex", "+ FullyQualifiedErrorId : WebCmdletWebResponseException,Microsoft.PowerShell.Commands.InvokeR", "estMethodCommand"], Some(refused)),
		(vec!["Downloading", "curl: (6) Could not resolve host: claude.ai"], Some("curl: (6) Could not resolve host: claude.ai")),
	] {
		assert_eq!(reason(&lines.iter().map(|line| (*line).to_owned()).collect()).as_deref(), expected, "{lines:?}");
	}
}

#[tokio::test]
async fn a_failed_npm_install_says_why_and_not_where_its_log_is() {
	let script = "echo 'npm error code EACCES' >&2; echo 'npm error Error: EACCES: permission denied' >&2; echo 'npm error A complete log of this run can be found in: /x/1-debug-0.log' >&2; exit 243";
	let programs = linked_codex(Programs::new("update-npm-fails"), "npm-global/lib/node_modules/@openai/codex/bin/codex.js");
	let dir = programs.0.display().to_string();
	let programs = programs.add("npm", &format!("case \"$1\" in\nroot) echo '{dir}/npm-global/lib/node_modules' ;;\ninstall) {script} ;;\nesac\n"));
	let (command, lines, ended) = ran(programs.codex_runtime(None).update().await).await;
	assert_eq!((command, lines.len(), ended), (CODEX_NPM, 3, Err("npm error Error: EACCES: permission denied".to_owned())));
}

/// The sleep holds the update's output open, as a helper an installer starts can.
#[tokio::test]
async fn an_update_ends_though_a_program_it_started_goes_on() {
	let programs = claude("update-helper", "sleep 30 & echo 2.1.340 > \"$dir/version\"; echo 'Updated.'");
	let began = std::time::Instant::now();
	let (_, lines, ended) = ran(programs.claude_runtime(None).update().await).await;
	assert_eq!((lines, ended), (vec!["Updated.".to_owned()], Ok(())));
	assert!(began.elapsed().as_secs() < 20, "the update waited for the program it left running");
}

/// A stand-in program at `file` under the folder, with `codex` on the PATH linking to it, as npm
/// and Homebrew link the programs they install.
fn linked_codex(programs: Programs, file: &str) -> Programs {
	let dir = programs.0.display().to_string();
	gs_base::fsx::write_text_atomic(&programs.0.join("version"), "0.150.0\n").unwrap();
	std::fs::create_dir_all(programs.0.join(file).parent().unwrap()).unwrap();
	let programs = programs.add(file, &format!("echo \"codex-cli $(cat '{dir}/version')\"\n"));
	std::os::unix::fs::symlink(programs.0.join(file), programs.0.join("codex")).unwrap();
	programs
}

/// `npm` and `brew` naming their folders under the stand-ins' folder; an install or upgrade
/// keeps its words in `asked` and writes the new version.
fn npm_and_brew(programs: Programs, npm_root: &str) -> Programs {
	let dir = programs.0.display().to_string();
	let updates = format!("echo \"$*\" >> '{dir}/asked'; echo 0.170.0 > '{dir}/version'");
	programs
		.add("npm", &format!("case \"$1\" in\nroot) echo '{dir}/{npm_root}' ;;\ninstall) echo 'changed 1 package in 3s'; {updates} ;;\nesac\n"))
		.add("brew", &format!("case \"$1\" in\n--prefix) echo '{dir}/homebrew' ;;\nupgrade) echo '==> Upgrading 1 outdated package:'; {updates} ;;\nesac\n"))
}

fn asked(programs: &Programs) -> String {
	std::fs::read_to_string(programs.0.join("asked")).unwrap_or_default()
}

#[tokio::test]
async fn codex_in_npms_folder_updates_with_npm() {
	let programs = npm_and_brew(linked_codex(Programs::new("update-npm"), "npm-global/lib/node_modules/@openai/codex/bin/codex.js"), "npm-global/lib/node_modules");
	assert_eq!(ran(programs.codex_runtime(None).update().await).await, (CODEX_NPM, vec!["changed 1 package in 3s".to_owned()], Ok(())));
	assert_eq!(asked(&programs), "install -g @openai/codex@latest\n");
}

#[tokio::test]
async fn codex_from_homebrew_updates_with_brew() {
	let programs = npm_and_brew(linked_codex(Programs::new("update-brew"), "homebrew/Caskroom/codex/0.150.0/codex-aarch64-apple-darwin"), "npm-global/lib/node_modules");
	assert_eq!(ran(programs.codex_runtime(None).update().await).await, (CODEX_BREW, vec!["==> Upgrading 1 outdated package:".to_owned()], Ok(())));
	assert_eq!(asked(&programs), "upgrade codex\n");
}

#[tokio::test]
async fn codex_installed_another_way_is_left_to_the_learner_with_the_command() {
	let programs = npm_and_brew(linked_codex(Programs::new("update-other"), "downloads/codex"), "npm-global/lib/node_modules");
	for folder in ["npm-global/lib/node_modules", "homebrew/Caskroom"] {
		std::fs::create_dir_all(programs.0.join(folder)).unwrap();
	}
	assert!(matches!(programs.codex_runtime(None).update().await, Ok(Update::Unknown { command: CODEX_NPM })));
	assert_eq!(asked(&programs), "", "nothing ran");
}

// The choice alone, since an environment always looks in Homebrew's own folders too: on a computer
// with Homebrew, a whole update would install the real Codex.
#[test]
fn codex_without_homebrew_or_npm_asks_for_node_and_offers_no_command() {
	assert!(matches!(codex_install_way(true, true), Ok(CODEX_BREW_INSTALL)));
	assert!(matches!(codex_install_way(false, true), Ok(CODEX_NPM)));
	assert!(matches!(codex_install_way(false, false), Err(Update::Missing { reason: CODEX_NEEDS_NODE, link: NODE_DOWNLOAD })));
}

#[tokio::test]
async fn an_update_is_refused_for_the_learners_own_command_and_the_stand_in() {
	let programs = claude("update-refusals", "exit 0");
	let refused = |update: Result<Update, String>| update.err().unwrap();
	assert_eq!(refused(programs.claude_runtime(Some("my-claude")).update().await), OWN_COMMAND);
	assert_eq!(refused(crate::fake::FakeAgent::new(Vec::new()).runtime().update().await), "the stand-in agent has no update");
}

#[tokio::test]
async fn a_missing_agent_installs_with_its_official_command_or_returns_the_command() {
	let empty = Programs::new("install-unknown");
	let bare_env = std::sync::Arc::new(AgentEnv::fixed(vec![(OsString::from("PATH"), empty.0.clone().into_os_string())]));
	let bare_claude = Runtime::claude(bare_env, empty.helper(), None);
	assert!(matches!(bare_claude.update().await, Ok(Update::Unknown { command: CLAUDE_INSTALL_UNIX })));

	let programs = Programs::new("install-claude");
	let dir = programs.0.display().to_string();
	let programs = programs
		.add("curl", "echo 'Downloading Claude Code...' >&2; cat <<'EOF'\n#!/bin/sh\necho '2.1.340 (Claude Code)'\nEOF\n")
		.add("bash", &format!("cat > '{dir}/claude' && chmod +x '{dir}/claude' && echo 'Installed Claude Code'\n"));
	let (command, lines, ended) = ran(programs.claude_runtime(None).update().await).await;
	assert_eq!((command, ended), (CLAUDE_INSTALL_UNIX, Ok(())));
	assert!(lines.iter().any(|l| l.contains("Installed Claude Code")), "{lines:?}");

	let codex_dir = Programs::new("install-codex");
	let cdir = codex_dir.0.display().to_string();
	let codex_dir = codex_dir.add(
		"brew",
		&format!("echo \"$*\" >> '{cdir}/asked'; printf '#!/bin/sh\\necho \"codex-cli 0.170.0\"\\n' > '{cdir}/codex'; chmod +x '{cdir}/codex'; echo 'Installed codex'\n"),
	);
	let (command, _, ended) = ran(codex_dir.codex_runtime(None).update().await).await;
	assert_eq!((command, ended), (CODEX_BREW_INSTALL, Ok(())));
	assert_eq!(asked(&codex_dir), "install codex\n");

	let agy_dir = Programs::new("install-agy");
	let adir = agy_dir.0.display().to_string();
	let agy_dir = agy_dir
		.add("curl", "echo 'Downloading Antigravity...' >&2; cat <<'EOF'\n#!/bin/sh\necho '1.6.1'\nEOF\n")
		.add("bash", &format!("cat > '{adir}/agy' && chmod +x '{adir}/agy' && echo 'Installed Antigravity'\n"));
	let (command, lines, ended) = ran(agy_dir.antigravity_runtime(None).update().await).await;
	assert_eq!((command, ended), (AGY_INSTALL_UNIX, Ok(())));
	assert!(lines.iter().any(|l| l.contains("Installed Antigravity")), "{lines:?}");

	let agy_upd = Programs::new("update-agy");
	let udir = agy_upd.0.display().to_string();
	gs_base::fsx::write_text_atomic(&agy_upd.0.join("version"), "1.5.20\n").unwrap();
	let agy_upd = agy_upd.add(
		"agy",
		&format!("dir='{udir}'\ncase \"$1\" in\n--version) cat \"$dir/version\" ;;\nupdate) echo 1.6.1 > \"$dir/version\"; echo 'Updated agy' ;;\nesac\n"),
	);
	let (command, _, ended) = ran(agy_upd.antigravity_runtime(None).update().await).await;
	assert_eq!((command, ended), (AGY_UPDATE, Ok(())));
}
