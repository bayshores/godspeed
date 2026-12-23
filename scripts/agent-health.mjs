// Read-only health report over saved godspeed chats and jobs.
// Run with `npm run agent:health` (reads LH_DATA_DIR or the OS app data folder; never writes).
import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const LEARNER_ANSWER_KINDS = new Set(["quiz", "explain", "code", "ask"]);
const TIMEOUT_PATTERN = /\btimed out\b/i;
const WALK_TIMEOUT_PATTERN = /\bsearch timed out after \d+s\b/i;

/**
 * Resolves the godspeed data directory from `LH_DATA_DIR` or the default OS location.
 * @param {Record<string, string | undefined>} [env]
 * @param {string} [platform]
 * @param {string} [homeDir]
 */
export function resolveDataDir(env = process.env, platform = process.platform, homeDir = homedir()) {
	const fromEnv = env.LH_DATA_DIR?.trim();
	if (fromEnv) return fromEnv;
	if (platform === "win32") {
		const appData = env.APPDATA?.trim() || path.join(homeDir, "AppData", "Roaming");
		return path.join(appData, "godspeed", "data");
	}
	if (platform === "linux") {
		const xdg = env.XDG_CONFIG_HOME;
		return path.join(xdg && path.isAbsolute(xdg) ? xdg : path.join(homeDir, ".config"), "godspeed", "data");
	}
	return path.join(homeDir, "Library", "Application Support", "godspeed", "data");
}

/** @param {unknown} value */
function finiteNumber(value) {
	return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** @param {unknown} content */
function extractText(content) {
	if (typeof content === "string") return content;
	if (!Array.isArray(content)) return "";
	return content
		.filter((block) => block && typeof block === "object" && block.type === "text" && typeof block.text === "string")
		.map((block) => block.text)
		.join("\n");
}

/** @param {Record<string, unknown>} message */
function isLearnerAnswer(message) {
	if (message.role !== "toolResult" || message.isError === true) return false;
	const details = message.details;
	return Boolean(details && typeof details === "object" && LEARNER_ANSWER_KINDS.has(String(/** @type {Record<string, unknown>} */ (details).kind ?? "")));
}

/** @param {Record<string, unknown>} message */
function isTurnBoundary(message) {
	if (message.role === "user" || message.role === "custom") return true;
	return isLearnerAnswer(message);
}

/**
 * Collects usage step records from a chat's `turns` list, falling back to assistant messages when
 * `turns` is absent.
 * @param {Record<string, unknown>} chat
 */
function usageStepsOf(chat) {
	/** @type {{ input: number; output: number; cacheRead: number; cacheWrite: number }[]} */
	const steps = [];
	const turns = Array.isArray(chat.turns) ? chat.turns : [];
	for (const turn of turns) {
		if (!turn || typeof turn !== "object" || !Array.isArray(turn.steps)) continue;
		for (const step of turn.steps) {
			if (!step || typeof step !== "object") continue;
			const input = finiteNumber(step.inputTokens) ?? 0;
			const output = finiteNumber(step.outputTokens) ?? 0;
			const cacheRead = finiteNumber(step.cacheReadTokens) ?? 0;
			const cacheWrite = Math.max(0, finiteNumber(step.cacheWriteTokens) ?? 0);
			steps.push({ input, output, cacheRead, cacheWrite });
		}
	}
	if (steps.length > 0) return steps;
	const messages = Array.isArray(chat.messages) ? chat.messages : [];
	for (const message of messages) {
		if (!message || typeof message !== "object" || message.role !== "assistant") continue;
		const usage = message.usage;
		if (!usage || typeof usage !== "object") continue;
		const u = /** @type {Record<string, unknown>} */ (usage);
		const input = finiteNumber(u.input) ?? 0;
		const output = finiteNumber(u.output) ?? 0;
		const cacheRead = finiteNumber(u.cacheRead) ?? 0;
		const cacheWrite = Math.max(0, finiteNumber(u.cacheWrite) ?? 0);
		steps.push({ input, output, cacheRead, cacheWrite });
	}
	return steps;
}

/** Lists JSON files in `dir`, returning empty when missing, unreadable, or not a directory. */
function listJsonFiles(dir) {
	if (!existsSync(dir)) return [];
	try {
		return readdirSync(dir).filter((name) => name.endsWith(".json")).sort();
	} catch {
		return [];
	}
}

/** @param {number[]} values */
function median(values) {
	if (values.length === 0) return 0;
	const sorted = [...values].sort((a, b) => a - b);
	const mid = Math.floor(sorted.length / 2);
	return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

/**
 * Reads saved chats and jobs under `dataDir` without modifying any files and summarizes tool
 * failures, timeouts, pre-word tool calls, and cache writes vs reads.
 * @param {string} dataDir
 */
export function analyzeDataDir(dataDir) {
	/** @type {Record<string, { calls: number; errors: number; timeouts: number }>} */
	const tools = {};
	/** @type {Record<string, number>} */
	const preWordTools = {};
	/** @type {number[]} */
	const callsBeforeWordsPerTurn = [];
	/** @type {string[]} */
	const corruptChats = [];
	/** @type {string[]} */
	const corruptJobs = [];

	let chatCount = 0;
	let totalSteps = 0;
	let inputTokens = 0;
	let outputTokens = 0;
	let cacheReadTokens = 0;
	let recordedCacheWriteSteps = 0;
	let unknownCacheWriteSteps = 0;
	let recordedCacheWriteTokens = 0;
	let cacheReadOnWriteTrackedSteps = 0;

	const chatsDir = path.join(dataDir, "chats");
	for (const file of listJsonFiles(chatsDir)) {
		let parsed;
		try {
			parsed = JSON.parse(readFileSync(path.join(chatsDir, file), "utf8"));
		} catch {
			corruptChats.push(file);
			continue;
		}
		if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
			corruptChats.push(file);
			continue;
		}
		chatCount += 1;
		const messages = Array.isArray(parsed.messages) ? parsed.messages : [];

		let inTeacherTurn = false;
		let sawWords = false;
		let callsBeforeWords = 0;
		const finishTeacherTurn = () => {
			if (!inTeacherTurn) return;
			callsBeforeWordsPerTurn.push(callsBeforeWords);
			inTeacherTurn = false;
			sawWords = false;
			callsBeforeWords = 0;
		};

		for (const raw of messages) {
			if (!raw || typeof raw !== "object") continue;
			const message = /** @type {Record<string, unknown>} */ (raw);
			if (isTurnBoundary(message)) {
				finishTeacherTurn();
				continue;
			}
			if (message.role === "assistant") {
				inTeacherTurn = true;
				const blocks = Array.isArray(message.content) ? message.content : [];
				for (const block of blocks) {
					if (!block || typeof block !== "object") continue;
					const b = /** @type {Record<string, unknown>} */ (block);
					if (b.type === "text" && typeof b.text === "string" && b.text.trim().length > 0) {
						sawWords = true;
					} else if (b.type === "toolCall" && !sawWords) {
						callsBeforeWords += 1;
						const name = typeof b.name === "string" && b.name ? b.name : "(unknown)";
						preWordTools[name] = (preWordTools[name] ?? 0) + 1;
					}
				}
				continue;
			}
			if (message.role === "toolResult") {
				const name = typeof message.toolName === "string" && message.toolName ? message.toolName : "(unknown)";
				const entry = (tools[name] ??= { calls: 0, errors: 0, timeouts: 0 });
				entry.calls += 1;
				const text = extractText(message.content);
				// Count timeouts on error results or find/grep walk timeouts, never normal document text.
				if ((message.isError === true && TIMEOUT_PATTERN.test(text)) || WALK_TIMEOUT_PATTERN.test(text)) {
					entry.timeouts += 1;
				}
				if (message.isError === true) entry.errors += 1;
			}
		}
		finishTeacherTurn();

		// Classify cache-write tracking per chat so genuine 0-write cache-hit steps in newer chats
		// stay in the ratio, while older chats with all-zero writes remain unknown.
		const chatSteps = usageStepsOf(parsed);
		const writeTracked = chatSteps.some((step) => step.cacheWrite > 0);
		for (const step of chatSteps) {
			totalSteps += 1;
			inputTokens += step.input;
			outputTokens += step.output;
			cacheReadTokens += step.cacheRead;
			if (writeTracked) {
				recordedCacheWriteSteps += 1;
				recordedCacheWriteTokens += step.cacheWrite;
				cacheReadOnWriteTrackedSteps += step.cacheRead;
			} else {
				unknownCacheWriteSteps += 1;
			}
		}
	}

	let jobCount = 0;
	let failedJobs = 0;
	/** @type {number[]} */
	const deliveryLagSeconds = [];
	const jobsDir = path.join(dataDir, "jobs");
	for (const file of listJsonFiles(jobsDir)) {
		let parsed;
		try {
			parsed = JSON.parse(readFileSync(path.join(jobsDir, file), "utf8"));
		} catch {
			corruptJobs.push(file);
			continue;
		}
		if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
			corruptJobs.push(file);
			continue;
		}
		jobCount += 1;
		if (parsed.status === "error") failedJobs += 1;
		const finishedMs = typeof parsed.finishedAt === "string" ? Date.parse(parsed.finishedAt) : Number.NaN;
		const deliveredMs = typeof parsed.deliveredAt === "string" ? Date.parse(parsed.deliveredAt) : Number.NaN;
		if (Number.isFinite(finishedMs) && Number.isFinite(deliveredMs) && deliveredMs >= finishedMs) {
			deliveryLagSeconds.push((deliveredMs - finishedMs) / 1000);
		}
	}

	const totalTurns = callsBeforeWordsPerTurn.length;
	const turnsWithToolsBeforeWords = callsBeforeWordsPerTurn.filter((count) => count > 0).length;
	const totalCallsBeforeWords = callsBeforeWordsPerTurn.reduce((sum, count) => sum + count, 0);
	const maxCallsBeforeWords = callsBeforeWordsPerTurn.reduce((max, count) => Math.max(max, count), 0);

	return {
		dataDir,
		chatCount,
		corruptChats,
		jobCount,
		failedJobs,
		corruptJobs,
		deliveryLagSeconds,
		tools,
		turns: {
			total: totalTurns,
			withToolsBeforeWords: turnsWithToolsBeforeWords,
			totalCallsBeforeWords,
			medianCallsBeforeWords: median(callsBeforeWordsPerTurn),
			maxCallsBeforeWords,
			topToolsBeforeWords: Object.entries(preWordTools).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])),
		},
		cache: {
			totalSteps,
			inputTokens,
			outputTokens,
			cacheReadTokens,
			recordedCacheWriteSteps,
			unknownCacheWriteSteps,
			cacheWriteTokens: recordedCacheWriteSteps > 0 ? recordedCacheWriteTokens : null,
			cacheReadOnWriteTrackedSteps,
		},
	};
}

/** @param {number} value */
function num(value) {
	return Math.round(value).toLocaleString("en-US");
}

/**
 * Formats a count with singular or plural noun.
 * @param {number} count
 * @param {string} singular
 * @param {string} [pluralForm]
 */
function plural(count, singular, pluralForm = `${singular}s`) {
	return `${num(count)} ${count === 1 ? singular : pluralForm}`;
}

/**
 * Formats an analyzed report as plain, readable text for the terminal.
 * @param {ReturnType<typeof analyzeDataDir>} report
 */
export function formatHealthReport(report) {
	const lines = [
		`Agent health report (${report.dataDir})`,
		`Saved chats read: ${num(report.chatCount)}${report.corruptChats.length > 0 ? ` (${plural(report.corruptChats.length, "unreadable file")} skipped)` : ""}`,
	];

	if (report.chatCount === 0 && report.jobCount === 0) {
		lines.push("No saved chats or jobs were found in this data folder.");
		return lines.join("\n");
	}

	lines.push("");
	lines.push("Tool errors and timeouts by tool:");
	const failingTools = Object.entries(report.tools)
		.filter(([, stats]) => stats.errors > 0 || stats.timeouts > 0)
		.sort((a, b) => b[1].timeouts + b[1].errors - (a[1].timeouts + a[1].errors) || a[0].localeCompare(b[0]));
	if (failingTools.length === 0) {
		lines.push("  None recorded across the saved chats.");
	} else {
		for (const [name, stats] of failingTools) {
			lines.push(`  ${name}: ${plural(stats.errors, "error")}, ${plural(stats.timeouts, "timeout")} (${plural(stats.calls, "total call")})`);
		}
	}

	lines.push("");
	lines.push("Tool calls before first words:");
	if (report.turns.total === 0) {
		lines.push("  No teacher turns were recorded.");
	} else {
		const share = Math.round((report.turns.withToolsBeforeWords / report.turns.total) * 100);
		lines.push(`  ${num(report.turns.withToolsBeforeWords)} of ${plural(report.turns.total, "turn")} (${share}%) called a tool before writing any words.`);
		lines.push(`  Total pre-word calls: ${num(report.turns.totalCallsBeforeWords)} (median ${report.turns.medianCallsBeforeWords}, max ${num(report.turns.maxCallsBeforeWords)} per turn).`);
		if (report.turns.topToolsBeforeWords.length > 0) {
			const top = report.turns.topToolsBeforeWords
				.slice(0, 6)
				.map(([name, count]) => `${name} (${num(count)})`)
				.join(", ");
			lines.push(`  Most common before first words: ${top}.`);
		}
	}

	lines.push("");
	lines.push("Cache writes vs reads:");
	if (report.cache.totalSteps === 0) {
		lines.push("  No model usage steps were recorded.");
	} else if (report.cache.cacheWriteTokens === null) {
		lines.push(`  Cache reads: ${num(report.cache.cacheReadTokens)} tokens across ${plural(report.cache.totalSteps, "model call")}.`);
		lines.push(`  Cache writes: unknown (${plural(report.cache.unknownCacheWriteSteps, "call")} recorded cacheWrite as 0 or missing, which older records wrote when cache writes were not tracked separately).`);
	} else {
		lines.push(`  Cache reads: ${num(report.cache.cacheReadTokens)} tokens across ${plural(report.cache.totalSteps, "model call")}.`);
		lines.push(`  Cache writes: ${num(report.cache.cacheWriteTokens)} tokens across ${plural(report.cache.recordedCacheWriteSteps, "call")} in write-tracked chats.`);
		if (report.cache.cacheReadOnWriteTrackedSteps > 0) {
			const ratio = (report.cache.cacheWriteTokens / report.cache.cacheReadOnWriteTrackedSteps).toFixed(2);
			lines.push(`  Write-to-read ratio in write-tracked chats: ${ratio}x (${num(report.cache.cacheWriteTokens)} written vs ${num(report.cache.cacheReadOnWriteTrackedSteps)} read).`);
		} else {
			lines.push("  Write-to-read ratio in write-tracked chats: no cache reads in those chats yet.");
		}
		if (report.cache.unknownCacheWriteSteps > 0) {
			lines.push(`  Unknown cache writes: ${plural(report.cache.unknownCacheWriteSteps, "call")} from older chats recorded cacheWrite as 0 or missing and were excluded from the write total.`);
		}
	}

	if (report.jobCount > 0 || report.corruptJobs.length > 0) {
		lines.push("");
		lines.push(`Background jobs: ${num(report.jobCount)} total, ${num(report.failedJobs)} failed${report.corruptJobs.length > 0 ? `, ${num(report.corruptJobs.length)} unreadable skipped` : ""}.`);
		if (report.deliveryLagSeconds.length > 0) {
			const maxLag = report.deliveryLagSeconds.reduce((max, value) => Math.max(max, value), 0);
			lines.push(`  Job delivery lag: median ${median(report.deliveryLagSeconds).toFixed(1)}s, max ${maxLag.toFixed(1)}s across ${plural(report.deliveryLagSeconds.length, "timestamped job")}.`);
		}
	}

	return lines.join("\n");
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
	const dataDir = resolveDataDir();
	console.log(formatHealthReport(analyzeDataDir(dataDir)));
}
