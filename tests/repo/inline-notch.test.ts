/**
 * WebKit can leave a display:inline element with clip-path (lh-notch) unpainted until selected.
 * Every inline HTML tag in src/frontend that carries lh-notch must also set a non-inline display
 * class (block, inline-block, flex, inline-flex, grid, inline-grid, table).
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import ts from "typescript";
import { sourceFiles } from "./counted-list.ts";

const root = path.resolve(import.meta.dirname, "../..");
const INLINE_TAGS = new Set(["a", "abbr", "b", "cite", "code", "em", "i", "kbd", "label", "mark", "q", "s", "small", "span", "strong", "sub", "sup", "time", "u"]);
const NOTCH = /(?:^|[\s"'`])lh-notch(?:$|[\s"'`])/;
const DISPLAY = /(?:^|[\s"'`])(?:(?:inline-)?(?:block|flex|grid)|table)(?:$|[\s"'`])/;

/** Collect string values of top-level `const NAME = "..."` bindings (`exportedOnly` for cross-file sharing). */
function topLevelStringConsts(source: ts.SourceFile, exportedOnly: boolean): Map<string, string> {
	const map = new Map<string, string>();
	for (const stmt of source.statements) {
		if (!ts.isVariableStatement(stmt)) continue;
		if (exportedOnly && !stmt.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword)) continue;
		for (const decl of stmt.declarationList.declarations) {
			if (ts.isIdentifier(decl.name) && decl.initializer && ts.isStringLiteralLike(decl.initializer)) {
				map.set(decl.name.text, decl.initializer.text);
			}
		}
	}
	return map;
}

/** Resolve all string tokens contributed by a JSX className attribute, expanding only identifier references inside JSX expressions. */
function classText(init: ts.JsxAttributeValue, consts: ReadonlyMap<string, string>): string {
	if (ts.isStringLiteral(init)) return init.text;
	if (!ts.isJsxExpression(init) || !init.expression) return "";
	const parts: string[] = [];
	const walk = (node: ts.Node) => {
		if (ts.isStringLiteralLike(node) || ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node)) {
			parts.push(node.text);
			return;
		}
		if (ts.isIdentifier(node)) {
			const val = consts.get(node.text);
			if (val !== undefined) parts.push(val);
			return;
		}
		// Skip property names on member access (obj.ROW should not expand const ROW).
		if (ts.isPropertyAccessExpression(node)) {
			walk(node.expression);
			return;
		}
		ts.forEachChild(node, walk);
	};
	walk(init.expression);
	return parts.join(" ");
}

/** Inline JSX tags in `text` whose className includes `lh-notch` without a non-inline display class. */
function unblockedInlineNotches(text: string, exportedConsts: ReadonlyMap<string, string>): string[] {
	const source = ts.createSourceFile("check.tsx", text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
	const local = new Map(exportedConsts);
	for (const [k, v] of topLevelStringConsts(source, false)) local.set(k, v);
	const bad: string[] = [];
	const visit = (node: ts.Node) => {
		if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && ts.isIdentifier(node.tagName) && INLINE_TAGS.has(node.tagName.text)) {
			const attr = node.attributes.properties.find(
				(p): p is ts.JsxAttribute => ts.isJsxAttribute(p) && ts.isIdentifier(p.name) && p.name.text === "className",
			);
			if (attr?.initializer) {
				const raw = classText(attr.initializer, local);
				if (NOTCH.test(raw) && !DISPLAY.test(raw)) {
					const line = source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1;
					bad.push(`line ${line}: <${node.tagName.text}>`);
				}
			}
		}
		ts.forEachChild(node, visit);
	};
	visit(source);
	return bad;
}

describe("inline-notch", () => {
	it("catches inline tags with lh-notch and no display class, ignores unrelated consts on string literals, and allows blockified ones", () => {
		const sample = [
			'const BAD_CHIP = "lh-notch bg-tone";',
			'const GOOD_CHIP = "inline-block lh-notch bg-tone";',
			'const tone = "flex";',
			"export function Demo() {",
			'  const localFlex = "flex";',
			"  return <>",
			'    <code className="lh-notch bg-tone">x</code>',
			'    <span className={cn("relative h-4 lh-notch")} />',
			"    <kbd className={BAD_CHIP}>K</kbd>",
			"    <kbd className={GOOD_CHIP}>K</kbd>",
			'    <span className="inline-block lh-notch">ok</span>',
			'    <span className="flex lh-notch">ok</span>',
			'    <div className="lh-notch">ok</div>',
			"  </>;",
			"}",
		].join("\n");
		assert.deepEqual(unblockedInlineNotches(sample, new Map([["bg", "block"]])), ["line 7: <code>", "line 8: <span>", "line 9: <kbd>"]);
	});

	it("no inline HTML element in src/frontend carries lh-notch without an explicit display class", () => {
		const files = sourceFiles(path.join(root, "src/frontend"));
		const texts = files.map((file) => ({ file, text: readFileSync(file, "utf-8") }));
		const exportedConsts = new Map<string, string>();
		for (const { file, text } of texts) {
			const src = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, file.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
			for (const [k, v] of topLevelStringConsts(src, true)) exportedConsts.set(k, v);
		}
		const bad: string[] = [];
		for (const { file, text } of texts) {
			if (!file.endsWith(".tsx")) continue;
			for (const hit of unblockedInlineNotches(text, exportedConsts)) {
				bad.push(`${path.relative(root, file)} ${hit}`);
			}
		}
		assert.deepEqual(bad, [], `inline tag uses lh-notch without a display class (inline-block, flex, etc.): ${bad.join("; ")}`);
	});
});
