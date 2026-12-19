# Features

Every feature a learner can use, and the control that reaches it. A feature is finished only when its Home is a control a learner can see before the feature exists. `tests/repo/features.test.ts` fails when a teacher tool is in no row, a row names a tool that is gone, a Home id is made nowhere in the app's code, or a Shown by file is not a layout check. Home holds the gpui id of the control, and Shown by holds the layout check file that draws or presses it.

To add a row:

1. Name the feature in the app's own words, and the page it lives on.
2. Put the gpui id of the control that reaches it in Home, as `crates/app/src` makes it: `ctl:<page>:<thing>` for a key or field, `reg:<name>` for a region. Write `none: <reason>` only when no such control exists.
3. Put the name of the file in `crates/app/src/layout_check/` whose check draws or presses that control in Shown by. A feature only the teacher makes needs one if any check draws it.
4. Put the teacher tools, key actions and pages the feature is the home of in Covers, each in backticks.

| Column | Holds |
|---|---|
| Home | The gpui id of the control a learner can click or see before the feature exists, as `ctl:<page>:<thing>` or `reg:<name>`. A block drawn only after the teacher made the thing is not a home. |
| Shown by | The file name in `crates/app/src/layout_check/` whose check draws or presses the Home control. |
| Made by | `learner` when a control of the app makes the thing, `teacher` when only the teacher's tool call can. |
| Covers | Teacher tools (`crates/services/src/workspace/tools.json`), key actions (`crates/app/src/kit/keymap.rs`) and pages (the `Place` and `SpacePage` values in `crates/app/src/pages/mod.rs`). |

## Features

| Feature | Page | Home | Shown by | Made by | Covers |
|---|---|---|---|---|---|
| No open space: on a first launch or with every space closed, the window makes a new space to type in by itself, with the keys in its Ask box; under its Ask box, quiet keys reopen up to three closed spaces and open Unsorted chats while a chat is in no space | Space, under the Ask box | `ctl:progress:reopen-<id>` | `screens_plus_page.rs` | learner |  |
| Unsorted chats: the chats from before every chat had a space, listed from the Menu or from under an empty space's Ask box while it is the only open space, and found by Search; one opens read-only (its writing keys show switched off, Esc and the More menu offer no Discard problem, and the services start no turn and take no Discard problem or plan end in it), and "Move to a space" at its foot or in its More menu carries it into a space to go on; the Graph's Unsorted group offers no Study | Menu; an empty space; Search; Lesson | `ctl:menu:unsorted-chats` | `screens_search.rs` | learner |  |
| Featured next deadline and later deadlines | Beside a space's chat | `ctl:progress:featured-deadline` | `screens_chat_first_shots.rs` | learner |  |
| A space's chat composer ("Ask anything", one Send key that shows once there is something to send, opens in place on `Place::SavedLesson`; every chat started there is in that space) | Space | `ctl:study:ask` | `screens_one_window.rs` | learner | `new-session` |
| Start a guided study plan from any chat (typing a topic in "Ask anything", or "Teach me" in a chat's Ideas) | Space; Lesson | `ctl:study:ask` | `screens_study.rs` | learner |  |
| A topic's end in a study plan: "Up next" with the next topic's title, then its opener at once, with no key to press; at the plan's last topic, the line "That was the last topic." | Lesson | none: drawn only after the teacher ends a topic | `lesson_keys.rs` | teacher |  |
| Ideas: what the teacher can do with one named thing (the open problem, the plan's current step, the chat, one of the nearest deadlines, the open file, or the space), at most six rows under the thing's name, only those the chat's teacher has the tools for, whose name row switches the thing in place; a press does it at once with nothing posted on the learner's side, and Try again sends a pick that did not go through, a row ending in "…" puts the start of the sentence in the box or opens a dialog ("Take a mock…" opens the mock's own), and "Find in my files…" asks the teacher to look until search finds words in files | Space; Lesson | `ctl:lesson:ideas` | `lesson_keys.rs` | learner |  |
| Add a space: the "+" key makes a space called "New space" and opens it, with no form to fill in; the teacher names it, and describes it from what the learner said, in its first chat's first reply; a new space left as it was made (no name, chat, file, deadline or edit) is removed when the window leaves it | Top bar, "+" | `ctl:nav:add-space` | `screens_plus_page.rs` | learner | `create_space` |
| Move a new chat to the space it fits: when the teacher names a new space and its chat belongs in a space the learner already has, a card under the reply says "This fits your <space> space." with "Keep it here" and "Move it there"; moving takes the chat there, as "Move to a space" does, and removes the new space when it holds nothing else; in the terminal command the offer is one line and `/move` takes it | A chat in a new space, under the teacher's reply | `ctl:lesson:move-there` | `screens_move_offer.rs` | learner |  |
| Switch between spaces | Top bar | `ctl:nav:space-<id>` | `reach.rs` | learner |  |
| Days left to a space's nearest deadline, on its tab ("today", "tomorrow", "3 days"; the open tab leaves them out while its page says that deadline in large words, and its name for screen readers still says them) | Top bar | `ctl:nav:space-<id>` | `screens_tab_row.rs` | learner |  |
| Open a space whose tab folded for lack of room ("N more", a row per folded space with its days left) | Top bar | `ctl:nav:more-spaces` | `screens_tab_row.rs` | learner |  |
| Edit a space's name and description | Space tab menu | `ctl:menu:edit-space` | `screens_space_dialogs.rs` | learner | `update_space` |
| A space's signature and icon | Edit space | `ctl:space-dialog:icon-<id>` | `screens_space_dialogs.rs` | learner |  |
| Rules for one space | Edit space | `ctl:space-dialog:rule-add` | `screens_space_dialogs.rs` | learner |  |
| Replies for one space, Short or Longer (Longer drops the four-line limit on teaching replies and the note after a long one, while help when stuck stays short; the teacher sets it when asked in a chat) | Edit space | `ctl:space-dialog:replies-short` | `screens_space_dialogs.rs` | learner |  |
| Close a space (a notice says "Closed <name>." with Undo, said once while it is up, also when the open space was closed outside the window; the words in its Ask box stay for the next space) | Edit space | `ctl:space-dialog:close-space` | `screens_space_dialogs.rs`, `screens_ask.rs` | learner | `update_space` |
| Reopen a closed space | Menu, a row per closed space; under an empty space's Ask box while it is the only open space; the terminal command's space question while every space is closed | `ctl:menu:reopen-<id>` | `screens_space_dialogs.rs` | learner | `update_space` |
| Delete a space | Space tab menu | `ctl:menu:delete-space` | `screens_popups.rs` | learner |  |
| A space's page (its nearest deadline and its day in large words on the left, ending in an arrow tile that opens it, how ready you are and the teacher's note on one line, a longer note unfolding in place from a chevron tile at the line's end, then up to three more deadlines and "N more"; on the right one panel with the lesson to go on with and the Ask box; one column where the page is under 1200 points; a space with no deadline shows its name and the teacher's note or else when it was last worked in, in a lesson or a chat, and an empty space shows only "What are you working toward?" over the Ask box, whose hint gives examples, in one column at every width) | Space | `ctl:nav:space-<id>` | `screens_one_window.rs` | learner | `SpacePage::Progress` |
| A space that lists only one chat, and nothing else, opens into that chat, from its tab and every other way into the space; the Progress menu item, which names the page, still opens its page | Top bar | `ctl:nav:space-<id>` | `screens_top_bar.rs` | learner |  |
| Take a mock for a whole space | A space's page or chat, Ideas on the space, Take a mock… | `ctl:progress:ideas` | `screens_ideas.rs` | learner |  |
| Open a deadline from the space's page (the nearest one by its words or its arrow tile, a later one, or the "N more" tile to show the rest) | Space | `ctl:progress:nearest` | `space_page_looks.rs` | learner |  |
| The sidebar: a space's chats and files in one panel at the window's left, under the top bar, its top and foot level with a chat's glass (Find, Chats, Files, Made), the same on every page of the space, its key after the window's buttons, where it stays open or shut; beside the page in a wide window, and stepping aside in a narrower one, where its key or the pointer resting at the window's left edge (a peek) lays it over the page, and Esc, a press outside, or a chat or file picked in it closes it; open or closed is kept for each space, and before the learner picks, it opens by itself only once the space lists two things (chats, files and made things) | Top bar | `ctl:head:sidebar` | `screens_sidebar.rs` | learner | `toggle-sidebar` |
| Chats list with "Show all N" (the sidebar's Find filters it; each chat is listed once, by its own space; the chats of a closed space come back when it is reopened; Search finds them, and opening one reopens its space; an empty list says "No chats yet.") | The sidebar | `ctl:sidebar:all-sessions` | `screens_one_window.rs` | learner | `Place::SavedLesson` |
| Go on with the newest unfinished lesson (the lesson tile on a space's page) | Space | `ctl:progress:lesson` | `screens_space_dialogs.rs` | learner |  |
| Teacher's note on a space (one quiet line under the large words: under how ready you are when the space has a deadline, else in place of when it was last worked in; cut to one line, with the whole note in its tip) | Space | none: drawn once the teacher wrote a note | `screens_one_window.rs` | teacher | `set_space_note` |
| Path to a goal: the subject's map, about 20 to 30 topics in the order to learn them, each linked to the topics it builds on, which the teacher sketches when it names a new space and keeps up to date; its next topic is the lesson tile's lesson | Space | `ctl:progress:lesson` | `screens_space_dialogs.rs` | teacher |  |
| The space's sky: its topics (its path's map, or else its Graph topics) drawn as the Graph draws them, in the fog all around a chat's glass (beside it, under a short right column, and above and below a pair floating in a tall window) and never under it; a topic learned or studied shows its stars and its name, one not yet learned shows two small stars, and the pointer resting on one shows its name and a Teach me key by its star that starts a lesson on it; the stars fade in once and then stay still, and a window with no room beside the chat draws no sky | Beside a space's chat | `reg:space-sky` | `screens_space_sky.rs` | teacher |  |
| Files list with collapsible groups and Add files | The sidebar | `ctl:sidebar:add` | `screens_one_window.rs` | learner | `add_space_file` |
| Drop files or a folder on the sidebar's Files: the files are copied in, and the first folder is linked when the space has no folder yet; a notice names each file whose name the space already has and each folder left out | The sidebar | `reg:sidebar:drop` | `screens_sidebar.rs` | learner |  |
| Made: the files the teacher made (an older godspeed's cheat sheets are such files), listed there and not under Files, each opening beside the page or the chat as a Files row does | The sidebar | `ctl:head:sidebar` | `screens_one_window.rs` | teacher |  |
| File opened beside the page (warm-paper PDF preview, page stepper, Enlarge, Print for a PDF, Show in Finder and close key; on a space's page in a pane at the window's right when the page is 992 points wide or wider, and on a narrower page a pane that covers the whole page, holds the keys and closes with Esc; beside a chat in the right column's File tab, with the citation hover tether) | Space; Lesson | `reg:ow-file:view` | `screens_one_window_p2.rs`, `space_page_motion.rs` | learner |  |
| Add or link a folder to a folderless space | Top bar | `ctl:head:add-folder` | `screens_one_window.rs` | learner | `link_space_folder` |
| The right column beside a space's chat shows by itself while it has something (a plan or open problem, an open file, a deadline, the teacher's question or kept takeaways), gliding in and out, and is not there while it has nothing | Beside a space's chat | `reg:ow-right:switcher` | `screens_chat_first_shots.rs` | learner |  |
| Right column Plan, File and Deadlines switcher (a tab with nothing to show is left out) | Beside a space's chat | `reg:ow-right:switcher` | `screens_chat_first_shots.rs` | learner |  |
| End plan | Lesson | `ctl:lesson:end-plan` | `screens_chat_first_shots.rs` | learner |  |
| Sync files across all spaces (pick spaces and files to keep searchable at 0 tokens or build facts, retry timed-out reads, rescan linked folders, or add, snooze or mute manual spaces) | Space tab menu | `ctl:menu:sync-space-files` | `screens_sync.rs` | learner |  |
| Local topic and related-file links (linked searchable files with Build facts in Graph topic panels) | Graph | `ctl:graph:topic-build-facts` | `screens_graph.rs` | learner |  |
| Find a chat or a file by name | The sidebar | `ctl:sidebar:find` | `screens_one_window.rs` | learner |  |
| A dot in the space's color, named "New", on newly scanned files in the Files list | The sidebar | `ctl:head:sidebar` | `screens_one_window.rs` | learner |  |
| A file's tools, under the `···` key on its row (shown under the pointer and on the open file's row) or a right-click on the row: Copy name, Copy full path, Mention in chat and Show in Finder; for a file in the space's linked folder also Rename (the name's field takes the row's place) and Move to Trash (which asks first) | The sidebar | `ctl:sidebar:more-<id>` | `screens_files.rs` | learner |  |
| Graph | Top bar; Graph | `ctl:head:space-graph` | `reach.rs` | learner | `SpacePage::Graph`, `Place::Graph`, `jump-graph` |
| Find on the Graph | Graph | `ctl:graph:find` | `screens_graph.rs` | learner |  |
| Topic and fact panels | Graph | `reg:scroll:graph:topic-pane` | `screens_graph.rs` | learner |  |
| All facts (every fact once, under the chat or file it was born in, with search and sorts) | Graph | `ctl:graph:all-facts` | `screens_graph_facts.rs` | learner |  |
| All spaces (the Graph widened to every open space, with the facts in no space as Unsorted last, and back) | Graph | `ctl:graph:all-spaces` | `screens_graph_spaces.rs` | learner |  |
| Delete facts (a press picks only that fact; the question names every fact) | Graph, All facts; Graph, a fact's panel | `ctl:graph:picked-delete` | `screens_graph_facts.rs` | learner |  |
| Import notes | Graph | `ctl:graph:import-notes` | `screens_graph.rs` | learner | `import_notes` |
| Graph zoom and pan (scroll, pinch, drag, +, - and 0 keys, and −, %, + controls in the foot bar) | Graph | `ctl:graph:zoom-in` | `screens_graph.rs` | learner |  |
| Arrange topics on the Graph | Graph | none: drag a topic cluster in far view (not in All spaces); Reset layout appears in the foot bar once moved |  | learner |  |
| A diagram close up: Enlarge opens it fitted, a drag pans, a scroll or pinch zooms about the pointer, and Zoom out, Fit and Zoom in sit along its foot | Lesson | `ctl:reading:mermaid-expand-<key>` | `screens_diagrams.rs` | learner |  |
| A figure close up, the same way: Enlarge above the figure the teacher drew | Lesson | `ctl:lesson:visual-<n>-open` | `screens_pan_zoom.rs` | learner |  |
| The plan map: a branching plan's unfolded step row carries a small map, and a click opens The plan, every step boxed with the current one lit, which pans and zooms the same way | Lesson | `ctl:lesson:plan-map-open` | `lesson_keys.rs` | learner |  |
| Add a deadline: tell the teacher in the space's Ask box, which starts a chat, or in a chat of the space, and it saves the deadline; the teacher also takes deadlines from the space's files | Space | `ctl:study:ask` | `screens_ask.rs` | teacher | `add_space_deadline` |
| The corner card: one card at a time waits for the learner in the window's bottom right corner, the most urgent first, and once it is answered the next comes in. Where the whole card would lie over the page, it rests as its title, which opens it | The corner of every page that shows corner cards; the title row opens it | `reg:corner-card` | `space_page_looks.rs` | learner |  |
| A card when a space looks to be missing a deadline | Corner on the space's page and its plugin tabs | `reg:gap-notice` | `screens_corner_cards.rs` | learner |  |
| A card that offers a check of a space, with its reasons: Run check has the teacher check it, Skip drops the offer, and a check that changed something shows what changed with Undo | The corner of every page that shows corner cards | `ctl:space-notice:run` | `screens_space_dialogs.rs` | learner |  |
| A deadline's page | Deadline | `ctl:progress:deadline-<id>` | `screens_deadlines.rs` | learner | `Place::Deadline` |
| Edit a deadline | Deadline | `ctl:head:edit-deadline` | `screens_deadlines.rs` | learner | `update_space_deadline` |
| Mark a deadline done | Deadline | `ctl:deadline:done` | `screens_deadlines.rs` | learner |  |
| Remove a deadline | Edit deadline | `ctl:deadline-dialog:remove` | `screens_deadlines.rs` | learner | `remove_space_deadline` |
| What a deadline covers and leaves out | Deadline | `ctl:deadline:covers-pick` | `screens_deadlines.rs` | learner |  |
| Ask the teacher to check what a deadline covers | Deadline | `ctl:deadline:covers-ask` | `screens_deadlines.rs` | learner |  |
| Study for a deadline | Deadline | `ctl:deadline:study` | `screens_deadlines.rs` | learner |  |
| Homework problems | Deadline, a lesson | `ctl:deadline:work` | `screens_deadlines.rs` | learner |  |
| Study guide for an interview | Deadline | `ctl:deadline:ask-guide` |  | teacher |  |
| What it's like file | Deadline | none: drawn only after the teacher linked the file |  | teacher |  |
| Mock exams (for a deadline or a whole space; a timed one waits on a ready page for its Start key, an untimed one shows its questions as soon as they are written; one Next question key saves and moves on, and End mock asks first only while a question is still empty) | Deadline; Ideas on a space; a mock | `ctl:progress:mock-start` | `screens_ideas.rs` | learner | `Place::Mock` |
| Write to the teacher in a lesson, in the writing row at the lesson sheet's foot: a question, or while it writes, what to focus on, with Stop at the row's end | Lesson | `ctl:lesson:writing` | `lesson_keys.rs` | learner |  |
| A lesson's model and effort, in the writing row | Lesson | `ctl:lesson:model` | `lesson_keys.rs` | learner |  |
| The desk: while the teacher works on a reply, in the lesson text with no box, one sentence on what it does, its steps (its own web searches and file reads too) and the page of the file it reads as a sheet of paper; its steps stay until the reply is finished, and in a wide window the page lies under the words at the left while the steps rest on the writing row at the right | Lesson | `reg:lesson:desk-paper` | `screens_live_lesson.rs` | learner |  |
| The teacher's reply, written into the chat or lesson as it comes | Lesson | `ctl:lesson:next` | `screens_approvals.rs` | learner |  |
| Allow, Deny or steer what the teacher wants to run (a command, a file change, a web page, or a proposed workspace plan), on a card on the desk | Lesson | `ctl:lesson:allow` | `lesson_keys.rs` | teacher | `propose_plan` |
| Stuck keys, over the writing row while a question or problem waits | Lesson | `ctl:lesson:hint` | `lesson_keys.rs` | learner |  |
| How a problem ended: under the learner's answer, the outcome and the teacher's verdict, with Show solution folding out the model solution; a discarded problem leaves one line | Lesson | none: drawn only after the teacher concluded a problem | `screens_lesson_close.rs` | teacher |  |
| As printed: a problem shown as its PDF page turns into the page's own white paper, in the open problem's head, with Enlarge beside it to fill the window with the page | Lesson | `ctl:lesson:piece-printed` | `screens_lesson_layout.rs` | learner |  |
| The open problem: whole from its first line (its part marked, its test, figure and choices too) as the first card of the right column's Plan tab, which an open problem brings up; with no right column, the plan bar over the chat names it and its Open shows it over the chat. The conversation keeps its whole height | Lesson | `ctl:lesson:problem-open` | `screens_lesson_layout.rs` | learner |  |
| A figure the teacher draws under its reply, or under a problem's text in the open problem while the learner works on it, in the theme's colors ("Draw it" in the writing row's Ideas asks for one) | Lesson | `ctl:lesson:ideas` | `lesson_keys.rs` | teacher |  |
| Answer a question with the keyboard | Lesson | `ctl:lesson:choice-<n>` | `screens_questions.rs` | learner | `question-focus`, `question-next-row`, `question-prev-row`, `question-pick-row`, `question-submit`, `question-pick-number` |
| Rename a chat or lesson (middle chat header when wide, top-bar crumb below 960 pt) | Lesson | `ctl:head:title` | `screens_lesson_panels.rs` | learner | `rename-session` |
| Session menu (`reg:menu:lesson-more`): discard the open problem, export, move, stats, delete (skip sits directly on the in-stream check card) | Lesson | `ctl:head:more` | `screens_lesson_panels.rs` | learner |  |
| Find in a lesson: the teacher's text, the learner's messages, each answered check's question and the learner's answer as written, asides and Up next titles; a check's words drawn as math, code or bold, the right answer, a problem's close, the learner's thinking and the check waiting below the chat are not searched (the list in `docs/ui-rules.md`, Find) | Lesson | `ctl:head:find` | `lesson_keys.rs`, `chat_find.rs` | learner | `find` |
| Document panel (narrow chat overlay; wide chats open PDFs in the right-column File tab) | Lesson | `ctl:head:document` | `screens_lesson_panels.rs` | learner |  |
| Attach pictures or PDFs (the `+` first among the writing row's keys) | Lesson; Space | `ctl:lesson:attach` | `screens_questions.rs` | learner |  |
| Your thinking in a lesson | Lesson | none: ⌘T shows or hides all of it; a single row's own key shows only on that row | `screens_questions.rs` | learner | `toggle-user-thinking` |
| Search chats (every chat by title, lessons too, grouped by space with each one's day, all opening on `Place::SavedLesson`), a sheet under the top bar's magnifier | Top bar's magnifier (its tip names ⌘⇧F) | `ctl:nav:search` | `screens_popups.rs` | learner | `chats-search` |
| Calculator | Any writing box | `ctl:menu:keyboard-shortcuts` | `shortcuts.rs` | learner | `calculator-keep` |
| A plugin's lesson word and space tab | Lesson, space tabs | `ctl:settings-plugins:add-tab` | `screens_settings_agent.rs` | learner | `Place::Plugin` |
| The teacher's key, whose tip says what the teacher is doing, and which opens and closes the teacher's sheet; while the teacher waits on you it grows from its icon into a tile reading "Needs you", and the tabs fold to give it room | Top bar | `ctl:nav:teacher` | `screens_teacher.rs`, `screens_tab_row.rs` | learner |  |
| Chat with the teacher on `LessonPage` inside a space's workspace: in-stream check cards (Answer, Skip, Stuck?), always-chat foot composer, steps and Allow cards on the desk, Stop by Send | Space; Lesson | `ctl:study:ask` | `screens_ask.rs` | learner |  |
| A session's model and effort in the overview composer | Space | `ctl:study:model` | `screens_ask.rs` | learner |  |
| Inline Quick check for due spaced-repetition questions (on a space's page, a row under the Ask box while questions are due; each answer's verdict stays in the card with the next question right under it, and the last verdict leaves Close) | Space | `ctl:progress:quick-check` | `screens_study.rs` | learner |  |
| The teacher's sheet, which drops from the teacher's key and floats over the page: what the teacher needs from you, what it is doing now and what it did, with Follow at its foot, never a chat or a box; Esc or a press outside closes it | Top bar's teacher key | `ctl:nav:teacher` | `screens_teacher.rs` | learner |  |
| What the teacher works on: each chat a page key handed it, with its steps while it works and Stop, Answer once it needs you and a row once it has replied; each job in the background, with how long it has run, Stop, and a fold with what it runs on | Teacher's sheet | `ctl:nav:teacher` | `screens_teacher.rs` | learner |  |
| Follow: while the teacher's sheet is closed, Follow's slip at the page's foot saying what the teacher does and listing its steps (whether Follow is on or off), with inline Follow, Back, Stop and Read controls, full-border highlights cleared on click/focus, grouped multi-deadline visits, pressable recent rows in the teacher's sheet, and Follow holding automatic moves on lessons and mocks | Teacher's sheet; the slip on every page but a lesson and a mock | `ctl:teacher:follow` | `screens_teacher.rs` | learner | `open_page` |
| Rules for every lesson, yours and the ones the teacher saved, as one list | Settings, Teacher | `ctl:settings-teaching:rule-add-input` | `screens_settings_agent.rs` | learner | `save_rule` |
| Delete a remembered note | Settings, Teacher | `ctl:settings-teaching:note-delete-<n>` | `screens_settings_agent.rs` | learner | `forget` |
| Notes in Obsidian or a notes folder: in every chat once a folder is picked, and in a lesson begun while one is; in a chat, the teacher writes one only when the learner asks or presses Note this | Settings, General; Progress; lesson end; Graph; Ideas | `ctl:settings:vault-other` | `screens_settings.rs` | teacher | `write_vault_note`, `search_vault` |
| Add a remembered note | Settings, Teacher | none: only the teacher adds one; you can only delete | `screens_settings_agent.rs` | teacher | `remember` |
| Settings | Menu | `ctl:menu:settings` | `reach.rs` | learner | `Place::Settings`, `open-settings` |
| Pick the teacher's agent, and see whether it can teach | Settings, Teacher; onboarding | `reg:agent:card` | `screens_settings_agent.rs` | learner |  |
| While the agent can't run, the overview composer shows why above its writing row, with the key that fixes it and the other agent | Space | `reg:study:setup-foot` | `screens_ask.rs` | learner |  |
| Log in to the agent | Settings, Teacher, and the card wherever it shows | `ctl:agent:account-key-0` | `screens_settings_agent.rs` | learner |  |
| Update the agent | Settings, Teacher, and the card wherever it shows | `ctl:agent:version-key-0` | `screens_settings_agent.rs` | learner |  |
| Teacher name | Settings, Teacher | `ctl:settings-teacher:name` | `screens_settings_agent.rs` | learner |  |
| Sounds | Settings, General | `ctl:settings:sounds` | `screens_settings.rs` | learner |  |
| Noise: soft brown noise to study to, on and off with one word, hidden while Sounds is off | Top bar | `ctl:nav:noise` | `screens_sound.rs` | learner |  |
| Deadline reminders | Settings, General | `ctl:settings:deadline-reminders` | `screens_settings.rs` | learner |  |
| Menu bar countdown | Settings, General | `ctl:settings:menu-bar-countdown` | `screens_settings.rs` | learner |  |
| Updates | Settings, General | `ctl:settings:update-check` | `screens_settings.rs` | learner |  |
| Release notes | Settings, General | `ctl:settings:release-notes` | `screens_settings.rs` | learner |  |
| Report a bug | Settings, General, Mac Help menu | `ctl:settings:report-bug` | `screens_settings.rs` | learner |  |
| Background: Fog, See-through (Mac only), Your picture or Plain color, each a tile with a small picture of it, under a darkness from 8 to 100%. The fog's color is picked under its tile, and no background follows the open space | Settings, Appearance | `ctl:settings:bg-fog` | `screens_appearance.rs` | learner |  |
| Your picture as the background, chosen, changed or removed. The picture and the plain color are kept while another background is picked | Settings, Appearance | `ctl:settings:bg-picture` | `screens_appearance.rs` | learner |  |
| A space's own color: any hue and strength, or one of the eight. With a free color, the space's small details (menu squares, meters, check boxes) use the nearest of the eight. | Space tab menu, Color | `ctl:menu:space-color` | `screens_appearance.rs` | learner |  |
| Reading font | Settings, Appearance | `ctl:settings:font-trigger` | `screens_settings.rs` | learner |  |
| Text size | Settings, Appearance | `reg:settings:text-size-slider` | `screens_settings.rs` | learner |  |
| Web search and Graph switches (the Graph switch is one: on, lessons add to the graph and the teacher reads it) | Settings, Teacher | `ctl:settings-teaching:tool-research` | `screens_settings_agent.rs` | learner |  |
| Quiz style | Settings, Teacher | `ctl:settings-teaching:quiz-mc` | `screens_settings_agent.rs` | learner |  |
| Edit full instructions (the texts the teacher reads before every lesson, in one list) | Settings, Teacher, under Setup | `ctl:settings-teacher:edit-instructions` | `screens_settings_agent.rs` | learner |  |
| Web search key | Settings, Teacher, under Web search | `ctl:settings-teaching:tavily-save` | `screens_settings_agent.rs` | learner |  |
| Teacher folder and start command | Settings, Teacher, under Setup | `ctl:settings-teacher:change-folder` | `screens_settings_agent.rs` | learner |  |
| Agent's own skills, plugins and MCP servers | Settings, Teacher | `ctl:settings-teaching:own-tools` | `screens_settings_agent.rs` | learner |  |
| Terminal command (`godspeed chat`, a folder's chat in the code editor's terminal, and `godspeed chat new` for another chat in that folder; the input stays under the chat with its own line editing, this run's earlier lines on the up arrow, Shift+Enter or Ctrl+J for a new line, and a paste as one message; there `/test` runs a coding problem's test, and then each save of the file does, and `/open` brings the window forward on the chat; a new chat in a space's linked folder takes that space, any other asks which space it is for, by number, the last number a new space that the teacher names (with no space at all it asks nothing and goes in a new one; while every space is closed, it lists them, and a number reopens one), and a folder with no chat may go on with one of its space's newest chats; a folder's chat from before every chat had a space asks the same and moves there before it goes on; a space closed in the window meanwhile, or that old chat deleted there, is said in a plain sentence and the question goes on; the window shows the test and its latest run under the problem, and names the chat's folder under its title; `godspeed help` lists them) | Settings, Teacher, under Setup | `ctl:settings-teacher:install-terminal` | `screens_settings_agent.rs` | learner |  |
| Copy the installed terminal command, to paste in a code editor's terminal | Settings, Teacher, under Setup | `ctl:settings-teacher:copy-terminal` | `screens_settings_agent.rs` | learner |  |
| Onboarding | First launch | `ctl:onboarding:start` | `screens_first_run.rs` | learner |  |
| What lessons and the Graph are: a card from the question mark beside the first space step's line | Onboarding, Add your first space | `ctl:onboarding:space-help` | `screens_first_run.rs` | learner |  |
| Page magnifier | Any page | `ctl:menu:keyboard-shortcuts` | `shortcuts.rs` | learner | `page-magnify` |
| Keyboard shortcuts list | Menu | `ctl:menu:keyboard-shortcuts` | `shortcuts.rs` | learner | `shortcuts` |
| Back and Forward | Mac Go menu | none: the Mac menu and ⌘[ and ⌘] only | `reach.rs` | learner |  |
| Open godspeed Folder | Menu; Mac File menu | `ctl:menu:open-godspeed-folder` | `screens_popups.rs` | learner |  |
| A page that is gone | Any address | `ctl:page:leave` | `screens.rs` | learner | `Place::Gone` |
| The agent's own tools | None | none: not a learner feature |  | teacher | `list_lessons`, `read_lesson`, `list_spaces`, `read_space`, `read_passage`, `search_graph`, `search_space_files`, `set_space_file_kind`, `unlink_space_folder` |

## Upgrade code

Code that only upgrades older installs. Remove it when its last row no longer applies.

| Code | What it does | Goes when |
|---|---|---|
| `crates/services/src/app/old_talk.rs` | Exports the old Talk chat once, as `Talk.md` in the godspeed folder. | Nobody updates from 0.6.6 or older. |
| `crates/services/src/app/old_setup.rs` and `crates/app/src/kit/old_setup_notice.rs` | Remove the old Claude Code plugin and the Codex server block, and show the corner card that offers to remove them. | Nobody updates from before 0.5.8. |
| `crates/core/src/spaces/prep_upgrade.rs` | Turns a space saved as a prep into a normal space with a study guide, an interview deadline and its mocks. | Nobody updates from 0.6.5 or older. |
