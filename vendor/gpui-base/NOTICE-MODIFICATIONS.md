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

A drag after a double-click released outside the field also took the double-clicked word, and copying it could panic once the text was shorter. Enter at the end of a wrapped line of code lost the line's indentation, and Enter in front of a line's indentation gave the line that indentation twice. Up with a line selected skipped the line above it.

| Where | Change |
|---|---|
| `src/input/base/state.rs` | A press forgets the word of an earlier double-click (`on_mouse_down`). Enter reads the indentation of the whole line, not of the visual row (`indent_of_next_line_at` and the bracket split in `enter`), and adds only the part of the indentation in front of the caret or the selection's end. Select all puts the caret at the end, also after a backward selection (`select_all`). Lines pasted into a field of one line join with one space instead of running together, or with none between two letters of Chinese, Japanese or Thai (`as_one_line`). Home, End, their Shift forms, Cmd+Backspace and Cmd+Delete go by the visual row in every box with soft wrap, and the two deletes take one sign when the caret already stands at the row's edge (`visual_row_at`). A double-click takes the word of the letter under the pointer, and past a wrapped row's end it stays on that row (`letter_at`, `word_offset_at`); `character_index_for_point` uses the same walk. A Shift+click keeps the double-clicked word or triple-clicked line whole (`last_clicked_range`). Unit tests of these and of Up and of a paste, in `tests::godspeed`, which `node scripts/test-gpui-base-patch.mjs` runs too. |
| `src/input/base/movement.rs` | Up with a selection moves from the start of the selection (`move_vertical`). Up, Down, Page Up and Page Down go to the right visual row of a paragraph that is not laid out, and never stop inside a letter or a joined emoji there (`vertical_target`), with a remembered column that counts from the start of the visual row (`preferred_column_for_with_affinity`). End remembers the right edge of its row for Up and Down (`end`). |
| `src/input/base/selection.rs` | A double or triple click records what it selected, for a Shift+click after it (`last_clicked_range`). Any change of the text forgets it (`push_history` in `state.rs`). |
| `src/input/base/touch.rs` | A long press takes the word of the letter under the finger (`on_long_press`). |

## Replace goes on, and an Alt click keeps the other carets

Replace in a code box stayed on the words it had just put in when they held the searched word, so replacing `i` with `idx` made `idxdx`. An Alt click whose pointer slipped by a point dropped every other caret, since any move began a block selection.

| Where | Change |
|---|---|
| `src/input/editor/search.rs` | The next match is the first one after the new words (`replace_current_search_match`). |
| `src/input/base/state.rs` | A block selection begins once the pointer left the press by more than a click's slip and reached another caret place (`ColumnarPress`, `on_drag_move`). Unit tests of both, in `tests::godspeed`. |

## A selection outlives a change after it

Any text that did not extend the one before dropped the whole selection. godspeed rewrites a formula's delimiters once the formula closes, so words picked in an earlier paragraph of a reply still being written lost their selection.

| Where | Change |
|---|---|
| `src/text/state.rs` | `set_text` keeps a selection that ends in blocks before the first changed byte (`keeps_selection`). Once the new text is parsed, the blocks up to the last selected one are put back with their selection, only when they are equal in both documents (`carry_selection`); of a table that is still being written, only the selected cells have to be equal (`Table::carry_selection`, `src/text/node.rs`). Otherwise the selection is dropped (`settle_selection`), also when an append changes a block that holds part of a selection kept by its words. Unit tests, in `tests::kept_selection`, which `node scripts/test-gpui-base-patch.mjs` runs too. |

## A double-click takes a whole word

A double-click on a word in Greek, Hebrew, Arabic, Korean or Hindi selected one letter, and on a flag or a joined emoji a part of it. The text view and the text field each had their own copy of the rule, which knew only Latin and Cyrillic letters.

| Where | Change |
|---|---|
| `src/text_boundary.rs` | A word is letters and digits of any script with spaces between its words. The range goes by graphemes, so marks stay with their letter and a sign of several characters is taken whole. In Chinese, Japanese, Thai, Lao, Khmer and Burmese a double-click takes one sign, as only a dictionary could find a word. Unit tests, which `node scripts/test-gpui-base-patch.mjs` runs too. |
| `src/text/selection.rs` | The text view uses that rule instead of its own copy (`word_range_at`). |

## A click on a link

A link opened on any release over it while nothing was selected. A click whose pointer slipped by one point lit a letter and opened nothing, and a press that began on a scrollbar or in a text field opened the link it was let go on.

| Where | Change |
|---|---|
| `src/text/text_view.rs` | `paint_link_clicks` opens a link that was pressed and released with the same button, with up to 2 points of slip. A double-click or a Shift+click selects instead. Each new press forgets the one before. Unit tests. |
| `src/text/state.rs` | `pressed_link` keeps the press while a reply is parsed again. |
| `src/text/inline.rs`, `src/text/inline_object.rs` | Words and formulas with a link use it. |

## A drag takes whole signs

A drag tested each character by its own width. A flag, a joined emoji or a letter with its accent apart is several characters, often drawn as one glyph, so a drag that ended on one lit all of it and copied a part. In selectable text outside the text view, the first letter of a wrapped row was looked for at the end of the row above, so a drag along the row missed it.

| Where | Change |
|---|---|
| `src/text/inline.rs` | `project_selection` goes by graphemes. A line end of two characters (`\r\n`) is one, and still counts as a line end. |
| `src/text_selection.rs` | `selection_range_for_run` goes by graphemes. `sign_place` puts the first letter of a wrapped row where it is drawn, for `project_selection` too. |
| `src/selectable_text.rs` | `selection_quads` lights such a row from its first letter. |

The tests are `a_drag_takes_a_sign_of_several_characters_whole` in each file, which `node scripts/test-gpui-base-patch.mjs` runs too. The wrapped row's tests are `a_drag_along_a_wrapped_row_takes_exactly_that_row`, `a_double_click_takes_the_first_word_of_a_wrapped_row` and `a_wrapped_row_is_lit_from_its_first_letter`.

## Plain texts and text views share one order

Selectable text outside a text view had order 0 unless its caller gave it a number, so all such texts counted as one place before every text view. In godspeed's chat, a drag from one message of the learner's to the next left out the reply between them, and one into a reply took lines it never crossed.

| Where | Change |
|---|---|
| `src/selectable_text.rs` | A `SelectableText` with no `document_order` stands where it is painted, as a text view does. It registers in `paint`, since `prepaint` runs for the whole window before any text view paints. |
| `src/text_selection.rs` | `TextSelection::end_bounds` gives where the texts that hold an end of the selection were painted, so a list that builds only the rows near its view can keep the rows between the two ends built. |

The tests are `a_text_with_no_order_stands_where_it_is_painted` and `end_bounds_are_those_of_the_texts_that_hold_an_end`, which `node scripts/test-gpui-base-patch.mjs` runs too.

## Right-to-left text

A selection was drawn between the caret places of its two ends, which in Hebrew or Arabic, or in a row that mixes them with English, is not where its letters stand. A drag over the text view took the wrong letters. In a paragraph with code or formulas, the parts of a right-to-left row stood in the order of an English one.

| Where | Change |
|---|---|
| `src/input/editor/display_map/inline_line.rs` | The caret place, the boxes of a range, and the cell of a selected newline, which stands left of a right-to-left row. No letter stands left of a row's first glyph (`index_for_x`). |
| `src/input/editor/display_map/text_wrapper.rs` | The caret, clicks past a row's right edge and shown spaces use them. Unit tests, in `tests::right_to_left`. |
| `src/input/base/element.rs` | A selection or a frame has several pieces on a row where the text changes direction, with an outline for each group (`outline_groups`). Unit test. |
| `src/input/base/state.rs` | The bounds of a range, for the input method too, run from left to right (`left_to_right`). |
| `src/text/inline/right_to_left.rs` (new) | Which text a drag selects, tested glyph by glyph, and the rectangles behind a range. Unit tests. |
| `src/text/inline.rs` | Uses it for a paragraph that holds right-to-left text (`project_selection`), and measures each row from glyph to glyph (`text_line_bounds`). The test text system orders right-to-left glyphs as the platforms do. |
| `src/text/inline/selection_paint.rs` | Hands `glyph_boxes` the shaped lines. |
| `src/text/inline_flow/part_order.rs` (new) | Which way each part of a row runs, and where the parts of a right-to-left row stand, with a bracket between two of them turned around and an emoji of several characters kept whole. Unit tests. |
| `src/text/inline_flow.rs` | Cuts the text of a right-to-left row where it changes direction and places the parts by `PartOrder`. Unit test. |
| `src/text/inline_object.rs` | A formula or image in a right-to-left paragraph is selected from its right edge. |
| `src/text/mod.rs`, `src/text_selection.rs`, `src/selectable_text.rs` | Selectable text outside a text view selects and paints by the same rules. |

`node scripts/test-gpui-base-patch.mjs` runs the unit tests.

## A wide table scrolls sideways

A table whose columns could not shrink far enough was cut at the view's right edge, and a formula wider than its column was cut at the column's edge. Stock GPUI Kit can scroll a table sideways, but its columns then stop shrinking at 160 to 480 points, so a table of long sentences would scroll instead of wrapping.

| Where | Change |
|---|---|
| `src/text/node.rs` | With sideways scroll on, a column shrinks as far as without it (4 rem), but never below its widest formula, image or mark that keeps its width (`MeasuredColumns`, `render_table`), and the row's width counts the frame's real border. A range to reveal in a column out of sight scrolls the table to it (`revealed_column`). When the table moves, a finished selection keeps its exact words (`hold_finished_selection`, `src/text/state.rs`). The scroll area and each cell carry a `reg:` name, which godspeed's layout check reads. The unit tests of the column widths cover the widest object. |
| `src/text/inline_flow.rs` | `intrinsic_width` also gives the width of the widest object. |
| `src/text/inline_object.rs` | `kept_width`: the width an object never gets narrower than. |

godspeed's tests of it are in `crates/app/src/layout_check/screens_reading_tables.rs`.

## Footnotes, links and code keep their form

A footnote showed only the words of its paragraphs, run together, and dropped its lists, code and tables. A link or code written as HTML in a line of text showed as plain words, though both work in an HTML block.

| Where | Change |
|---|---|
| `src/text/format/markdown.rs` | A footnote's first paragraph stands beside its mark and its other blocks under it (`ast_to_node`). `inline_html_mark` reads `<a href>` and `<code>`, with the character references of an address read (`decoded_attr`). Unit tests. |

## A reference link opens its address

A link whose address stands in a definition of its own (`[the manual][1]`, with `[1]: https://example.com` further down) looked like a link and opened nothing: the parser found the address, and the view never got it. In a reply that is still being written, a definition that arrived after its link left the link as plain words with their brackets, and so did a link that came after its definition. A footnote's mark (`[^1]`) stayed as written the same way.

| Where | Change |
|---|---|
| `src/text/state.rs` | `parse_content` hands the definitions to the view. A text that holds one, or a footnote (`NodeContext::has_footnotes`), is parsed whole each time more is added to it (`UpdateFuture`), since only the last block is parsed again otherwise. That parse keeps the scroll position, keeps a selection whose words did not change, and drops one when a block above the last one changed. A fade starts again from the first block that changed (`commit_parsed_update`). Unit tests, among them of a text that arrives in pieces. |

## An HTML table keeps its columns

An empty cell of an HTML table was left out, so the cells after it moved one column to the left, under the wrong heading. A merged cell (`colspan`, `rowspan`) moved them too. The rows of a `<tfoot>` and the `<caption>` were not shown at all.

| Where | Change |
|---|---|
| `src/text/format/html.rs` | Each cell goes in the column a browser gives it: an empty cell keeps its place, and a merged cell stands in the first place it covers and leaves the others empty (`parse_table_section`, `parse_table_row`). The rows of the foot come last, and the caption is a paragraph above the table. A row with nothing in it is still not drawn. Unit tests. |

## Bold text and streamed highlight fades

Bold text over a translucent inherited text color (`a < 1.0`) lifts to full alpha (`a = 1.0`) while preserving the container's hue, so emphasis reads cleanly on dark glass surfaces without overriding blockquotes, headings, or opaque default themes. Range highlight backgrounds fade alongside streamed letter reveals so nothing paints ahead of revealed letters.

| Where | Change |
|---|---|
| `src/text/node.rs` | Add `fade_backgrounds` (handling overlapping/unsorted fades) and apply it where `range_backgrounds` are passed alongside stream fades (`code_block`, plain paragraph, image paragraph, and `InlineFlow`). Add `surface_opacity` calling `stream_fade::first_leaf_key` so `BlockNode::Surface` and a list item's number, bullet or task box fade in with their first non-empty leaf instead of standing ahead of revealed text. Unit tests for both; the list's is in the app, `crates/app/src/reading/teacher_text_tests.rs`. |
| `src/text/inline.rs` | In `text_runs`, when a bold run has no explicit color and the inherited `default_style.color.a < 1.0`, lift `a` to `1.0` before applying `highlight` (preserving container hue and stream fade-out). Unit test. |
| `src/text/stream_fade.rs` | Add `first_leaf_key` built on `leaves` (including `BlockNode::Custom` and skipping empty table cells) and `#[cfg(test)] StreamFadeFrame::for_test`. |

## Copy keeps a first line's indent

Copy took the blanks off both ends of the selected text, so code picked from the start of an indented line lost the indent of that line alone.

| Where | Change |
|---|---|
| `src/text_selection.rs` | `text_to_copy` takes off whole blank lines at the start and all blanks at the end. |
| `src/text/text_view.rs`, `src/root.rs` | Both Copy actions use it. Unit test in `text_view.rs`. |

## A list under a task keeps its markers

A numbered or bulleted list inside a task (`- [ ]`) was drawn with no numbers and no bullets.

| Where | Change |
|---|---|
| `src/text/node.rs` | Only a task itself has its box in place of a marker (`render_list_item_row`). |
| `src/text/document.rs` | `NodeRenderOptions` no longer carries `todo`, which told every block under a task that it was one. Unit test in `src/text/text_view.rs`. |

## A growing text box follows the text size

A text box that grows with its words counted its rows again only for new words or a new width. After a change of the text size its last rows were cut off, or empty rows stayed.

| Where | Change |
|---|---|
| `src/input/base/element.rs` | `prepaint` counts the rows once the new font has wrapped the text, and asks for a frame when they changed. Unit test in `src/input/base/state.rs`. |

## A formula knows the room beside its paragraph

A long formula in a list step, a quote or a box was fitted to the whole column, so its end was cut off by what the marker, the bar or the padding takes.

| Where | Change |
|---|---|
| `src/text/document.rs` | `NodeRenderOptions` carries `inset`, the width taken by what is around a block. |
| `src/text/node.rs` | List items, quotes and surfaces add their own to it (`render_list_item`, `render_block`), and `Paragraph::render` hands it to its flow. A table cell gets none. |
| `src/text/inline_flow.rs`, `src/text/inline_element.rs` | `InlineRenderContext::inset` tells it to an inline renderer. The app's test is in `crates/app/src/layout_check/screens_long_formulas.rs`. |

## A text field after a paste, a cancelled accent and a mouse selection

A paste of more rows than a box shows left the caret out of sight. An accent or an input-method word begun over selected words and then cancelled removed them without a word to the app. Shift+Up and Shift+Down after a selection made with the mouse went to the column of the press. Tab on whole selected lines also moved the line after them.

| Where | Change |
|---|---|
| `src/input/base/state.rs` | `scroll_to_with_padding` limits its scroll by the rows the text has now, not by the height last painted. `report_composition` reports what an ended composition changed, for `unmark_text` and for a cancel in `replace_and_mark_text_in_range`. `select_to_with_affinity` always remembers the column of the end it moved. Unit tests. |
| `src/input/base/selection.rs` | A double and a triple click remember the column of the selection's end. |
| `src/input/base/element.rs` | `empty_bottom_height` is open to `state.rs`. |
| `src/input/editor/indent.rs` | `compute_block_indent` leaves out a last line the selection only ends in front of. Unit test in `state.rs`. |

## A stream reads as its whole text does

Text that arrives in pieces is parsed again from the start of the last block only, so a block that later turned out to belong to the one above it stayed apart. A formula written as `$$x + 1$$` right below a list step cut the list in two, and the second part began at 1 again. The spaces in front of a code fence were left out of that parse, so they stayed on each line of the code.

| Where | Change |
|---|---|
| `src/text/state.rs` | While the line that tells what the last block is has not ended, and the block stands right below words or could be the next step of a list, a new piece is parsed with the whole text (`may_join_the_block_above`, `UpdateFuture`). Ordinary words, quotes, and lists and headings that have words never ask for it. `parse_content` takes the spaces in front of the last block with it. Unit tests, one of which compares a stream with a full parse at every letter. |
