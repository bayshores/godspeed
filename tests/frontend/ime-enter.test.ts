/**
 * WebKit fires IME confirmation Enter with isComposing false and keyCode 229.
 * Every text-entry Enter handler in src/frontend (JSX onKeyDown, bubble-phase keydown listeners,
 * and *KeyDown hook handlers) must guard via isImeComposing (or isStartKey / isTypingSurface),
 * and no frontend file may check raw .isComposing directly.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import ts from "typescript";
import { sourceFiles } from "./counted-list.ts";

const root = path.resolve(import.meta.dirname, "../..");
const GUARDED = /\b(?:isImeComposing|isStartKey|isTypingSurface|typingIn)\b/;
const ENTER_KEY = /\.key\s*[!=]==?\s*["']Enter["']/;
const BUTTON_ACTIVATE = /\.key\s*===\s*["']Enter["']\s*\|\|\s*\w+\.key\s*===\s*["'] ["']/;

/** Collect same-file function / arrow definitions by name so handler refs and helper calls resolve. */
function collectFunctions(source: ts.SourceFile): Map<string, ts.Node> {
	const fns = new Map<string, ts.Node>();
	const walk = (node: ts.Node) => {
		if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.initializer) {
			fns.set(node.name.text, node.initializer);
		} else if (ts.isFunctionDeclaration(node) && node.name) {
			fns.set(node.name.text, node);
		}
		ts.forEachChild(node, walk);
	};
	walk(source);
	return fns;
}

/** Expand a handler node plus any same-file helper functions it calls (one level). */
function expandedText(node: ts.Node, source: ts.SourceFile, fns: ReadonlyMap<string, ts.Node>): string {
	const parts = [node.getText(source)];
	const walk = (n: ts.Node) => {
		if (ts.isCallExpression(n) && ts.isIdentifier(n.expression)) {
			const callee = fns.get(n.expression.text);
			if (callee) parts.push(callee.getText(source));
		}
		ts.forEachChild(n, walk);
	};
	walk(node);
	return parts.join("\n");
}

/** Unchecked Enter handlers or raw .isComposing checks in `text`. */
function imeProblems(text: string): string[] {
	const source = ts.createSourceFile("check.tsx", text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
	const bad: string[] = [];
	const seen = new Set<string>();
	const lineOf = (node: ts.Node) => source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1;
	const report = (node: ts.Node, msg: string) => {
		const entry = `line ${lineOf(node)}: ${msg}`;
		if (!seen.has(entry)) {
			seen.add(entry);
			bad.push(entry);
		}
	};

	const fns = collectFunctions(source);

	const checkHandler = (reportAt: ts.Node, handler: ts.Node) => {
		const target = ts.isIdentifier(handler) ? (fns.get(handler.text) ?? handler) : handler;
		const body = expandedText(target, source, fns);
		if (ENTER_KEY.test(body) && !BUTTON_ACTIVATE.test(body) && !GUARDED.test(body)) {
			report(reportAt, "Enter without isImeComposing");
		}
	};

	const visit = (node: ts.Node) => {
		if (ts.isPropertyAccessExpression(node) && node.name.text === "isComposing") {
			report(node, "raw .isComposing (use isImeComposing)");
		}
		// Any JSX onKeyDown attribute (inline, identifier ref, or calling a same-file helper).
		if (ts.isJsxAttribute(node) && ts.isIdentifier(node.name) && node.name.text === "onKeyDown" && node.initializer && ts.isJsxExpression(node.initializer) && node.initializer.expression) {
			checkHandler(node, node.initializer.expression);
		}
		// Bubble-phase addEventListener("keydown", handler) on any target (window, field, element).
		if (
			ts.isCallExpression(node) &&
			ts.isPropertyAccessExpression(node.expression) &&
			node.expression.name.text === "addEventListener" &&
			node.arguments.length === 2 &&
			ts.isStringLiteral(node.arguments[0]!) &&
			node.arguments[0]!.text === "keydown"
		) {
			checkHandler(node, node.arguments[1]!);
		}
		// Named *KeyDown functions (e.g. hook callbacks passed into child components).
		if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && /KeyDown$/.test(node.name.text) && node.initializer) {
			checkHandler(node, node.initializer);
		}
		if (ts.isFunctionDeclaration(node) && node.name && /KeyDown$/.test(node.name.text)) {
			checkHandler(node, node);
		}
		ts.forEachChild(node, visit);
	};
	visit(source);
	return bad;
}

describe("ime-enter", () => {
	it("catches unguarded JSX, helper-call, listener and hook Enter handlers and raw .isComposing", () => {
		const sample = [
			"function Demo(field: HTMLElement) {",
			'  const raw = (e) => { if (e.key === "Enter" && !e.isComposing) go(); };',
			'  const safe = (e) => { if (e.key === "Enter" && !isImeComposing(e)) go(); };',
			'  const helper = (e) => { if (e.key === "Enter") save(); };',
			'  const onInputKeyDown = (e) => { if (e.key === "Enter") findNext(); };',
			'  field.addEventListener("keydown", (e) => { if (e.key === "Enter") submit(); });',
			'  window.addEventListener("keydown", (e) => { if (e.key === "Enter" && !isTypingSurface(e)) ok(); });',
			'  field.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") toggle(); });',
			'  return <>',
			'    <input onKeyDown={(e) => { if (e.key === "Enter") save(); }} />',
			'    <input onKeyDown={(e) => helper(e)} />',
			'    <input onKeyDown={raw} />',
			'    <input onKeyDown={safe} />',
			'    <textarea onKeyDown={(e) => { if (isStartKey(e)) go(); }} />',
			"  </>;",
			"}",
		].join("\n");
		assert.deepEqual(imeProblems(sample), [
			"line 2: raw .isComposing (use isImeComposing)",
			"line 5: Enter without isImeComposing",
			"line 6: Enter without isImeComposing",
			"line 10: Enter without isImeComposing",
			"line 11: Enter without isImeComposing",
			"line 12: Enter without isImeComposing",
		]);
	});

	it("every Enter keydown handler in src/frontend guards against IME composition via isImeComposing", () => {
		const bad: string[] = [];
		for (const file of sourceFiles(path.join(root, "src/frontend"))) {
			const text = readFileSync(file, "utf-8");
			for (const hit of imeProblems(text)) {
				bad.push(`${path.relative(root, file)} ${hit}`);
			}
		}
		assert.deepEqual(bad, [], `IME-unsafe Enter handling: ${bad.join("; ")}`);
	});
});
