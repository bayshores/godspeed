/**
 * A removed thing is named nowhere. A comment, a doc line, a test's name or a text that still
 * speaks of it says something false, and no other check reads prose for that. Removing a
 * feature adds the words a reader would write for it to GONE.
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";

const root = path.resolve(import.meta.dirname, "../..");
const TEXT = /\.(?:ts|tsx|js|mjs|cjs|rs|css|html|md|json|toml|sh)$/;
/** What each version did is told with the names of its day; boards are pictures of their day. */
const HISTORY = /^(?:crates\/core\/src\/records\/changelog\.json$|docs\/design\/)/;
const SELF = "tests/repo/gone-things.test.ts";

/** The words for each removed thing, and what a line that reaches for them says now. */
const GONE: { words: RegExp; say: string }[] = [
	{ words: /(?<![a-z])panel(?:'s |[ _])chats?(?![a-z])/i, say: "a chat (the teacher's panel became its sheet, which holds no chat)" },
	{ words: /\bpanel's (?:writing row|list)\b/i, say: "the overview composer or the sessions list (the teacher's panel became its sheet, which holds no chat)" },
	{ words: /\beither window\b/i, say: "the window (the app has one window)" },
	{ words: /\bchat(?:'s own)? window\b|\bpop(?:ped)? out\b/i, say: "nothing (a chat has no window of its own)" },
	{ words: /\b(?:src|tests)\/(?:frontend|shared)\b|\bcrates\/(?:shell|server)(?![\w-])|\bgs-(?:shell|server)(?![\w-])/, say: "the gpui app's own file (the React screens, the Tauri shell and the HTTP server are deleted)" },
	{ words: /\bnpm run (?:layout|lint|dev|build|desktop:\w+)\b/, say: "a command that exists (the old app's npm commands are deleted)" },
	{ words: /\b(?:GET|POST|PUT|PATCH|DELETE) \/api\//, say: "the service function (the app calls the services directly; no route exists)" },
	{ words: /\bIntel (?:chip|Macs?(?! OS X))\b|\bmac-intel\b|\bmacos-\d+-intel\b|darwin-x86_64|x86_64-apple-darwin|\bosx-x64\b|\bmac-x64\b/i, say: "nothing (godspeed has no Intel Mac build)" },
	{ words: /\b(?:no_plot_yet|plot_tool|plot_expr|lesson_parts|07\.3-plots|onPlot|on_plot|BeforeToolCall|BeforeToolCallFn|PartsVerdict|reply_parts_problems|CurveTable|curve_refusal|study_call_check|study_quiz_call)\b/i, say: "visual or demo (Study's plot tool and pair-holding hook are deleted)" },
	{ words: /\b(?:start_lesson|ask_deadline_date|talk_setup|talk_opening|talk_prompt|talk_call|TurnCause::Talk|SKIP_LINE|DATE_ASKED|agent_writes_plan|create_talk_chat|list_talk_chats|Place::Study)\b/i, say: "unified chat_setup, create_chat, plan_running_now or Place::SavedLesson (the separate Talk pipeline, start_lesson and ask_deadline_date are deleted)" },
	{ words: /\b(?:start_lesson_from_box|BoxAction::Submit|MiddleInline::File|inline_file_contents|InlineFileSpec|one_window(?:::|\/)inline_file|inline_file\.rs)\b/, say: "unified composer ask, check-card submit_answer, or right-column File tab (start_lesson_from_box, BoxAction::Submit, MiddleInline::File and inline_file.rs are deleted)" },
	{ words: /\b(?:Keep readable|Words contrast|Brightness strip|is_hex_color|DIALOG_SWATCH_SIDE)\b/, say: "the color part's Hue and Strength strips (the app holds a color's brightness; the practice window's switches and measurements are gone)" },
	{ words: /\bteacher's Activity\b|\bActivity (?:page|column|pane)\b|\bRunning in the background\b|\b(?:in|open|shut|close) Activity\b|\bActivity is (?:shut|open)\b/, say: "the teacher's sheet under its key (the Activity page is gone)" },
	{ words: /\bright-edge strip\b|\bstrip's peek\b|\bteacher (?:strip|peek)\b|\bhover strip\b|\bteacher_popover\b|\bteacher's pop-?up\b/i, say: "the teacher's key in the top bar, or its sheet (the right-edge strip, its peek and the teacher's pop-up are gone)" },
	{ words: /\bGraph costs\b|\bcost_summary\b|\bgraph_costs\b/, say: "nothing (Graph costs are gone)" },
	{ words: /\b(?:Place::CheatSheet|CheatSheet(?:Page|Model|Changed|Store|sState)|MadeKind::CheatSheet|MiddleInline::CheatSheet|Head::CheatSheet|ParsedSheet|MadeSheet|made_sheets|cheat_sheet_writer|sheet_reply|cheat_sheets_dir|space_sheet_key|sheet_canvas|talk_floor|AskedOn)\b|cheat-sheet-changed|\bstudy::cheat_sheet\b|\b06\.7-cheat-sheets\b|\bCheat Sheet Studio\b|\b(?:New|Make a) cheat sheet\b/, say: "a file the teacher made, listed under Made (the cheat sheet page, its writer and its records are deleted; an old sheet is now a file in its space)" },
	{ words: /\b(?:bar_key|small_key|icon_key)\b/, say: "size.key, keys::icon or keys::close (the smaller key sizes and the dialog's own icon key are deleted)" },
	{ words: /\bdefault button\b|\bDefaultButton\b/i, say: "the lit key, which the layout gate finds by its mark (the default-button role is deleted)" },
	{ words: /\bpressed_while_open\b/, say: "nothing (every key whose pop-up is open shows pressed)" },
];

/** The lines of `text` that name a removed thing, each as "<line number>: say <what>". */
function goneIn(text: string): string[] {
	return text.split("\n").flatMap((line, i) => GONE.filter((gone) => gone.words.test(line)).map((gone) => `${i + 1}: say ${gone.say}`));
}

describe("a removed thing", () => {
	it("is named in no tracked file", () => {
		const files = execFileSync("git", ["ls-files"], { cwd: root, encoding: "utf-8" })
			.split("\n")
			.filter((file) => TEXT.test(file) && !HISTORY.test(file) && file !== SELF && existsSync(path.join(root, file)));
		const found = files.flatMap((file) => goneIn(readFileSync(path.join(root, file), "utf-8")).map((line) => `${file}:${line}`));
		assert.deepEqual(found, []);
	});

	it("is found in made-up lines, and a line that names none is not", () => {
		const lines = [
			"// The teacher panel's chat keeps its box.",
			"const chats = panel.chats;",
			"Pop out puts it in the chat window.",
			"The pop-out key's id.",
			"async fn a_panel_chat_keeps_its_mark() {}",
			"The model key sits in the panel's writing row.",
			"Close does nothing in either window.",
			"// Mirrors src/frontend/lib/api.ts, which crates/server serves.",
			"gs-shell-rpc is in crates/shell-rpc.",
			"Run npm run layout first.",
			"/// What GET /api/chats returns, read from the store's /api/chats folder.",
			"Intel Macs load it at run time.",
			'const UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)";',
			"- os: macos-26-intel",
			'archive: "pdfium-mac-x64.tgz",',
			"// Check NO_PLOT_YET before sending.",
			"let no_plot_yet = true;",
			"const name = PLOT_TOOL;",
			"Use plot_expr to parse the curve.",
			"See agent::tools::lesson_parts.",
			"See docs/architecture/07.3-plots for details.",
			"Set onPlot on the quiz.",
			"Set on_plot on the quiz.",
			"Register a BeforeToolCall hook.",
			"Accept a BeforeToolCallFn callback.",
			"Match on PartsVerdict.",
			"Call reply_parts_problems on the reply.",
			"Return Nudge::CurveTable.",
			"Format with curve_refusal.",
			"Wire study_call_check into setup.",
			"Dispatch through study_quiz_call.",
			"Draw a figure with visual or mention a plot in prose.",
			"Call start_lesson with topic and space_id.",
			"Call ask_deadline_date before adding the deadline.",
			"Build the turn with talk_setup.",
			"Prepend talk_opening to a fresh session.",
			"Load talk_prompt for the workspace chat.",
			"Route desk steps through talk_call.",
			"Start the work with TurnCause::Talk.",
			"Send SKIP_LINE when the learner presses Skip.",
			"Check DATE_ASKED in the transcript.",
			"Only register plan_init when agent_writes_plan is true.",
			"Call create_talk_chat on first send.",
			"Read chats through list_talk_chats.",
			"Open Place::Study(id) for a plain chat.",
			"Create chats with create_chat, setup via chat_setup, track plan_running_now, and open Place::SavedLesson(id).",
			"Call start_lesson_from_box on the overview composer.",
			"Dispatch BoxAction::Submit from the foot writing row.",
			"Open MiddleInline::File in the middle sheet.",
			"Render inline_file_contents in the middle column.",
			"Build InlineFileSpec for Space landing.",
			"Import crate::kit::one_window::inline_file.",
			"See crates/app/src/kit/one_window/inline_file.rs.",
			"Use BoxAction::Send, open_right_file, and right_file.rs.",
			"Turn on Keep readable and watch the Words contrast line.",
			"Drag the Brightness strip.",
			"Check it with is_hex_color.",
			"Nothing is left under Running in the background in the teacher's Activity.",
			"Open the Activity page to watch it.",
			"The slip reaches the right-edge strip.",
			"The strip's peek offers Go to.",
			"See kit/teacher_popover.rs.",
			"Sum them with cost_summary for Graph costs.",
			"Drag the Hue strip, or read the lesson's problem strip.",
			"The teacher's sheet under its key lists what runs.",
			"Open Place::CheatSheet(id) from the deadline page.",
			"Midterm 2 cheat sheet.pdf opens like any file.",
			"Listen for cheat-sheet-changed.",
			"Open MiddleInline::CheatSheet beside the chat.",
			"Match Head::CheatSheet in the page's head.",
			"Read the reply into a ParsedSheet.",
			"Import gs_core::study::cheat_sheet::sheet_prompt.",
			"See docs/architecture/06.7-cheat-sheets.md.",
			"Press Make a cheat sheet on the deadline page.",
			"The originals are still in the cheat-sheets folder of your godspeed folder.",
			"Size it with size.bar_key or size.small_key.",
			"Build it with dialog::icon_key.",
			"Draw keys::bar_keycap beside the tile.",
			"Find it as the view's default button.",
			"Give it the DefaultButton role.",
			"Call .pressed_while_open() on the trigger.",
		];
		assert.deepEqual(goneIn(lines.join("\n")), [
			`1: say ${GONE[0]!.say}`,
			`3: say ${GONE[3]!.say}`,
			`5: say ${GONE[0]!.say}`,
			`6: say ${GONE[1]!.say}`,
			`7: say ${GONE[2]!.say}`,
			`8: say ${GONE[4]!.say}`,
			`10: say ${GONE[5]!.say}`,
			`11: say ${GONE[6]!.say}`,
			`12: say ${GONE[7]!.say}`,
			`14: say ${GONE[7]!.say}`,
			`15: say ${GONE[7]!.say}`,
			`16: say ${GONE[8]!.say}`,
			`17: say ${GONE[8]!.say}`,
			`18: say ${GONE[8]!.say}`,
			`19: say ${GONE[8]!.say}`,
			`20: say ${GONE[8]!.say}`,
			`21: say ${GONE[8]!.say}`,
			`22: say ${GONE[8]!.say}`,
			`23: say ${GONE[8]!.say}`,
			`24: say ${GONE[8]!.say}`,
			`25: say ${GONE[8]!.say}`,
			`26: say ${GONE[8]!.say}`,
			`27: say ${GONE[8]!.say}`,
			`28: say ${GONE[8]!.say}`,
			`29: say ${GONE[8]!.say}`,
			`30: say ${GONE[8]!.say}`,
			`31: say ${GONE[8]!.say}`,
			`33: say ${GONE[9]!.say}`,
			`34: say ${GONE[9]!.say}`,
			`35: say ${GONE[9]!.say}`,
			`36: say ${GONE[9]!.say}`,
			`37: say ${GONE[9]!.say}`,
			`38: say ${GONE[9]!.say}`,
			`39: say ${GONE[9]!.say}`,
			`40: say ${GONE[9]!.say}`,
			`41: say ${GONE[9]!.say}`,
			`42: say ${GONE[9]!.say}`,
			`43: say ${GONE[9]!.say}`,
			`44: say ${GONE[9]!.say}`,
			`45: say ${GONE[9]!.say}`,
			`47: say ${GONE[10]!.say}`,
			`48: say ${GONE[10]!.say}`,
			`49: say ${GONE[10]!.say}`,
			`50: say ${GONE[10]!.say}`,
			`51: say ${GONE[10]!.say}`,
			`52: say ${GONE[10]!.say}`,
			`53: say ${GONE[10]!.say}`,
			`55: say ${GONE[11]!.say}`,
			`56: say ${GONE[11]!.say}`,
			`57: say ${GONE[11]!.say}`,
			`58: say ${GONE[12]!.say}`,
			`59: say ${GONE[12]!.say}`,
			`60: say ${GONE[13]!.say}`,
			`61: say ${GONE[13]!.say}`,
			`62: say ${GONE[13]!.say}`,
			`63: say ${GONE[14]!.say}`,
			`66: say ${GONE[15]!.say}`,
			`68: say ${GONE[15]!.say}`,
			`69: say ${GONE[15]!.say}`,
			`70: say ${GONE[15]!.say}`,
			`71: say ${GONE[15]!.say}`,
			`72: say ${GONE[15]!.say}`,
			`73: say ${GONE[15]!.say}`,
			`74: say ${GONE[15]!.say}`,
			`76: say ${GONE[16]!.say}`,
			`77: say ${GONE[16]!.say}`,
			`79: say ${GONE[17]!.say}`,
			`80: say ${GONE[17]!.say}`,
			`81: say ${GONE[18]!.say}`,
		]);
	});
});
