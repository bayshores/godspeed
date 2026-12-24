# Tool-content presentation recovery

How screens repair broken LaTeX and escaping in text the agent wrote into a tool call, without changing what is saved. Read this before you touch math display in question cards, problems or answer reveals.

## Where the code lives

| File | What it does |
|---|---|
| `crates/app/src/reading/repair.rs` | `repair_math_for_display`, the one entry point for display recovery, and `transform_math_delimiters`. |
| `crates/app/src/reading/table_bars.rs` | Finds the table rows, and keeps a formula with a bar in one cell of its row. |
| `crates/app/src/reading/tex_scan.rs` | TeX command probes, environment and comment boundaries, document-level escape recovery (`recover_document_layout`) and the extra-layer code fence decode. |
| `crates/app/src/reading/math_nodes.rs` | Applies the repair to the text before the math in it is laid out and drawn. |
| `crates/agent/src/tools/heal.rs` | Argument shape healing, a separate step (below). |

## The rule

Recovery changes only what the learner sees. Saved tool arguments, option identities, learner answers, shuffling, grading and later answer snapshots use the content as parsed from the schema, never the repaired text.

The app runs the text through `repair_math_for_display`, then the Markdown renderer (`math_nodes.rs`).

Three separate steps:

1. Argument and shape parsing: decodes encoded argument shapes, then converts, validates and cleans them against the schema. No LaTeX recovery.
2. Content projection: tells literal code, prose and document structure, and math apart, and recovers only the escaping defects below.
3. Presentation: renders Markdown and math (`crates/app/src/math/`), including paragraph layout. In a committed-answer reveal only the first paragraph sits inline with its label; later paragraphs keep normal layout.

## Recovery rules

### Literal code

Code and inline-code ranges come from the CommonMark parser with its math extension (fences, indentation, quotes, lists, no separate container rules). The projection copies them as they are and never turns a syntax tree back into Markdown.

### Code fences with one extra layer

A complete fence that arrived with its line breaks and quotes escaped once more, such as a whole fence on one line with `\n` between its lines, is decoded as one unit and shown as code.

- Only a complete fence qualifies: opening and closing fence of the same kind, every line break encoded, and the text decodes as one JSON string into exactly one code block.
- The decode is one layer for the whole fence. Quotes and backslashes inside the program are never replaced one by one.
- A fence with mixed real and encoded line breaks, an invalid escape, a missing close or two extra layers stays as written, and so does everything inside it.
- Real fences, inline code and fences inside an outer code example are never decoded.
- A valid encoding is evidence, not proof: a program with a literal `\n` in a single-quoted string can look the same as a misplaced line break, and that case is decoded. There is no per-language repair.

### Document escapes

A literal two-character `\n` differs from a real newline.

- Recover document layout only with evidence: repeated document escapes, or one alongside over-escaped known TeX commands.
- Complete known TeX words starting with n (`\nu`, `\nabla`, `\neq`, declared macros) win over reading `\n` as a line break.
- Code, real TeX comments and recognized path tokens are protected.
- Recovered `$$` display framing puts the formula and closing fence on their own lines. Decoding only the opening line could turn the closing dollars into wrong TeX.

### Command prefixes swallowed by JSON

Inside math, a control character can be what is left after JSON consumed the start of a command, for example TAB followed by `ext` instead of `\text`. Recovery rebuilds a command only if the control character plus the whole following word names a known TeX command. Every supported case recovers in one pass.

| Case | What happens |
|---|---|
| Inline math | Recognized prefixes recover, including real line feed plus `u` to `\nu`, TAB plus `o` to `\to`. No word-length limit. |
| Display math | Real line feeds and CRLF stay as source formatting. Other recognized prefixes recover. |
| Commands already written correctly | Stay commands in both modes. `\nu` is never decoded into a line feed plus `u`. |
| Unrecognized whitespace | Stays. `x<TAB>+<TAB>y` does not become invented `\t` or `\ty` commands. |

This is ambiguous by nature: whitespace followed by a variable can spell a command, and a successful TeX parse cannot tell the meanings apart. The policy targets LaTeX the agent typically writes, not every arrangement a person could type.

### Extra backslashes, percentages and rows

Recovery checks the original TeX context before changing a run of backslashes.

- Complete environment pairs and `\substack` arguments written correctly keep their row separators.
- Environment pairs consistently over-escaped set an escaping factor for commands and rows. An encoded four-backslash row becomes two backslashes, not one.
- Outside protected row and comment contexts, extra backslashes before known commands can recover. Unknown command words are never invented.
- Doubled percent escapes in ordinary numbers can recover to `\%`, including a percentage ending a display formula. Real comment text or equation rows after it stay literal.
- Extra guard: partial recovery never turns source that parses into source that fails to parse. Parse success is not the main test, since a broken matrix and a lost percentage both parse.

Unbalanced, unsupported or ambiguous content is not rewritten into new math. This is escaping recovery, not general TeX repair, with no language-specific decoders.

### Display blocks with glued dollars

Every lesson text, the teacher's prose included, goes through `transform_math_delimiters` (`crates/app/src/reading/repair.rs`). Besides turning `\(...\)` and `\[...\]` into dollar math, it fixes one authoring slip: a display block whose `$$` sits on the line of its first and last rows (`$$\begin{aligned}` ... `\end{aligned}$$`). Markdown opens a math block only at `$$` alone on its line, so this would show as raw TeX. The pass moves both `$$` onto lines of their own. Words before an opening `$$` at the end of a line (`We get: $$`) stay on their line when a lone `$$` below closes the block, since the parser would else read math within the sentence. Punctuation right after the closing `$$` joins the formula's last row, and words after it start the next line. In a list step it also keeps every row at least as far in as the step, and in a quote or a key-idea box it starts every line with the quote marks, since any other line would end the step or the box. Only as many `>` as the box has are read as quote marks, so a row that begins with the relation `>` keeps it. Code, one-line `$$...$$` math and blocks already on their own lines stay as written.

A `\[...\]` formula becomes a display block. In a quote or a list step the block stays inside it: each of its lines starts with the same quote marks and indent, and words after the formula start the next line. A `\[...\]` alone on an indented line, in a table cell, or in a numbered step that the parser reads as words (one not numbered 1 right below a sentence), is written on one line as `$$...$$`, since a cell holds no block.

A `\(...\)` formula that starts a line and breaks over two lines is written on one line for the same reason: its `$$` would open a block that never closes. Quote marks at the start of its later lines and TeX comments are left out, since they would end up inside the formula.

A formula in a sentence that breaks before a sign Markdown reads first, such as `So $a` and `+ b$` on the next line, is written on one line too, or the sign would start a list or a quote and cut the formula. Two dollars around the steps of a real list are no formula and stay as they are.

### Bars in table rows

Markdown cuts a table row into cells at every bar before it looks for math, so `| $P(A|B)$ | words |` would lose its last cell. In a row that would get more cells than its table has columns, `transform_math_delimiters` writes a formula's `|` as `\vert` and its `\|` as `\Vert`. A formula whose bars are all written `\|` cuts no cell and stays as it is. Where TeX takes no `\vert`, such as a column setting `{c|c}`, the bar is written `\|`, which Markdown turns back into a plain bar. In any other row `\|` keeps its Markdown meaning, one plain bar.

The parser also looks for no table in a line that starts with a mark of its own, such as `**`, a backtick or `$`, so in a table without bars at its edges the row `**Sum** | 3` would end the table. `open_rows` (`crates/app/src/reading/table_bars.rs`) puts a bar in front of such a row.

### Prices

"A coffee costs $4 and a muffin costs $3" has two dollars that are not math. A dollar before a digit is read as a price when the dollar that would close it stands before another digit, or has a space before it and more words or a formula right after it (`is_price` in `crates/core/src/messages/content_reader.rs`, which both readers of math spans use). `transform_math_delimiters` writes such a price as `\$4`, since the Markdown parser would pair the two dollars. A lone price, and a formula with a digit first that is not closed yet, get the backslash too. If a price waited for a second dollar, a paragraph already shown would change while the reply is written, and everything below it would be written out again. A dollar in a bare web address stays as it is, because Markdown takes no backslash off there.

A money sign within a formula in a line, as in `\(\$5\)`, is written `\text{\textdollar}`, since the parser knows no `\$` in math and would count that dollar with the ones that close the formula. In a display block outside quotes and lists it stays `\$`, because only a line of its own closes the block.

## Saved answers

A saved answer is shown with the display text the agent wrote in the original tool call, without changing the recorded answer.

- Option labels match only through an unambiguous selected value, an exact or recovered label, or the one pair left in a complete one-to-one match.
- Ambiguous rows keep their saved snapshots.
- Saved order, indices, selected values, verdicts, confidence and learner text stay as recorded.
- Dismissed answers are returned unchanged.
- Nothing is migrated; no record is rewritten.

## Tests

The repair's tests sit beside it in `crates/app/src/reading/repair.rs`, `crates/app/src/reading/table_bars.rs` and `crates/app/src/reading/tex_scan.rs`, with the labeled corpus in `crates/app/src/math/corpus_test.rs`.
