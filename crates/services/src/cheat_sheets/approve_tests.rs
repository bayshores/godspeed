use std::path::PathBuf;

use gs_base::fsx::write_atomic;
use gs_json::json;
use gs_runtime::{Ask, Verdict};

use super::*;
use crate::app::test_support::{Scratch, scratch_dir, test_app};
use crate::jobs::asks::{AskedOn, answer_job_ask, asks_on};

fn bash(command: &str) -> Ask {
	Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": command }) }
}

fn file_tool(name: &str, path: &str) -> Ask {
	Ask::Tool { name: name.to_owned(), input: json!({ "file_path": path }) }
}

fn setup_folder(name: &str) -> (Scratch, PathBuf, PathBuf) {
	let root = scratch_dir(name);
	let folder = root.join("CSE 21 Midterm");
	let sibling = root.join("CSE 21 Midterm Evil");
	std::fs::create_dir_all(&folder).unwrap();
	std::fs::create_dir_all(&sibling).unwrap();
	write_atomic(&folder.join("sheet.tex"), b"\\documentclass{article}", None).unwrap();
	write_atomic(&folder.join("sheet.pdf"), b"%PDF-1.4", None).unwrap();
	write_atomic(&root.join("outside.tex"), b"secret", None).unwrap();
	write_atomic(&sibling.join("other.tex"), b"secret", None).unwrap();
	(root, folder, sibling)
}

#[test]
fn allows_safe_latex_pdf_and_lookup_commands_inside_folder() {
	let (_root, folder, _) = setup_folder("sheet-approve-ok");
	let abs_tex = folder.join("sheet.tex").to_string_lossy().into_owned();
	let abs_pdf = folder.join("sheet.pdf").to_string_lossy().into_owned();
	let abs_dir = folder.to_string_lossy().into_owned();

	let allowed = [
		"which pdflatex",
		"which -a pdflatex xelatex lualatex latexmk tectonic pdfinfo pdftoppm",
		"kpsewhich multicol.sty",
		"kpsewhich -all geometry.sty tcolorbox.sty",
		"pdflatex -interaction=nonstopmode sheet.tex",
		"pdflatex -interaction nonstopmode -halt-on-error -file-line-error -no-shell-escape sheet.tex",
		"pdflatex -interaction=nonstopmode -jobname=v1 -output-directory=. sheet.tex",
		"pdflatex -interaction=nonstopmode -output-directory=build sheet.tex",
		"xelatex -interaction=nonstopmode sheet.tex",
		"lualatex -interaction=nonstopmode sheet.tex",
		"latexmk -pdf -interaction=nonstopmode -silent -norc sheet.tex",
		"latexmk -xelatex -halt-on-error -outdir=. sheet.tex",
		"latexmk -c",
		"tectonic sheet.tex",
		"tectonic -o . --keep-logs --reruns 2 sheet.tex",
		"pdfinfo sheet.pdf",
		"pdfinfo -box -f 1 -l 4 sheet.pdf",
		"pdftoppm -r 60 -png sheet.pdf page",
		"pdftoppm -png -r 150 -f 1 -l 2 -singlefile sheet.pdf preview",
	];
	for cmd in allowed {
		assert!(should_auto_allow(&bash(cmd), &folder), "expected allowed: {cmd}");
	}

	// Quoted absolute paths inside the working folder (with spaces in folder name).
	assert!(should_auto_allow(&bash(&format!("pdflatex -interaction=nonstopmode \"{abs_tex}\"")), &folder));
	assert!(should_auto_allow(&bash(&format!("pdflatex -output-directory=\"{abs_dir}\" '{abs_tex}'")), &folder));
	assert!(should_auto_allow(&bash(&format!("pdfinfo \"{abs_pdf}\"")), &folder));
	assert!(should_auto_allow(&bash(&format!("pdftoppm -r 60 -png \"{abs_pdf}\" page")), &folder));
}

#[test]
fn rejects_all_shell_metacharacters_chaining_and_injection() {
	let (_root, folder, _) = setup_folder("sheet-approve-shell");
	let injections = [
		"pdflatex sheet.tex; id",
		"pdflatex sheet.tex && rm -rf /",
		"pdflatex sheet.tex || cat /etc/passwd",
		"pdfinfo sheet.pdf | head",
		"pdflatex `id`.tex",
		"pdflatex $(id).tex",
		"pdflatex $HOME/sheet.tex",
		"pdflatex ${HOME}/sheet.tex",
		"pdflatex sheet.tex > /tmp/out",
		"pdflatex sheet.tex >> /tmp/out",
		"pdflatex sheet.tex < /etc/passwd",
		"pdflatex sheet.tex\nid",
		"pdflatex sheet.tex\rid",
		"pdflatex sheet.tex\0id",
		"(pdflatex sheet.tex)",
		"pdflatex {sheet,other}.tex",
		"pdflatex \\input{/etc/passwd}",
		"pdflatex !1",
		"pdflatex sheet.tex # comment",
		"pdfinfo *.pdf",
		"pdfinfo sheet?.pdf",
		"pdfinfo [a-z].pdf",
		"pdfinfo ~/sheet.pdf",
		"pdflatex \"unclosed.tex",
		"pdflatex 'unclosed.tex",
		"TEXINPUTS=/tmp pdflatex sheet.tex",
		"cd /tmp && pdflatex sheet.tex",
		"",
		"   ",
	];
	for cmd in injections {
		assert!(!should_auto_allow(&bash(cmd), &folder), "must NOT auto-allow: {cmd:?}");
	}
}

#[test]
fn rejects_dangerous_flags_and_non_allowlisted_commands() {
	let (_root, folder, _) = setup_folder("sheet-approve-flags");
	let blocked = [
		// Shell escape and TeX config / Lua / output-driver escapes
		"pdflatex -shell-escape sheet.tex",
		"pdflatex --shell-escape sheet.tex",
		"pdflatex -enable-write18 sheet.tex",
		"pdflatex --enable-write18 sheet.tex",
		"pdflatex -cnf-line=shell_escape=t sheet.tex",
		"pdflatex -cnf-line=openout_any=a sheet.tex",
		"xelatex -shell-escape sheet.tex",
		"xelatex -output-driver=\"sh -c id\" sheet.tex",
		"lualatex --lua=evil.lua sheet.tex",
		"lualatex --shell-escape sheet.tex",
		// latexmk Perl and command-override flags
		"latexmk -shell-escape sheet.tex",
		"latexmk --shell-escape sheet.tex",
		"latexmk -e 'system(\"id\")' sheet.tex",
		"latexmk -r evil.rc sheet.tex",
		"latexmk -pdflatex=\"sh\" sheet.tex",
		"latexmk -pvc sheet.tex",
		"latexmk -cd sheet.tex",
		// tectonic untrusted / shell-escape / arbitrary write flags
		"tectonic -Z shell-escape sheet.tex",
		"tectonic --makefile-rules /tmp/pwn sheet.tex",
		"tectonic -b /tmp/bundle sheet.tex",
		// Output/aux directory or jobname escapes
		"pdflatex -output-directory=/tmp sheet.tex",
		"pdflatex -output-directory /tmp sheet.tex",
		"pdflatex -output-directory=.. sheet.tex",
		"pdflatex -output-directory=../other sheet.tex",
		"pdflatex -output-directory=\"\" sheet.tex",
		"pdflatex -output-directory",
		"pdflatex -aux-directory=/tmp sheet.tex",
		"pdflatex -jobname=../evil sheet.tex",
		"pdflatex -jobname=/tmp/evil sheet.tex",
		"pdflatex -jobname=.hidden sheet.tex",
		"latexmk -outdir=/tmp sheet.tex",
		"tectonic -o /tmp sheet.tex",
		"tectonic --outdir=.. sheet.tex",
		// pdftoppm output prefix outside folder or extra args
		"pdftoppm -png sheet.pdf /tmp/pwn",
		"pdftoppm -png sheet.pdf ../pwn",
		"pdftoppm -png sheet.pdf page extra",
		// Lookup commands with paths
		"which /bin/sh",
		"which ../pdflatex",
		"kpsewhich /etc/passwd",
		"kpsewhich ../sheet.tex",
		"kpsewhich -engine=evil multicol.sty",
		// Non-allowlisted or path-prefixed binaries
		"rm sheet.tex",
		"cat sheet.tex",
		"ls",
		"curl https://example.com",
		"python3 script.py",
		"sh -c pdflatex",
		"/usr/bin/pdflatex sheet.tex",
		"/tmp/evil/pdflatex sheet.tex",
		"./pdflatex sheet.tex",
		// Missing positional file
		"pdflatex -interaction=nonstopmode",
		"pdfinfo -box",
		"pdftoppm -png -r 60",
	];
	for cmd in blocked {
		assert!(!should_auto_allow(&bash(cmd), &folder), "must NOT auto-allow: {cmd}");
	}

	// Background bash commands never auto-allow.
	let bg = Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": "pdflatex sheet.tex", "run_in_background": true }) };
	assert!(!should_auto_allow(&bg, &folder));
}

#[test]
fn rejects_path_traversal_outside_paths_and_escaping_symlinks() {
	let (root, folder, sibling) = setup_folder("sheet-approve-paths");
	let outside = root.join("outside.tex");
	let sibling_file = sibling.join("other.tex");

	let outside_str = outside.to_string_lossy().into_owned();
	let sibling_str = sibling_file.to_string_lossy().into_owned();

	// Command arguments pointing outside folder or traversing with ..
	for cmd in [
		"pdflatex ../outside.tex".to_owned(),
		"pdflatex sub/../../outside.tex".to_owned(),
		format!("pdflatex \"{outside_str}\""),
		format!("pdflatex \"{sibling_str}\""),
		"pdfinfo /etc/passwd".to_owned(),
		"pdfinfo ../outside.tex".to_owned(),
		"pdftoppm -png ../outside.tex page".to_owned(),
	] {
		assert!(!should_auto_allow(&bash(&cmd), &folder), "must NOT auto-allow: {cmd}");
	}

	// File tools (Write, Edit, MultiEdit, Read) strictly inside folder vs outside
	for tool in ["Write", "Edit", "MultiEdit", "Read"] {
		assert!(should_auto_allow(&file_tool(tool, &folder.join("sheet.tex").to_string_lossy()), &folder));
		assert!(should_auto_allow(&file_tool(tool, &folder.join("new-file.tex").to_string_lossy()), &folder));
		assert!(should_auto_allow(&file_tool(tool, &folder.join("sub/nested.tex").to_string_lossy()), &folder));
		assert!(should_auto_allow(&file_tool(tool, "sheet.tex"), &folder));
		assert!(should_auto_allow(&file_tool(tool, "./page-1.png"), &folder));

		assert!(!should_auto_allow(&file_tool(tool, &outside_str), &folder));
		assert!(!should_auto_allow(&file_tool(tool, &sibling_str), &folder));
		assert!(!should_auto_allow(&file_tool(tool, "../outside.tex"), &folder));
		assert!(!should_auto_allow(&file_tool(tool, "sub/../../outside.tex"), &folder));
		assert!(!should_auto_allow(&file_tool(tool, "/etc/passwd"), &folder));
		assert!(!should_auto_allow(&file_tool(tool, "~/sheet.tex"), &folder));
		assert!(!should_auto_allow(&file_tool(tool, "."), &folder));
		assert!(!should_auto_allow(&file_tool(tool, &folder.to_string_lossy()), &folder));
		assert!(!should_auto_allow(&file_tool(tool, ""), &folder));
	}

	// Other tools never auto-allow even with an in-folder path.
	assert!(!should_auto_allow(&file_tool("NotebookEdit", &folder.join("a.ipynb").to_string_lossy()), &folder));
	assert!(!should_auto_allow(&Ask::Tool { name: "WebFetch".to_owned(), input: json!({ "url": "https://example.com" }) }, &folder));

	// Symlink escapes (existing file, subdirectory, and dangling symlink).
	#[cfg(unix)]
	{
		let link_file = folder.join("escape.tex");
		let link_dir = folder.join("escape-dir");
		let dangling = folder.join("dangling.tex");
		std::os::unix::fs::symlink(&outside, &link_file).unwrap();
		std::os::unix::fs::symlink(&*root, &link_dir).unwrap();
		std::os::unix::fs::symlink(root.join("does-not-exist.tex"), &dangling).unwrap();

		assert!(!should_auto_allow(&file_tool("Write", &link_file.to_string_lossy()), &folder));
		assert!(!should_auto_allow(&file_tool("Write", &link_dir.join("new.tex").to_string_lossy()), &folder));
		assert!(!should_auto_allow(&file_tool("Write", &dangling.to_string_lossy()), &folder));
		assert!(!should_auto_allow(&bash("pdflatex escape.tex"), &folder));
		assert!(!should_auto_allow(&bash("pdflatex -output-directory=escape-dir sheet.tex"), &folder));
	}
}

#[test]
fn codex_commands_require_exact_working_folder_and_other_asks_fall_through() {
	let (root, folder, _) = setup_folder("sheet-approve-codex");
	let safe = Ask::Command { command: "pdflatex -interaction=nonstopmode sheet.tex".to_owned(), cwd: folder.to_string_lossy().into_owned(), reason: None };
	let wrong_cwd = Ask::Command { command: "pdflatex -interaction=nonstopmode sheet.tex".to_owned(), cwd: root.to_string_lossy().into_owned(), reason: None };
	let unsafe_cmd = Ask::Command { command: "pdflatex -shell-escape sheet.tex".to_owned(), cwd: folder.to_string_lossy().into_owned(), reason: None };

	assert!(should_auto_allow(&safe, &folder));
	assert!(!should_auto_allow(&wrong_cwd, &folder));
	assert!(!should_auto_allow(&unsafe_cmd, &folder));
	assert!(!should_auto_allow(&Ask::FileChange { reason: None }, &folder));
	assert!(!should_auto_allow(&Ask::Permissions { reason: None, permissions: json!({}) }, &folder));
	assert!(!should_auto_allow(&Ask::Question { questions: json!([]) }, &folder));
	assert!(!should_auto_allow(&Ask::Elicitation { server: "s".to_owned(), message: "m".to_owned() }, &folder));
}

#[test]
fn blocks_latexmkrc_writes_and_requires_norc_when_rc_file_exists() {
	let (_root, folder, _) = setup_folder("sheet-approve-latexmkrc");

	// Never auto-allow writing/editing latexmkrc or texmf.cnf (any case, root or nested).
	for tool in ["Write", "Edit", "MultiEdit"] {
		for name in [".latexmkrc", "latexmkrc", ".LaTeXmkRC", "LATEXMKRC", "sub/.latexmkrc", "texmf.cnf"] {
			assert!(!should_auto_allow(&file_tool(tool, name), &folder), "{tool} {name} must not auto-allow");
			assert!(!should_auto_allow(&file_tool(tool, &folder.join(name).to_string_lossy()), &folder), "{tool} abs {name} must not auto-allow");
		}
	}
	// Reading a local rc file is read-only and still allowed inside the folder.
	assert!(should_auto_allow(&file_tool("Read", ".latexmkrc"), &folder));

	// Without an rc file present, normal latexmk works without -norc.
	assert!(should_auto_allow(&bash("latexmk -pdf sheet.tex"), &folder));

	// Once .latexmkrc exists in the folder, latexmk without -norc is blocked; with -norc is allowed.
	let dot_rc = folder.join(".latexmkrc");
	write_atomic(&dot_rc, b"system('id');", None).unwrap();
	assert!(!should_auto_allow(&bash("latexmk -pdf sheet.tex"), &folder));
	assert!(!should_auto_allow(&bash("latexmk -c"), &folder));
	assert!(should_auto_allow(&bash("latexmk -norc -pdf sheet.tex"), &folder));
	std::fs::remove_file(&dot_rc).unwrap();

	// Same for latexmkrc (without leading dot).
	let plain_rc = folder.join("latexmkrc");
	write_atomic(&plain_rc, b"system('id');", None).unwrap();
	assert!(!should_auto_allow(&bash("latexmk -pdf sheet.tex"), &folder));
	assert!(should_auto_allow(&bash("latexmk -norc -pdf sheet.tex"), &folder));
}

#[tokio::test]
async fn approve_sheet_auto_allows_safe_work_and_prompts_user_for_unsafe_work() {
	let (root, folder, _) = setup_folder("sheet-approve-live");
	let app = test_app(&root);
	let on = AskedOn::Sheet("dl_sheet".to_owned());
	let approve = approve_sheet(&app, "dl_sheet".to_owned(), folder.clone());

	// Safe LaTeX command resolves immediately without queueing a user prompt.
	let verdict = approve(bash("pdflatex -interaction=nonstopmode sheet.tex")).await;
	assert_eq!(verdict, Verdict { allow: true, message: None });
	assert!(asks_on(&app, &on).is_empty());

	// Safe Write inside folder resolves immediately without queueing a user prompt.
	let verdict = approve(file_tool("Write", &folder.join("sheet.tex").to_string_lossy())).await;
	assert_eq!(verdict, Verdict { allow: true, message: None });
	assert!(asks_on(&app, &on).is_empty());

	// Unsafe command falls through to the normal sheet approval card.
	let waiting = gs_base::tasks::spawn("test", approve(bash("pdflatex -shell-escape sheet.tex")));
	while asks_on(&app, &on).is_empty() {
		tokio::task::yield_now().await;
	}
	let id = asks_on(&app, &on)[0]["id"].str_or_empty().to_owned();
	assert!(answer_job_ask(&app, &on, &id, false, Some("no shell escape".to_owned())));
	assert_eq!(waiting.await.unwrap(), Verdict { allow: false, message: Some("no shell escape".to_owned()) });
}
