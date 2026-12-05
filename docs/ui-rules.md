# UI rules

Read before building or changing any screen, control, pop-up or label. Each rule ends with the check to run before calling the change finished. The app's screens are checked by its layout gate (`crates/app/src/layout_check/`, [checks.md](checks.md)).

## Crafted, not just working

A UI change must fit the app as if it was always there. Working is not finished.

- Before building, work out the whole interaction: where it opens, its size, what it covers or moves, how it closes, every state.
- A new part never squeezes or splits what the learner is working on.
- Size follows content. Nothing small floats in a big empty box. A control sits beside what it acts on.
- A box with nothing in it is not drawn. A column appears with its first thing (the cheat sheet's chat column, once something is asked). The layout gate fails a hollow box.
- Before showing the owner, look at each state in the real window as the owner would. Fix anything you would not call good.

## Say it once

- Each fact shows in one place. No status, name, instruction or count repeated in a second label, sentence or chip visible at the same time.
- A sentence never repeats the label of the button beside it.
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
- A title wraps; it is never cut with "...". Only the top bar's names give way, as the Top bar section says, and a session's name in a row of a list (Study's Sessions list, Activity's asked rows), which is one line, cut with "…" and shown in full under the pointer.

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

The top bar is the one place for a page's own actions and for where the learner is. Its parts are in `crates/app/src/look/quiet/top_bar.rs` and `crates/app/src/look/quiet/top_bar/menus.rs`.

| What | Where | How |
|---|---|---|
| A page's own actions | The bar's right side, before Menu | `page_actions` (`top_bar/menus.rs`), each a flat word as tall as the bar, a block of the bar's ink while its panel is open; Menu is the same word; never a row under the bar |
| Where the learner is inside a space | After the lit space tab, on its block of the space's color, after a "›" | The crumb (`lesson_bar_crumb`, `mock_bar_crumb`, `cheat_sheet_bar_crumb`): a lesson's title, a deadline's name, "Cheat sheet" |
| Find | A magnifying glass in the bar, on every page that can find; open, its field takes the place of that page's own words only, so on Files and Graph the space's Edit space stays, and on a lesson every word gives way | `crates/app/src/look/quiet/bar_find.rs` |
| The app's size while it is not 100%, or the page's while a pinch magnifies it | Before Menu, on Menu's line when the bar is two lines | `zoom_word`: the number ("125%"), there only while zoomed or magnified; a click goes back to 100% |
| Noise | Before Menu, on Menu's line when the bar is two lines, and at the right end of the mock's own bar | `noise_word`: a flat word, a block of the bar's ink while the noise plays; gone while Sounds is off. The noise is made in the app (`crates/app/src/sound/`), plays on across pages, is off at every launch and is saved nowhere |
| A shortcut | Inside the button whose action it is, read from the key registry | `cap` (`crates/app/src/kit/keys.rs`) |

- No plate key in the top bar or in a page's own bar (the mock's): every word there is flat like the tabs. The layout gate fails a key in a bar. A pop-up that hangs from the bar keeps its keys.
- A bar word is there only while it acts or tells something: no status for a thing that is not made yet, and no switched-off key for it (the cheat sheet's Show in Finder and Print show once the sheet is made).
- Page tabs (Progress, Files, Graph, Deadlines) and keys inside a card stay on the page.
- Bar words are real buttons or links, never a clickable span: the bar is the window's drag band, and only buttons, links and fields are cut out of it (`crates/app/src/layout_check/window_drag.rs` checks it).
- Crowded, the bar gives way in this order : the unlit tabs' names down to 8 letters, then those tabs scroll with the lit tab kept in view. The lit tab and its crumb never give way to the other tabs; in a strip too narrow for both, the crumb's name gives way down to 12 letters, then the lit tab's name down to its dot. The date and the clock stay on every page at every width: under 700 points Find is its glass alone, the page's words sit closer, and a plugin's word shortens to five letters before a word would reach the clock.
- The bar is the same on every page: no page changes its height or takes a part of it away. Its text and controls stay at 100% scale when the learner zooms with ⌘+ / ⌘− or changes Text size. Below 1100 points one line cannot hold it all, so it is two lines tall on every page, Home too: the date, the page's words and the clock above Home, the tabs and Menu. On that top line a Find field narrows before it would reach the date. Whatever sits under the bar reads its height from the look's `bar_h` and `bar_h_narrow` (`crates/app/src/look/quiet/tokens.rs`), never a fixed 48 points. A menu from a page's word hangs from that word's line and may cover the line below while it is open. Windows that stay open, the teacher's window and a plugin's window, hang under the whole bar.
- Before calling a bar change finished, check that no page draws its actions under the bar, and look at the bar at 1440, 1100, 800 and 640 points wide with the longest real names, on Home and on a page with words in the bar.

## The strip

The strip is the teacher's panel at its narrowest, down the window's right edge under the top bar. What it holds and does is in [08.1.2](architecture/08.1.2-the-teachers-round-and-the-strip.md#the-strip).

- It is 28 points wide (`strip_w`, `crates/app/src/look/quiet/tokens.rs`) on every page in the app shell and made of the top bar's dark. Nothing else sits on the window's right edge, and no page draws under it: a page ends where the strip starts.
- Its marks (the square, the name, the arrow, "needs you", "your turn", the notices' count, a deadline's countdown) are plain words and shapes, never a key. Anything that needs a key or a longer line goes in its peek, which is a pop-up and keeps its keys.
- A new thing the teacher says or waits for is a row in the peek or a notice, never a new mark or a control elsewhere in the bar.
- No notice comes out by itself over a page: it waits in the strip's count, which lights as it arrives. Only an error comes out, because it must be seen.
- What the teacher does in a lesson's turn is the lesson's desk, in the lesson text ([7.1](architecture/07.1-while-the-teacher-works.md)); the strip, the peek's status row and the panel's head then say only "Working", and the strip adds "needs you" while the desk asks the learner to allow something.
- What the teacher does while it works outside lessons is Follow's slip, one line at the page's foot that ends at the strip in the same dark ([8.1.7](architecture/08.1.7-follows-slip.md)): the step it is on (or "Writing reply"), why Follow waits, its count of steps, the list of them, and inline Follow, Back, Stop/Read and Go to controls, shown whether Follow is on or off. While the slip is up the strip, the peek's status row and the panel's head say only "Working", and the strip's one announcer reads the slip's words. The peek keeps what needs the learner.
- Before calling a change to the strip, the peek or a page's right side finished, look at the page with the peek out and with the panel open, at 1512, 1100 and 640 points wide.

## Page layout

Every page, the lesson page included, uses one column and one set of spacing, so nothing moves as the learner goes from page to page. The values live in the look's tokens (`crates/app/src/look/quiet/tokens.rs`). Page files use those tokens, never their own numbers.

| What | Value | Where it applies |
|---|---|---|
| Column | At most 1460 wide, centered, sides 32 (24 when the room is under 900) | Every page |
| Top of a page with a title | 40 from the top bar to the title, or to a deadline's head (its name is in the bar) | Home, Study, a deadline, Settings, All facts, Lessons with no space |
| Page title | 64 (44 when the room is under 900), light | Every page's one h1 |
| Title to what is under it | 32 | Under a page title, and above a second section title on a page (Done or past) |
| Between cards | 24, across and down | Every page; also a tab row to the first card |
| Card | On a sheet, inset 24 on the sides and bottom, 20 on top | Every card with a title or plain content |
| Card head | One 48-point line for the title (28, light) and its key, 12 points above the content | Every card title, and a section title outside a card |
| Card title | 28, light | Every card, section, dialog and pop-up title |
| Heading inside a card | 17, regular | A group's name over its rows in a card, a panel or a dialog, and one choice's or one result's name. A heading takes one of the three title sizes, never a size of its own |
| Dialog | The dialog shell (`crates/app/src/kit/dialog.rs`): the card title, Close, one padding, the page dimmed under it; 560 wide, or 780 for a list or a document | Every dialog; a picture shown full size covers the page in paper instead |
| Tabs | 17-point words on a 2-point line | A space's pages, Settings' sections, the parts of an area's full instructions |
| End of a page | 64 under the last card | Every page that scrolls |
| Line length | 75 characters | Sentences and paragraphs outside lesson text |
| Keys | 40 high; a small key 30; 48 for a page's main action and the plate beside it (`crates/app/src/kit/keys.rs`) | Every key |
| Fields | 40 high (`crates/app/src/kit/field.rs`) | Every field |
| Chips | `crates/app/src/kit/chips.rs`, cut by a 2 px step. A tag is 24 high, 13-point medium words on one line; an item is at least 32 high, 15-point words that wrap. A chip that is a button and opens what it names answers the pointer | A tag: a word that says how the thing beside it stands (Right, New, In use, late, a tab's count). An item: a thing by its name (a linked fact, a rule, a file, a version made) |

- Pages with the same head start their first card at the same height: a space's pages under the tab row, title pages under the title. The lesson page has no head (its title and words sit in the top bar): its step line starts 20 points under the bar, and its text 24 points under the step line, or under the bar when there is none.
- Sheets side by side end on the same line: the shorter one grows to the taller one's foot (Home's spaces beside the week), and a block alone in a row of two takes the row (Home's Continue card or Work on next).
- The width is used, not stretched: wide, a page puts a second block in a side column (Home's spaces, Files' recent changes, the Study page's deadlines) or lays its cards and groups in columns (Deadlines, Settings). Fields stay field-sized and keys stay as wide as their words.
- A different kind of object keeps its own numbers and says why: a card with a count block on its edge (Home's next card, Progress's next deadline, a Deadlines row, a Study page row, a deadline's head, the Files head) has no inset where the block is; the Graph picture runs under the tab row; side lists of picks in Settings have an 8-point inset as their rows carry their own; the Study page's back link sits above its title; a deadline's head sheet is at least as tall as its days block, with the page's main keys at its end.
- The lesson lies in sheets on the dot grid, as the Ask page's chat does, with Ask's page frame. [5.2](architecture/05.2-the-lesson-page.md) says how the code places each part.

  | Lesson's room | Nothing to work on | A question waits | An open problem |
  |---|---|---|---|
  | 1000 points or more | One sheet; the text in a column at most 760 wide in its middle, the writing row at its foot as wide | Two sheets 24 apart: the text, and the turn (420 to 688 wide) with the question, "Stuck?" and the writing row | The problem card at the left, a third of the pair (360 to 520, a printed page 520), 24 from the lesson sheet |
  | Under 1000 points | One sheet | One sheet; the question over the writing row, with a key that folds it | The problem strip on top over the lesson sheet, folded to a still excerpt |

  - Sheets side by side end on one line. The text is the one scroll in the lesson sheet, and its edges fade on the sheet's fill; "Latest" stands in the sheet over the writing row.
  - One writing row, with Ideas at its left and exactly one bright key. In a window under 700 points tall an empty row lays its field and keys on one line (Ask's too), and takes its two lines back once something is typed or attached.
  - Folded, the problem strip is a still excerpt, not a scroll: up to four whole lines of the part the learner is on (or the statement's top), with no fade and no scrollbar. In a short room it gives way first so the text keeps 160 points, but never below two lines. "Whole problem" (then "Less") opens it to at most 60% of the room, always leaving the writing row and 160 points of the text, and there it scrolls. It stays open until the learner first sends, and never folds while it has choices. In a window under 700 points tall it steps aside while a choice question waits, so the first choice shows, and glides back once the question is gone. A written or code question keeps it, since the answer is often about the problem. A printed problem's card head has "As printed" and "Enlarge".
  - An unstarted lesson is composed as Ask's new chat: in one sheet, the plan open as plain rows (no fold key, no map) with the writing row and Start right under it, in the middle of the room, and no step line over the sheet. On Start the row glides to the sheet's foot and the plan glides back into the step line.
  - On a sheet, a pressable plate (a choice, an answered question's card) takes the raised key fill of a key on a sheet; a block set into the sheet and not pressed (a figure, diagram, printed page, code block, typed answer, review card, Allow card, note page) takes the sheet's well fill. The learner's own lines stay sheets, as on Ask.
  - The text: steps 40 apart; a step's heading (its number on a block of the space's color, then its name) shows only when the page holds more than one step. The learner's own lines are plates at the right, as wide as their words up to 82% of the column.
  - What is asked is the largest text on the page: a question up to 140 characters in a window at least 700 points tall is 28 points (34 on a page of its own from 1280 points of room), a longer one 22, with one kind tag under it (Warm-up, Recall, Quiz, Prediction, Explain, Code, Question, From earlier). The "My words" ask carries its tag over it instead. A problem shows only the part it is on as its tag, and a warm-up (a problem not on the lesson's list) shows "Warm-up". Choices are plates 56 points tall for one line; up to four short ones (12 characters or fewer, no descriptions) stand side by side, and the picked one is an ink plate while it can still change, then a quiet plate. "How sure?" names the picked level in words. A code question's editor is 232 points tall. In a short room what is asked keeps 120 points and the text gives way first.
  - The writing row holds the field and every key that sends or moves the lesson on: "Ask {teacher}" or Send, the bright key that names the press (Start, Submit answer, Send, Continue, Next problem, Done for today, Start again), and while the teacher works, Stop. Ideas shows the "Try asking" lines while nothing is asked and the teacher is idle, and not while Start waits. The bright key is the one that moves the lesson on while the field is empty, the ask key once the learner types or attaches, none while an Allow card waits. With a problem open and nothing asked the field says "An answer or a question" and its key says Send. A failed turn's line and "Try again" sit in the row's notched error well. Skip question and Discard problem are the first line of the top bar's More.
  - An answered question is one line in the text.
- The Study hub pairs the Sessions card beside the composer or active chat (and lets an active lesson toggle the same Sessions card from `Sessions` in the top bar). Wide, the two start on one line (an open chat's first line stands on the card's head line) and end on one (the card's foot is the writing row's keys' foot), the sessions scroll inside their card, and the composer or chat stands in the middle of the room beside the card, at most 820 points wide. One over the other, their sides agree. In a chat, tiles (a row to press, a step at work, a card that waits, the learner's plates, the field) end on the column's sides, and words stand 12 points in from its left, where a tile's words stand. A new session is one group in the middle of the room, top to bottom: the field first with its space picker, optional Start from facts, model key, plain Ask key and bright Study key, then "Try asking" with its lines as chips that wrap, each as wide as its words, and "All ideas", which lays its groups in columns under them. With a quick chat's first message the writing row glides from the middle to the window's foot.
- Only screens that are one centered box (onboarding, dialogs, Not found) stay centered.
- The layout gate reports the lesson's writing row outside the lesson's window at any width, and two neighbouring sheets in a page's column at the wrong gap. What the learner pans may be partly out of view without being reported as hidden.
- A page works in the narrowest room the teacher's panel leaves it (480 points). No column has a fixed width that starves its neighbour: it gives way, or the columns go one over the other (the cheat sheet over its chat under 768 points; its pages one under another in a canvas under 640; Settings' list of picks over its sheet under 760). A panel beside a lesson (the cheat sheet, the Document panel) covers the lesson where the lesson would keep under 480 points beside it, and Close brings the lesson back as it was.
- A row of words with keys at its end (a Study page row, Progress's next deadline, the Files head) drops the keys under the words where the words would be squeezed, never shortening a name to make room for a key.
- A tab row  stays on one line: too narrow for its tabs, they scroll sideways with the lit tab kept in view and a cut end dissolved in the dither, as the top bar's tabs do, so the page under them never moves down.
- The learner types to the teacher in the Study hub, or in a lesson's or a cheat sheet's own box, and nowhere else. The teacher's panel is Activity with the teacher's name and Follow in its head, never a box. A key on another page that asks the teacher opens the panel beside that page, so the learner watches the steps, and Study's quick chat holds the answer ([8.1.8](architecture/08.1.8-the-ask-pages-chat.md)).
- A view that fits its content (the cheat sheet canvas) fits it again when its room changes, until the learner moves the view.
- Before calling a page change finished, look at it at 1512, 1100 and 640 points wide, with the teacher's panel open too.

## Motion and waiting

The app moves in one register, quick and quiet, like an e-ink page redrawing. The moves are in `moves()` of `crates/app/src/look/quiet/tokens.rs`; the shared mechanics are in `crates/app/src/motion/`.

- Motion is part of every UI change, built in the same change without being asked: for each new or changed thing, decide how it arrives, leaves, changes size, swaps what it holds, and answers the pointer and a press. Nothing pops in, vanishes or snaps. A UI change is finished only when its motion has been filmed and watched frame by frame; pictures of it at rest are not enough.
- The timings are 110 ms (fast), 160, 220 (slow) and 420 (page). Things arrive on the curve (0.2, 0, 0, 1) and leave on (0.4, 0, 1, 1). Code takes a move from `moves()` and never writes its own.
- Things enter in 160 ms and leave in 110 ms. A leaving thing is held on screen until its exit has played; nothing pops away. While it leaves it takes no click or focus.
- A row or a card that leaves a list fades out in its place; one that joins after the list first drew steps in. An error line under a form or a key rises in (`crates/app/src/kit/error_line.rs`), again with new words, and fades out with its last words; a question that asks before something is lost rises in where it asks.
- Anything that replaces part of a page appears stepped (`stepped_list`, `crates/app/src/kit/pencil.rs`), top to bottom, one thing moving at a time. A teacher's reply is drawn as it is written, with the writing mark at its end.
- A page change is the one large move (420 ms): the pages are sheets lying side by side (`crates/app/src/motion/travel.rs`). A still copy of the old page leaves while the new one arrives.

  | From, to | The window travels |
  |---|---|
  | Home, a space, what the + reaches, Settings | Sideways, in the order of the top bar |
  | A space's tabs | Sideways under the space's head, in the order of the tabs; the head stays still |
  | To a deeper page (a deadline's page or the start page, then a lesson, a mock, a cheat sheet) | The deeper page is laid on top from the bottom edge |
  | Back from a deeper page | That sheet is taken off, downward |
  | Settings sections, a mock's questions, a mock's screens (waiting, answering, results) | Sideways, in their order |
  | An area's full instructions in Settings | Laid on top from the bottom edge, and taken off downward |

- A new page takes its place in `crates/app/src/motion/travel.rs` (its depth and its column). A page never animates its own arrival.
- A page that has to be read before it shows keeps the old page until it is read, so the click is answered at once, and a key that starts or reopens a lesson stays busy until the page shows.
- The lit one of a row of tabs is marked by one box that slides to it (`crates/app/src/motion/fill.rs`): the block under the lit tab of the top bar (the page's paper under Home and Study, the space's color under a space's tab, whose words and work tag change ink as it slides), the underline of a space's tabs and of Settings, the fill of the picked one of a segmented pick, whose words change color as it slides. A tab never draws its own lit background or underline.
- A press sinks and comes back up in 110 ms: a key onto its lip or into its shadow, anything else that presses by 1 point. Nothing shrinks under the pointer.
- Under the pointer a thing answers before it is pressed, in 110 ms: a plate rises 1 point off its lip, a main key 2 points off its shadow, a word key is swept by a highlighter in the second ink, a row that presses takes a 4-point bar of the second ink on its left (in a pop-up list instead, one notched highlight glides to the row under the pointer or the keys), and an answer choice rises 3 points. What rises still answers to the pointer on the foot it left (its lip, its shadow, the strip under a choice), so a pointer there does not drop it and lift it again.
- A check box's mark set after the box first drew is drawn in left to right in four steps, in 160 ms; taken away, it goes at once.
- A page's own words in the top bar fade in with the page.
- The lesson's book opens or shuts only when a reply has landed whole, at most once per reply, never while the learner reads a reply that is still arriving and never on a stopped or failed one. The page takes its new layout and its rest in one step, and the pages are moved there with transforms and clips: no line wraps anew, the writing row keeps the keyboard and a line being typed, and the page does not scroll by itself during the move or after it. Between two tasks nothing slides. With reduced motion nothing slides and the page is placed at once.
- Before calling a change to the lesson's layout or its scrolling finished, film the book opening and shutting in the real window with the clock slowed, three rounds in a row, and list every change of the scroll position after the reply landed: one placement at the flip, then only what follows a card that opens. Check it once with reduced motion and once while typing in the box.
- The lesson text's newest step and the turn's task glide to a new height where they would jump (`crates/app/src/motion/glide.rs`: a reply growing as it is written, the desk opening or leaving, the task changing what it holds, a problem folding), 110 to 320 ms by how far the edge travels, parts that change together in the same time. What a part holds is laid out at its new size at once and the edge uncovers it. The page holds still while they glide, then glides to its rest once. A new width or a window of another size lays the page out at once.
- The Graph slip travels in from past the room's foot by its own height (220 to 320 ms by height) and leaves the same way (110 to 160 ms), cut at the room's foot so it never draws over the foot line; a panel shown alone does the same from the room's foot. The panel is laid over the picture and taken off it: the picture stays drawn under a panel in its place until the panel has arrived, then fades out, and it takes the whole room with its fade the moment a panel starts to leave, so no frame shows an empty room. A panel that moves between the slip and the picture's place keeps its sheet, whose top edge travels between the two places. A panel that replaces another keeps the slip: its edge glides to the new height and uncovers the new panel, whose blocks step in top to bottom; a panel that grows in place ("N more") rides its edge up and its new rows come up from the foot. The picture re-fits once to the final height. An opened fact's moon prints row by row, link chips step in left to right 20 ms apart and a topic's moons 15 ms apart, the last of a row by 160 ms. A panel there at first render is simply there.
- Follow's slip travels like the Graph slip (`crates/app/src/motion/travel.rs`), up from past the window's foot and down again, while the page's foot glides with it; up at the window's first read of a live round, it and the page's room are simply there. Its words and count step in when they change, its list folds (`crates/app/src/kit/fold.rs`), and a lit mark fades in over 160 ms and out over 110 ms.
- A new keyframe needs a reason the existing ones can't serve.
- Every animation has a reduced-motion switch, kept in one place (`crates/app/src/motion/mod.rs`): a place, size or offset is at its end at once, and a tone (an opacity or a color) still fades, briefly. Code that moves things or waits for a move asks `cx.reduce_motion()` first.
- A wait while data is read is a placeholder (`crates/app/src/kit/placeholder.rs`): blocks in the size of what comes, shown only after the read has waited a moment, and pulsing as one. What replaces a wait the learner saw inside a page that is already shown steps in; what was there at first render never animates, and neither does a page's first content after its own wait, since a page opens at rest.
- A failed load rises in (`crates/app/src/kit/error_line.rs`).
- Three moments print their rows top to bottom (`print_reveal`, `crates/app/src/kit/pencil.rs`): the verdict on an answer just given, the Done stamp on a deadline just ticked (with the done sound), and the line that says the lesson is over. Each is named where the thing happens (an answer sent, Mark done pressed, the lesson's end arriving) and stays named for 840 ms (`MOMENT_MS`, `crates/app/src/kit/deadlines/cards.rs`). A mark first drawn while its thing is named prints once and ends its own print; all three use it. Whatever is drawn without that is at rest: a page that opens, a window resized, a row redrawn. A fourth moment needs a reason these three don't cover.
- A page opens at rest: after it first shows, nothing in it moves, arrives or changes size by itself. What the first drawing needs is read before it: the page's data (the active space's record, progress and sheets are read once for the window, in the frame) and stored state (a draft, an open panel, a dragged width) when the page is made.
- A wait has the shape of what comes, at the place it will appear, and shows objects (the lesson's desk shows the page of the file the teacher reads as paper), not skeleton bars. It has one live element. A wait for the teacher says in plain words what it does: the lesson's desk has one sentence and the teacher's steps ([7.1](architecture/07.1-while-the-teacher-works.md)), and while it shows, the strip and the teacher's panel say only "Working".
- Before calling a waiting state finished, reload a lesson mid-wait at 1440, 1100 and 640 points wide: it shows without motion, in place, and nothing jumps as the reply's words come or when the turn ends.

## Shape

Every corner is cut in pixel steps. Nothing is round, and nothing is outlined with a thin line.

| Thing | Drawn by | Corner |
|---|---|---|
| A box on the page | The sheet (`crates/app/src/kit/sheet.rs`) | Two 4 px steps, on a lip |
| A pop-up, a menu, a dialog | The popup host (`crates/app/src/kit/popup/`) | Two 4 px steps, cut, so what it holds ends at the same steps |
| A field, a chip, a tile, a row of a menu | `field.rs`, `chips.rs`, `menu.rs` in `crates/app/src/kit/` | One 2 px step |
| A key | `keys.rs` in `crates/app/src/kit/` | One 3 px step |

- A pop-up that meets the top bar, the strip or the window's edge is square there, and the dark edge steps into it at the corner at the corner.
- On a dark background a floating pop-up has a 2 px rim, since the page is close to its color.
- A pop-up opened from a key in a bar hangs from it (`menu::hanging` and `popup::hanging_card`): it starts at the lower edge of the bar, or of the bar's line, that holds the key, one side lined up with the key, square on top with stepped lower corners and no rim. The layout gate's rule 13 checks the edge and the side.
- A floating pop-up never covers the key that opened it: with no room under the key it opens 4 points above it, and only where neither side has room does it keep its own side. The layout gate's rule 14 checks it.
- A menu row is words only, 40 points tall with 12-point sides (`MENU_ITEM`): a space's color square before the words where the row names a space, and at most one thing after them (the shortcut on a key cap, a quiet word, or the picked row's check). No row is lit when a menu opens, apart from the picked row, which keeps the lit tone and a check; the pointer or an arrow key lights one.
- A shortcut is drawn on key caps: in a menu row as one cap (`KeyHint`), in the Keyboard shortcuts list as one cap per key.
- A line is 2 px or it is not there: no 1 px or 1.5 px edge. What a line would hold apart is held apart by a fill or by room.
- An end that cuts content off (a scrolling box, a row of tabs) dissolves in the dither (hard 2 px cells that thin toward the edge), never in a soft fade. An end that hides only the box's own room at its top or foot shows no dither, since nothing there is left to read (`EndRoom` in `crates/app/src/kit/scroll_edges.rs`).
- A cut box cuts what sticks out of it. The cut lifts while keyboard focus is inside, so the focus ring shows whole. A box that holds something that hangs past its edge (the code editor's hints) stays square.
- A field wears no ring. While it holds the keyboard, clicked or reached by Tab, it wears a 2 px edge in the ring's ink inside its box, arriving in 110 ms, so it keeps its size and its cut corner cuts the edge in the same steps.

## Type

Interface and lesson text are one face, Literata, so they stay apart by size, weight and color, as a book sets its running text apart from its headings and notes.

- Lesson text is the reading size (17 px at 100%) in the body ink. Interface words are 15 px or smaller, the name of a thing and the one sentence a dialog says are 17, and large interface text is light (a page's title, a card's title, `text-ask`), labels medium. A lesson's own question is reading text and keeps its sizes (Page layout). Nothing in the interface is heavier than medium, except the legend of a main or danger key.
- Text is set as a book sets it: old-style figures in running words, lining figures where numbers line up (a count, code, math), a 1.6 line, and no word alone on a paragraph's last line.
- Ink is never pure white. Every ink is a soft paper color, half warm and half the background's own hue (`crates/app/src/look/derive_theme.rs`), so it is warm on a gray page and close to gray on a blue one, and each still reaches its contrast: 7 to 1 for words, 4.5 for quiet words and for a space's second ink, 3 for an edge. Words on a space's color are in one dark ink (`ON_SPACE`) that reaches 4.5 on all eight.
- No small grey label: a line the learner needs is the `ui` role even when it is quiet, and one that says what is already clear is cut. Only code may be small and quiet.
- Every text size is a rung of the ladder in `TypeScale` (`crates/app/src/look/tokens.rs`). A component never sets a size, a line height, a corner or a timing of its own. Text from 30 px up that is not asked text is a display size (a count block's numeral, the wordmark) and is set where it is drawn: 32, 48 or 64.

| Role | Size | For |
|---|---|---|
| `small` | 13 | A key's shortcut mark, a page number, code |
| `ui` | 15 | Interface words: rows, fields, keys |
| `section` | 17 | The name of a thing in a row or tile, a tab, a big key's legend, the sentence a dialog or an empty box says |
| `title` | 22 | A long question, a space's signature, the one line of a box that holds only it (a failed load, a mock being written) |
| `display` | 28 | A card's title |
| `ask` | 34 | What is asked, set light |

- The sizes are `TypeScale` roles, so a size is a role and never a number: `ui` and `section` leave the line height to their box, and a key takes `key`. A role added to the ladder is added in `crates/app/src/look/tokens.rs` and `crates/app/src/look/quiet/tokens.rs` together.
- Settings, Appearance, Reading font changes lesson text only; the interface stays Literata.
- Dates and counts are DotGothic16, which is drawn on a 16-point grid: it is 16 points by itself, or a display size of 32, 48 or 64 in a count block, and never a size of the ladder. Code and the agent's screen are the system monospace.
- Italic is the voice of a quiet line: words in the second or third ink and a field's placeholder are set in Literata's italic. What presses never is (a key, a link, a tab, and every word of a row that is a button or a link), nor a count or code, also when it stands inside a quiet line. Elsewhere italic is only where a book would set it (a work's title, a term as it is defined).
- A space has a second ink, its own color made bright enough to read on the background (`spot_ink` in `crates/app/src/look/derive_theme.rs`; outside a space it is the text ink). It goes on small things only: the line under a space's tabs, quiet counts and dates, a main key's shadow, a source mark's number, a link's underline, the caret of a typing box, the bar on a row under the pointer, and as a wash the text selected on the page and the sweep under a word key. On a dark background a sheet of a space stands on a lip of the space's color, and so does Home's card of the next deadline; on Paper both keep the plain lip. On Paper the top bar's own words and a pop-up, and on any background a slip of paper, take their own ink for it. A space's color is never a tint over the page.
- Keys come in three ranks, so a view's one main action is the only heavy thing on it:

| Rank | Key kind | Look | For |
|---|---|---|---|
| Main | `KeyKind::Main` | A tile like the g in the logo: a face inside a 2-point ink edge, on a dithered ink shadow down and to the right. Pressing slides it into its shadow. `KeyKind::Danger` is the same tile in red. | A view's one main action; the key that deletes |
| Plate | `KeyKind::Plain` | A small sheet: a soft face with one step cut from each corner, on a lip. Pressing sinks it onto the lip. | A view's other actions |
| Word | `KeyKind::Quiet` | A plain word. The pointer sweeps a highlighter in the second ink under it. | A lesser action, and one that repeats on every row or card (a deadline's "Mark done") |

- A word key that starts a column of text stands with its word on the column's edge.
- A key's own color comes from its kind, never from a fill, edge or corner set at the key. On a dark bar a button is a bar word (`KeyKind::Bar`).
- A key takes its size from its kind (`crates/app/src/kit/keys.rs`): the key, the small key for a key in a row, a line of text or a card's corner, or the big key for a page's main action. A new key never gets a height, padding or font size of its own; a key that holds only a glyph is square at its size.
- Before calling a UI change finished, check that a new key uses one of those three sizes and that no interface text is set at lesson text's size and weight.
