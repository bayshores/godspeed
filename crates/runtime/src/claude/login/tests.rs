//! Claude Code's sign-in on a stand-in `claude` that prints what the real one prints with no
//! terminal: the link, then the prompt for a code, which has no line end.

use super::*;

#[test]
fn the_link_is_read_once_its_line_is_whole() {
	let printed = "Opening browser to sign in…\nIf the browser didn't open, visit:\nhttps://claude.com/cai/oauth/authorize?code=true&state=s\nPaste code here if prompted > ";
	assert_eq!(sign_in_link(printed), Some("https://claude.com/cai/oauth/authorize?code=true&state=s"));
	assert_eq!(sign_in_link("visit:\nhttps://claude.com/cai/oauth/auth"), None, "half a line");
	// A terminal hyperlink (OSC 8) around the link.
	let linked = "visit:\n\x1b]8;;https://claude.com/cai/oauth/authorize?state=s\x07https://claude.com/cai/oauth/authorize?state=s\x1b]8;;\x07\n";
	assert_eq!(sign_in_link(linked), Some("https://claude.com/cai/oauth/authorize?state=s"));
}

#[cfg(unix)]
mod stand_in {
	use std::ffi::OsString;
	use std::path::PathBuf;

	use rustix::process::Pid;

	use super::*;
	use crate::process::NO_CLAUDE;

	const LINK: &str = "https://claude.com/cai/oauth/authorize?code=true&client_id=c&state=s";

	/// A folder holding a stand-in `claude` whose `auth login` prints the link and the prompt,
	/// then runs `then` (with `$dir` its folder).
	struct Folder(PathBuf);

	impl Folder {
		fn new(name: &str, then: &str) -> Folder {
			let prints = format!("printf 'Opening browser to sign in…\\nIf the browser didn'\\''t open, visit:\\n{LINK}\\nPaste code here if prompted > '\n");
			Folder::with_script(name, &format!("echo \"$@\" > \"$dir/args\"\necho $$ > \"$dir/pid\"\n{prints}{then}"))
		}

		fn with_script(name: &str, body: &str) -> Folder {
			use std::os::unix::fs::PermissionsExt;
			let dir = std::env::temp_dir().join(format!("gs-claude-login-{name}-{}", gs_base::ids::uuid()));
			std::fs::create_dir_all(&dir).unwrap();
			let claude = dir.join("claude");
			gs_base::fsx::write_text_atomic(&claude, &format!("#!/bin/sh\ndir='{}'\n{body}", dir.display())).unwrap();
			std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
			Folder(dir)
		}

		fn env(&self) -> AgentEnv {
			AgentEnv::fixed(vec![(OsString::from("PATH"), OsString::from(format!("{}:/usr/bin:/bin", self.0.display())))])
		}

		fn read(&self, name: &str) -> String {
			std::fs::read_to_string(self.0.join(name)).unwrap_or_default()
		}

		/// The process id the stand-in wrote to `name`.
		fn pid(&self, name: &str) -> Pid {
			Pid::from_raw(self.read(name).trim().parse().unwrap()).unwrap()
		}
	}

	fn alive(pid: Pid) -> bool {
		rustix::process::test_kill_process(pid).is_ok()
	}

	/// Whether `pid` ends within a few seconds.
	async fn ends(pid: Pid) -> bool {
		let gone = gs_base::clock::within(5_000, async {
			while alive(pid) {
				gs_base::clock::sleep(20).await;
			}
		});
		gone.await.is_some()
	}

	impl Drop for Folder {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	#[tokio::test]
	async fn the_link_comes_back_and_a_pasted_code_reaches_its_input() {
		let folder = Folder::new("code", "read -r code\necho \"$code\" > \"$dir/code\"\necho 'Login successful.'\n");
		let (login, url, ended) = start(&folder.env()).await.unwrap();
		assert_eq!(url, LINK);
		assert_eq!(folder.read("args"), "auth login --claudeai\n");
		assert_eq!(login.send_code(" \n").await, Err("The code is one line of text.".into()));
		login.send_code("  abc#123  ").await.unwrap();
		assert_eq!(ended.await.unwrap(), Ok(()));
		assert_eq!(folder.read("code"), "abc#123\n");
	}

	#[tokio::test]
	async fn a_sign_in_that_fails_says_so_in_plain_words() {
		let folder = Folder::new("fails", "read -r code\necho 'OAuth login failed: invalid code' >&2\nexit 1\n");
		let (login, _, ended) = start(&folder.env()).await.unwrap();
		login.send_code("wrong").await.unwrap();
		assert_eq!(ended.await.unwrap(), Err("The sign-in didn't work. Try again.".into()));
	}

	#[tokio::test]
	async fn cancel_ends_the_child_by_its_own_process() {
		let folder = Folder::new("cancel", "exec sleep 30\n");
		let (login, _, ended) = start(&folder.env()).await.unwrap();
		let pid = folder.pid("pid");
		assert!(alive(pid));
		login.cancel();
		assert_eq!(ended.await.unwrap(), Err("the sign-in was cancelled".into()));
		assert!(ends(pid).await, "the stand-in ended");
	}

	#[tokio::test]
	async fn the_browser_a_sign_in_opened_stays_open_after_it() {
		for (name, then, cancels) in [("browser-done", "", false), ("browser-cancel", "exec sleep 30\n", true)] {
			// The stand-in's browser is its child and holds its outputs, as one started on Linux does.
			let folder = Folder::with_script(name, &format!("echo $$ > \"$dir/pid\"\nsleep 30 &\necho $! > \"$dir/browser\"\necho '{LINK}'\n{then}"));
			let (login, _, ended) = start(&folder.env()).await.unwrap();
			let browser = folder.pid("browser");
			if cancels {
				login.cancel();
			}
			let ended = gs_base::clock::within(10_000, ended).await;
			let stand_in_ended = ends(folder.pid("pid")).await;
			gs_base::clock::sleep(200).await;
			let stayed = alive(browser);
			let _ = rustix::process::kill_process(browser, rustix::process::Signal::KILL);
			assert!(stayed, "{name}: the browser stays open");
			assert!(stand_in_ended, "{name}: the sign-in itself ended");
			let expected = if cancels { Err("the sign-in was cancelled".to_owned()) } else { Ok(()) };
			assert_eq!(ended.expect("told while the browser is open").unwrap(), expected, "{name}");
		}
	}

	#[tokio::test]
	async fn a_claude_that_ends_before_its_link_says_no_page_opened() {
		let none = AgentEnv::fixed(vec![(OsString::from("PATH"), OsString::from("/nonexistent-gs"))]);
		assert_eq!(start(&none).await.err(), Some(NO_CLAUDE.to_owned()));
		for (name, exit) in [("no-link-failed", 2), ("no-link-done", 0)] {
			let folder = Folder::with_script(name, &format!("echo 'Not available'\nexit {exit}\n"));
			assert_eq!(start(&folder.env()).await.err().as_deref(), Some("The sign-in page didn't open. Check your internet connection and try again."), "exit {exit}");
		}
	}
}
