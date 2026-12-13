# UI rules

Read before building or changing any screen, control, pop-up or label. Each rule ends with the check to run before calling the change finished. The app's screens are checked by its layout gate (`crates/app/src/layout_check/`, [checks.md](checks.md)).

## Crafted, not just working

A UI change must fit the app as if it was always there. Working is not finished.

- Before building, work out the whole interaction: where it opens, its size, what it covers or moves, how it closes, every state.
- A new part never squeezes or splits what the learner is working on.
- Size follows content. Nothing small floats in a big empty box. A control sits beside what it acts on.
- A box with nothing in it is not drawn. A column appears with its first thing. The layout gate fails a hollow box.
- Before showing the owner, look at each state in the real window as the owner would. Fix anything you would not call good.

## Say it once

- Each fact shows in one place. No status, name, instruction or count repeated in a second label, sentence or chip visible at the same time.
- A sentence never repeats the label of the button beside it.
- No dot between two facts ("From earlier · Base rates"). Say one of them, or set them as a name and a quiet line, or write a plain phrase. `tests/repo/dot-dividers.test.ts` checks the strings and chars in the code the app builds, and What's new.
- No em-dash (—) in words on the screen, and no en-dash (–) as a divider. Use a comma, a period or two sentences. The same test checks the gpui app's strings, and What's new for the em-dash.
- No small status dot beside a state word, anywhere. No check sees one, so look for it in every change.
- A key is a glass tile with the key's radius: never a pill, no outline, no shadow, no lip. This is the owner's ruling for the glass look.
- The lesson text holds only lesson content: nothing the teacher was handed, no status of the app, no copy of the plan (the step row is its one home).
- Failure help shows when it fails, not always.
- Before calling a UI change finished, read every word on the changed screen in each state (empty, working, failed) and cut what is said twice.

## Obsidian and Notes folder

| Where the notes go | The interface says |
|---|---|
| A folder Obsidian lists, or one that holds `.obsidian/` | "Obsidian": "Saved to Obsidian", "Open in Obsidian" |
| Any other folder | "Notes folder" or "Notes": "Saved to your notes folder", "Show in Finder" |

"Vault" is only a word in code and docs, never in the interface.

## No button behind a button

A click does the thing; it does not open a box holding the button for the thing.

- A control never opens a pop-up, menu, card or dialog holding only one action. It does that action itself.
- A pop-up is for a choice between two or more things, or for something that arrives by itself (a notice, a question).
- Holds in every state: a menu down to one entry does that entry on the first click.
- Before calling a UI change finished, click every control on the changed screen in each state and count what opens. One action inside means the pop-up goes.

## No label sandwich

A big title never sits between a small line above and a small line below.

- Nothing small above a title: no eyebrow, category line or date line.
- A title gets at most one supporting line, under or beside it. More facts go into that line or a chip beside the title, or are cut.
- Holds for every title: page heads, cards, rows, pop-ups, empty states.
- Before calling a UI change finished, check every title on the changed screen for a small line above it.

## No wide buttons

A button is as wide as its words.

- No button stretched across its sheet, row or page.
- A button sits at the end of the row or sheet it acts on.
- A key keeps at least 8 points beside its words: its padding comes from the key's own kind (`crates/app/src/kit/keys.rs`), never a padding of its own.

## No key piles

A list of things to open (related topics, linked facts, files) is rows, not keys. Keys are for actions.

- A row is a square in the thing's color and its name. Rows may wrap as chips, each a well with the thing's square or moon and its name, like the links in a Graph panel (the links in the Graph's panels, `crates/app/src/kit/graph/panels.rs`). The whole row or chip is the click.
- A title wraps; it is never cut with "...". Only the top bar's names give way, as the Top bar section says, and a session's name in a row of a list (Study's Sessions list, a row of the teacher's sheet), which is one line, cut with "…" and shown in full under the pointer.

## Ideas

A press in Ideas does one thing to one named thing, at once (`crates/app/src/derive/ideas.rs`).

- The list names its thing first, by the learner's own name for it (the open problem, the plan's current step, the chat, the deadline the page's large words name, the open file, the space), then at most six rows of what can be done with it now. No groups and no grayed rows: a row that cannot act is left out, as a row whose tool the chat's teacher lacks is (switched off in Settings, no notes folder, or a chat begun in a folder from the terminal, which draws nothing), and Quiz me while a question waits that the learner must answer first, since a pick there goes as a side question, whose turn can ask nothing. A page about no one thing, as the "+" page is, has no Ideas.
- A press on the name row turns the same list into the page's things, the shown one ticked: the chat's own, the nearest four deadlines, the open file, the space with its color square, and last a deadline whose moment has passed. A press on one, Esc or Left turns it back into that thing's rows; Esc there closes the list, and the keys go back to Ideas.
- The name row is a menu row: one line, cut with "…" when the name is long.
- A pick tells the teacher what was asked and on what. Nothing shows on the learner's side but the teacher at work, on the press's own frame; the reply's first sentence names it. In a chat it goes to that chat, beside a question that waits to be answered as typed words go; on a space's page it starts a new chat. A row that starts what a page's key starts (Study, Work on it, Study it, Take a mock…) does what that key does.
- While the teacher works or a chat starts, the Ideas key is inactive in its place, so the keys beside it never move. While the teacher is not connected it shows as always, and a pick waits behind Send's gate, under the connect step.
- A row that needs one more detail ends in "…". It puts the start of the sentence in the box, sending nothing, and leaves the box as typing those words would; or it opens the dialog where the details are picked ("Take a mock…" opens the mock's own).

## Nothing hidden

A feature has a control a learner can see.

- A key, gesture, right-click or hover may repeat a visible control. It is never the only way to something.
- A thing only the teacher makes has its asking control on the page where it will show, drawn before the thing exists.
- Before calling a UI change finished, read the changed screen for a control at rest that reaches each feature it touches.

## Look at the real window


- Before calling a UI change finished, look at it in the real app window at 1440, 1100 and 640 points wide; 640 is the narrowest the window goes.
- Check each state the change touches, scrolled a little and at the scroll end too, for text on text, text under another box, content spilling out of its box and sideways scrolling.
- Anything that sticks out of its own box (a tag, a badge, a pop-up) sits on a layer above what can move under it, or does not stick out at all. Pop-ups go through the popup host (`crates/app/src/kit/popup/`) or a dialog, which no box can clip.
- The layout gate (`crates/app/src/layout_check/`) draws the screens in `screens.rs` as each opens and scrolled, and fails overlapping text, text or a control another box is drawn over, content outside its box or the window, a text cut off, a control under a scrollbar, a hollow box and a page that scrolls into empty room under the last thing it holds. A new screen or state gets an entry there.

## Top bar

The top bar is the one place for a page's own actions and for where the learner is. Its parts are in `crates/app/src/look/quiet/top_bar.rs` and the files of `crates/app/src/look/quiet/top_bar/`.

The bar has no fill of its own. Everything in it is a glass tile 36 points high (`bar_tile_h`), its corners 10, 4 apart, made by `crates/app/src/kit/bar_tile.rs`: a word tile has 14 points each side of its words, an icon tile is a 36 point square with an 18 point icon. On the Mac the window's buttons sit in their housing at the left and the tabs start two gaps after it; the bar's keys end 16 points from the right.

| What | Where | How |
|---|---|---|
| The open spaces | After the window's buttons | `top_bar/tabs.rs`: each tab a tile as wide as its name (room kept for the name in Medium, so its weight moves no other tab), with its tags after the name at the quiet tone, 8 apart: "N New" and the days to the space's nearest deadline still to come ("today", "tomorrow", "3 days"). The open tab leaves its days out while its page says that same deadline in large words: the days shrink and fade on the Zen spring, and the tab's width and every tile after it glide with them in one move, never a jump. On any other page they come back the same way, and under Reduce Motion both happen at once. Tags hide under 1080 points and in a bar too crowded for them, leaving the same way. A name longer than its room fades out over its last 16 points (`crates/app/src/kit/fade_end.rs`), never with a "…", and the whole name is the tab's tip. The open tab is the bar's one lit thing (`top_bar/lit.rs`) and its name is Medium |
| Tabs that do not fit | "N more", after the last shown tab | `top_bar/row.rs` and `derive/bar_tabs.rs`: tabs show in their order while they fit, the open one always; the rest fold into one tile whose menu has a row per folded space, with its days at the end; a pick opens that space |
| A new space, or a closed one again | "+", after the tabs | `plus_tab` (`top_bar/menus.rs`): a square tile; with closed spaces it opens a menu that offers them |
| The column toggles | Left: before the page's words; right: after them (`⌘B`, `⌥⌘B`) | `ctl:head:file-tree` toggles the left Chats and Files rail (or File Tree drawer under 1340 pt); `ctl:head:right-col` toggles the 368 pt right Plan, File and Deadlines column at 960 pt and up. Each is an icon tile, never lit: its column shows whether it is open |
| A page's own actions | The bar's keys, before Menu | `page_actions` (`top_bar/menus.rs`), each a word tile, never lit (a panel's word tells screen readers whether its panel is open); Menu is the same tile; never a row under the bar |
| Where the learner is inside a space | After the lit space tab, on the same lit glass, after a "›" | The crumb (`session_bar_crumb`, `mock_bar_crumb`): shown for a deadline, mock, or a narrow chat under 960 pt; on wide chats (960 pt and up) the chat title and More menu move cleanly into the middle chat header (`reg:lesson:sheet-head`) |
| Find | A word tile, "Find", in the bar on a chat and on the Graph; a space's page has none, since the bar's one magnifier is Search (its chats filter opens with `⌘F`); open, its field takes the place of that page's own words only, so on Files and Graph the space's Edit space stays, and on a lesson every word gives way | `crates/app/src/look/quiet/bar_find.rs` |
| The app's size while it is not 100%, or the page's while a pinch magnifies it | First of the bar's keys, so its coming and going moves no other; on Menu's line when the bar is two lines | `zoom_word`: the number ("125%"), there only while zoomed or magnified; a click goes back to 100% |
| Noise | Inside Menu while Sounds is on, and as a tile before Menu only while playing | `noise_word` and `app_menu`: off at launch, saved nowhere, plays on across pages, hidden while Sounds is off (`crates/app/src/sound/`) |
| Search | A magnifier tile just before the teacher's key, on every page with the bar | `crates/app/src/kit/search.rs`: a sheet under its key (below); `⌘⇧F` opens the same sheet, and the key's tip names it ("Search chats (⌘⇧F)") |
| The teacher | A graduation cap tile just before Menu, on every page with the bar; while the teacher waits on the learner it grows into a tile reading "Needs you" (no dot, no count, no fill, never lit), its words sliding in from under its end on the Zen spring, at once under Reduce Motion; the tabs lay out for its end width so they fold without crossing it. It keeps "Needs you" while its sheet is open, and has no mark for "your turn" (the sheet lists that lesson) | `crates/app/src/kit/teacher_sheet.rs` and `crates/app/src/look/quiet/top_bar/grow.rs`: the teacher's sheet under its key (below); its tip says what the teacher is doing ("Quigley, needs you") |
| A shortcut | Inside the button whose action it is, read from the key registry | `cap` (`crates/app/src/kit/keys.rs`) |

- Every key in the top bar or in a page's own bar (the mock's) is a bar tile from `kit/bar_tile.rs`, and the open tab's lit glass, drawn only by `top_bar/lit.rs`, is the bar's one lit thing; `tests/repo/lit-tab-keys.test.ts` checks both. Inside the lit glass the crumb's words and the `⋮` are rows, clear at rest; a `⋮` shows pressed, never lit, while its menu is open, as every key does while its pop-up is open. A pop-up that hangs from the bar keeps its keys.
- A bar word is there only while it acts or tells something: no status for a thing that is not made yet, and no switched-off key for it (the file pane's Print shows only for a PDF).
- Page tabs (Progress, Files, Graph, Deadlines) and keys inside a card stay on the page.
- Bar words are real buttons or links, never a clickable span: the bar is the window's drag band, and only buttons, links and fields are cut out of it (`crates/app/src/layout_check/window_drag.rs` checks it).
- Crowded, the bar gives way in this order (`crates/app/src/derive/bar_tabs.rs`): first the tabs' names shorten, with their tags kept; then the tabs drop their tags, under 1080 points or wherever the names at their shortest would still not fit; then tabs fold into "N more" from the first that does not fit, the open tab always shown. The names share the room the bar's look counts, which keeps room for the teacher's key to read "Needs you", so no name changes as the teacher starts or stops waiting. They share the shortening by how far each is over its shortest, so the longest gives the most, and the open tab's name shortens only once the others are at theirs; a name's shortest is its room in the compact look, 172 points for the open tab and 132 for the others (152 and 104 beside a lesson's crumb), so a cut name always shows well over four letters. A name changes width by traveling: it follows the window's edge while the window is dragged, and glides on the Zen spring when a tab opens, the look changes or the bar changes form, never in one frame and never turning back. A bar in its compact look takes the wide look again only with 8 points to spare, so a window at the limit keeps its look (`crates/app/src/derive/bar_look.rs`). The open tab's crumb keeps 220 points (280 in the wide look) before other tabs show, and takes any room left over; in less, the crumb's name gives way, then the open tab's name. A crumb's widest name travels between its two sizes on the look's glide as the bar changes look, so what stands after it moves there. The page's words keep their own switch at 1080 points, and Graph's key cap and the open Find field travel between their two sizes on the same glide. A chat in no space keeps the tabs' least room after its crumb, and its crumb's name gives way first.
- The bar's text and controls scale gently with Text size up to `1.25×` (`48..=56 px` per row) and never shrink below 100%. Where one line cannot hold a page's own words, the open tab's whole name with its crumb (the crumb's link at least 24 points), and the teacher's key reading "Needs you", the page's words go on a line above the tabs, Search, the teacher's key and Menu, and the bar is two lines tall. The two switch points are one rule (`two_lines` in `crates/app/src/derive/bar_lines.rs`): a bar on one line takes two where one line no longer holds those; a bar on two lines takes one again only where one line also shows every tab, tag and name as long as two lines show them, with 8 points to spare, so a window at the limit never flickers. So as the window widens it never shows fewer tabs or tags, nor a shorter name, and the bar changes form at most once, and as it narrows the bar changes form at most once. A page or a tab opened, a new window or a change of Text size switches as one line would, so one width may show either form by how the window got there. While the page's words travel between their looks at 1080 points, a bar on two lines keeps them, and two lines taken then switch as one line would once the words rest: a window resized across 1080 points in one step to just above where one line holds may take two lines while those words travel, then go back to one. The bar works this out from the widths it drew on the frame before, with no second layout. Room for "Needs you" is always kept, so the bar's height never changes with what the teacher is doing. The "+" page and Settings have no words of their own and keep one line. The bar moves between its two forms and never jumps: going to two lines it grows while the tabs and the keys after them drop straight down, then the page's words slide right along the first line while the tabs reach left; going back runs in reverse, so no part crosses another (`crates/app/src/look/quiet/top_bar/lines.rs`, each half in 0.22 s on the Zen browser's ease, at once under Reduce Motion). Whatever sits under the bar reads its height from the look's `bar_h` and `bar_h_narrow` (`crates/app/src/look/quiet/tokens.rs`), never a fixed 48 points. A menu from a page's word hangs from that word's line and may cover the line below while it is open. Windows that stay open, the teacher's window and a plugin's window, hang under the whole bar.
- A sheet under its key (`crates/app/src/kit/bar_sheet.rs`) is a sheet the learner works in that hangs from its own tile: it draws the window's background inside itself, one side lined up with its key, and grows down out of the bar in 0.22 s while the page under the bar recedes to 35% with it (one timing for both, `hang_share`); it fades out in 0.11 s. When its rows change, its edge glides to their new height (at once under Reduce Motion), never jumping. Esc and a press outside close it, and a press on the receded page does nothing else; the frame's keys and Follow's moves leave the keys in it. Its key shows pressed, never lit, while it is open. A list in a sheet lights one row at a time, with the menu's cursor and row (`MenuCursor`, `row_frame`), whether the pointer or the arrow keys moved it.
- Before calling a bar change finished, check that no page draws its actions under the bar, and look at the bar at 1440, 1100, 800 and 640 points wide with the longest real names, on a space's page and on a page with words in the bar.

## The teacher's sheet

The teacher's sheet is a sheet under the teacher's key in the top bar (`crates/app/src/kit/teacher_sheet.rs`, its rows in `teacher_sheet_rows.rs`). What it holds and does is in [08.1.2](architecture/08.1.2-the-teachers-round-and-the-sheet.md#the-teachers-sheet).

- It is never a chat or a box. What needs the learner comes first, each a tile with its key (Answer, Open, or Try again beside the × that waves it off); then what runs now; then what the teacher did; Follow is the row at its foot, with its switch.
- A row that goes somewhere closes the sheet and then goes there; the sheet fades out as it was when pressed. Stop, a job's fold and Follow keep it open.
- A row that comes while the sheet is open grows in. A row that leaves goes at once, and the sheet's edge glides to its new height.
- A new thing the teacher says or waits for is a row in the sheet or a notice, never a new mark or a control elsewhere in the bar.
- A notice stands above the corner cards, which never move for it, and floats over what is under it like any pop-up, on the panel's glass made a little darker (black at 26%, where a panel's is 20%) so its close key stays readable over the fog's lightest part; the room a page keeps at its foot is the cards' alone (`crates/app/src/kit/notice.rs`, `crates/app/src/kit/corner_room.rs`). Six kinds of red words take `Tokens::error_ink`, a red made only as light as the panel's floor needs on its glass, so they keep 4.5 to 1 on every background, wash and darkness: a notice's error, a menu's danger row, the teacher's sheet's red lines, the top bar's field error pill, and a mock's Wrong or Partly verdict and its go-over error on its results. Other red words on a panel still use the plain red and are not yet held to that floor.
- What the teacher does in a lesson's turn is the lesson's desk, in the lesson text ([7.1](architecture/07.1-while-the-teacher-works.md)); the sheet then shows only the chat's title and Stop for it.
- What the teacher does while it works outside lessons is also Follow's slip, one line at the page's foot ([8.1.7](architecture/08.1.7-follows-slip.md)): the step it is on (or "Writing reply"), why Follow waits, its count of steps, the list of them, and inline Follow, Back, Stop/Read and Go to controls, shown whether Follow is on or off. The sheet keeps what needs the learner.
- Before calling a change to the sheet finished, look at it with the teacher working, waiting on the learner and with nothing done yet, at 720, 1100, 1440 and 2200 points wide.

## Page layout

Every page, the lesson page included, uses one column and one set of spacing, so nothing moves as the learner goes from page to page. The values live in the look's tokens (`crates/app/src/look/quiet/tokens.rs`). Page files use those tokens, never their own numbers.

| What | Value | Where it applies |
|---|---|---|
| Column | At most 1460 wide, centered, sides 32 (24 when the room is under 900) | Every page |
| Top of a page with a title | 40 from the top bar to the title, or to a deadline's head (its name is in the bar) | Study, a deadline, Settings |
| Page title | 64 (44 when the room is under 900), light | Every page's one h1 |
| Title to what is under it | 32 | Under a page title, and above a second section title on a page (Done or past) |
| Between cards | 24, across and down | Every page; also a tab row to the first card |
| Card | On a sheet, inset 24 on the sides and bottom, 20 on top | Every card with a title or plain content |
| Card head | One 48-point line for the title (28, light) and its key, 12 points above the content | Every card title, and a section title outside a card |
| Card title | 28, light | Every card, section, dialog and pop-up title |
| Heading inside a card | 17, regular | A group's name over its rows in a card, a panel or a dialog, and one choice's or one result's name. A heading takes one of the three title sizes, never a size of its own |
| Dialog | The dialog shell (`crates/app/src/kit/dialog.rs`): the card title, the × alone on a glass tile at the head's right end (`keys::close`), unless the dialog has its own Cancel key (a dialog that saves with its main key, or one that asks to confirm); Cancel sits left of the main key, one padding, the page dimmed under it; 560 wide, or 780 for a list or a document | Every dialog; a picture shown full size covers the page in paper instead |
| Tabs | 17-point words; the lit one on the lit glass (`motion::fill`) | A space's pages, Settings' sections, the parts of an area's full instructions |
| End of a page | 64 under the last card | Every page that scrolls |
| Line length | 75 characters | Sentences and paragraphs outside lesson text |
| Keys | 40 high, the × alone on its tile too (`keys::close`); 48 for a page's main action and the key beside it (`crates/app/src/kit/keys.rs`). No key is smaller, outside the top bar's 36-point tiles. A row in a list (`Key::list_row`) is not a key: it runs its list's full width and keeps its height, at least 30, by the owner's decision. An item chip's words and ×, and a file tree row's More key, count as rows, as tall as what holds them (`crates/app/src/kit/chips.rs`, `crates/app/src/kit/files_tab/tree.rs`). A control inside a row or a field is as tall as what holds it and 40 wide, the glyph unchanged (`Key::held`). A key that sets no height is a key high, and `tests/repo/key-height.test.ts` reads the code for one set smaller | Every key |
| Fields | 40 high (`crates/app/src/kit/field.rs`) | Every field |
| Chips | `crates/app/src/kit/chips.rs`, cut by a 2 px step. A tag is 24 high, 13-point medium words on one line; an item is at least 32 high, 15-point words that wrap. A chip that is a button and opens what it names answers the pointer | A tag: a word that says how the thing beside it stands (Right, New, In use, late, a tab's count). An item: a thing by its name (a linked fact, a rule, a file, a version made) |

- Pages with the same head start their first card at the same height: a space's pages under the tab row, title pages under the title. The lesson page has no head (its title and words sit in the top bar): its step line starts 20 points under the bar, and its text 24 points under the step line, or under the bar when there is none.
- Sheets side by side end on the same line: the shorter one grows to the taller one's foot, and a block alone in a row of two takes the row.
- The width is used, not stretched: wide, a page puts a second block in a side column (Files' recent changes, the Study page's deadlines) or lays its cards and groups in columns (Deadlines, Settings). Fields stay field-sized and keys stay as wide as their words.
- A different kind of object keeps its own numbers and says why: a card with a count block on its edge (a Deadlines row, a Study page row, a deadline's head, the Files head) has no inset where the block is; the Graph picture runs under the tab row; side lists of picks in Settings have an 8-point inset as their rows carry their own; the Study page's back link sits above its title; a deadline's head sheet is at least as tall as its days block, with the page's main keys at its end.
- Every chat and lesson sits inside its space's 3-column workspace (`LessonPage`, `crates/app/src/frame/lesson_workspace.rs`); an unsorted chat, from before every chat had a space, reads alone with no side columns, and its foot says "This chat is read-only." beside a "Move to a space" key. Its writing keys (a waiting question's choices, Skip, Stuck? and Answer; a checkpoint's Continue; a pinned problem's choice rows and Return; End plan) show switched off, in the look they have while the teacher works. [5.2](architecture/05.2-the-lesson-page.md) says how the code places each part.

  | Workspace width | Columns | Chat stream, checks, and right column |
  |---|---|---|
  | 1340 points or more (3-column) | Left rail (296 pt, Chats and Files), fluid middle chat or overview sheet, right column (368 pt, `Plan / File / Deadlines` switcher) | Chat title and More sit in the middle chat header (`reg:lesson:sheet-head`); active checks render inline inside the reading column; clicking a file or citation opens the warm-paper `File` tab in the right column without changing middle-sheet width |
  | 960 to 1339 points (2-column) | Fluid middle sheet and right column (368 pt) | Left Chats and Files rail collapses into the `⌘B` drawer; middle chat header and right `Plan / File / Deadlines` column stay visible |
  | Under 960 points (1-column narrow) | Single fluid middle column | Top bar shows the lit session crumb (`ctl:head:title`, `ctl:head:more`); a compact top `Plan` bar replaces the right column; the reading column stays pinned above the foot composer |

  - Sheets side by side end on one line. The reading column (`scroll:lesson:column`) is the one scroll in the chat sheet, with edge fades on `surface.sheet`; "Latest" stands over the foot composer when scrolled up.
  - One always-chat foot composer (`"Ask anything"`, `ctl:lesson:send`), with `+` (attach pictures or PDFs) and then Ideas at the left of its keys (inactive in its place while the teacher works), model picker, Stop while busy, and one `Send` key that always sends `ChatInput::Text` or steers a running reply and never grades a check card. In a window under 700 points tall an empty foot composer lays its field and keys on one line, and takes its two lines back once something is typed or attached.
  - Active checks (`reg:lesson:check-card`) render inline in the reading stream as borderless `surface.raised` cards carrying their own prompt, choices (or `"Your answer"` input or code editor), `"How sure?"` 1 to 5 picker, `"Stuck?"` menu (`I don't know`, `Give me a hint`, `Make it simpler`), `Skip`, and `Answer`. Active check cards are cull-pinned so scrolling up never drops in-progress answers. Answering or skipping smoothly collapses the card via shared `glide("check:{tool_call_id}")` into a compact 44 pt `Block::Answered` row; `Skip` settles in quiet neutral ink with zero red or green flash.
  - Exactly one control is the lit tile at any instant (`BrightKey` priority: `Allow` > `Send` > `Answer` > `Continue` > `Retry`), cross-fading in 110 ms when typing in `"Ask anything"` quiets `Answer` or `Continue` and lights `Send`.
  - When a study plan runs, the right column shows the stationary 40 pt mode switcher (`Plan <done/total>`, `File` when open, `Deadlines` with an urgent badge only within 7 days), above the hug-content `Plan` card (vertical step rows, optional `Plan map`, and permanent `End plan`) and a separate hug-content `Kept` takeaways card below it (hidden when empty).
  - An open problem still uses its `Left` card at wide widths or `Pinned` folded strip at narrow widths (`Whole problem` / `Less`, `As printed`, `Enlarge`), and `Discard problem` stays in the More menu.
  - An empty session opens directly on the chat sheet with its foot composer ready without a separate start sheet.
  - On a sheet, a pressable plate (a choice, an answered question's card) takes the raised key fill of a key on a sheet; a block set into the sheet and not pressed (a figure, diagram, printed page, code block, typed answer, review card, Allow card, note page) takes the sheet's well fill. The learner's own lines stay tonal bubbles at the right up to 82% of the column.
  - The text: steps 40 apart; a step's heading (its number on a block of the space's color, then its name) shows only when the page holds more than one step. File citations render as inline chips (`Slide 12`) that illuminate the matching warm-paper PDF page header in the right `File` tab on hover (`110 ms`) and jump there on click.
  - What is asked is the largest text on the card: a short written question is 28 points (24 in a short window), a choice or long question 22, with one kind tag beside it. Choices are notched plates 56 points tall for one line; up to four short ones stand side by side, and the picked one is lit while open. "How sure?" names the picked level in words. A code question's editor is 232 points tall.
- The "+" page shows only while no space is open: "There is no space yet." and an "Add a space" key that opens the same dialog as the "+" tab. While every space is closed it says "Every space is closed." instead, over one row per closed space (its color square, its name and "Reopen"), which reopens it as the "+" tab's menu does. While a chat is in no space, an "Unsorted chats" key beside Add a space opens the same list as the Menu's row. The sign-in card a space's Ask box shows sits above the words while the teacher needs it. Once a space is open the window leaves it for the start page (the last space, else the first open one).
- A space's page (`crates/app/src/kit/space_page/`, placed by `crates/app/src/derive/space_page.rs`) is large words on the fog at the left and one glass panel at the right, in the same layout for every space.
  - The large words say the nearest deadline still to come and its day, then "You are N% ready" in quiet words; with no readiness known, that line is not there. The teacher's note on the space follows as one quiet line, cut with its whole text in its tip. Only when the note is longer than its line does the line end in "…" and a 40-point glass tile with a chevron (a Tab stop named "Show the whole note", then "Show less"): pressing it unfolds the whole note in place, the chevron turns, and what is under it travels down in one glide; pressing again folds it. The fold is not kept: a space's page arrives with the note folded. Up to three more deadlines follow as rows, then "N more", which shows the rest in place, and the rows travel when the note comes or goes. A deadline row opens the deadline's page.
  - A space with no deadline shows its name, a quiet line with the teacher's note or else when it was last worked in, and Add a deadline. An empty space (no chat, file or deadline) asks "What are you working toward?" with Add a deadline and Add files.
  - The panel holds the lesson tile (the lesson to go on with, the view's one bright key), the Ask box, a Quick check row while questions are due, and the Chats and files row. While a Quick check is open, the lesson tile is a plain tile. While the Ask box is the panel's only part (an empty space), the two are one surface: the box draws no frame of its own on the panel's glass, and the change to and from the framed form travels.
  - Under 1200 points the words sit over the panel in one column. From 1600 to 2000 points the page grows one size, about 1.17, as far as the window's height allows. A page taller than its window scrolls.
  - The page lays out in the room above the lasting corner cards, so no card lies over a key of it, and its parts travel as a card comes or goes. A panel part that comes or goes while the page rests (a lesson the teacher makes or one finished, Quick check when its last review is done) glides, and the parts under it travel one way. On a tab switch the room and the panel's parts move with the words as one move, from where each was drawn. A part on its way out keeps its words, its count and its name until it is gone.
  - Chats and files is a sheet over the page (`crates/app/src/kit/chats_files_sheet.rs`): Back, its name and a Find field across its head, the page behind it receding as under a dialog, Esc or a press outside closing it. Its chats and files sit in two columns where the sheet is wide enough, else one over the other. A file pressed in it opens in a pane with a close key, and the sheet closes. On a page 992 points wide or wider the pane stands at the window's right and the page moves over to make room. On a narrower page the pane covers the whole page under the top bar, with the page's margins: the page behind it is hidden and takes no press and no Tab, the focus goes into the pane, and Esc or the × closes it and gives the focus back to the key that opened the sheet. ⌘N, Study in the app's menu and the sheet's New chat close it the same way before they focus the Ask box, from whatever page they start. The pane travels in from the right and out the same way, and a page resized across 992 moves it between the two places in one glide (`crates/app/src/derive/space_page.rs`, `file_pane`).
- Only screens that are one centered box (onboarding, dialogs, Not found) stay centered.
- The layout gate reports the lesson's writing row outside the lesson's window at any width, and two neighboring sheets in a page's column at the wrong gap. What the learner pans may be partly out of view without being reported as hidden.
- A page works in a window 480 points wide. No column has a fixed width that starves its neighbor: it gives way, or the columns go one over the other (Settings' list of picks over its sheet under 760). A panel beside a lesson (the Document panel) covers the lesson where the lesson would keep under 480 points beside it, and Close brings the lesson back as it was.
- A row of words with keys at its end (a session row, the Files head) drops the keys under the words where the words would be squeezed, never shortening a name to make room for a key.
- A tab row stays on one line: too narrow for its tabs, they scroll sideways with the lit tab kept in view and a cut end dissolved in the dither, so the page under them never moves down. The top bar's tabs fold into "N more" instead, as its section says.
- The learner types to the teacher in the overview composer on a space's page, or in a session's own box, and nowhere else. The teacher's sheet is never a box. A key on another page that asks the teacher opens the teacher's sheet over that page, so the learner watches the steps, and the sheet's row for the chat it made (Answer while it waits, its reply once it came, Open if its turn did not go through) opens that chat on `LessonPage` ([8.1.8](architecture/08.1.8-the-ask-pages-chat.md)).
- A view that fits its content (an enlarged diagram or figure) fits it again when its room changes, until the learner moves the view.
- Before calling a page change finished, look at it at 1512, 1100 and 640 points wide.

## Motion and waiting

The app moves in one register, quick and quiet. The moves are in `moves()` of `crates/app/src/look/quiet/tokens.rs`; the shared mechanics are in `crates/app/src/motion/`.

- Motion is part of every UI change, built in the same change without being asked: for each new or changed thing, decide how it arrives, leaves, changes size, swaps what it holds, and answers the pointer and a press. Nothing pops in, vanishes or snaps. A UI change is finished only when its motion has been filmed and watched frame by frame; pictures of it at rest are not enough.
- The timings are 100 ms (a tone or a press, on the curve CSS calls `ease`), 110 ms (fast), 160, 220 (slow), 420 (page) and 600 ms (the words' color between spaces). Things arrive on the curve (0.2, 0, 0, 1) and leave on (0.4, 0, 1, 1). Code takes a move from `moves()` and never writes its own.
- Things enter in 160 ms and leave in 110 ms. A leaving thing is held on screen until its exit has played; nothing pops away. While it leaves it takes no click or focus.
- A row or a card that leaves a list fades out in its place; one that joins after the list first drew steps in. An error line under a form or a key rises in (`crates/app/src/kit/error_line.rs`), again with new words, and fades out with its last words; a question that asks before something is lost rises in where it asks.
- Anything that replaces part of a page appears stepped (`stepped_list`, `crates/app/src/kit/pencil.rs`), top to bottom, one thing moving at a time. A teacher's reply is drawn as it is written, with the writing mark at its end.
- A page change is the one large move (420 ms): the pages are sheets lying side by side (`crates/app/src/motion/travel.rs`). A still copy of the old page leaves while the new one arrives.

  | From, to | The window travels |
  |---|---|
  | A space, what the + reaches, Settings | Sideways, in the order of the top bar; from one space's page to another's the page stays and its words slide (below) |
  | A space's tabs | Sideways under the space's head, in the order of the tabs; the head stays still |
  | To a deeper page (a deadline's page or the start page, then a lesson or a mock) | The deeper page is laid on top from the bottom edge |
  | Back from a deeper page | That sheet is taken off, downward |
  | Settings sections, a mock's questions, a mock's screens (waiting, answering, results) | Sideways, in their order |
  | An area's full instructions in Settings | Laid on top from the bottom edge, and taken off downward |

- A new page takes its place in `crates/app/src/motion/travel.rs` (its depth and its column). A page never animates its own arrival.
- A page that has to be read before it shows keeps the old page until it is read, so the click is answered at once, and a key that starts or reopens a lesson stays busy until the page shows.
- The lit one of a row of tabs is marked by one box that slides to it (`crates/app/src/motion/fill.rs`): the lit glass under the lit tab of a space's tabs, of Settings and of the right switcher, and a white 14% fill under the picked one of a segmented pick. A tab never draws its own lit background.
- A change to another kind of background fades from the old one in 0.42 s (`moves.backdrop`, `Leaving` in `crates/app/src/look/mod.rs`). The background of the window's first frame, and a color or a darkness being dragged, are there on the same frame; a saved picture is read after that frame, so it fades in over the fog. A second change before a fade is half done keeps fading from the same old background. Under Reduce Motion the fade takes 0.1 s.
- The top bar's lit glass glides to a newly opened tab on the Zen spring (`crates/app/src/motion/spring.rs`: critically damped, one swing in 0.30 s, at rest within 0.6 s), each edge moving one way and never past the tab. It aims at where the tab comes to rest, so tags and a `⋮` that come and go on tabs before it never turn it back. It is drawn on its own while it glides and is part of its tab at rest; the clicked name turns Medium on the click's own frame. When tabs fold or unfold, every tile of the row travels to its new place on the same spring, all starting together, so none jumps or crosses another. A tile that joins the row rides in from the end of the tile before it, and a tile is drawn only up to the next one and the row's end, so it is uncovered as the row moves out of its way, and a window narrowing faster than the tiles travel never draws one over Search. A tile that leaves the row, a tab that folds or "N more" once every tab shows, rides out the same way: it goes to where the tile before it ends, and the tiles after it cover it. While the bar moves to two lines, the row's line keeps its one-line room until it has dropped, so the row keeps the tabs it showed before the move and cuts what does not fit yet at its end, rather than fold a tab the second line shows again. Under Reduce Motion the glass and the tiles are there at once.
- A press adds white to the part's fill and squeezes the whole part, words with it, about its center to 0.985, every key alike, in 100 ms, and back in 100 ms. Nothing sinks, and layout, hit areas and neighbors never move. Under Reduce Motion the tone changes and the scale does not.
- Under the pointer a thing answers before it is pressed, in 100 ms: a tile takes white 10% over its fill and its rim brightens, a row in a list that is clear at rest takes white 10%, and a well keeps its black and takes the white over it. Nothing rises or moves under the pointer. What responds keeps its hit box anchored with no layout shift.
- A check box's mark set after the box first drew is drawn in left to right in four steps, in 160 ms; taken away, it goes at once.
- A page's own words in the top bar fade in with the page.
- From one space's page to another's, the words that differ slide (`crates/app/src/motion/words.rs`): the old words travel 24 points out and fade while the new ones travel 24 points in from the same side, together, on the Zen spring, at rest in about 0.3 s. Both are drawn on every frame, so no frame is empty, and what is the same on both pages holds still. A panel part only one page has fades and closes up with the words, and the panel centers again on the same frames, so what is under it travels one way (`crates/app/src/kit/space_page/panel.rs`). Under Reduce Motion the words cross-fade in 0.1 s and nothing travels.
- When a space's page changes between its one-column and side-by-side layouts, its parts travel to their new places on the Zen spring, on paths that never cross, and are at their places at once under Reduce Motion (`crates/app/src/layout_check/space_page_motion.rs`).
- The Chats and files sheet rises 8 points and fades in as a dialog does, and fades out when it closes.
- Switching between `Plan`, `File`, and `Deadlines` inside the fixed 368 pt right column settles the new body into place without blanking (160 ms opacity 0.45 to 1.0 and 4 to 0 pt top settle) while the switcher pill glides via `motion::fill::sliding`, so the middle chat sheet width and passage line breaks never shift. Toggling the right column (`⌥⌘B`) glides its width smoothly between 368 pt and 0 pt over 220 ms. Ending a plan fades out the `Plan` tab while `motion::inert` blocks clicks.
- In-stream check cards share the `glide("check:{tool_call_id}")` height box with their settled `Block::Answered` row so submitting or skipping collapses cleanly over 220 ms from ~340 pt to 44 pt without scrolling jumps. Right and Wrong verdicts play a 220 ms inverse flash plus 9-step `print_reveal`; `Skip` folds quietly to its neutral `Skipped` row with zero red or green flash. Typing in `"Ask anything"` cross-fades the bright primary fill from `Answer` or `Continue` to `Send` in 110 ms.
- Every motion above is verified frame by frame at `t = 0, 110, 220 ms` and at rest (`frames_asked_at_rest == 0`) in `crates/app/src/layout_check/screens_chat_first_shots/motion.rs` and `reduced_motion.rs`.
- The Graph's panel floats at the picture's left, 600 wide, on a room 1000 or more wide: the picture keeps its layout, and the camera flies the picked topic into the free room beside the panel. On a narrower room the panel docks under the picture as a slip, and on a room under 470 tall it takes the picture's place. The constellation is drawn straight on the window's background, with no grid.
- The Graph slip travels in from past the room's foot by its own height (220 to 320 ms by height) and leaves the same way (110 to 160 ms), cut at the room's foot so it never draws over the foot line; a panel shown alone does the same from the room's foot. The panel is laid over the picture and taken off it: the picture stays drawn under a panel in its place until the panel has arrived, then fades out, and it takes the whole room with its fade the moment a panel starts to leave, so no frame shows an empty room. A panel that moves between the slip and the picture's place keeps its sheet, whose top edge travels between the two places. A panel that replaces another keeps the slip: its edge glides to the new height and uncovers the new panel, whose blocks step in top to bottom; a panel that grows in place ("N more") rides its edge up and its new rows come up from the foot. Under a docked slip the picture re-fits once to the final height; beside a floating panel it never re-fits. An opened fact's moon fades in (160 ms), link chips step in left to right 20 ms apart and a topic's moons 15 ms apart, the last of a row by 160 ms. A panel there at first render is simply there.
- The Graph's All facts is a sheet with the dialogs' motion. Its foot glides open with the first pick, glides shut when none is picked, and grows in place into the question before a delete (220 ms), and the list above it gives way; the line on a fact a picked fact builds on fades in over 160 ms. The fact panel's Delete grows the same question out of the panel's foot, which stays in sight while the fact above it scrolls.
- Follow's slip travels like the Graph slip (`crates/app/src/motion/travel.rs`), up from past the window's foot and down again, while the page's foot glides with it; up at the window's first read of a live round, it and the page's room are simply there. Its words and count step in when they change, its list folds (`crates/app/src/kit/fold.rs`), and a lit mark fades in over 160 ms and out over 110 ms.
- A new keyframe needs a reason the existing ones can't serve.
- Every animation has a reduced-motion switch, kept in one place (`crates/app/src/motion/mod.rs`): a place, size or offset is at its end at once, and a tone (an opacity or a color) still fades, briefly. Code that moves things or waits for a move asks `cx.reduce_motion()` first.
- A wait while data is read is a placeholder (`crates/app/src/kit/placeholder.rs`): blocks in the size of what comes, shown only after the read has waited a moment, and pulsing as one. What replaces a wait the learner saw inside a page that is already shown steps in; what was there at first render never animates, and neither does a page's first content after its own wait, since a page opens at rest.
- A failed load rises in (`crates/app/src/kit/error_line.rs`).
- Three moments print their rows top to bottom (`print_reveal`, `crates/app/src/kit/pencil.rs`): the verdict on an answer just given, the Done stamp on a deadline just ticked (with the done sound), and the line that says the lesson is over. Each is named where the thing happens (an answer sent, Mark done pressed, the lesson's end arriving) and stays named for 840 ms (`MOMENT_MS`, `crates/app/src/kit/deadlines/cards.rs`). A mark first drawn while its thing is named prints once and ends its own print; all three use it. Whatever is drawn without that is at rest: a page that opens, a window resized, a row redrawn. A fourth moment needs a reason these three don't cover.
- A page opens at rest: after it first shows, nothing in it moves, arrives or changes size by itself. What the first drawing needs is read before it: the page's data (the active space's record, progress and sheets are read once for the window, in the frame) and stored state (a draft, an open panel, a dragged width) when the page is made.
- A wait has the shape of what comes, at the place it will appear, and shows objects (the lesson's desk shows the page of the file the teacher reads as paper), not skeleton bars. It has one live element. A wait for the teacher says in plain words what it does: the lesson's desk has one sentence and the teacher's steps ([7.1](architecture/07.1-while-the-teacher-works.md)).
- Before calling a waiting state finished, reload a lesson mid-wait at 1440, 1100 and 640 points wide: it shows without motion, in place, and nothing jumps as the reply's words come or when the turn ends.

## Shape

The look is glass. The window shows the background picked in Settings, Appearance (the gray fog picture, the Mac's blurred desktop, the learner's own picture, or a plain color held dark) under a black layer, 30% to start and 6 to 60%, which the page calls Darkness. 6% is the least because it is the lowest whole percent at which full words, in any space's color, keep their floor below on the fog in any color, the desktop and a picture (`DARKNESS_LEAST` in `crates/core/src/records/settings_look.rs`). Where quiet words would miss it, they are lifted just enough to keep it (`words_on` in `crates/app/src/look/quiet/tokens.rs`), never past full words, and full words where the lift falls short; from the start darkness, 30%, up they are as the tiers below say. The fog is washed in one color the learner picks under its tile (the first space color to start, held at the space colors' lightness); the desktop, a picture and a plain color stay as they are. No background follows the open space (`crates/app/src/kit/backdrop.rs`, `crates/app/src/look/ground.rs`). Every surface is white or black at an alpha over that, so what is behind a part shows through it. The look's glass parts are named in `GlassLooks` (`crates/app/src/look/glass.rs`) and painted by `crates/app/src/kit/glass.rs`. There is one look for everyone: no light theme.

| Thing | Drawn by | Glass | Corner |
|---|---|---|---|
| A box on the page, a column or pane beside it, a sheet | `kit/sheet.rs`, `glass.panel` | Black 20%, a rim that fades from white 18% at the top to 5% at the foot, one soft shadow | 22 |
| A pop-up, a menu, a dialog | The popup host (`kit/popup/`), `kit/dialog.rs` | The panel's glass over a copy of the window's own background drawn inside it | 18, at all four corners, also where it hangs from a bar |
| A key with words, a tab, a card set into a sheet | `kit/keys.rs`, `kit/key_ranks.rs`, `glass.tile` | White 7%, rim 12% to 3% | 10 |
| The lit one: the open tab, the picked choice, a view's bright key, a step's number | `glass.lit` | White 14.5% and a trace of the space's color, rim 28% to 8% | 10 |
| A row in a list | `kit/menu.rs`, keys of kind `Row` and `Bar` | Clear at rest; white 10% under the pointer | 12 |
| A field, a block set into a sheet and not pressed, the Ask box | `field.rs`, `glass.well`, `kit/sheet.rs` (`inset`) | Black 20%; black 30% with a rim from white 32% to 10% while it holds the keyboard | 13 (a field 10) |
| A small mark, a space's color square, a chip | `tokens.radius.square`, `tokens.radius.mark_key` | | 3 and 5 |

- A corner is a rung of `Radii` (`crates/app/src/look/tokens.rs`), never a number written where it is drawn. Zero is only for a key that is flush with a bar.
- A part that opens over words (a menu, a dialog, a cover over a lesson) draws the window's background inside itself, so nothing beneath shows through it (`glass::over_words`). A dialog also makes the page below it recede to 35% (`kit::backdrop::veil` at `RECEDE`); the top bar stays as it is.
- A box that hides nothing is only a glass box (`glass::backdrop`). A `.bg` of a surface token is never a cover: surfaces are see-through.
- No tile, key or row is filled with a space's color or a status color. A status color goes on words, and a verdict chip is its color's 16% wash with the words in the full color.
- No key or bar word is bare words: a word key is a tile, and a list row is lit by the pointer.
- A pop-up that meets the top bar or the window's edge is flush with that edge, its corners still round.
- A pop-up opened from a key in a bar hangs from it (`menu::hanging` and `popup::hanging_card`): it starts at the lower edge of the bar, or of the bar's line, that holds the key, one side lined up with the key, round at all four corners. The layout gate's rule 13 checks the edge and the side.
- A floating pop-up never covers the key that opened it: with no room under the key it opens 4 points above it. The layout gate's rule 14 checks it.
- A floating pop-up from a key below the bars never covers a bar or the window's buttons: its room above the key ends at the lowest bar, and what is taller than its room scrolls inside it (`popup::surface`). The layout gate's rule 16 checks it.
- A floating pop-up picks its side once per opening and keeps it until it closes, so only its height changes while it is open, down to its head and two rows. When even those no longer fit on its side and the other side has more room, it turns; with room for them on neither side, it keeps the roomier side and may cover its key. One whose list changes while it is open, as Ideas does, picks its side for its longest list (`HostSpec::tallest`), so a longer list never lands squeezed on the side it opened on.
- A menu row is words only, 40 points tall with 12-point sides (`MENU_ITEM`): a space's color marker before the words where the row names a space, or the left chevron of a list's way back out of a deeper list, and at most one thing after them (the shortcut on a key cap, a quiet word, or the picked row's check). No row is lit when a menu opens, apart from the picked row, which keeps the lit tone and a check; the pointer or an arrow key lights one.
- A shortcut is drawn on key caps: in a menu row as one cap (`KeyHint`), in the Keyboard shortcuts list as one cap per key.
- On the Mac the window's three buttons sit in a glass housing in the top bar's gutter (`look/quiet/top_bar/housing.rs`): 36 tall, its ends half circles centered on the first and last button, so the room beside the buttons is the same on both sides. The gaps beside it still drag the window.
- The only 1 px line is a glass rim. Any other line is 2 px or it is not there; what a line would hold apart is held apart by tone or by room.
- Every icon across the interface renders through one smooth vector icon set (`crates/app/src/kit/icons.rs` and `crates/app/src/kit/pixel_icon.rs`) at uniform stroke weight and optical scale.
- A scrolling box ends hard over glass (`crates/app/src/kit/scroll_edges.rs`): there is no flat color to fade into. An end that hides only the box's own room at its top or foot is the same (`EndRoom`).
- A clipped box cuts what sticks out of it. The clip lifts while keyboard focus is inside, so the focus ring shows whole. A box that holds something that hangs past its edge (the code editor's hints) stays square.
- A color is picked in the color part (`crates/app/src/kit/color_part.rs`): a Hue strip and a Strength strip at a lightness the app holds, drawn bright even where the color picked is held dark (a plain background). Strength runs from gray to the strongest color a screen shows at that hue, so its whole length is of use and its knob keeps its place when the hue changes. Each is drawn 28 high and pressed across a key's height that reaches into the room around it, and for a space the eight space colors as quick picks, each a 40-point glass tile holding a square of its color. A space's color is set only here, from the Color row of its tab's menu; Edit space holds no color. Each strip sits under its name. While a strip is dragged the window follows on the same frame; the pick is saved when the strip is let go, clicked or stepped with the arrow keys.
- A slider (`crates/app/src/kit/slider.rs`) marks only the stops worth naming on a long scale. A slider whose value redraws the window (the darkness) shows each stop while dragged and saves once, when let go. A slider is moved by its knob, a press on its track or the arrow keys. Text size resizes the whole app, so a drag moves only its knob and its number, and the app takes the size when the knob is let go.
- A slider and a color strip share one knob (`crates/app/src/kit/knob.rs`): round, with a white ring, a soft halo under the pointer and a slightly smaller knob while held. A press on the knob keeps the place it was grabbed at, so the knob never hops under the pointer. A drag follows the pointer anywhere in the window, off the control too, until the button is let go.
- A field wears no outer ring. While it holds the keyboard, clicked or reached by Tab, it darkens to black 30% and its rim comes up, in 110 ms, keeping its size.

## Type

Interface words, every heading, and dates, clocks and counts are set in Geist (Light, Regular and Medium), lesson reading prose uses Literata, and code uses Monaspace Neon.

- Lesson text is the reading size (17 px at 100%) in the body ink. Interface words are 15 px or smaller, the name of a thing and the one sentence a dialog says are 17, and large display text is light Geist (a page's title, a card's title, `text-ask`), with primary action labels medium. A lesson's own question is reading text and keeps its sizes (Page layout). Nothing in the interface is heavier than medium.
- Numerals match their role: lining proportional figures in interface controls, old-style proportional figures in Literata reading prose, and tabular lining figures in counts, dates, timers and code so digits align in columns.
- Words are the open space's color mixed into white (12% of the space's color, 88% white), which glides between spaces (`crates/app/src/look/tint.rs`). The tiers are `one` and `body` at 90%, `two` and `three` at 70%, `four` at 45% and `max` at 100%. Quiet words are 70% rather than 60% so they stay readable over the lightest fog from the start darkness, 30%, up. No word sits on a solid space color. Two floors hold, both measured by the layout gate (`crates/app/src/layout_check/hover_contrast.rs`), on the page as seen for the background picked: the fog's lightest gray (the services dim a picture until its lightest pixel is no lighter, `FOG_LIGHTEST_GRAY`), or the plain color, under the darkness, and for the fog under its wash in any color (`crates/app/src/layout_check/screens_appearance.rs`):

| Where the words are | Contrast floor | Why |
|---|---|---|
| On a glass panel: a panel, a sheet, a menu, a pop-up, a dialog, a notice (`PANEL_WORDS_FLOOR`) | 4.5 | The panel darkens the fog under it. A later change to a tone cannot lower this quietly. |
| Straight on the fog, or on a lit tile under the pointer, open or pressed: the bar, a tab (`WORDS_FLOOR`) | 2.8 | The owner keeps the picked fog and the 30% darkness, and the fog's lightest patches are where words measure lowest. |
- No small grey label: a line the learner needs is the `ui` role even when it is quiet, and one that says what is already clear is cut. Only code and compact key caps may be small.
- Every text size is a rung of the ladder in `TypeScale` (`crates/app/src/look/tokens.rs`). A component never sets a size, a line height, a corner or a timing of its own. Text from 30 px up is a display role of the same ladder (`ask`, `large`, `mark`, `page_title`): a count block's numeral and the wordmark take one, never a size of their own.

| Role | Size | For |
|---|---|---|
| `small` | 13 | A key's shortcut mark, a page number, code |
| `ui` | 15 | Interface words: rows, fields, keys |
| `section` | 17 | The name of a thing in a row or tile, a tab, a big key's legend, the sentence a dialog or an empty box says |
| `title` | 22 | A long question, a space's signature, the one line of a box that holds only it (a failed load, a mock being written) |
| `display` | 28 | A card's title |
| `ask` | 34 | What is asked and a mock's score, set light |
| `large` | 56 | A space's page's large words, set light: its nearest deadline and its day, its name, or the question an empty space asks |

- The sizes are `TypeScale` roles, so a size is a role and never a number: `ui` and `section` leave the line height to their box, and a key takes `key`. A role added to the ladder is added in `crates/app/src/look/tokens.rs` and `crates/app/src/look/quiet/tokens.rs` together.
- Settings, Appearance, Reading font changes lesson text only; the interface stays Geist.
- Dates, clocks and counts are 14 px Geist Regular with tabular figures (`Role::Count`), so a changing count holds still; code and the agent's screen stay in Monaspace Neon.
- Interface words are never italic, since Geist has none. Words the learner reads keep Literata's italic (teacher notes, `Role::Note`).
- A space has a second ink, its own color mixed half into white so it reads on the fog (`Tokens::spot`). It goes on small things only: quiet counts and dates, a source mark's number, a link's underline, the caret of a typing box, and a subtle wash on selected text. A space's color is carried by the window's tint, never by a fill.
- Keys are glass tiles, and a view's one main action is the only lit one, in a space or not, on a page or in a dialog. Any key whose pop-up is open shows pressed, never lit (the pop-up's host tells the key it is open). An on/off key that is on shows the same pressed look (`Key::on`); lit is only for the one main action of a view. When two actions are open at once, the lit one finishes what the learner is doing now: Use folder while a folder's path is typed, Send while the sign-in asks for its code. A corner notice (an update, a space check, an overdue deadline) comes to the learner, so its keys are plain tiles and the page keeps its lit key. A dialog whose one action deletes shows the danger tile and no lit key. A row in a list never holds the lit tile; its keys are plain tiles:

| Rank | Key kind | Look | For |
|---|---|---|---|
| Main | `keys::main`: `KeyKind::Tile` with `selected(true)` | The lit tile (`glass.lit`), rimmed | A view's one main action |
| Danger | `KeyKind::Danger` | A deep red glass tile | The key that deletes |
| Secondary | `KeyKind::Tile` | The glass tile | A view's other actions |
| Quiet | `KeyKind::Quiet` | A filled tile with no rim (`glass.card`), one tone step lighter than its surface | A lesser action, and one that repeats on every row or card (a deadline's "Mark done") |
| Row | `KeyKind::Row`, `Bar` | Clear at rest, white 10% under the pointer | A row in a list, a crumb's word or a `⋮` on the top bar's lit glass, a word of the menu row (`Bar` also keeps the window draggable and opens its tip under the bar) |
| Bar tile | `KeyKind::BarTile`, made only by `kit/bar_tile.rs` | The glass tile, never lit | Every tile of the top bar; the open tab carries the lit glass under its tile. Like `Bar` it keeps the window draggable and opens its tip under the bar |

- A key's own color comes from its kind, never from a fill, edge or corner set at the key; a fill set at a key is read as "lit".
- A key takes its size from its kind (`crates/app/src/kit/keys.rs`): the key, 40 high, also in a row, a line of text or a card's corner (`snug()` gives it a quiet key's narrower sides), or the big key for a page's main action. The × that closes a notice, a corner pop-up, a side panel or a dialog, or clears a field, is the same 40-point tile (`keys::close`). The × that ends an item chip keeps its small glyph and answers across the chip's height and a key's width (`chips::remove_key`). A new key never gets a height, padding or font size of its own; a key that holds only a glyph is square at its size.
- Before calling a UI change finished, check that a new key uses one of those sizes and that no interface text is set at lesson text's size and weight.
