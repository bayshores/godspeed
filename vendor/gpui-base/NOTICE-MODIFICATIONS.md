# Changes made for godspeed

This folder is gpui-base 0.11.0 from crates.io (GPUI Kit's base crate, Apache-2.0, see `LICENSE-APACHE`), changed by the godspeed project. Every changed file starts with a line that says so, and each change is marked `Modified for godspeed`. How to redo the changes on a newer gpui-base is in the godspeed repo's `docs/gpui-vendored.md`.

## Letter reveal

A streamed reply's letters show one after another at a steady pace behind the words that arrived, each fading in, with a caret after the last letter shown. Stock GPUI Kit fades an update in whole or word by word, so a word appears at once, and it draws no caret. godspeed's chat shows the teacher's replies this way.

| Where | Change |
|---|---|
| `src/text/letter_reveal.rs` (new) | When each letter starts: the pace, the catch-up once the letters waiting would take longer than a set time, the hurry once something comes after the text and when its letters have all begun, and the last word held while the text is written. Where the caret stands, and its fade in and out. A formula, a source mark or a diagram counts as one letter. Its unit tests. |
| `src/text/stream_fade.rs` | `TextViewMotion::with_letter_pace`. Each new letter is a fade segment of its own that waits for its turn until it is given a start. Letters at the same fade are one range. A frame carries the caret, and whether a later frame looks different. While letters are paced, a formula or diagram block is a leaf of its own. What showed of a rewritten text keeps showing. |
| `src/text/state.rs` | `TextViewState::set_writing`, `TextViewState::take_caret_foot`, where the caret was last painted, and `TextViewState::hurry`, which gives when the hurried letters have all begun. The fade reads gpui's clock, which a test steps, and a paced reveal asks for every screen frame rather than a frame each 33 ms. A text that shares a start with the one before fades from where they part, as an extension does, instead of showing at once, and so does the first text given to an empty view. |
| `src/text/node.rs` | Hands the caret to the text it stands in, and each formula or diagram its fade. |
| `src/text/inline_flow.rs` | In a paragraph with formulas, the caret goes to the line that holds it, and a formula paints at its fade. |
| `src/text/inline.rs` | Paints the caret after the words, and notes where. |
| `src/text/mod.rs` | The `letter_reveal` module. |

## What follows a formula at a line's end

Where a line broke right after a formula, the sentence's period stood alone on the next line, and a space before the next words pushed them in from the left edge. After a word both stay on the word's line.

| Where | Change |
|---|---|
| `src/text/inline_flow.rs` | `hanging_len` keeps the closing marks and spaces after an object on the object's line, though the text after an object is an item of its own. Unit test, which `node scripts/test-gpui-base-patch.mjs` runs. |

## Code block actions

The actions a text view's caller puts on a fenced code block (the Copy key) stood on a fill of the code background, so the corner showed a box even when the key was hidden.

| Where | Change |
|---|---|
| `src/text/node.rs` | The actions' holder draws no fill and no corners; the caller draws any backing its actions need. |

`node scripts/test-gpui-base-patch.mjs` in the godspeed repo runs the unit tests with GPUI Kit's own tests of the text view, and `npm run rust:check` runs that script.

## Colors blend in RGB

A color that moves to another blended its hue, saturation and lightness, so a slightly blue gray going to black passed through teal, green and olive. godspeed's switch knob showed it.

| Where | Change |
|---|---|
| `src/animation.rs` | `Lerp for Hsla` blends red, green, blue and alpha and turns the result back, which every color transition (`motion::to`) uses. godspeed's test is `a_color_glide_from_a_tinted_gray_to_black_never_turns_colorful`, in `crates/app/src/motion/mod.rs`. |

## Outdent takes a tab

Shift+Tab took indentation from a line only when it began with the spaces the Tab key inserts, so a line indented with a tab never moved.

| Where | Change |
|---|---|
| `src/input/editor/indent.rs` | An outdent takes one leading tab, or one step of spaces (`outdent_range`), and carets and selections move by the length really removed (`removed_before`). Unit test, which `node scripts/test-gpui-base-patch.mjs` runs too. |

## Selections and Enter in a text field

A drag after a double-click released outside the field also took the double-clicked word, and copying it could panic once the text was shorter. Enter at the end of a wrapped line of code lost the line's indentation. Up with a line selected skipped the line above it.

| Where | Change |
|---|---|
| `src/input/base/state.rs` | A press forgets the word of an earlier double-click (`on_mouse_down`). Enter reads the indentation of the whole line, not of the visual row (`indent_of_next_line_at` and the bracket split in `enter`). Unit tests of these and of Up, in `tests::godspeed`, which `node scripts/test-gpui-base-patch.mjs` runs too. |
| `src/input/base/movement.rs` | Up with a selection moves from the start of the selection (`move_vertical`). |

## Bold text and streamed highlight fades

Bold text over a translucent inherited text color (`a < 1.0`) lifts to full alpha (`a = 1.0`) while preserving the container's hue, so emphasis reads cleanly on dark glass surfaces without overriding blockquotes, headings, or opaque default themes. Range highlight backgrounds fade alongside streamed letter reveals so nothing paints ahead of revealed letters.

| Where | Change |
|---|---|
| `src/text/node.rs` | Add `fade_backgrounds` (handling overlapping/unsorted fades) and apply it where `range_backgrounds` are passed alongside stream fades (`code_block`, plain paragraph, image paragraph, and `InlineFlow`). Add `surface_opacity` calling `stream_fade::first_leaf_key` so `BlockNode::Surface` fades in with its first non-empty leaf instead of painting an empty box ahead of revealed text. Unit tests for both. |
| `src/text/inline.rs` | In `text_runs`, when a bold run has no explicit color and the inherited `default_style.color.a < 1.0`, lift `a` to `1.0` before applying `highlight` (preserving container hue and stream fade-out). Unit test. |
| `src/text/stream_fade.rs` | Add `first_leaf_key` built on `leaves` (including `BlockNode::Custom` and skipping empty table cells) and `#[cfg(test)] StreamFadeFrame::for_test`. |
