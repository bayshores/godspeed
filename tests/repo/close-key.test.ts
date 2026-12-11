/**
 * The × that closes or removes something has one way: `keys::close` (`kit/keys.rs`) or, at the end
 * of an item chip, `chips::remove_key` (`kit/chips.rs`). No other key builder chain (`Key::new(...)`
 * or a `keys::` builder, its arguments and its `.method(...)` calls) draws the close glyph
 * (`PixelGlyph::Close` or `IconName::Close`).
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, keyChains, readAppCode, type RustToken, rustTokens } from "./rust-source.ts";

/** The two builders of the ×. */
const HOMES = new Set(["crates/app/src/kit/keys.rs", "crates/app/src/kit/chips.rs"]);

/** Whether `tokens` name the close glyph: `PixelGlyph::Close` or `IconName::Close`. */
function namesClose(tokens: readonly RustToken[]): boolean {
	return tokens.some((token, i) => ["PixelGlyph", "IconName"].includes(token.text) && tokens[i + 1]?.text === ":" && tokens[i + 2]?.text === ":" && tokens[i + 3]?.text === "Close");
}

/** How many key chains in `text` draw the close glyph. */
function closeKeys(text: string, code = readAppCode(text).code): number {
	return keyChains(rustTokens(text, code)).filter((chain) => namesClose(chain.args) || chain.calls.some((call) => namesClose(call.args))).length;
}

/** Each file outside the ×'s builders that draws its own ×, and how many when more than one. */
function found(): string[] {
	return appSources()
		.filter(({ file }) => !HOMES.has(file))
		.flatMap(({ file, text, code }) => {
			const n = closeKeys(text, code);
			return n === 0 ? [] : [n === 1 ? file : `${file}, ${n} times`];
		});
}

describe("the close key", () => {
	it("is drawn only by keys::close and chips::remove_key", () => {
		const own = found();
		assert.deepEqual(own, [], `Use keys::close (or chips::remove_key at a chip's end) for the ×:\n${own.join("\n")}`);
	});

	it("is found in a key's arguments and its calls, and not in a mark or a comment", () => {
		const source = [
			'let a = keys::icon("p", "a", PixelGlyph::Close, "Cancel", cx);',
			"let b = Key::new(id, KeyKind::Row).size(px(24.)).child(PixelIcon::new(PixelGlyph::Close).size(px(12.)));",
			"let c = Key::new(id, KeyKind::Tile).child(Icon::new(IconName::Close)).child(words);",
			"let d = div().child(PixelIcon::new(PixelGlyph::Close).color(wrong));",
			"// Key::new(id, KeyKind::Row).child(PixelIcon::new(PixelGlyph::Close))",
			'let e = keys::close("p", "e", cx).tip("Cancel");',
		].join("\n");
		assert.equal(closeKeys(source), 3);
	});
});
