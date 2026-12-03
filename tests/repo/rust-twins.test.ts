/**
 * Values the browser and the Rust server each hold a copy of. A change on one
 * side only fails here. Each Rust value is read from its source file as text.
 */
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { describe, it } from "node:test";
import { ATTACHMENT_ACCEPT, MAX_ATTACHMENTS } from "../../src/shared/core/attachments.ts";
import { MAX_LINKED_FILES, SIGNATURE_MAX, SPACE_ICONS, SUPPORTED_SPACE_FILE_EXTENSIONS } from "../../src/shared/core/contracts/space.ts";
import { KEY_SCOPES, KEYBOARD_ACTIONS } from "../../src/shared/core/keyboard.ts";
import { isQuestionTool } from "../../src/shared/core/pending.ts";
import { subscriptionLabel } from "../../src/shared/core/prices.ts";
import { RAMP_COLORS, rampColor, tally, topicStatus } from "../../src/shared/core/progress.ts";
import { DONT_KNOW } from "../../src/shared/core/question-grading.ts";
import { FACTORY_SETTINGS } from "../../src/shared/core/settings.ts";
import { TOOL_SWITCH_LABELS } from "../../src/shared/core/tool-switches.ts";
import { APP_ICONS, GRAPHITE } from "../../src/frontend/components/settings/appearance-model.ts";
import { FIGURE_COLORS } from "../../src/frontend/components/artifacts/figure-model.ts";
import { PIECE_WIDTHS } from "../../src/frontend/components/citations/page-piece-model.ts";
import { MAX_LESSON_FILES } from "../../src/frontend/components/files/files-pick-model.ts";
import { VAULT_WORDS } from "../../src/frontend/components/vault/vault-model.ts";
import { TITLE_CUT } from "../../src/frontend/components/lesson/wait-model.ts";
import { HELP_LINES } from "../../src/frontend/components/lesson/lesson-box-model.ts";
import { STATUS_LEGEND } from "../../src/frontend/components/overview/overview-model.ts";
import { CHANGE_PATH_LINE, PATH_LINE } from "../../src/frontend/components/teacher/starter-model.ts";
import { DATE_TOOL, LESSON_TOOL, SKIP_LINE } from "../../src/frontend/components/teacher/talk-model.ts";
import { LESSON_CHECKS } from "../../scripts/gpui-smoke.mjs";

const read = (path: string) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf-8");
const ts = (name: string) => read(`src/shared/core/${name}.ts`);
const rust = (path: string) => read(`crates/core/src/${path}.rs`);

/** What follows `= ` in `const NAME ... = <value>;`, in either language. */
function valueOf(source: string, name: string): string {
	const found = new RegExp(`const ${name}\\b[^=]*=([\\s\\S]*?);\\s*$`, "m").exec(source)?.[1];
	assert.ok(found !== undefined, `no const ${name} found`);
	return found.trim();
}
const quoted = (text: string) => [...text.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]!);
function strings(source: string, name: string): string[] {
	const found = quoted(valueOf(source, name));
	assert.ok(found.length > 0, `const ${name} holds no text`);
	return found;
}
const number = (source: string, name: string) => Number(valueOf(source, name).replaceAll("_", ""));

describe("question tools", () => {
	it("are the same names", () => {
		const names = strings(rust("messages/pending"), "QUESTION_TOOLS");
		assert.deepEqual(strings(ts("pending"), "QUESTION_TOOLS"), names);
		for (const name of names) assert.equal(isQuestionTool(name), true, name);
	});
});

describe("the figure tool", () => {
	it("is the same name", () => {
		assert.deepEqual(strings(ts("native-messages"), "VISUAL_TOOL"), strings(rust("session/tool_switches"), "VISUAL_TOOL"));
	});
});

describe("why a lesson's turn runs", () => {
	it("is the same causes in the same order", () => {
		assert.deepEqual(strings(ts("contracts/lesson-work"), "TURN_CAUSES"), strings(rust("session/turn_cause"), "TURN_CAUSES"));
	});
});

describe("the Stuck? keys' lines", () => {
	it("are the hint line and the simpler line, which the server reads as their own causes", () => {
		assert.deepEqual([HELP_LINES.hint], strings(rust("session/turn_cause"), "HINT_LINE"));
		assert.deepEqual([HELP_LINES.simpler], strings(rust("session/turn_cause"), "SIMPLER_LINE"));
	});

	it("include the I don't know line, which the server reads as a go-ahead", () => {
		assert.deepEqual([DONT_KNOW], strings(rust("session/turn_cause"), "DONT_KNOW"));
	});
});

describe("what a permission question is about", () => {
	it("is the same kinds in the same order", () => {
		assert.deepEqual(strings(ts("contracts/lesson-work"), "APPROVAL_KINDS"), strings(rust("session/approval_card"), "APPROVAL_KINDS"));
		assert.deepEqual(strings(ts("contracts/lesson-work"), "APPROVAL_SUBJECTS"), strings(rust("session/approval_card"), "APPROVAL_SUBJECTS"));
	});
});

describe("proposal weight tiers", () => {
	it("are the same names in order", () => {
		assert.deepEqual(strings(ts("contracts/proposals"), "WEIGHT_TIERS"), strings(rust("spaces/work_weight"), "WEIGHT_TIERS"));
	});
});

describe("a lesson title cut short", () => {
	it("ends with the mark the lesson page looks for", () => {
		assert.ok(rust("contracts/graph").includes(`format!("{}${TITLE_CUT}"`));
	});
});

describe("the teacher's question for a date", () => {
	it("is asked by a tool the Ask page has, which says what the Skip key sends", () => {
		const tools = JSON.parse(read("crates/services/src/talk/tools.json")) as { name: string; description: string }[];
		const said = `"${SKIP_LINE}"`;
		assert.ok(tools.some((tool) => tool.name === LESSON_TOOL), LESSON_TOOL);
		assert.ok(tools.find((tool) => tool.name === DATE_TOOL)?.description.includes(said), "tools.json");
		assert.ok(read("crates/services/src/talk/prompt.rs").includes(said), "prompt.rs");
	});
});

describe("who writes a note", () => {
	it("is the same two values", () => {
		assert.deepEqual([...VAULT_WORDS], strings(rust("records/settings"), "VAULT_WORDS"));
	});
});

describe("plan labels", () => {
	it("are the same prefixes and labels", () => {
		const pairs = strings(rust("session/prices"), "PLAN_LABELS");
		assert.deepEqual(strings(ts("prices"), "PLAN_LABELS"), pairs);
		for (let i = 0; i < pairs.length; i += 2) assert.equal(subscriptionLabel(`${pairs[i]}model`), pairs[i + 1]);
	});
});

describe("tool switches", () => {
	const source = rust("session/tool_switches");
	it("the toggleable tools are the same", () => {
		const names = strings(source, "TOGGLEABLE_TOOLS");
		assert.deepEqual(strings(ts("tool-switches"), "TOGGLEABLE_TOOLS"), names);
		assert.deepEqual(Object.keys(TOOL_SWITCH_LABELS), names);
	});
	it("the switch labels are the same", () => {
		const match = /fn switch_label[\s\S]*?\{\s*match tool \{([\s\S]*?)_ =>/.exec(source)?.[1] ?? "";
		const pairs = Object.fromEntries([...match.matchAll(/"(\w+)" => "([^"]+)"/g)].map((m) => [m[1]!, m[2]!]));
		assert.ok(Object.keys(pairs).length > 0);
		assert.deepEqual(TOOL_SWITCH_LABELS, pairs);
	});
});

describe("a figure's colors", () => {
	it("are the same names, in order", () => {
		assert.deepEqual([...FIGURE_COLORS], strings(read("crates/agent/src/tools/visual.rs"), "FIGURE_COLORS"));
	});
});

describe("space limits", () => {
	const source = rust("contracts/space");
	it("signature length and linked file count are the same", () => {
		assert.equal(SIGNATURE_MAX, number(source, "SIGNATURE_MAX"));
		assert.equal(MAX_LINKED_FILES, number(source, "MAX_LINKED_FILES"));
	});
	it("the subject icons are the same, in order", () => {
		const inRust = [...valueOf(source, "SPACE_ICONS").matchAll(/\("([\w-]+)", "([^"]+)"\)/g)].map((m) => [m[1], m[2]]);
		assert.ok(inRust.length > 0);
		assert.deepEqual(Object.entries(SPACE_ICONS), inRust);
	});
	it("the supported file extensions are the same, in order", () => {
		const inRust = ["TEXT", "CODE", "DOCUMENT", "TRANSCRIPT", "RECORDING"].flatMap((kind) => strings(source, `${kind}_EXTENSIONS`));
		assert.deepEqual([...SUPPORTED_SPACE_FILE_EXTENSIONS], inRust);
	});
});

describe("attachment limits", () => {
	const inRust = rust("messages/attachments");
	const inTs = ts("attachments");
	it("the count is the same", () => {
		assert.equal(MAX_ATTACHMENTS, number(inRust, "MAX_ATTACHMENTS"));
	});
	it("the size limits are the same", () => {
		for (const name of ["MAX_IMAGE_BYTES", "MAX_PDF_BYTES"]) assert.equal(valueOf(inTs, name), valueOf(inRust, name), name);
	});
	it("a PDF's note has the same lines", () => {
		for (const name of ["PDF_NOTE_HEAD", "PDF_NOTE_PATH", "PDF_NOTE_TAILS"]) assert.deepEqual(strings(inTs, name), strings(inRust, name), name);
	});
	it("the accepted types are the same", () => {
		for (const name of ["IMAGE_TYPES", "HEIC_TYPES", "PDF_TYPE"]) assert.deepEqual(strings(inTs, name), strings(inRust, name), name);
		assert.equal(ATTACHMENT_ACCEPT, [...strings(inRust, "IMAGE_TYPES"), ...strings(inRust, "PDF_TYPE")].join(","));
	});
	it("the refusals are the same words", () => {
		assert.deepEqual(strings(inTs, "HEIC_REFUSAL"), strings(inRust, "HEIC_REFUSAL"));
		const tooMany = valueOf(inTs, "TOO_MANY_REFUSAL").replaceAll("`", "").replace("${MAX_ATTACHMENTS}", String(MAX_ATTACHMENTS));
		assert.equal(tooMany, strings(inRust, "TOO_MANY_REFUSAL")[0]);
	});
});

describe("progress thresholds", () => {
	it("a hinted answer counts the same", () => {
		const weight = Number(/const HINTED_WEIGHT: f64 = ([\d.]+);/.exec(rust("study/answers"))?.[1]);
		assert.equal(tally([{ outcome: "hinted" }]).rate, weight);
	});
	it("the status cut-offs are the same", () => {
		const body = /fn topic_status[\s\S]*?\n\}/.exec(rust("study/progress"))?.[0] ?? "";
		const [strong, shaky] = [...body.matchAll(/r >= ([\d.]+)/g)].map((m) => Number(m[1]));
		assert.equal(strong, 0.85);
		assert.equal(shaky, 0.55);
		assert.equal(topicStatus(strong!), "strong");
		assert.equal(topicStatus(strong! - 0.001), "shaky");
		assert.equal(topicStatus(shaky!), "shaky");
		assert.equal(topicStatus(shaky! - 0.001), "weak");
		assert.equal(topicStatus(null), "untested");
	});
	it("the colour steps are the same", () => {
		const limits = /fn ramp_step[\s\S]*?\[([\d., ]+)\]\.iter/.exec(rust("study/progress"))?.[1]?.split(",").map(Number) ?? [];
		assert.equal(limits.length, RAMP_COLORS.length - 1);
		limits.forEach((limit, i) => {
			assert.equal(rampColor(limit - 0.001), RAMP_COLORS[i]);
			assert.equal(rampColor(limit), RAMP_COLORS[i + 1]);
		});
	});
});

describe("factory settings", () => {
	it("the defaults the browser reads are the ones the server sends", () => {
		const source = rust("records/settings");
		const teacherName = /DEFAULT_TEACHER_NAME: &str = "([^"]+)"/.exec(source)?.[1];
		const general = /"general": \{([^}]*)\}/.exec(source)?.[1] ?? "";
		const inRust = Object.fromEntries([...general.matchAll(/"(\w+)": (true|false|"[^"]*"|DEFAULT_TEACHER_NAME)/g)].map((m) => [m[1]!, m[2] === "DEFAULT_TEACHER_NAME" ? teacherName : JSON.parse(m[2]!)]));
		assert.deepEqual(FACTORY_SETTINGS.general, inRust);
		assert.equal(/"graph": \{ "enabled": (true|false)/.exec(source)?.[1], String(FACTORY_SETTINGS.graph.enabled));
		assert.match(source, /"background": null,\s*"fontFamily": null/);
		assert.deepEqual(FACTORY_SETTINGS.appearance, { background: null, fontFamily: null });
	});
});

/** The same words as each language writes them: `inRust` in the gpui app's file, `inTs` in today's. */
function bothWrite(rustPath: string, inRust: string, tsPath: string, inTs: string) {
	assert.ok(read(rustPath).includes(inRust), `${rustPath} no longer writes ${inRust}`);
	assert.ok(read(tsPath).includes(inTs), `${tsPath} no longer writes ${inTs}`);
}

describe("Home in the gpui app", () => {
	const home = "crates/app/src/derive/home.rs";
	const model = "src/frontend/components/home-page/home-page-model.ts";
	it("says how the last 7 days went in today's words", () => {
		const [studied, studiedModel] = ["crates/app/src/derive/studied.rs", "src/frontend/components/home-page/studied-model.ts"];
		bothWrite(studied, '"No studying in the last 7 days."', studiedModel, '"No studying in the last 7 days."');
		bothWrite(studied, '"You studied {studied} of the last 7 days and answered {total} {}.", if total == 1 { "question" } else { "questions" }', studiedModel, '`You studied ${');
		bothWrite(studied, '"You studied {studied}', studiedModel, ' of the last 7 days and answered ${plural(answers, "question")}.`');
	});
	it("says each space's line and its new files in today's words", () => {
		const [spaces, list] = ["crates/app/src/derive/spaces.rs", "src/frontend/components/home-page/space-list-model.ts"];
		for (const line of ['"Couldn\'t load its progress."', '"No study files yet."', '"since yesterday"']) bothWrite(spaces, line, list, line);
		bothWrite(spaces, 'format!("Next up: {next}")', list, "`Next up: ${");
		bothWrite(spaces, 'format!("since {}", weekday(first))', list, '`since ${first.toLocaleDateString("en-US", { weekday: "long" })}`');
		bothWrite(spaces, '"{} new {} {since}", fresh.len(), if fresh.len() == 1 { "file" } else { "files" }', list, ' new ${fresh.length === 1 ? "file" : "files"} ${since}`');
	});
	it("words a deadline's card, its keys and an empty week in today's words", () => {
		bothWrite(home, 'format!("was due {}"', model, "`was due ${");
		bothWrite(home, '0 => "today".to_owned(),\n\t\t1 => "tomorrow".to_owned(),', model, 'days === 0 ? "today" : days === 1 ? "tomorrow"');
		bothWrite(home, 'format!(" at {}", clock_label(time))', model, "` at ${clockLabel(d.time)}`");
		bothWrite(home, 'format!("due {day}{at}")', model, "`due ${day}${at}`");
		bothWrite(home, 'format!("the {} is {}{day}{at}", event_word(&deadline.kind), if days > 1 { "on " } else { "" })', model, '`the ${EVENT_WORD[d.kind] ?? "test"} is ${days > 1 ? "on " : ""}${day}${at}`');
		bothWrite(home, '"quiz" => "quiz",\n\t\t"interview" => "interview",\n\t\t_ => "test",', model, '{ quiz: "quiz", interview: "interview" }');
		bothWrite(home, 'format!("In the middle of {topic}.")', "src/frontend/components/overview/lesson-record-model.ts", "`in the middle of ${at.inTopic}`");
		bothWrite(home, '1 => Some("1 topic left today.".to_owned()),\n\t\tn => Some(format!("{n} topics left today.")),', model, '`${topics} ${topics === 1 ? "topic" : "topics"} left today.`');
		bothWrite(home, '"Nothing more is planned today."', "src/shared/core/continue-study.ts", '"Nothing more is planned today."');
		bothWrite(home, "{teacher} can add them from your files.", model, "${teacher} can add them from your files.");
		const overview = "src/frontend/components/overview/overview-model.ts";
		bothWrite(home, 'format!("{} of {} problems done", problems.done, problems.total)', overview, "`${p.done} of ${p.total} problems done`");
		bothWrite(home, 'format!("{}% ready", (ready * 100.).round())', overview, "`${percent(d.ready)}% ready`");
		const keys = arms(read(home), "MainKey");
		assert.equal(keys.length, 3);
		assert.deepEqual([...keys].sort(), quoted(/button: ([^;]*);/.exec(read(model))?.[1] ?? "").sort());
		bothWrite("crates/app/src/look/quiet/home.rs", '"Couldn\'t load your deadlines."', "src/frontend/components/home-page/deadlines-card.tsx", '"Couldn\'t load your deadlines."');
	});
});

describe("a space's line on Home", () => {
	it("names the topic statuses in the same words and order in the gpui app", () => {
		assert.deepEqual(strings(read("crates/app/src/derive/spaces.rs"), "STATUS_WORDS"), STATUS_LEGEND.map((status) => status.label));
	});
});

describe("a space's Progress in the gpui app", () => {
	const inApp = read("crates/app/src/derive/progress.rs");
	it("names the confidence levels in the same words", () => {
		assert.deepEqual(strings(inApp, "CONFIDENCE_WORDS"), strings(read("src/frontend/components/confidence-line.tsx"), "CONFIDENCE_WORDS"));
	});
	it("asks the teacher for a path, or to change it, in the same words", () => {
		assert.deepEqual(strings(inApp, "PATH_LINE"), [PATH_LINE]);
		assert.deepEqual(strings(inApp, "CHANGE_PATH_LINE"), [CHANGE_PATH_LINE]);
	});
	it("offers a new space's ways to start with the same lines", () => {
		assert.deepEqual(strings(inApp, "START_LINES"), [...read("src/frontend/components/overview/start-tiles.tsx").matchAll(/line: "([^"]+)"/g)].map((m) => m[1]));
	});
	it("says every topic is strong, and explains the confidence bars, in the same words", () => {
		assert.ok(read("src/frontend/components/overview/path-block.tsx").includes(strings(inApp, "ALL_STRONG")[0]!));
		const card = read("src/frontend/components/overview/confidence-card.tsx");
		for (const said of strings(read("crates/app/src/look/quiet/progress_side.rs"), "CONFIDENCE_EXPLAINED")) assert.ok(card.includes(said), said);
	});
	it("says where confidence runs ahead, how many were right and when the teacher's note was written in today's words", () => {
		const [progress, overview] = ["crates/app/src/derive/progress.rs", "src/frontend/components/overview/overview-model.ts"];
		bothWrite(progress, `format!("At {} you're right less often than you think."`, overview, "`At ${list} you're right less often than you think.`");
		for (const line of [`"after today's lesson"`, `"after yesterday's lesson"`]) bothWrite(progress, line, overview, line);
		bothWrite(progress, `format!("after {}'s lesson", weekday(at_ms))`, overview, '`after ${written.toLocaleDateString("en-US", { weekday: "long" })}\'s lesson`');
		bothWrite(progress, 'format!("after the {} lesson"', overview, "`after the ${");
		const shared = "src/shared/core/progress.ts";
		bothWrite(progress, 'format!(", {} solved with hints", tally.hinted)', shared, "`, ${t.hinted} solved with hints`");
		bothWrite(progress, 'format!("{} of {} right{hinted}", tally.right, tally.answered)', shared, "`${t.right} of ${t.answered} right${hintedWords(t)}`");
	});
	it("says a page that could not load, or has no facts or deadlines to show, in today's words", () => {
		const overview = "src/frontend/components/overview";
		bothWrite("crates/app/src/look/quiet/progress.rs", `"Couldn't load this space's progress."`, `${overview}/space-overview.tsx`, `"Couldn't load this space's progress."`);
		const side = "crates/app/src/look/quiet/progress_side.rs";
		bothWrite(side, '"No study files yet."', `${overview}/space-facts.tsx`, ">No study files yet.<");
		bothWrite(side, '"No facts yet. They show up once your agent reads the files."', `${overview}/space-facts.tsx`, ">No facts yet. They show up once your agent reads the files.<");
		bothWrite(side, '"Can you trust your confidence?"', `${overview}/confidence-card.tsx`, ">Can you trust your confidence?<");
		bothWrite("crates/app/src/look/quiet/progress_now.rs", '"Nothing is coming up."', `${overview}/overview-body.tsx`, '"Nothing is coming up."');
	});
});

describe("a lesson in the gpui app", () => {
	const words = read("crates/app/src/derive/lesson.rs");
	const box = read("crates/app/src/pages/lesson_state.rs");
	const said = (source: string, pattern: RegExp) => [...source.matchAll(pattern)].map((m) => m[1]!);
	it("says what the teacher does while the learner waits in today's sentences", () => {
		const wait = read("src/frontend/components/lesson/wait-model.ts");
		const doing = said(words, /TurnCause::\w+ => "([^"]+)"/g);
		assert.equal(doing.length, 8);
		for (const line of doing) {
			const tail = line.replace(/^is /, "");
			const cap = `${tail[0]!.toUpperCase()}${tail.slice(1)}`;
			assert.ok(wait.includes(`\${name} ${line}`) || wait.includes(`"${cap}"`), line);
		}
		assert.ok(words.includes('TurnCause::Message if has_steps => "is working on it."') && wait.includes('"Working on it."'));
	});
	it("gives a verdict, names the right choice and says what comes next in today's words", () => {
		const card = read("src/frontend/components/answered-card.tsx");
		const verdicts = said(words, /Verdict::\w+ => "([^"]+)"/g);
		assert.equal(verdicts.length, 3);
		for (const word of verdicts) assert.ok(card.includes(`"${word}"`), word);
		assert.ok(read("src/frontend/components/answered-card-model.ts").includes("`The answer was ${") && words.includes('format!("The answer was {}, {}.",'));
		const next = read("src/frontend/components/lesson/turn-next-model.ts");
		assert.ok(next.includes("`${stop.next} is next.`") && words.includes('format!("{next} is next.")'));
		for (const name of ["LAST_TOPIC", "DONE_FOR_TODAY"]) assert.ok(next.includes(`"${strings(words, name)[0]}"`), name);
		assert.ok(next.includes('"Start again"') && read("crates/app/src/pages/lesson_next.rs").includes('NextKey::StartAgain => "Start again".into()'));
	});
	it("words the go-ahead and why no problem can open yet the same way", () => {
		const helpers = read("src/frontend/components/lesson/chat-helpers.ts");
		for (const word of ['"Continue"', '"Next problem"']) assert.ok(helpers.includes(word) && words.includes(word), word);
		const planRow = read("src/frontend/components/lesson/plan-row-model.ts");
		assert.ok(planRow.includes("return `Start ${problemName(number)}`;") && words.includes('format!("Start {}", problem_name(number))'));
		assert.ok(planRow.includes("? `problem ${number}` : number") && words.includes('format!("problem {number}") } else { number.to_owned() }'));
		const chat = read("src/frontend/components/chat.tsx");
		const homework = read("crates/app/src/pages/lesson_homework.rs");
		for (const why of ['"The teacher is writing."', '"Answer the question first."']) assert.ok(chat.includes(why) && homework.includes(why), why);
	});
	it("offers the same lines to try asking and words its box the same way", () => {
		const model = read("src/frontend/components/lesson/lesson-box-model.ts");
		assert.deepEqual(strings(box, "TRY_ASKING"), said(model, /\{ line: "([^"]+)"/g));
		for (const name of ["SUBMIT", "SEND", "WRITTEN", "REASONING", "QUESTION"]) assert.ok(model.includes(`"${strings(box, name)[0]}"`), name);
		assert.ok(model.includes("`Tell ${s.teacher} what to focus on`") && box.includes('format!("Tell {teacher} what to focus on")'));
		assert.ok(model.includes("`Ask ${s.teacher}`") && box.includes('format!("Ask {teacher}")'));
	});
	it("says Activity has nothing yet, and a plugin did not load, in today's words", () => {
		bothWrite("crates/app/src/kit/activity.rs", 'format!("Nothing yet. What {teacher} reads and builds shows here.")', "src/frontend/components/teacher/teacher-activity.tsx", "Nothing yet. What {name} reads and builds shows here.");
		bothWrite("crates/app/src/look/quiet/lesson_head.rs", `format!("{} didn't load.", failed.name)`, "src/frontend/components/plugins/plugin-frame.tsx", "`${manifest.name} didn't load.`");
	});
});

describe("addresses in the gpui app", () => {
	it("are today's router's, in its order", () => {
		const router = read("src/frontend/routes/router.tsx");
		// `*` is what no other address matches, which the gpui app's gone page is.
		const paths = [...router.matchAll(/index: true|path: "([^"]+)"/g)].map((m) => (m[1] === undefined ? "/" : `/${m[1]}`)).filter((path) => path !== "/*");
		assert.deepEqual(strings(read("crates/app/src/route.rs"), "ROUTES"), paths);
	});
	it("say an address leads nowhere in today's words", () => {
		bothWrite("crates/app/src/pages/mod.rs", `"This page doesn't exist."`, "src/frontend/routes/not-found.tsx", "This page doesn&apos;t exist.");
		bothWrite("crates/app/src/kit/not_built.rs", '"Go to Home"', "src/frontend/routes/not-found.tsx", "Go to Home");
	});
});

describe("pop-ups and Search lessons in the gpui app", () => {
	it("word Delete space, Close space and Search lessons the same as today's app", () => {
		const dialog = "crates/app/src/kit/dialog.rs";
		const spaceDialog = "src/frontend/components/space-dialog.tsx";
		bothWrite(dialog, '"Cancel"', spaceDialog, "Cancel");
		bothWrite(dialog, '"Close space"', spaceDialog, "Close space");
		bothWrite(dialog, '"Delete space"', spaceDialog, "Delete space");
		bothWrite(
			dialog,
			'"This permanently removes the space, all its lessons, its copied files, and its knowledge graph. A linked folder on your computer is not touched. This cannot be undone."',
			spaceDialog,
			"This permanently removes the space, all its lessons, its copied files, and its knowledge graph. A linked folder on your computer is not touched. This cannot be undone.",
		);
		bothWrite("crates/app/src/frame/popups.rs", 'format!("Delete {name}?")', spaceDialog, "`Delete ${record.name}?`");
		const search = "crates/app/src/kit/search.rs";
		const searchTs = "src/frontend/components/search-lessons.tsx";
		for (const line of ['"Search lessons"', '"Search every lesson"', '"No lessons match."', '"No lessons yet."', '"Couldn\'t load your lessons."']) {
			bothWrite(search, line, searchTs, line);
		}
	});
});

describe("keys in the gpui app", () => {
	const list = read("crates/app/src/kit/keymap.rs");
	// The rows of the Rust list. A row that fires or is only listed has a scope; a row of the Mac's Go menu is always global.
	const rows = [...list.matchAll(/^\t(fires|listed|mac_menu)\("([^"]+)", "([^"]+)", (?:Scope::(\w+), )?"([^"]+)"/gm)].map((m) => ({ kind: m[1]!, id: m[2]!, label: m[3]!, scope: (m[4] ?? "Global").toLowerCase(), key: m[5]! }));
	it("are today's list in its order, the display-only ones too", () => {
		const today = rows.filter((row) => row.kind !== "mac_menu").map((row) => ({ id: row.id, label: row.label, scope: row.scope, binding: row.key, displayOnly: row.kind === "listed" }));
		assert.deepEqual(today, KEYBOARD_ACTIONS.map((action) => ({ id: action.id, label: action.label, scope: action.scope, binding: action.binding, displayOnly: action.displayOnly === true })));
	});
	it("go Back and Forward with the keys of today's Mac Go menu", () => {
		const menu = read("crates/shell/src/menu.rs");
		const mac = rows.filter((row) => row.kind === "mac_menu");
		assert.deepEqual(mac.map((row) => row.id), ["back", "forward"]);
		for (const row of mac) assert.ok(menu.includes(`item("page:${row.id}", "${row.label}", Some("${row.key.replace("mod+", "CmdOrCtrl+")}"))`), row.id);
	});
	it("group them under today's heads, in today's order", () => {
		assert.deepEqual([...list.matchAll(/Scope::\w+ => "([^"]+)"/g)].map((m) => m[1]), KEY_SCOPES.map((scope) => scope.label));
	});
});

describe("plugin and demo pages in the gpui app", () => {
	const [talk, frame] = ["crates/app/src/browser/plugin_talk.rs", "src/frontend/components/plugins/plugin-frame-model.ts"];
	it("speak the same MCP Apps version to a plugin and refuse it in the same words", () => {
		assert.deepEqual(strings(read(talk), "PROTOCOL_VERSION"), strings(read(frame), "PROTOCOL_VERSION"));
		bothWrite(talk, '"Send ui/initialize first."', frame, '"Send ui/initialize first."');
		bothWrite(talk, 'format!("godspeed has no tool {}', frame, "`godspeed has no tool ${name}");
		bothWrite(talk, `format!("godspeed doesn't handle {method}.")`, frame, "`godspeed doesn't handle ${method}.`");
	});
	it("give a demo the lesson card's bridge, unchanged", () => {
		const inRust = /const BRIDGE: &str = r#"([\s\S]*?)"#;/.exec(read("crates/app/src/browser/demo.rs"))?.[1];
		const inTs = /const DEMO_BRIDGE_SCRIPT = `([\s\S]*?)`;/.exec(read("src/frontend/components/artifacts/demo-card.tsx"))?.[1];
		assert.ok(inRust?.startsWith("<script>"), "no bridge found in demo.rs");
		assert.equal(inRust, inTs);
	});
});

describe("app icons", () => {
	it("have the same names in Settings, on the server, in the Mac shell and as picture files", () => {
		const offered = APP_ICONS.flatMap(({ icon }) => (icon === null ? [] : [icon]));
		assert.deepEqual(strings(rust("records/settings"), "APP_ICONS"), offered);
		const shell = read("crates/shell/src/mac/app_icon.rs");
		assert.deepEqual([...shell.matchAll(/icons\/choices\/(\w+)\.png/g)].map((m) => m[1]), offered);
		assert.deepEqual([...shell.matchAll(/\("(\w+)", include_bytes/g)].map((m) => m[1]), offered);
		for (const picture of ["graphite", ...offered]) assert.ok(read(`public/app-icons/${picture}.svg`).startsWith("<svg"), picture);
	});
});

describe("Graphite", () => {
	it("is one color for the page and for the window before the page paints", () => {
		const window = /^const GRAPHITE: Color = Color\(((?:0x[0-9a-f]{2}, ){3})0xff\);$/m.exec(read("crates/shell/src/window.rs"))?.[1];
		assert.ok(window, "no const GRAPHITE in the shell's window.rs");
		assert.equal(`#${window.replaceAll(/0x|, /g, "")}`, GRAPHITE);
	});
});

describe("files the page ships", () => {
	it("each have a type the server sends them as", () => {
		const types = read("crates/server/src/http/ui.rs");
		const files = readdirSync(new URL("../../public", import.meta.url), { recursive: true, encoding: "utf-8" });
		for (const file of files.filter((name) => name.includes("."))) assert.ok(types.includes(`"${file.slice(file.lastIndexOf("."))}" =>`), file);
	});
});

describe("files one lesson works from", () => {
	it("are as many on the Files page as the server takes", () => {
		assert.equal(MAX_LESSON_FILES, number(read("crates/services/src/turns/files_lesson.rs"), "MAX_LESSON_FILES"));
	});
});

describe("page picture widths", () => {
	it("are the same steps", () => {
		const inRust = read("crates/services/src/app/reading_pages.rs");
		assert.deepEqual([...PIECE_WIDTHS], [...valueOf(inRust, "PIECE_WIDTHS").matchAll(/\d+/g)].map((m) => Number(m[0])));
	});
});

describe("the Claude helper's tool server", () => {
	it("is the name godspeed's tools are told apart by", () => {
		const helper = read("crates/runtime/src/claude/claude-helper.mjs");
		const protocol = read("crates/runtime/src/claude/protocol.rs");
		assert.deepEqual(strings(helper, "TOOL_SERVER"), strings(protocol, "TOOL_SERVER"));
	});
});

describe("the layout check's stand-in teacher", () => {
	it("tells an Ask page chat by words the chat's prompt holds", () => {
		const [key] = strings(read("scripts/layout-helper.mjs"), "TALK_KEY");
		assert.ok(read("crates/services/src/talk/prompt.rs").includes(key!), `the prompt no longer says "${key}"`);
	});
});

/** The text each `Type::Variant => "text"` arm gives, in order: a variant may hold data, and the
 *  text may lead a tuple (`=> ("text", …)`). */
const arms = (source: string, type: string) => [...source.matchAll(new RegExp(`${type}::\\w+(?:\\([^)]*\\))? => \\(?"([^"]+)"`, "g"))].map((m) => m[1]!);

describe("the agent's setup", () => {
	const contract = ts("contracts/agent-health");
	const health = read("crates/runtime/src/health.rs");
	it("names the same checks, in the card's order", () => {
		assert.deepEqual(strings(contract, "AGENT_CHECKS"), arms(health, "Check"));
	});
	it("names the same problems", () => {
		assert.deepEqual(strings(contract, "AGENT_PROBLEMS"), arms(health, "Problem"));
	});
	it("names the same states of a check", () => {
		assert.deepEqual(strings(contract, "CHECK_STATES"), arms(read("crates/services/src/app/agent_health.rs"), "Outcome"));
	});
	it("names the same states of an update", () => {
		assert.deepEqual(strings(contract, "UPDATE_STATES"), arms(read("crates/services/src/app/agent_update.rs"), "Stage"));
	});
});

describe("text size in the gpui app", () => {
	it("uses today's zoom ladder", () => {
		const nums = (text: string) => [...text.matchAll(/\d+(?:\.\d+)?/g)].map((m) => Number(m[0]));
		const browser = nums(valueOf(read("src/frontend/components/settings/text-size-model.ts"), "LADDER"));
		const shell = nums(valueOf(read("crates/shell/src/zoom.rs"), "LADDER"));
		const gpui = nums(valueOf(read("crates/app/src/view_state.rs"), "TEXT_SIZES"));
		assert.deepEqual(gpui, browser);
		assert.deepEqual(gpui, shell);
	});
});

describe("teacher done sound in the gpui app", () => {
	it("collapses nearby replies over today's gap", () => {
		const browser = number(read("src/frontend/components/teacher/done-sound-model.ts"), "DONE_GAP_MS");
		const gpui = number(read("crates/app/src/sound/done.rs"), "DONE_GAP_MS");
		assert.equal(gpui, browser);
	});
});

describe("the packaged gpui app's smoke test", () => {
	it("names the self-test's lesson checks as the app does", () => {
		const selfTest = read("crates/app/src/self_test/mod.rs");
		assert.deepEqual(LESSON_CHECKS, [...strings(selfTest, "LESSON"), ...strings(selfTest, "LESSON_UI")]);
	});
});
