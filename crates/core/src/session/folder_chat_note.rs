//! What the teacher is told in a chat the learner started from a terminal in their own code
//! folder: where it works, that the terminal shows plain text only, and that code lives in the
//! learner's files. Pure.

use super::jobs::JobKind;
use super::tool_switches::VISUAL_TOOL;

/// The tools whose result only the window can show. A folder chat's teacher does not get them.
pub const WINDOW_ONLY_TOOLS: [&str; 2] = [VISUAL_TOOL, JobKind::Demo.name()];

/// The note for a chat started in `folder`, with godspeed's own folder at `godspeed_folder`.
/// `free_writes`: the agent changes files inside `folder` without the learner being asked.
pub fn folder_chat_note(folder: &str, godspeed_folder: &str, free_writes: bool) -> String {
	let changes = if free_writes { "you may create and change files inside it without asking" } else { "the learner is asked before each file you create or change" };
	format!(
		"# In the learner's terminal\n\n\
		The learner reads and writes this chat in a terminal inside their own code editor, in the folder `{folder}`. You work in that folder: commands run there, and {changes}.\n\n\
		- **Plain text only.** The terminal draws no LaTeX, tables or pictures, so this chat has no figure tool (`visual`) and no demo tool (`demo`). Don't plan around them or offer them. Explain with words and code, write math in plain characters (`x^2`, `O(n log n)`), and keep replies short.\n\
		- **Code lives in their files.** For a coding problem, write a starter file and a test for it into the folder, then pose it with `problem`: name the file in the statement, and give `file` and `test` (one command that runs the test from the folder and exits 0 only when the work is right; prefer the language's own runner and plain asserts over a test library that may not be installed). godspeed runs it when the learner types `/test`, then on each save, and shows them the output. You are told when it passes, and their next message carries the latest result, so don't run it yourself. Never write the solution into their file or the test. `conclude` it as you would any problem.\n\
		- **godspeed's own folder** is `{godspeed_folder}`: the `spaces/`, `made/`, `cheat-sheets/` and `.godspeed/` paths named above are inside it."
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_note_names_both_folders_and_the_plain_text_rule() {
		let note = folder_chat_note("/Users/ada/code/cse29", "/Users/ada/godspeed", true);
		assert!(note.starts_with("# In the learner's terminal\n\n"));
		assert!(note.contains("in the folder `/Users/ada/code/cse29`"));
		assert!(note.contains("is `/Users/ada/godspeed`"));
		assert!(note.contains("Plain text only."));
		assert!(note.contains("give `file` and `test`") && note.contains("when the learner types `/test`, then on each save"));
		for tool in WINDOW_ONLY_TOOLS {
			assert!(note.contains(&format!("(`{tool}`)")), "the note says {tool} is gone");
		}
		assert!(!note.contains('\t'), "the source's indent stays out of the note");
		assert!(note.contains("commands run there, and you may create and change files inside it without asking.\n"));
		let asked = folder_chat_note("/Users/ada", "/Users/ada/godspeed", false);
		assert!(asked.contains("commands run there, and the learner is asked before each file you create or change.\n") && !asked.contains("without asking"));
	}
}
