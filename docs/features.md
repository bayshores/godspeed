# Features

Every feature a learner can use, and the control that reaches it. A feature is finished only when its Home is a control a learner can see before the feature exists. `tests/repo/features.test.ts` fails when a teacher tool is in no row, or a row names a tool that is gone. That a row's Home control is in the gpui app is not checked yet; the Home ids and the `npm run layout` screens below are the React screens'.

To add a row:

1. Name the feature in the app's own words, and the page it lives on.
2. Put the `data-testid` of the control that reaches it in Home. Write `none: <reason>` only when no such control exists.
3. Put the name of a screen in `scripts/layout-screens.mjs` that draws that control in Shown by. A feature only the teacher makes needs one.
4. Put the teacher tools, key actions and routes the feature is the home of in Covers, each in backticks.

| Column | Holds |
|---|---|
| Home | The control a learner can click or see before the feature exists. A block drawn only after the teacher made the thing is not a home. |
| Shown by | The exact name of a screen in `scripts/layout-screens.mjs` that draws the Home control. |
| Made by | `learner` when a control of the app makes the thing, `teacher` when only the teacher's tool call can. |
| Covers | Teacher tools (`crates/services/src/talk/tools.json`), key actions (`KEYBOARD_ACTIONS`) and routes (`src/frontend/routes/router.tsx`). |

## Features

| Feature | Page | Home | Shown by | Made by | Covers |
|---|---|---|---|---|---|
| Home | Home | `nav-home` | | learner | |
| Next deadline with its Start key | Home | `today-start` | | learner | |
| Study page | Study; top bar, plus list | `plus-study` | Home, the plus list | learner | `new`, `new-session` |
| Start a lesson from a typed topic, before the first space too | Home; Study | `home-study-input` | Home with no space | learner | `start_lesson` |
| Add a space | Top bar, plus list | `spaces-plus` | Home, the plus list | learner | `create_space` |
| Switch between spaces | Top bar | `space-tabs` | | learner | |
| Edit a space's name and description | Space head, Edit space | `space-edit` | | learner | `update_space` |
| A space's signature, icon and color | Edit space | `space-edit` | | learner | |
| Rules for one space | Edit space | `space-edit` | | learner | |
| Close a space | Edit space | `space-close` | | learner | `update_space` |
| Reopen a closed space | Top bar, plus list | `spaces-plus` | The plus list with a closed space | learner | `update_space` |
| Delete a space | Edit space | `space-delete` | | learner | |
| Progress | Progress | `nav-progress` | | learner | `space` |
| Lessons on Progress | Progress | `lesson-record` | Progress | learner | `chat/:id` |
| Continue your newest unfinished lesson, large at the top of the side column (and under deadlines on Home), with when it was left, where it stopped and the older unfinished ones under it | Progress; Home | `unfinished-key` | Progress, a lesson but no deadline | learner | |
| Confidence against results | Progress | `overview-confidence` | | learner | |
| The deadline after the next one, on the next deadline's card | Progress | `next-deadline-next` | Progress with a homework next | learner | |
| Most needed topic | Progress | `most-needed` | | learner | |
| Teacher's note | Progress | none: drawn only after the teacher wrote one | | teacher | |
| Path to a goal | Progress | `space-start-path` | Progress, a new space | teacher | |
| Files | Files | `nav-files` | | learner | `space/files` |
| Add or drop files | Files | `space-add-files` | | learner | `add_space_file` |
| Link a folder | Files | `space-pick-folder` | | learner | `link_space_folder` |
| Re-link or unlink a folder | Files, linked folder | `space-unlink-folder` | | learner | `unlink_space_folder` |
| Show a space's shortcuts in Finder | Files | `files-show-shortcuts` | | learner | |
| Move, retry, remove or show a file | Files, a file's More menu | `files-list` | Files | learner | `set_space_file_kind` |
| Browse and organize files in a live folder tree with inline preview | Files | `files-view` | | learner | |
| Quick File Tree drawer (browse, copy paths and mention files from any page) | Top bar | `toggle-file-tree` | | learner | `toggle-file-tree` |
| Find a file by name | Files | `files-find` | Files, Find open | learner | |
| A "new" mark on the Files tab while a space has files the learner has not seen there yet | Space tabs | `nav-files` | | learner | |
| Pick files, then Study | Files | `files-pick` | Files, picking files | learner | |
| Search inside files | Files | `files-ask-inside` | Files, nothing found | teacher | `search_space_files` |
| Graph | Graph | `nav-graph` | | learner | `graph`, `jump-graph` |
| Find on the Graph | Graph | `graph-find` | Graph, Find open | learner | |
| Topic and fact panels | Graph | `graph-topic` | Graph, a topic picked | learner | |
| All facts table | Graph | `open-chain-table` | | learner | |
| Delete facts | Graph, All facts | `chain-delete` | | learner | |
| Import notes | Graph | `import-notes` | | learner | `import_notes` |
| Graph zoom and pan | Graph | none: scroll, pinch or drag only | | learner | |
| A diagram close up: Enlarge opens it fitted, a drag pans, a scroll or pinch zooms about the pointer, and Zoom out, Fit and Zoom in sit along its foot | Lesson | `md-mermaid-expand` | | learner | |
| A figure close up, the same way: Enlarge above the figure the teacher drew | Lesson | `visual-open` | | learner | |
| The plan map: a branching plan's unfolded step row carries a small map, and a click opens The plan, every step boxed with the current one lit, which pans and zooms the same way | Lesson | `plan-map-open` | | learner | |
| The cheat sheet canvas: every kept version's pages on a dotted plane, newest on the left, a drag or scroll pans, a pinch or Ctrl and a scroll zooms, and −, the percent, +, Fit and Point at the sheet below | Cheat sheet | `cheat-sheet-zoom` | | learner | |
| Deadlines | Deadlines | `nav-deadlines` | | learner | `space/deadlines` |
| Add a deadline | Home, Deadlines | `home-add-deadline` | Home, the Add deadline menu | learner | `add_space_deadline` |
| A card when a space looks to be missing a deadline | Home and that space's pages | `gap-notice` | Files while the top bar asks about a missing deadline | learner | |
| The outline of a deadline that looks missing, in the week, which opens in the card above | Home | `week-gap` | Home with the outline of a missing deadline | learner | |
| The outline of a deadline that looks missing, among the rows | Deadlines | `gap-row` | Deadlines with the outline of a missing deadline | learner | |
| Ask the teacher to update a space: a new chat on the Ask page, with the panel opened to watch it | Deadlines | `deadlines-update` | Deadlines, the key that asks the teacher to update | learner | |
| A deadline's page | Deadline | `deadline-open` | Deadlines | learner | `space/deadline/:id` |
| Edit a deadline | Deadline | `deadline-edit` | | learner | `update_space_deadline` |
| Mark a deadline done | Home | `today-done` | | learner | |
| Move a deadline to another day: drag its block in Home's week onto the day, its time stays, and the notice's Undo moves it back | Home | none: a drag of a week block only | | learner | |
| Change a deadline's date from Home's top card: Change date opens a calendar on its day, and a day picked moves it there with the same notice and Undo | Home | none: a key of the gpui app's top card, which has no test id | | learner | |
| Remove a deadline | Edit deadline | `deadline-remove` | | learner | `remove_space_deadline` |
| What a deadline covers and leaves out | Deadline | `deadline-edit-files` | | learner | |
| Ask the teacher to check what a deadline covers | Deadline | `deadline-ask` | | learner | |
| Study for a deadline | Deadline | `deadline-study` | | learner | |
| Homework problems | Deadline, a lesson | `deadline-work` | Homework deadline with its two keys | learner | |
| Study guide for an interview | Deadline | none: the key shows only for an interview with nothing to plan from, and no layout screen draws it | | teacher | |
| What it's like file | Deadline | none: drawn only after the teacher linked the file | | teacher | |
| Mock exams | Deadline, a mock | `deadline-mock-take` | | learner | `space/mock/:spaceId/:mockId` |
| Make a cheat sheet | Cheat sheet | `cheat-sheet-empty` | Cheat sheet, not made | teacher | |
| Open a cheat sheet | Deadline, a lesson | `deadline-cheat-sheet` | | learner | `space/deadline/:id/cheat-sheet` |
| Cheat sheet beside a lesson | Lesson | `lesson-cheat-sheet` | Lesson with a quiz and the cheat sheet docked | learner | |
| Write to the teacher in a lesson, in the writing row at the lesson sheet's foot: a question, or while it writes, what to focus on, with Stop at the row's end | Lesson | `composer` | | learner | |
| The desk: while the teacher works on a reply, in the lesson text with no box, one sentence on what it does, its steps (its own web searches and file reads too) and the page of the file it reads as a sheet of paper, with no paper of its own while the open problem's sheet is on the page; its steps stay until the reply is finished, and in a wide window the page lies under the words at the left while the steps rest on the writing row at the right | Lesson | `agent-at-work` | Lesson whose first reply the teacher works on | learner | |
| The teacher's reply, written into the lesson as it comes (and a Start key on a never-started lesson) | Lesson | `composer` | | learner | |
| Allow, Deny or steer what the teacher wants to run (a command, a file change, a web page, or a proposed workspace plan), on a card on the desk, or under a cheat sheet's working line while the teacher works on it | Lesson; Cheat sheet; Ask | `agent-at-work` | Lesson whose first reply the teacher works on | teacher | `propose_plan` |
| Stuck keys, over the writing row while a question or problem waits | Lesson | `help-hint` | | learner | |
| How a problem ended: under the learner's answer, the outcome and the teacher's verdict, with Show solution folding out the model solution; a discarded problem leaves one line | Lesson | none: drawn only after the teacher concluded a problem | | teacher | |
| As printed: a problem shown as its PDF page turns into the page's own white paper, in the problem card's head, with Enlarge beside it to fill the window with the page | Lesson | `piece-printed` | Homework lesson with a problem's page as printed | learner | |
| Whole problem: in a room under 1000 points wide a long problem is a strip over the lesson sheet folded to a few still lines of the part the learner is on, and one key in its head opens it and folds it again | Lesson | `turn-whole` | Lesson with a long problem folded over the text | learner | |
| A figure the teacher draws under its reply, or under a problem's text in the problem card while the learner works on it, in the theme's colors ("Draw it" in the writing row's Ideas asks for one) | Lesson | `lesson-idea` | Homework lesson with a figure under the method | teacher | |
| Answer a question with the keyboard | Lesson | `question-option` | | learner | `question-focus`, `question-next-row`, `question-prev-row`, `question-pick-row`, `question-submit`, `question-pick-number` |
| Rename a lesson | Lesson | `lesson-title` | Lesson with a 40-letter title among five open spaces | learner | `rename-session` |
| Lesson menu: skip the waiting question or discard the open problem (its first line, in an open lesson), export, move, stats, delete | Lesson, Progress | `lesson-more` | Lesson, its menu | learner | |
| Find in a lesson | Lesson | `lesson-find` | Lesson with Find open in the bar | learner | `find` |
| Document panel | Lesson | `lesson-document` | Lesson on files with the Document panel open | learner | |
| Attach pictures or PDFs | Lesson; Ask | `attach-button` | | learner | |
| Your thinking in a lesson | Lesson | none: ⌘T shows or hides all of it; a single row's own key shows only on that row | | learner | `toggle-user-thinking` |
| Search lessons | Menu | `menu-search-lessons` | | learner | `sessions-search` |
| Calculator | Any writing box | `menu-shortcuts` | Home, the keyboard shortcuts list | learner | `calculator-keep` |
| A plugin's lesson word and space tab | Lesson, space tabs | `plugins-add` | Settings, Plugins, Add | learner | `space/plugin/:id` |
| Teacher's strip, which opens and closes the teacher's panel and says when the teacher needs you | Right edge | `strip` | | learner | |
| Ask page: the teacher's chats, one page for a new chat and for each | Ask, after Home in the top bar | `nav-ask` | | learner | `ask/:id?` |
| Chat with the teacher outside lessons: its reply written as it comes, its steps and Allow cards in the chat, Stop by Send | Ask | `talk-try` | Ask, a new chat | learner | |
| A chat's model, by Send | Ask | `talk-model` | Ask, its model list | learner | |
| A chat's space: picked for a new chat in its writing box, shown as a square on each chat row, and named under each Try asking idea | Ask | `nav-ask` | | learner | |
| The teacher's panel: Activity on every page (with Waiting for you at the top for locally detected file and space updates), with the teacher's name or Working and the Follow key above it, never a chat or a box | Teacher's panel, opened from the strip | `activity-list` | Teacher's panel beside a lesson | learner | |
| You asked: the lines a page key handed the teacher, each with its steps while it works, a Stop, and Answer or Read once it needs you or has replied | Teacher's panel, Activity | `deadlines-update` | Deadlines, the teacher asked to update with the page's key | learner | |
| Chats list, with New chat | Ask | `ask-chats` | Ask, a chat beside the chats | learner | |
| Follow: while the panel is shut, Follow's slip at the page's foot saying what the teacher does and listing its steps (whether Follow is on or off), with inline Follow, Back, Stop and Read controls, full-border highlights cleared on click/focus, grouped multi-deadline visits, clickable Recent rows in Activity, and Follow holding automatic moves on lessons, mocks, cheat sheets and Ask | Teacher's panel; the slip on every page but a lesson, a mock, a cheat sheet and Ask | `follow-start` | | learner | `open_page` |
| Try asking | Ask | `talk-try` | Ask, a new chat | learner | |
| Preparing for something dated with no deadline: the teacher asks for the date first, and a Skip key under its question starts the lesson without one | Ask | `talk-try` | Ask, a new chat | learner | `ask_deadline_date` |
| Everything the teacher can do | Ask | `talk-all-ideas` | Ask, all ideas | learner | |
| Activity and graph costs | Teacher's panel, Activity | `activity-list` | Teacher's Activity | learner | |
| Saved rules | Settings, Teaching | `area-detail` | | learner | `save_rule` |
| Delete a remembered note | Settings, Teaching | `remembered-notes` | | learner | `forget` |
| Notes in Obsidian or a notes folder | Settings, General; Progress; lesson end; Graph | `vault-pick` | Settings, General | teacher | `write_vault_note`, `search_vault` |
| Add a remembered note | Settings, Teaching | none: only the teacher adds one; you can only delete | | teacher | `remember` |
| Settings | Menu | `settings-entry` | | learner | `settings`, `open-settings` |
| Pick the teacher's agent and model, and see whether it can teach | Settings, Teacher; onboarding | `agent-card` | Settings, Teacher | learner | |
| How hard the teacher thinks (effort): picked under Model for lessons and new chats, and for one chat in its model list by Send; only the levels the model offers, Default when none is picked | Settings, Teacher; Ask | `agent-card` | Settings, Teacher | learner | |
| While the agent can't run, the Ask page's writing row says why, with the key that fixes it and the other agent | Ask | `talk-setup` | Ask while the agent isn't logged in | learner | |
| Log in to the agent | Settings, Teacher, and the card wherever it shows | `agent-row-account` | Settings, Teacher, logged out | learner | |
| Update the agent | Settings, Teacher, and the card wherever it shows | `agent-row-version` | Settings, Teacher, too old | learner | |
| Teacher name | Settings, Teacher | `teacher-name-row` | Settings, Teacher | learner | |
| Sounds | Settings, General | `group-sounds` | Settings, General | learner | |
| Noise: soft brown noise to study to, on and off with one word, hidden while Sounds is off | Top bar | `noise-word` | Home with Sounds on, Noise in the top bar | learner | |
| Deadline reminders | Settings, General | `deadline-reminders-row` | | learner | |
| Menu bar countdown | Settings, General | `menu-bar-countdown-row` | | learner | |
| Updates | Settings, General | `update-check` | | learner | |
| Release notes | Settings, General | `release-notes` | | learner | |
| Report a bug | Settings, General, Mac Help menu | `report-bug` | | learner | |
| Background | Settings, Appearance | `group-background` | | learner | |
| Reading font | Settings, Appearance | `font-trigger` | Settings, Appearance, the font list | learner | |
| Text size | Settings, Appearance | `slider-text-size` | | learner | |
| App icon | Settings, Appearance | `group-app-icon` | | learner | |
| Teaching areas and switches | Settings, Teaching | `area-detail` | | learner | |
| Quiz style | Settings, Teaching | `quiz-style` | | learner | |
| Edit full instructions | Settings, Teaching | `area-detail` | | learner | |
| Web search key | Settings, Teaching | `web-search` | | learner | |
| Teacher folder and start command | Settings, Teacher | `agent-folder-change` | | learner | |
| Welcome screen | First launch | `welcome-go` | | learner | |
| Onboarding | First launch | `onboarding-intro` | Onboarding | learner | |
| Page magnifier | Any page | `menu-shortcuts` | Home, the keyboard shortcuts list | learner | `page-magnify` |
| Keyboard shortcuts list | Menu | `menu-shortcuts` | | learner | `shortcuts` |
| Back and Forward | Mac Go menu | none: the Mac menu and ⌘[ and ⌘] only | | learner | |
| Open godspeed Folder | Mac File menu | none: the Mac menu only | | learner | |
| A page that is gone | Any address | none: shown for an address that is no page, not a feature | | learner | `*` |
| The agent's own tools | None | none: not a learner feature | | teacher | `list_lessons`, `read_lesson`, `list_spaces`, `read_space`, `read_passage`, `search_graph` |

## Upgrade code

Code that only upgrades older installs. Remove it when its last row no longer applies.

| Code | What it does | Goes when |
|---|---|---|
| `crates/services/src/app/old_talk.rs` | Exports the old Talk chat once, as `Talk.md` in the godspeed folder. | Nobody updates from 0.6.6 or older. |
| `crates/services/src/app/old_setup.rs` and `src/frontend/components/agent-folder/folder-notice.tsx` | Remove the old Claude Code plugin and the Codex server block, and offer to set up the godspeed folder. | Nobody updates from before 0.5.8. |
| `crates/shell/src/first_run.rs` | On the first launch after the Electron app, backs up the data once and removes what Electron left. | Nobody updates from the Electron app (before 0.6.1). |
| `crates/core/src/spaces/prep_upgrade.rs` | Turns a space saved as a prep into a normal space with a study guide, an interview deadline and its mocks. | Nobody updates from 0.6.5 or older. |
