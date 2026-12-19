/**
 * Page entities in `crates/app/src/pages/` must defer any `Frame` navigation call (`frame.go`,
 * `complete_onboarding`, `study_topic`, `start_*_lesson`, and other `Frame` methods that invoke
 * `Frame::go` or `Frame::leave_previous`) inside `cx.defer(...)`. Calling them synchronously while
 * a page entity is borrowed (including inside `bridge::read` / `bridge::run` callbacks) panics with
 * a re-entrant entity borrow when `Frame::leave_previous` or `Frame::arrive` updates the same page.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens, type RustToken } from "./rust-source.ts";

const PAGES_DIR = "crates/app/src/pages/";

const FRAME_NAV_METHODS = new Set([
	"go",
	"open_at",
	"open_when_space_ready",
	"back",
	"forward",
	"complete_onboarding",
	"study_topic",
	"study_topic_with",
	"study_in",
	"go_start",
	"open_space",
	"open_space_after_removing",
	"open_lesson_at",
	"finish_closed_space",
	"finish_deleted_space",
	"reopen_and_open_space",
	"open_settings_and_check_updates",
	"open_due_soon_space",
	"go_space_page",
	"go_study",
	"follow_go",
	"follow_back",
	"close_space_from_gap",
]);

function isFrameNavMethod(name: string): boolean {
	return FRAME_NAV_METHODS.has(name) || /^start_[a-z0-9_]+_lesson$/.test(name);
}

/** Index of the `)` closing the `(` at `openParen`, or -1 if unmatched. */
function closeParenAt(tokens: RustToken[], openParen: number): number {
	let depth = 0;
	for (let i = openParen; i < tokens.length; i++) {
		const text = tokens[i]!.text;
		if (text === "(") depth++;
		else if (text === ")" && --depth === 0) return i;
	}
	return -1;
}

/** First parameter identifier of a closure `|param, ...|` inside `[from, to]`, if any. */
function closureFirstParam(tokens: RustToken[], from: number, to: number): string | undefined {
	for (let i = from; i + 1 < to; i++) {
		if (tokens[i]!.text !== "|") continue;
		const next = tokens[i + 1]!.text;
		if (next === "mut" && i + 2 < to) return tokens[i + 2]!.text;
		return next;
	}
	return undefined;
}

/**
 * Un-deferred `Frame` navigation calls inside `.update(...)` in `source`, each reported as
 * `line <n>: <method>`.
 */
function findUndeferredFrameNav(source: string, code?: string): string[] {
	const production = code ?? readAppCode(source).code;
	const tokens = rustTokens(production);
	const deferSpans: [number, number][] = [];
	for (let i = 0; i + 2 < tokens.length; i++) {
		if (tokens[i]!.text === "." && tokens[i + 1]!.text === "defer" && tokens[i + 2]!.text === "(") {
			const close = closeParenAt(tokens, i + 2);
			if (close > i + 2) deferSpans.push([i + 2, close]);
		}
	}

	const hits: string[] = [];
	for (let i = 0; i + 2 < tokens.length; i++) {
		if (tokens[i]!.text !== "." || tokens[i + 1]!.text !== "update" || tokens[i + 2]!.text !== "(") continue;
		const close = closeParenAt(tokens, i + 2);
		if (close <= i + 2) continue;

		const isDeferred = deferSpans.some(([from, to]) => from < i && close < to);
		if (isDeferred) continue;

		const receiverIsFrame = tokens[i - 1]?.text === "frame";
		const paramIsFrame = closureFirstParam(tokens, i + 3, close) === "frame";
		for (let j = i + 3; j < close; j++) {
			const cur = tokens[j]!.text;
			const next = tokens[j + 1]?.text ?? "";
			const after = tokens[j + 2]?.text ?? "";
			const fourth = tokens[j + 3]?.text ?? "";
			if (cur === "Frame" && next === ":" && after === ":" && j + 3 < close && isFrameNavMethod(fourth)) {
				const line = production.slice(0, tokens[j]!.at).split("\n").length;
				hits.push(`line ${line}: Frame::${fourth}`);
				continue;
			}
			if ((receiverIsFrame || paramIsFrame) && cur === "." && j + 2 <= close && isFrameNavMethod(next) && after === "(") {
				const line = production.slice(0, tokens[j + 1]!.at).split("\n").length;
				hits.push(`line ${line}: .${next}(`);
			}
		}
	}
	return hits;
}

describe("page frame navigation re-entrancy", () => {
	it("catches un-deferred navigation calls and allows cx.defer-wrapped ones", () => {
		const sample = [
			"fn bad_direct(&mut self, cx: &mut Context<Self>) {",
			"    let _ = self.frame.update(cx, |frame, cx| frame.go(Place::Home, cx));",
			"    let _ = page.frame.update(cx, |frame, cx| frame.complete_onboarding(None, cx));",
			"    frame.update(cx, |frame, cx| frame.study_topic(None, topic, cx));",
			"    frame.update(cx, |frame, cx| frame.start_mock_review_lesson(s, m, q, cx));",
			"    frame.update(cx, Frame::back);",
			"}",
			"fn good_deferred(&mut self, cx: &mut Context<Self>) {",
			"    cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(Place::Home, cx)));",
			"    cx.defer(move |cx| {",
			"        frame.update(cx, |frame, cx| frame.start_files_lesson(s, ids, None, cx));",
			"    });",
			"    // let _ = self.frame.update(cx, |frame, cx| frame.go(Place::Home, cx));",
			"    let _ = self.frame.update(cx, |frame, _| frame.play_done());",
			"}",
			"#[cfg(test)]",
			"fn test_only() {",
			"    frame.update(cx, |frame, cx| frame.go(Place::Home, cx));",
			"}",
		].join("\n");

		assert.deepEqual(findUndeferredFrameNav(sample), [
			"line 2: .go(",
			"line 3: .complete_onboarding(",
			"line 4: .study_topic(",
			"line 5: .start_mock_review_lesson(",
			"line 6: Frame::back",
		]);
	});

	it("defers every Frame navigation call inside crates/app/src/pages", () => {
		const violations: string[] = [];
		for (const { file, text, code } of appSources()) {
			if (!file.startsWith(PAGES_DIR)) continue;
			for (const hit of findUndeferredFrameNav(text, code)) {
				violations.push(`${file}: ${hit}`);
			}
		}
		assert.deepEqual(
			violations,
			[],
			`Wrap Frame navigation calls in cx.defer(...) inside ${PAGES_DIR} so Frame::leave_previous / Frame::arrive cannot re-entrantly borrow the active page:\n${violations.join("\n")}`,
		);
	});
});
