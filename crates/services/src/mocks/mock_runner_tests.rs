//! Run examples on this computer: a right answer passes, a wrong one says what it returned,
//! broken code says why, a loop is stopped, and only the learner's own function is ever called.

use gs_base::re::Re;

use super::*;
use crate::app::test_support::scratch_dir;

fn question() -> Json {
	json!({
		"id": "q1",
		"title": "Add",
		"statement": "Add two numbers.",
		"kind": "code",
		"fn": { "name": "add", "params": ["a", "b"] },
		"examples": [{ "args": "[1,2]", "expected": "3" }, { "args": "[-1,1]", "expected": "0" }],
	})
}

fn with_fn(name: &str, params: &[&str], examples: Json) -> Json {
	let mut q = question();
	q.as_obj_mut().unwrap().insert("fn", json!({ "name": name, "params": params }));
	if !examples.is_null() {
		q.as_obj_mut().unwrap().insert("examples", examples);
	}
	q
}

/// The test's own variables, whose `PATH` holds this computer's programs.
fn own_vars() -> Vec<(OsString, OsString)> {
	std::env::vars_os().collect()
}

async fn js(question: &Json, code: &str) -> Json {
	run_examples(&OwnRuns::default(), &std::env::temp_dir(), &own_vars(), question, code, MockLanguage::Javascript, None).await.unwrap()
}

#[tokio::test]
async fn a_right_javascript_answer_passes_and_what_it_printed_is_kept() {
	let run = js(&question(), "function add(a, b) { console.log('adding'); return a + b; }").await;
	assert_eq!(run["examples"], json!([{ "returned": "3", "passed": true }, { "returned": "0", "passed": true }]));
	assert_eq!(run["printed"], Json::from("adding\nadding"));
}

#[tokio::test]
async fn a_wrong_answer_says_what_it_returned_and_what_one_threw() {
	let wrong = js(&question(), "const add = (a, b) => a - b;").await;
	assert_eq!(wrong["examples"], json!([{ "returned": "-1", "passed": false }, { "returned": "-2", "passed": false }]));
	let threw = js(&question(), "function add() { throw new RangeError('no'); }").await;
	assert_eq!(threw["examples"][0], json!({ "error": "RangeError: no", "passed": false }));
}

#[tokio::test]
async fn code_that_doesnt_parse_says_why_without_the_temp_folders_path() {
	let run = js(&question(), "function add(a, b) { return a +").await;
	assert_eq!(run["examples"], json!([]));
	let error = run["error"].as_str().unwrap();
	assert!(error.starts_with("solution.js:") && error.contains("SyntaxError"), "{error}");
	// "export" makes Node read the file as a module, which names it by URL.
	let as_module = js(&question(), "export function add(a, b) {\n  return a +;\n}").await;
	let error = as_module["error"].as_str().unwrap();
	assert!(error.contains("SyntaxError"), "{error}");
	assert!(Re::new(r"^solution\.js:\d", "").test(error), "no file:// before the name: {error}");
}

#[tokio::test]
async fn code_that_never_ends_is_stopped() {
	let run = js(&question(), "function add() { while (true) {} }").await;
	assert_eq!(run["error"], Json::from("Your code ran for more than 5 seconds and was stopped."));
}

#[tokio::test]
async fn a_built_in_of_the_functions_name_is_never_called() {
	let evil = with_fn("eval", &["code"], json!([{ "args": "[\"console.log('RAN')\"]", "expected": "null" }, { "args": "[\"1\"]", "expected": "1" }]));
	let run = js(&evil, "// nothing written yet").await;
	let none = json!({ "error": "Your code has no function named eval.", "passed": false });
	assert_eq!(run["examples"], json!([none, none]));
	assert!(run.get("printed").is_none());
	let own = js(&with_fn("fetch", &["a", "b"], Json::Null), "function fetch(a, b) { return a + b; }").await;
	assert_eq!(own["examples"], json!([{ "returned": "3", "passed": true }, { "returned": "0", "passed": true }]), "the learner's own function of that name runs");
}

#[tokio::test]
async fn a_function_assigned_without_a_declaration_runs_and_a_built_in_still_does_not() {
	let passes = json!([{ "returned": "3", "passed": true }, { "returned": "0", "passed": true }]);
	assert_eq!(js(&question(), "add = (a, b) => a + b;").await["examples"], passes);
	let fetch = with_fn("fetch", &["a", "b"], Json::Null);
	assert_eq!(js(&fetch, "fetch = (a, b) => a + b;").await["examples"], passes, "in place of the built-in");
	assert_eq!(js(&fetch, "").await["examples"][0]["error"], Json::from("Your code has no function named fetch."));
}

#[tokio::test]
async fn an_error_on_the_learners_first_line_shows_only_their_code() {
	let run = js(&question(), "\"use strict\"; add = (a, b) => a + b;").await;
	let error = run["error"].as_str().unwrap();
	assert!(error.starts_with("solution.js:1\n\"use strict\"; add =") && error.contains("ReferenceError") && !error.contains("before.js"), "{error}");
}

#[cfg(unix)]
#[tokio::test]
async fn node_is_found_on_the_path_given_and_gets_the_variables_given() {
	use std::os::unix::fs::PermissionsExt;
	let dir = std::env::temp_dir().join(format!("gs-mock-runner-node-{}", ids::uuid()));
	std::fs::create_dir_all(&dir).unwrap();
	// Named otherwise than on Unix, as Windows writes it.
	let vars: Vec<(OsString, OsString)> = vec![("Path".into(), dir.clone().into()), ("GS_NOTE".into(), dir.join("note").into())];
	let run = async || run_examples(&OwnRuns::default(), &std::env::temp_dir(), &vars, &question(), "", MockLanguage::Javascript, None).await.unwrap();
	assert_eq!(run().await["error"], Json::from("godspeed couldn't find Node.js on this computer. Install Node.js, or answer in Python."));

	let node = dir.join("node");
	fsx::write_text_atomic(&node, "#!/bin/sh\necho \"$0\" > \"$GS_NOTE\"\n").unwrap();
	std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
	run().await;
	assert_eq!(std::fs::read_to_string(dir.join("note")).unwrap().trim(), node.to_string_lossy());
	std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn godspeeds_own_settings_stay_out_of_the_learners_program() {
	let vars = [("LH_DESKTOP_API_SECRET", "s"), ("lh_data_dir", "d"), ("NODE_OPTIONS", "--x"), ("NODE_COMPILE_CACHE", "/c"), ("PYTHONIOENCODING", "latin-1"), ("PATH", "/bin"), ("HOME", "/h")];
	let env = run_env(vars.into_iter().map(|(k, v)| (k.into(), v.into())));
	let env: Vec<(String, String)> = env.into_iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
	assert_eq!(env, [("PATH", "/bin"), ("HOME", "/h"), ("PYTHONIOENCODING", "utf-8")].map(|(k, v)| (k.to_owned(), v.to_owned())));
}

#[cfg(target_os = "linux")]
#[test]
fn an_appimages_python_folder_stays_out_of_the_learners_program() {
	let vars = [("APPDIR", "/tmp/.mount_g"), ("PYTHONHOME", "/tmp/.mount_g/usr/")];
	let env = run_env(vars.into_iter().map(|(k, v)| (k.into(), v.into())));
	assert_eq!(env, vec![(OsString::from("PYTHONIOENCODING"), OsString::from("utf-8"))]);
}

#[tokio::test]
async fn the_program_gets_nothing_to_read_and_pythons_prints_in_utf8() {
	let read = js(&question(), "function add() { return require('node:fs').readFileSync(0, 'utf8'); }").await;
	assert_eq!(read["examples"][0], json!({ "returned": "\"\"", "passed": false }), "stdin is closed, so reading it ends at once");
	let env = js(&question(), "function add() { return [process.env.PYTHONIOENCODING, process.env.NODE_COMPILE_CACHE ?? null, Object.keys(process.env).filter((k) => k.startsWith('LH_'))]; }").await;
	assert_eq!(env["examples"][0], json!({ "returned": "[\"utf-8\",null,[]]", "passed": false }));
}

/// A program that waits half a minute.
#[cfg(unix)]
const WAITS: &str = "'sleep', ['30']";
#[cfg(windows)]
const WAITS: &str = "'ping', ['-n', '30', '127.0.0.1']";

#[cfg(unix)]
fn alive(pid: &str) -> bool {
	std::process::Command::new("/bin/kill").args(["-0", pid]).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

#[cfg(windows)]
fn alive(pid: &str) -> bool {
	let listed = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output();
	listed.is_ok_and(|listed| String::from_utf8_lossy(&listed.stdout).split_whitespace().any(|word| word == pid))
}

#[tokio::test]
async fn every_process_the_learners_program_started_is_ended_however_the_run_ends() {
	let dir = std::env::temp_dir().join(format!("gs-mock-runner-{}", ids::uuid()));
	std::fs::create_dir_all(&dir).unwrap();
	let pid_file = dir.join("pids");
	// Starts a waiting child that shares the run's output and doesn't keep the program waiting,
	// and notes its pid.
	let starts = |then: &str| {
		format!(
			"function add(a, b) {{ const c = require('node:child_process').spawn({WAITS}, {{ stdio: 'inherit' }}); c.unref(); require('node:fs').appendFileSync({}, c.pid + '\\n'); {then} }}",
			gs_json::quote(&pid_file.to_string_lossy())
		)
	};
	let gone = || async {
		let text = std::fs::read_to_string(&pid_file).unwrap();
		std::fs::remove_file(&pid_file).unwrap();
		let pids: Vec<&str> = text.trim().split('\n').collect();
		assert!(!pids.is_empty());
		for _ in 0..150 {
			if !pids.iter().any(|p| alive(p)) {
				break;
			}
			clock::sleep(20).await;
		}
		assert!(!pids.iter().any(|p| alive(p)), "no child is left running");
	};

	// On Windows an ended program's tree can no longer be found, as with Node.
	#[cfg(unix)]
	{
		let t0 = clock::now_ms();
		let finished = js(&question(), &starts("return a + b;")).await;
		assert_eq!(finished["examples"], json!([{ "returned": "3", "passed": true }, { "returned": "0", "passed": true }]));
		assert!(clock::now_ms() - t0 < 4000, "a child holding the output open doesn't keep the run waiting");
		gone().await;
	}

	let looped = js(&question(), &starts("while (true) {}")).await;
	assert!(looped["error"].str_or_empty().contains("more than 5 seconds"));
	gone().await;

	// Written at once: process.stdout queues behind a busy loop on a Mac's pipe.
	let loud = js(&question(), &starts("while (true) try { require('node:fs').writeSync(1, 'x'.repeat(65536)); } catch {}")).await;
	assert_eq!(loud["error"], Json::from("Your code printed too much and was stopped."));
	gone().await;

	let request = Abort::new();
	let stop = request.clone();
	gs_base::tasks::spawn("test", async move {
		clock::sleep(500).await;
		stop.abort();
	});
	let left = run_examples(&OwnRuns::default(), &std::env::temp_dir(), &own_vars(), &question(), &starts("while (true) {}"), MockLanguage::Javascript, Some(&request)).await.unwrap();
	assert_eq!(left["error"], Json::from("The run was stopped."));
	gone().await;
	std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_quit_ends_the_run_in_flight_and_removes_its_folder() {
	let tmp = std::env::temp_dir().join(format!("gs-mock-runner-quit-{}", ids::uuid()));
	std::fs::create_dir_all(&tmp).unwrap();
	let (runs, vars, question) = (OwnRuns::default(), own_vars(), question());
	let folders = || std::fs::read_dir(&tmp).unwrap().count();
	// The program starts on the run's first poll, so it runs once the second branch is polled.
	let (run, (during, after)) = tokio::join!(
		biased;
		run_examples(&runs, &tmp, &vars, &question, "function add() { while (true) {} }", MockLanguage::Javascript, None),
		async {
			let during = folders();
			runs.stop_all();
			(during, folders())
		}
	);
	assert_eq!((during, after), (1, 0), "the run's folder goes with the quit");
	assert_eq!(run.unwrap()["error"], Json::from("Your code stopped before the examples ran."), "it was ended by the quit, not by its time limit");
	std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn a_run_ends_its_whole_process_group_or_on_windows_its_process_tree_while_the_program_runs() {
	assert_eq!(stop_command(4242, "darwin", true), Some(Stop::Group(4242)));
	assert_eq!(stop_command(4242, "linux", false), Some(Stop::Group(4242)), "the group outlives the program while a child of it runs");
	assert_eq!(stop_command(4242, "win32", true), Some(Stop::Command(["taskkill", "/T", "/F", "/PID", "4242"].map(str::to_owned).to_vec())));
	assert_eq!(stop_command(4242, "win32", false), None, "an ended program's pid may be another program's");
}

#[test]
fn a_python_that_only_opens_an_installer_is_passed_over() {
	let (yes, no) = (|| true, || false);
	assert!(is_stand_in_python("/usr/bin/python3", "darwin", &no, &no), "a Mac without developer tools");
	assert!(!is_stand_in_python("/usr/bin/python3", "darwin", &yes, &no));
	assert!(!is_stand_in_python("/opt/homebrew/bin/python3", "darwin", &no, &no));
	let store = "C:\\Users\\me\\AppData\\Local\\Microsoft\\WindowsApps\\python.exe";
	assert!(is_stand_in_python(store, "win32", &no, &no));
	assert!(!is_stand_in_python(store, "win32", &no, &yes), "Python from the Store");
	assert!(!is_stand_in_python("C:\\Python312\\python.exe", "win32", &no, &no));
	assert!(!is_stand_in_python("/usr/bin/python3", "linux", &no, &no));
}

#[test]
fn the_stores_python_is_told_by_its_packages_folder() {
	let apps = scratch_dir("store-python");
	let python = apps.join("python.exe");
	std::fs::create_dir_all(apps.join("PythonSoftwareFoundation.PythonManager_qbz5n2kfra8p0")).unwrap();
	assert!(!has_store_python(&python), "its install manager is no Python");
	std::fs::create_dir_all(apps.join("PythonSoftwareFoundation.Python.3.12_qbz5n2kfra8p0")).unwrap();
	assert!(has_store_python(&python));
}

/// Windows without the Store's Python still has python.exe in WindowsApps, which opens the Store.
#[cfg(windows)]
#[test]
fn the_stores_python_stand_in_is_found_on_the_path_and_never_taken() {
	let Some(local) = std::env::var_os("LOCALAPPDATA") else { return };
	let apps = Path::new(&local).join("Microsoft").join("WindowsApps");
	if !apps.join("python.exe").exists() || has_store_python(&apps.join("python.exe")) {
		return;
	}
	let apps = apps.to_string_lossy().into_owned();
	assert!(find_in("python", Some(&apps), &[], &|_| true).is_some(), "the stand-in is on the path");
	assert_eq!(find_in("python", Some(&apps), &[], &|file| !is_stand_in_python(&file.to_string_lossy(), "win32", &|| true, &|| has_store_python(file))), None);
}

#[test]
fn a_folder_is_named_by_url_as_node_names_it() {
	if cfg!(windows) {
		assert_eq!(file_url("C:\\Users\\me\\AppData\\Local\\Temp\\godspeed-run-aB3\\"), "file:///C:/Users/me/AppData/Local/Temp/godspeed-run-aB3/");
		assert_eq!(file_url("C:\\tmp\\a b#c%d\\é\\"), "file:///C:/tmp/a%20b%23c%25d/%C3%A9/");
		return;
	}
	assert_eq!(file_url("/private/var/folders/x_y/T/godspeed-run-aB3/"), "file:///private/var/folders/x_y/T/godspeed-run-aB3/");
	assert_eq!(file_url("/tmp/a b#c%d/é/"), "file:///tmp/a%20b%23c%25d/%C3%A9/");
}

#[tokio::test]
async fn python_runs_when_this_computer_has_it_and_never_its_built_ins() {
	let python = |question: Json, code: &'static str| async move { run_examples(&OwnRuns::default(), &std::env::temp_dir(), &own_vars(), &question, code, MockLanguage::Python, None).await.unwrap() };
	let run = python(question(), "def add(a, b):\n    return a + b\n").await;
	if run["error"].str_or_empty().contains("couldn't find Python") {
		return;
	}
	assert_eq!(run["examples"], json!([{ "returned": "3", "passed": true }, { "returned": "0", "passed": true }]));
	let evil = with_fn("exec", &["code"], json!([{ "args": "[\"print('RAN')\"]", "expected": "null" }, { "args": "[\"1\"]", "expected": "null" }]));
	let refused = python(evil, "x = 1\n").await;
	assert_eq!(refused["examples"][0]["error"], Json::from("Your code has no function named exec."));
	assert!(refused.get("printed").is_none());
	let asks = python(question(), "def add(a, b):\n    print('→')\n    return int(input())\n").await;
	assert_eq!(asks["printed"], Json::from("→\n→"));
	assert!(asks["examples"][0]["error"].str_or_empty().starts_with("EOFError"), "input() ends at once");
}
