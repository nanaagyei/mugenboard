# Mugen — Feature Parity Matrix

Features are listed vertically, platforms horizontally: **macOS** (SwiftUI app in
`mac/Sources/OpenBoard/`), **Windows** (WinUI 3 app in `windows/src/OpenBoard.App/` +
`windows/src/OpenBoard.Core/`), **Linux** (GTK 4 app in `linux/src/`). A shared Rust
core (`core/`) sits underneath all three.

## How to read this matrix

- ✅ — implemented in that platform's GUI
- ◐ — implemented with a divergence or limitation (stated in the cell)
- ❌ — no GUI surface; annotated `CLI` when the core CLI/MCP binary still provides it
- Cells judge the **GUI**. "The bridge exposes it" is not counted as present — the
  shared-core analysis found several capabilities that every bridge can call but a
  given GUI never does (e.g. cycles, item links on macOS/Linux).

Method: derived from source (all Swift files in `mac/Sources/OpenBoard/`, all C# under
`windows/src/`, all Rust under `linux/src/`, plus `core/src/store.rs`, `core/src/ffi.rs`,
`core/src/agent.rs`, `core/src/connector/`), 2026-12-12, then re-audited cell by cell
against the code the same day. There are no TODO/stub implementations
in any app; every ❌ below is an absent feature, not a broken one.

## Summary

Counts generated mechanically from the tables below (185 feature rows; a cell's first
symbol decides it, so "❌ GUI · ✅ CLI" counts as ❌).

| Platform | ✅ Full | ◐ Partial | ❌ Missing in GUI | Rows |
|---|---|---|---|---|
| macOS | 159 | 12 | 14 | 185 |
| Windows | 156 | 23 | 6 | 185 |
| Linux | 95 | 55 | 35 | 185 |

Headline gaps:

- **macOS** is the most complete GUI (connectors, GitHub, agents, and sharing all have screens;
  notes with drawn diagrams and tables like Linux). It has no first-run welcome yet. Board
  display options (layout, backlog, density, swimlanes, done window, card fields/style)
  are still one global setting; Windows keeps them per project.
- **Windows** matches macOS on everyday features, connectors, GitHub, agents, and shared
  projects. Its notes draw diagrams and tables in the preview only.
- **Linux** has a solid core GUI but the longest missing list (no full connector
  management, commits, menu bar, settings search). Its single binary delegates all arguments to the core CLI, so it is
  **CLI-complete** despite the GUI gaps.
- **Cycles are missing in all three GUIs and in the CLI/MCP**: the core store has full CRUD
  (reachable only through UniFFI/FFI, called by no GUI); cycle data round-trips through
  export/import/sync untouched. The sync feed (`changes`/`apply`/`batch`) is CLI-only on
  every platform, by design.

## 1. Window & navigation

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| First-run onboarding | ❌ | ✅ Welcome screen, data import and first-project guidance | ❌ |
| Single main window, custom chrome | ✅ hidden titlebar, traffic lights over sidebar | ✅ tall titlebar with menu bar and search button | ◐ hidden titlebar; only the sidebar top drags the window (own colored window-control dots, hidden with the sidebar) |
| Sidebar resize by dragging its edge | ✅ 210–320pt, persisted | ✅ 210–320pt, persisted on release | ❌ fixed 240px minimum, no handle |
| Hide/show sidebar | ✅ ⌘S, animated | ✅ title bar button or Ctrl+S, animated | ✅ Ctrl+S, not animated; below 1100px it also hides while a task is open |
| Peek sidebar from the left edge when hidden | ✅ 6pt strip, 350ms grace | ✅ 6pt strip, 350ms grace | ❌ |
| Page frame (rounded card inset around the page) | ✅ width/corner/full-screen options | ✅ same options, Ctrl+Alt+F | ◐ fixed card (12px corners, 8px inset, none on the left beside the sidebar), always on; no options or shortcut |
| Window size/position persisted | ✅ frame autosaved by name | ✅ bounds incl. maximized, 800×560 min | ◐ size and maximized state restored, placement left to the window manager |
| Launch failure screen + error surfacing | ✅ "Can't Open Your Data" + error alert | ✅ failure window with Retry and the data and backup folders + closable InfoBar | ✅ selectable error and store path, Retry and Quit on launch failure, AlertDialog on failed actions |
| One-open-at-a-time overlay rule | ✅ 15 presentation cases, mutually exclusive | ✅ Presentation enum, mutually exclusive | ◐ modal dialogs independent; no central arbitration |
| Close dialogs by clicking outside | ❌ sheets close by button or Esc; ⌘K search closes on an outside click | ✅ setting, on by default; a menu open over the dialog closes first, and unsaved edits ask | ❌ |
| Project dots + number-key project switching | ✅ ⌃1–9, ⌥⌘←/→, ⌘P list | ✅ Alt+1–9, Ctrl+Alt+←/→, Ctrl+P list | ◐ Alt+1–9 and dots (all shown, no 4-dot scroll window); no prev/next shortcut, no project list |
| Swipe/wheel pager between projects | ✅ trackpad swipe over the sidebar, rubber-band + overscroll "+" page | ✅ horizontal wheel over the sidebar (Shift-wheel anywhere) + overscroll "+" page | ◐ sideways scroll over the sidebar steps one project; no slide, overscroll page, or theme blend |
| Mouse back/forward buttons switch project | ✅ buttons 3/4 over the sidebar, while swipe switching is on | ✅ XButton1/2 anywhere in the window, always on | ❌ |
| Drag bottom-bar dots to reorder projects | ✅ system drag; target dot shows its icon (no insertion line) | ✅ mouse drag; target dot outlined; ↑↓ buttons in Manage Projects too | ❌ (menu Move left/right only) |

## 2. Projects

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Create project | ✅ draft page slid in past last project | ✅ draft page slid in past last project | ◐ modal form |
| Suggested/derived project key while typing | ✅ live suggestion + "Tasks show as KEY-1" preview | ◐ suggestion placeholder + live hint; key box takes 10 chars, core refuses over 5 on Create | ◐ no live suggestion; empty key derived by core at create; field capped at 5 chars |
| Rename project inline | ✅ double-click title, ⌃⌘R, menu | ✅ double-click the name in the sidebar or page header, Ctrl+Alt+R, menu; a click on either icon changes it | ◐ project form only |
| One project menu everywhere | ◐ identical from title, sidebar, dots, list, menu bar; Home tiles have none | ✅ same from sidebar header, dots, Home tiles, list (page header has none) | ◐ shorter menu (no Rename, New Module, Manage Projects; adds Move left/right); page-header ⋯ and dot right-click only; Home tiles have none |
| Manage projects (list, reorder, archive/restore, delete) | ✅ sheet, drag reorder | ✅ drag reorder, or ↑↓ buttons | ◐ no manage page; restore only inside Settings |
| Archive / restore project | ✅ | ✅ | ◐ restore via Settings list only |
| Delete project with confirmation | ✅ cascading-delete warning | ✅ | ✅ |
| Project Settings | ◐ name/key/notes/repo/icon/label renames/new label atomic on Save; label color and delete write immediately | ✅ name/key/notes/icon and label names, colors, new and deleted labels atomic on Save; a refused key writes none of it | ◐ name/key/icon/theme only; no notes, repo, or label editing |
| Git repository linking in GUI | ✅ path field + folder chooser | ✅ Git Repository… in the project menu, path field | ✅ Git repository… in the project menu, path field + folder chooser |
| Project color as its own picker | ❌ color token assigned by rotation at creation, never editable; theme colors are separate | ◐ theme's first color becomes the project color | ❌ color token assigned by rotation at creation, never editable; theme colors are separate |
| Project icon picker (emoji + symbols + clear) | ◐ search in emoji tab only; 111 SF Symbols (mostly filled) | ◐ search in both tabs; 19 symbols drawn from vector paths, rest mapped to Segoe glyphs (some shared) | ◐ search in emoji tab only; 111 symbols redrawn from Phosphor paths |
| Tabs Overview/Board/Modules/Labels with shortcuts | ✅ ⌘1–4 | ✅ Ctrl+1–4 | ◐ tabs exist, no shortcuts |

## 3. Board, list & lanes

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Kanban board with backlog-first column toggle | ✅ lanes 240–300pt, shrink to 240 before scrolling | ✅ width clamped 240–380 | ✅ 304px columns |
| Board cards: type/id/title/property chips | ✅ priority, ≤2 labels or "N labels", module, due, agent | ✅ same (priority as an icon in the ID row) + blocked chip | ◐ every label as its own chip (no ≤2 / "N labels" cap); labels and module only on the current project's board; no blocked chip |
| Priority fades to neutral gray on done items | ❌ stays in priority color (Urgent stays red) | ✅ Urgent badge and signal bars use gray/tertiary on board, list, and Home; green reserved for Done/Improvement | ❌ stays in priority color |
| Card density Comfortable/Compact | ✅ | ✅ | ✅ |
| Click card selects; click title again renames inline | ✅ board; in List, double-click the title renames | ✅ board; in List, double-click the title renames (the rest of the row opens the edit sheet, as Ctrl+O does) | ◐ click selects; no inline rename (panel title only) |
| Drag card between lanes / reorder in lane | ✅ live lifted overlay, glides into slot | ✅ ghost card, 185ms landing glide | ◐ GTK system drag, snapshot icon, hovered column tinted; no insertion indicator or reflow |
| Swimlanes None/Module/Priority/Label, collapsible | ✅ (collapse state session-only) | ✅ (collapse state in-memory) | ✅ Display options, collapse state per project for the session |
| Swimlane drag reassigns module/priority/label | ✅ | ✅ reassigns and reorders relative to visible cards | ✅ atomic lane and row change, including same-lane reorder |
| Inline new-task field per lane | ◐ top/bottom position setting, stays open after each task; header "+" opens the New Work Item sheet when swimlanes are on | ✅ position setting, stays open after each task; with swimlanes on it opens under the lane header | ◐ inline entry at the bottom, closes after each task. With swimlanes, header "+" opens the new work item dialog; no setting |
| Add lane | ✅ starts In Progress | ✅ starts In Progress | ◐ only from a lane's "…" menu (backlog's included); starts To Do, change via its "Type: …" items |
| Lane rename / retype (Counts As) / move / delete | ✅ "…" and right-click menus; delete sends tasks to the previous board lane, else next, else Backlog | ✅ same | ◐ "…" menu only (no right-click); delete sends tasks to Backlog |
| Empty-lane hints | ✅ "Drop tasks here" / "No matching tasks"; "Empty" in swimlane cells | ✅ "Drop tasks here" / "No matching tasks" on lanes; "Empty" in swimlane cells | ◐ empty swimlane cells only |
| List layout grouped by lane | ◐ no drag; always shows backlog, ignores swimlanes | ◐ no drag; always shows backlog, ignores swimlanes; all labels shown | ◐ no drag; always shows backlog; opening a row clears active filters |
| Task context menu (card and row) | ✅ rename, pin, status/priority/type/labels, copy ID, release, archive, delete | ✅ same + Open…, Add Link… | ◐ Move to lane (lands at its end), pin, copy ID, release, archive, delete; no rename or field pickers |
| Delete key deletes selected task, Esc deselects | ✅ ⌫ on board and List (honours confirm setting); Esc on board and in panel | ✅ Delete (honours confirm setting) on board and List; Esc on board, List, and in panel | ◐ Esc closes the panel; no Delete key |
| Keyboard move to top of previous/next lane, mark done | ✅ `[` `]` and ⌘↩ | ✅ Ctrl+`[`/`]` and Ctrl+Enter | ✅ Ctrl+`[`/`]` and Ctrl+Enter |
| Done lanes time window (7d/30d/all) | ✅ | ✅ | ✅ |
| Done lanes collapse/hide (Expanded / Collapsed rail / Hidden) | ◐ any lane folds to a strip (header click, lane menu, ⌘K, ⌥⌘B for the backlog, ⌥⇧⌘B to unfold all), also with swimlanes, and takes drops; remembered per lane; opening an item unfolds its lane; no Hidden, and List doesn't fold | ✅ per-project setting, animated rail & List drawer, drag-to-Done drop target, Ctrl+Shift+D | ❌ |

## 4. Task detail & creation

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Inspector panel with Details/History tabs | ✅ 330pt right-side panel, Board tab (Kanban or List) | ✅ 356px column, resizable from 320px and persisted, Board tab (Kanban or List) | ✅ 360px column beside the page |
| Inspector panel resize by dragging its edge | ✅ from 300pt until the page has 400pt left, persisted | ✅ from 320px, persisted | ❌ fixed 360px |
| Expand panel to full edit sheet (⌘O) | ✅ | ✅ Ctrl+O | ◐ Edit in the panel or Ctrl+O opens the form (640px); no commit field |
| Title/notes autosave with dirty indicator | ✅ 2s pause, Return, blur, or ✓ | ✅ 2s pause, ✓ buttons, Return, blur | ◐ Return or focus-leave only (title, notes, due); no ✓, no timer |
| Status/Type/Priority/Module editing in panel | ✅ status moves task to top of lane | ✅ status moves task to top of lane | ✅ status moves task to end of lane |
| Labels editor in panel | ✅ chips + "+" toggle menu | ✅ chips + toggle menu | ✅ checkboxes, saved when popover closes |
| Dependencies | ✅ Move cards, edit links, highlight longest open chain and copy Mermaid | ✅ same | ✅ same |
| Due date editing | ✅ calendar picker with Today / No Due Date in panel; quick presets in sheet | ✅ calendar, Today and clear in panel; presets in sheet | ◐ calendar with Today, Clear and keyboard entry in the panel, no sheet presets |
| Repeating tasks | ✅ Repeat in the panel and form, card mark | ✅ same | ✅ same |
| Created/Completed timestamps in panel | ◐ Completed and Committed rows; Created only in History | ✅ Created, Updated, Completed | ◐ Created only |
| New/Edit work-item sheet | ✅ 820pt; due date presets only (no calendar) | ◐ 820–900pt; due date presets only; no commit field | ◐ 520px create, 640px edit; labels; calendar for the due date, a wrong date is marked in place; no commit field; create-then-update in two steps, always at the lane end |
| Quick Add with project, priority, labels and date chips | ✅ ⌃⌘N, and a shortcut from any app (off until chosen in Settings) | ✅ Ctrl+Shift+Space, and a shortcut from any app (off until chosen in Settings) | ✅ Ctrl+Alt+N in the app, and an optional shortcut from any app on desktops that support it |
| New tasks take the board's filters (module, label, person, type, priority) | ✅ sheet and inline field; Home's quick add takes its type and priority filters | ✅ sheet and inline field | ✅ form and inline field |
| "Create more" (keep entering tasks) | ✅ | ✅ | ❌ |
| Copy task ID | ✅ panel, menus (⌥⌘C for full commit hash) | ✅ panel and card menu | ✅ click the ID in the panel or use the card and row context menus |
| Delete task with optional confirmation | ✅ setting "Ask before deleting" | ✅ same setting | ◐ always confirms; no setting |

## 5. Markdown notes editor

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Live Preview: caret line raw, other lines formatted | ✅ all lines formatted when unfocused | ◐ caret-aware formatting plus optional live preview below the editor | ✅ marks hidden off the caret line |
| Block/inline subset (headings, lists, quotes, rules, bold, italic, strike, code, links) | ✅ | ✅ | ◐ h4–h6 render at h3 size; no nested inline marks; `__bold__` renders as italic; rules dimmed, not drawn (`***`/`___` unsupported); list markers and `[ ]` not redrawn |
| Clickable checklist toggle | ❌ drawn glyphs; complete by editing text | ◐ works in preview surface only | ✅ click the marker in the task panel or new-item editor |
| Clickable links | ◐ `[text](url)` links in the editor, http/https/mailto only; bare web addresses aren't links | ◐ preview surface only; http/https/mailto only; notes Link uses an inline field (Ctrl+Shift+K) | ✅ Ctrl+click Markdown links and bare web addresses in the editor (HTTP and HTTPS only) |
| Note images | ✅ drawn in the editor from local `attachments/` files; paste, or Insert › Image…; click the button to open the file | ◐ preview only local `attachments/` files, including mid-line and list images; click opens the file; Image button calls `AddAttachment`; `file://` sources are not loaded | ◐ drawn in the editor from local `attachments/` files; Insert › Image…; no paste from the clipboard |
| Images from the web in notes, in Markdown or the `<img>` tags GitHub writes, with a switch in Settings | ✅ in the editor and comments | ✅ in the preview | ✅ in the editor and comments |
| Diagrams (Mermaid flowchart, sequence) and tables drawn in notes | ✅ in place of their text, below it while the caret is in it; opens larger in a popover | ◐ in the preview; not beside the text being edited, and no larger view | ✅ in place of their text, below it while the caret is in it; opens larger in a window |
| Insert menu for code, diagrams, tables, lists | ✅ beside the notes, and Task › Insert in Notes (⌃⌥⌘C, F, Q, T, X, L, H, U) | ◐ Link and Image buttons only | ✅ beside the notes (Ctrl+Alt+C, F, Q, T, X, L, H, U) |
| Fenced code panel + language label + copy button | ✅ one rounded panel per fence | ◐ panel + copy in preview; no panel/copy in edit mode | ◐ shaded editable blocks, only the language shows of the fences while the caret is elsewhere, Copy code at cursor (Ctrl+Shift+C) |
| Syntax highlighting in fences | ✅ 14 grammars, 41 fence aliases | ✅ same 14 grammars, 44 fence aliases | ◐ line-based tokens for 14 language groups (41 aliases), no multiline syntax state |
| ⌘B / ⌘I wrap selection | ✅ (⌘B bold, ⌘I italic) | ✅ Ctrl+B/I | ◐ Ctrl+B/I, toggles off when the selection includes the marks; does nothing without a selection (macOS/Windows insert an empty pair) |
| Editor grows with text then scrolls | ✅ between min/max heights; in the panel down to its bottom | ◐ grows in the panel, down to its bottom at least; capped with scroll in sheet | ◐ panel: fills the remaining height and scrolls; new-item dialog grows uncapped |

## 6. Home, overview, filters, modules, labels, pins

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Home reachable from sidebar | ✅ Home button across from the sidebar button, ⌘0 | ✅ Home nav item | ✅ Home tab |
| Home blocks: overdue, due this week, in progress, projects grid | ✅ four styles (Day, Week, Focus, and the blocks as Cards), chosen on the page, in Settings, or ⌃⌘1–4; a bar to show one project, filter, and add; Day grouped by time or project, with quick add; items open beside the page; finish with undo, and drag to another day in Week; in Cards, rows and tiles have no context menus | ✅ rows and tiles have context menus | ◐ blocks exist; rows/tiles have no context menus |
| Overview page | ✅ four styles, chosen on the page, in Settings, or ⌥⌘1–4: Tiles (a tile for every item, with pictures or shapes and colors to choose), Map (modules by status, with drag), Story (a timeline), and Cards: stat tiles (incl. Overdue), progress, due-soon and completed cards, clickable label/module cards, Edit Project… | ◐ open, in-progress, overdue and done tiles; labels card has no per-label progress | ◐ display-only: progress + lane counts, nothing clickable |
| Filters Type/Priority/Labels/Module | ✅ | ✅ | ✅ |
| Filters by state, due date (late, today, next 7 days, none), and words in the title, notes, or ID | ✅ words with ⇧⌘F | ✅ words with Ctrl+Shift+F | ✅ all in the Filters menu |
| Saved views: a filter with a name in the sidebar, for one project or all of them; rename, reorder, change its filter, delete | ✅ ⇧⌘V, also in ⌘K | ✅ Ctrl+Shift+V, also in Ctrl+K | ✅ Ctrl+Shift+V, also in Ctrl+K |
| Filter by assignee (or unassigned); a new item goes to the one person shown | ✅ once a project has more than one person or something assigned | ✅ same as macOS | ✅ same as macOS |
| My tasks on Home, once something is assigned to you | ✅ a My tasks button on the bar, in every style | ✅ a My tasks block | ✅ a My tasks block |
| What others changed since you last looked: a summary above the page, a dot on changed items | ✅ on cards and rows; opening an item or Mark Changes as Read (⌥⌘U) clears it | ✅ the same, Ctrl+Alt+W | ✅ on cards and rows; opening an item or marking all as read clears it |
| Activity of a shared project by day, with a filter by person | ✅ ⌘5 | ✅ Ctrl+5 | ✅ Activity in the sidebar, Ctrl+Shift+R |
| Comments below a work item, in Markdown, with a list of people after "@"; your own can be edited and deleted | ✅ | ✅ | ✅ |
| Inbox: mentions, comments, answers, and items assigned to you, with what is unread | ✅ beside Home, ⌥⌘N | ✅ in the sidebar, Ctrl+Alt+N | ✅ in the sidebar, Ctrl+Shift+B |
| Notifications about the Inbox while Mugen isn't in front, with a setting | ✅ asks macOS for permission when the first one is due | ✅ | ✅ |
| Reminder each morning of what is due and late, at a time you choose, while Mugen is open | ✅ Settings › General | ✅ Settings › General | ✅ Settings |
| Reminder of a single work item, on its due date or the day before; its notification has Open, Done, and Tomorrow | ✅ task panel or Task › Remind Me, ⇧⌘D | ✅ task panel | ✅ task panel |
| Icon beside the clock or in the menu bar with what is due today and late, Quick Add, and Quit; Mugen stays open there when its window closes | ✅ Settings › General, off by default; also stays in the Dock | ✅ Settings › General, off by default | ❌ |
| Start when you sign in to the computer | ✅ Settings › General, off by default; says when it is turned off in System Settings | ✅ Settings › General, off by default; says when Windows turned it off | ❌ |
| Blocked filter on board and list | ✅ | ✅ in the Words and views menu | ✅ "Blocked only" in the Filters menu |
| Filter state persistence | ◐ session only; cleared on project/Home change and when a task opens from Home, search, or Overview; kept across tabs | ◐ same as macOS | ◐ session only; also cleared on every tab switch and when opening an item the board doesn’t show |
| Active module scope chip with clear | ✅ view, module, or words chip (no label chip) | ✅ view, module, or words chip | ✅ view or module pill with ✕ clears it (Filters button also tinted) |
| Display menu: card fields, backlog, density, done window | ✅ | ✅ (+ swimlanes here, not in Settings) | ✅ (+ card glass/solid and swimlanes) |
| Board display settings per project | ❌ one global UserDefaults set for every project | ✅ layout, backlog, density, swimlanes, done window, card fields, and card style under `boardPrefs` in `settings.json`; a project with none starts from the previous global value | ❌ one global key=value set for every project |
| Modules tab: cards, progress, editor | ✅ name + description in one sheet | ✅ name + description in one editor | ◐ create asks name only; description via separate prompt |
| Archive and unarchive modules | ✅ Archived section on Modules; archived modules and their pins are hidden from the sidebar | ✅ Archived section with Restore, hidden sidebar entries and pins | ❌ |
| Module delete confirmation | ❌ immediate | ✅ confirms | ✅ confirms |
| Labels tab + management (add/rename/recolor/delete) | ✅ managed in Project Settings; tab is display + "View on Board" | ✅ managed in Project Settings, or right-click a label in the sidebar or on the tab (Delete confirms); tab adds progress bars | ✅ managed on Labels page |
| Pin task/module to sidebar + reorder pins | ✅ drag reorder | ✅ native drag + Move up/down | ◐ Move up/down via context menu only |
| Foldable sidebar sections (Pinned/Modules/Labels) | ✅ remembered globally by name | ✅ remembered globally by key | ❌ sections always expanded |
| Cycles tab/page/picker/pins | ❌ | ❌ | ❌ (core store CRUD exists, no CLI either; see Appendix A) |

## 7. Search & command palette (⌘K / Ctrl+K)

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Cross-project search: projects, tasks, modules | ✅ core-ranked; 40 tasks, ≤8 projects, ≤8 modules | ✅ core-ranked; 40 tasks, ≤8 projects, ≤8 modules | ◐ core `search`; 12 tasks, ≤8 projects, ≤8 modules; list doesn't scroll |
| Settings reachable from palette | ✅ opens pane, scrolls, highlights row | ✅ opens pane and highlights the card | ❌ settings are not searchable |
| Palette command breadth | ✅ ~28 command builders (navigation, project, tab, layout, swimlanes, task actions, connectors), expanded per project/lane; no import/export | ✅ same set minus Swimlanes, with Run All Connectors (26 builders); no import/export | ◐ 11 hardcoded commands (work item links, new item/project, home, Kanban, List, sidebar, settings, configure connectors, export, import), matched by title substring, no keywords |
| Labels as search results | ❌ (label names are match fields, not results) | ✅ opens the label's board; the project's name or key narrows it | ❌ |
| Empty-query project switcher | ✅ all projects + 2 new commands | ✅ all projects + 2 new commands | ❌ only the 11 commands; results appear on typing, above the commands |

## 8. Links, commits, history & agent claims

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Parent and child work items | ✅ Subtasks in the panel (⌘J), Parent row, searchable parent picker (⌃⌘P), progress on cards and rows (stays on this computer in a shared project) | ✅ Parent picker, inline subtasks (Ctrl+Shift+O) and board progress (stays on this computer in a shared project) | ✅ Searchable Parent picker, subtasks in the panel with a field to add one, progress on cards and rows (stays on this computer in a shared project) |
| Questions about open subtasks | ✅ asked before a parent is finished or archived (menus, keys, drag): do the same to them, leave them, or cancel; a bar offers the parent when its last subtask is done | ✅ same, the bar stays until closed | ✅ same as macOS |
| Subtasks on cards | ✅ the parent's name on a subtask's card; the parent's card lists its subtasks (click the count, ⌃⌘U); "Subtasks as cards" in the display options hides their own cards (⌃⌘H) | ✅ same (Ctrl+J, Ctrl+Alt+D) | ✅ same (Ctrl+J, Ctrl+H) |
| Subtask from a checklist line | ✅ "From the Checklist" in the task panel; the line and what is indented below it leave the notes | ✅ same | ✅ same |
| Internal links blocks/relates/evidence in GUI | ✅ Add Link sheet (⌘L; search by id or words; blocks, blocked by, relates), Links section, badges, open target, http evidence, remove | ✅ Add Link dialog (Ctrl+L), badges, open target, launch http evidence, remove | ◐ Links in the task panel with state, open target; Links dialog (Ctrl+L) with search by id or words, remove; evidence copy only |
| Blocked chip on board (unfinished blocker) | ✅ board cards only | ✅ board cards and list rows | ✅ board cards and list rows |
| "Ready to start" notice when the last blocker is done | ✅ bar at the bottom of the window, with Open | ❌ | ✅ bar at the bottom of the window, with Open |
| Outside (connector) links shown on a task | ✅ read-only chips; click opens an HTTP(S) URL (disabled without one), copy ID/URL | ✅ read-only chips; click opens an HTTP(S) URL (copies the ID without one), copy ID/URL | ✅ read-only references, copy ID and open or copy HTTP(S) URLs |
| Outside links create/disconnect in GUI | ❌ CLI/connector only | ❌ CLI only | ❌ CLI only |
| GitHub sign-in | ✅ Settings › GitHub, with the code to copy | ✅ Settings › GitHub, with the code to copy | ✅ Settings › GitHub, with the code to copy |
| Link a repository and import its GitHub issues | ✅ Project Settings › GitHub, ⇧⌘G: search, tick issues, filter by label | ✅ Project Settings › GitHub, Ctrl+Alt+G: search, tick issues, filter by label | ✅ Project Settings › GitHub: search, tick issues, filter by label |
| Make a project of a GitHub repository | ✅ Add from GitHub… in the empty states, File menu, ⌥⇧⌘N, ⌘K | ✅ Add from GitHub… on the welcome screen, in the empty states, File menu, Ctrl+Alt+Shift+N, Ctrl+K | ✅ Add from GitHub… in the empty states, Ctrl+K |
| Two-way sync with GitHub issues | ✅ once a minute while the app is open, Sync with GitHub Now ⌥⌘G, Create GitHub Issue ⌃⌘G, a notice on the board when it fails | ✅ once a minute while the app is open, Sync with GitHub Now Ctrl+Alt+Y, Create GitHub Issue Ctrl+Alt+U, a notice on the board when it fails | ✅ once a minute while the app is open, Sync Now, Create GitHub Issue, a notice on the board when it fails |
| New GitHub issues become items by themselves | ✅ asked when linking, with how many come in; a switch in Project Settings | ✅ same | ✅ same, the switch in the project's GitHub window |
| Who has an issue on GitHub | ✅ `@name` on cards, rows, and in the task panel; taking an item assigns you there and asks before you join someone | ✅ same | ✅ same |
| Own title and notes kept off GitHub | ✅ a switch per project; Send to GitHub… or Use GitHub's in the task panel | ✅ same | ✅ same |
| Start Work (a branch in its own folder) | ◐ ⌃⌘B or the task panel; removing the folder is CLI only (`mugen remove-folder`) | ◐ Ctrl+Alt+B or the task panel; not for repositories inside WSL; removing the folder is CLI only (`mugen remove-folder`) | ◐ from the task panel; removing the folder is CLI only (`mugen remove-folder`) |
| Pull request state on a task, Done when it merges | ✅ on cards and in the task panel | ✅ on cards and list rows, and in the task panel | ✅ on cards and in the task panel |
| File attachments on work items | ✅ GlassGroup section, drag & drop, NSOpenPanel multi-select, QuickLook thumbnails, Open, Show in Finder, Remove, missing-file state, ⇧⌘A, clipboard image paste | ✅ Picker, drag & drop, thumbnails, open, reveal in Explorer, remove, and missing-file state in TaskPanel | ✅ FileDialog multi-select, DropTarget, gdk_pixbuf thumbnails, gio open, FileManager1 reveal (w/ parent-dir fallback), confirm-gated remove, missing-file state |
| Commit ID set/view/unlink in GUI | ✅ field with resolve, unlink, copy full hash; Show/Hide Commit Date ⌥⌘D | ✅ link, change, unlink, and copy full hash in the task panel | ❌ GUI; values preserved untouched through edits / CLI |
| Commit details (full `git show`, open on GitHub/GitNav) | ✅ local sheet + external destinations (setting), Open Commit ⌥⌘O | ✅ dialog with the full text, open on GitHub | ❌ |
| History tab per task | ✅ who (“Ama”, “Claude for Ama”) + sync outcome (applied/older/refused) | ◐ the tool only, not the person; relative time, and sync outcome (applied/older/refused/renumbered) | ✅ who and sync outcome when recorded |
| Restore a single history change in GUI | ◐ task changes (`t<seq>`) only; no project-level (`e<seq>`) | ◐ task changes (`t<seq>`) only; no project-level (`e<seq>`) | ❌ CLI (`restore-change`) |
| Time tracking (log time, one running timer, delete an entry) | ❌ GUI · ✅ CLI (`time…`) | ❌ GUI · ✅ CLI (`time…`) | ❌ GUI · ✅ CLI (`time…`) |
| Archive/restore task + archived-items view | ✅ sheet per project | ✅ dialog per project | ✅ page per project (rows cannot be opened) |
| Delete archived task for good | ✅ always confirms (ignores the delete setting) | ✅ inline confirm | ✅ confirms |
| Your name, emoji picture, and color | ✅ Settings › General | ✅ Settings › General | ✅ Settings › You |
| People of a project: add, rename, This Is Me, remove, bring back | ✅ Project Settings | ✅ People… in the project menu and Project Settings, Ctrl+Shift+H, Ctrl+K | ✅ Project settings › Manage…, Ctrl+K |
| Assign a work item to a person, shown on its card | ✅ task panel, sheet, context and Task menus, ⇧⌘M for yourself, ⌘K | ◐ task panel, context and Task menus, Ctrl+Shift+U, Ctrl+Shift+M for yourself, Ctrl+K; not in the work item sheet | ✅ task panel, form, card menu, Ctrl+Shift+A, Ctrl+Shift+M for yourself |
| See which AI agents are installed, add your own command | ✅ Settings › Agents: version, path, or what is wrong; Look Again, Add Command, Remove | ✅ Settings › Agents: version, path, or what is wrong; Look Again, Add Command, Remove | ✅ Settings › Agents: version, path, or what is wrong; Look Again, Add Command, Remove |
| Choose the default agent and one per project | ✅ Settings › Agents, Project Settings | ✅ Settings › Agents, Project Settings | ✅ Settings › Agents, Project settings |
| Planning providers (Test, model, use and remove) | ✅ Settings › Agents | ✅ Settings › Agents | ✅ Settings › Agents |
| Planning helpers (break down, draft, tidy, weekly update, ask; preview, add selected, undo) | ✅ ⌘7, ⌘K; not in shared projects | ✅ Ctrl+7, Ctrl+K; not in shared projects | ✅ Ctrl+7, Ctrl+K; not in shared projects |
| Start with Agent (brief, branch, and the agent in your terminal) | ✅ ⇧⌘B, the task panel, card menu, ⌘K; optional offer on a move to In Progress; your own lines per project | ✅ Ctrl+Shift+B, the task panel, card menu, Ctrl+K; Windows Terminal or a console window; optional offer on a move to In Progress; your own lines per project | ✅ the task panel and card menu; optional offer on a move to In Progress; your own lines per project |
| Agent runs (Agents page, Runs tab, time and last note on cards, Stop, Resume) | ✅ ⇧⌘J | ✅ Ctrl+Shift+J | ✅ Ctrl+Shift+J |
| Review an agent's work (changed lines, the project's checks, Accept, Ask for Changes, Discard) | ✅ ⇧⌘Y, the Agents page, Runs tab, card menu, ⌘K; checks in Project Settings | ✅ Ctrl+Shift+Y, the Agents page, Runs tab, card menu, Ctrl+K; checks in Project Settings | ✅ Ctrl+Shift+Y, the Agents page, Runs tab, card menu, Ctrl+K; checks in Project settings |
| A queue that works through tasks with agents (order, limits, pause, Stop All) | ✅ ⌃⌘J, the Agents page, card and module menus, ⌘K; Go or Pause with ⌥⇧⌘J; Stop All in the sidebar | ✅ Ctrl+Shift+Q, the Agents page, card and module menus, Ctrl+K; Go or Pause with Ctrl+Alt+Q; Stop All in the sidebar | ✅ Ctrl+Shift+Q, the Agents page, card and module menus, Ctrl+K; Stop All in the sidebar |
| What agents and planning helpers used this week (time of agents, tokens as reported), with weekly limits | ✅ the Agents page, Runs tab, Planning Helpers; ⇧⌘L | ✅ the Agents page, Runs tab, Planning Helpers; Ctrl+Shift+L | ✅ the Agents page, Runs tab, Planning Helpers; Ctrl+Shift+L |
| Agent chip / held-by display | ✅ card, row, panel (blocked highlighted on card/row) | ✅ card, row, panel | ✅ card, row, panel |
| Release a held task from GUI | ✅ panel, menus, palette, ⌥⌘L | ✅ panel, menus, palette, Ctrl+Alt+L | ✅ panel button and card menu |
| Claim a task / set yourself Working or Blocked in GUI | ❌ by design (apps never claim) | ❌ by design | ❌ by design |
| Share a project with invited people through a private Git repository | ✅ Share Project ⇧⌘S; invite, let in, remove, owners, and leave in Project Settings › People | ✅ Share Project Ctrl+Shift+S, Ctrl+K; invite, let in, remove, owners, and leave in People | ✅ the project menu, Ctrl+K; invite, let in, remove, owners, and leave in People |
| Share a project through a relay of your own, without a Git repository | ✅ Share Project, Relay; changes arrive within seconds | ✅ same | ✅ same |
| Step-by-step guide to sharing a board | ✅ File › Sharing Guide, ⌘K, and from Share, Invite, and Join | ✅ Help › Sharing Guide, Ctrl+K, and from Share, Invite, and Join | ✅ Ctrl+K, and from Share, Invite, and Join |
| Join a shared project from a `mugen://` link or by pasting it | ✅ ⌥⌘J, ⌘K | ✅ Ctrl+Alt+J, Ctrl+K; Windows opens the links with Mugen, which Settings › General turns off | ✅ Ctrl+K |
| Whether a shared project is up to date, and what waits to be sent | ✅ header, sidebar, Project Settings › People; syncs by itself, or ⌥⌘S | ✅ header, sidebar, People; syncs by itself, or Ctrl+Alt+S | ✅ header, sidebar, People; syncs by itself, or Sync Now |
| Attached files in a shared project | ✅ up to 10 MB each; the row says when one is on its way, waits to be sent, or isn't shared | ✅ same | ✅ same |
| Both versions when two people changed one field of a work item | ✅ task panel › View Both, ⌥⌘V | ✅ task panel › View Both, Ctrl+Alt+V | ✅ task panel › View Both |

## 9. Settings, appearance, themes & app icon

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Settings window with panes + search jump-to-setting | ✅ 880×700 default (resizable, Esc clears search then closes), 7 panes, ⌘F search, ⌘K handoff, scroll + highlight | ✅ 880×700 default (resizable, Esc clears search then closes), 6 panes (no Connectors), Ctrl+F search, Ctrl+K handoff | ◐ single 440px modal, subset of controls, no search, no panes |
| Appearance system/light/dark + accent choice | ✅ follows system accent option | ✅ follows Windows accent option | ✅ follows GNOME scheme/accent when available (other desktops: light unless set); accent defaults to blue, system accent is opt-in |
| Global interface style (glass vs solid everywhere) | ✅ Liquid Glass / Solid setting | ◐ experimental "tinted search and menus" toggle only | ◐ translucent CSS on board cards only |
| Card glass/solid style | ✅ own setting, real glass effect | ◐ "Acrylic" label over a translucent brush in dark mode only; light cards opaque white (no AcrylicBrush used) | ◐ Display menu picker; board cards only, Home blocks stay solid |
| Per-project theme editor (≤3 colors, Auto/Light/Dark, intensity, grain) | ✅ Arc-style dot field, live preview, saves on close | ✅ same editor; swatch pages unlabelled | ✅ same editor incl. live preview |
| Theme tint scope (window+sidebar / sidebar only / off) | ✅ | ✅ | ❌ no setting; theme always tints window, sidebar, and page |
| App icon picker, 11 styles × light/dark look | ✅ live Dock icon; Finder icon updates at next build | ✅ live window icon and matching Start Menu and taskbar shortcuts | ◐ name-only dropdown, no thumbnails; writes hicolor PNG |
| Open at launch (Home or last project) | ✅ | ✅ | ◐ last project restored; no setting |
| Settings storage | ✅ UserDefaults | ✅ `settings.json` beside the store | ✅ key=value file in XDG config |
| Told about a new version | ✅ asked once; then a daily look at GitHub, a card in the sidebar, What's New with Download, ⇧⌘U | ✅ asked once; then a daily look at GitHub, a card in the sidebar, What's new with Download, Ctrl+Shift+F1 | ✅ asked once; then a daily look at GitHub, a card in the sidebar, What's new with Download |

## 10. Import, export & backup

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Export all data to JSON | ✅ ⇧⌘E | ✅ Ctrl+Shift+E | ✅ Ctrl+Shift+E |
| Export one project | ✅ Project menu | ✅ Project menu | ✅ Project menu |
| Import with Merge / Replace All | ✅ mode alert, summary alert | ✅ mode dialog, summary dialog | ✅ confirm dialog (merge default); Replace writes a safety backup first; summary in a generic message dialog |
| Import older export versions (v1–13) | ✅ same core importer | ✅ | ✅ |
| Automatic daily backup, keep newest 14, Back Up Now | ✅ launch check + Data pane | ✅ hourly timer + Data pane button | ◐ startup/hourly check, keeps 14 (pre-import backups count, and one skips that day's automatic backup); no Back Up Now, no on/off setting |
| Attached files in backups, brought back on import | ✅ setting in Data pane, on by default; summary alert counts missing files | ✅ setting in Data pane, on by default; summary dialog counts missing files | ✅ checkbox in Settings, on by default; summary counts missing files |
| Open data file / backups folder in file manager | ✅ "Show in Finder" | ✅ Explorer select/open | ✅ Settings opens the data and Backups folders |

## 11. Connectors

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Connector management GUI (install, fields, secrets, permissions, schedule, test, actions, log, run/stop, reset) | ✅ Settings › Connectors, full manifest-field rendering | ✅ Settings › Connectors (Ctrl+Alt+K), full manifest-field rendering | ◐ Settings lists installed connectors, missing settings and Run now for enabled one-shot jobs; Ctrl+K → Configure connectors edits global scalar fields and secrets. Other operations use the CLI |
| Per-project connector enable + settings | ✅ in Project Settings | ✅ in Project Settings | ❌ CLI (`connector enable/set … --project`) |
| Scheduler runs while the app is open | ✅ in-process hub, 1s generation poll | ✅ in-process hub, 1s generation poll | ❌ run `connector serve` separately |
| Attention indicator outside Settings | ✅ puzzle button appears in the bottom bar while a connector needs attention | ✅ the same button in the bottom bar | ❌ |
| Run All Connectors from menu/palette | ✅ ⌥⌘R | ✅ Ctrl+F5, File menu, palette | ❌ CLI (`connector run ID` each, or `connector serve`) |
| Connector questions (e.g. S3 Sync's Send or Discard after rejoining) | ✅ dialog over the window with Decide Later, and on the connector's row | ✅ dialog over the window with Decide Later, and on the connector's row | ❌ CLI (`connector run ID` prints it; `--action` answers) |

## 12. Keyboard, menus, platform & agent entry points

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Menu bar with the full command set | ✅ App/Edit/File/Project/View/Task menus | ✅ title-bar File/View/Project/Task/Help (no Swimlanes item: Display menu only) | ❌ no menu bar; popovers, context menus, tooltips only |
| Keyboard Shortcuts help | ❌ | ✅ Ctrl+/ dialog renders the command table | ❌ |
| Shortcut on every menu/context action | ◐ 6 menu items have none (Archived Work Items, Leave Project, Delete Project, Archive Task, Delete Task, Stop All Agents of the Queue); context-menu actions have none | ◐ 8 menu commands have none (Exit, Archived Work Items, Delete Project, Archive Task, Delete Task, Stop All Agents of the Queue, Agents guide, About); context-menu actions have none | ◐ limited global set (Ctrl+0, Ctrl+,, Ctrl+Shift+I/E, Esc, …; no tab, lane-create, or module shortcuts) |
| Live reload when CLI/agent writes externally | ✅ 1s `data_version` poll; skips during a drag, inline rename, or New Project form; panel merges edits | ✅ same poll, same skips; panel protects unsaved text | ◐ 1s poll, never pauses; each reload rebuilds page and sidebar, dropping half-typed inline entries, open popovers, and a drag in flight |
| CLI available from shipped install | ✅ app binary itself, via `Contents/Helpers/mugen` symlink | ◐ separate `bin\mugen.exe`; GUI ignores its own argv | ✅ same binary: any argument runs the CLI |
| MCP server (`mugen mcp`) | ✅ same binary | ✅ `bin\mugen.exe mcp`; Settings buttons copy Windows + WSL commands | ✅ same binary |
| Sync feed `changes` / `apply` / `batch` | ❌ GUI · ✅ CLI | ❌ GUI · ✅ CLI | ❌ GUI · ✅ CLI |
| Install `mugen` on PATH from inside the app | ✅ Settings › General links it in `~/.local/bin`; another program's is left alone; the PATH line to add is shown, not written | ✅ Settings toggle edits user PATH | ✅ Settings links it in `~/.local/bin`; another program's is left alone; the PATH line to add is shown, not written |

## Appendix A — Core capabilities with no (or CLI-only) GUI surface

These live in `core/`; except where noted they work identically through the CLI/MCP
binary on all three platforms, and the GUIs above simply don't expose them.

- **Cycles:** full CRUD on the store (`cycles`, `create_cycle`, `update_cycle`,
  `delete_cycle`), reachable through UniFFI and the FFI dispatch only — **no CLI command
  or MCP tool**, and no GUI calls them (Windows has wrappers, unused). Task `cycle_id` and
  cycle pins are stored; cycle writes enter the change feed, round-trip through
  export/import/apply, and `e<seq>` changes can be restored. Cycle names are not indexed
  by `search.rs`.
- **Sync feed:** `changes` (with `--follow`, `--connector`), `apply`, hybrid clocks and
  per-field last-writer-wins are `pub(crate)` in the core — CLI and connectors only. GUIs
  instead poll `data_version()` once a second.
- **Time tracking:** logged time and one running timer per device (`log_time`, `start_timer`,
  `stop_timer`, `list_time` in the CLI, MCP, and C ABI). Deleting an entry (`time-delete`) is on the
  command only. Entries sync between your own devices (never in a shared project), export, and can be restored; no GUI shows or starts them.
- **Batch:** `openboard batch` (one transaction, `$N.field` references) — CLI/connector only.
- **Agent-only tools:** `claim_task`, `set_agent_session` (Working/Blocked). No shipped GUI
  calls them: macOS uses `claim_task` only in seed data and never calls
  `set_agent_session`; Windows uses `ClaimTask` in seed data and `SetAgentSession` in tests
  only; Linux calls neither (only `release_task`).
- **Connector permissions model:** `read/write-tasks/links/create/delete/apply` are enforced
  for running connectors by `core/src/connector/guard.rs`; the declared `network` permission
  is shown at install time but explicitly unenforced, and `set_project_repository` maps to
  no permission (connectors can never call it).
- **Store methods present on bridges but unused by GUIs** (non-test call sites):
  - all three: the cycle methods; `search_tasks` (tasks-only search); `create_project` (GUIs use
    `create_project_from`; macOS calls it only in seed data).
  - macOS: `set_outside_state`, `disconnect_task`, `outside_link`,
    `connector_state`, `set_connector_state`; `connect_task` only in connector checks.
  - Windows, not wrapped in C# (9 of the 65 FFI methods): `save_project_settings`
    (atomic), `update_task_from`
    (field-level merge; Windows uses full-object `update_task`), `restore_change`, and the
    six outside-link and connector-state methods (`outside_link`, `connect_task`, `set_outside_state`, `disconnect_task`, `connector_state`,
    `set_connector_state`). Wrapped but unused: cycles, `SearchTasks`, `CreateProject`.
  - Linux: connector state, cycles,
    `create_project`, `update_task_from`, `restore_change`,
    `save_project_settings`, `suggest_project_key`, `rename_project`, repository and commit.
- **FFI gaps:** the dispatch lacks `resolve_commit` (`set_task_commit` resolves on save).
  `hub_*` is the connector hub, `github_*` the GitHub one, `agent_*` the agent one, `share_*` the sharing one, and `job_*` runs any call that takes a while.

## Appendix B — Windows implementation and checks

- All three apps use [JSON export format 18](core/src/transfer.rs) and can import older exports.
- The window opens at 1320×840 scaled to the display, with an 800×560 minimum.
  It responds to fullscreen changes but has no F11 toggle. Store errors appear in an InfoBar.
- The sidebar pager switches projects past 30% or on a flick. Folding a section affects
  all projects. Drag pinned rows to reorder them. Drag projects in Manage Projects,
  or use its arrows, to reorder them.
- Rename a project or change its icon from the sidebar or page header. The New Project form
  accepts up to ten characters in the key field. The core enforces five alphanumeric
  characters at most when saving.
- Board lanes range from 240 to 380 pixels. Titles wrap to four lines. List rows show
  all labels. Double-click a row's title to rename it, or the rest of the row to edit the work item. The sheet offers quick dates,
  while the panel has a clear button.
- Use Ctrl+/ to see shortcuts. The Help menu also links to the agents guide.
  Context menu actions can lack a keyboard shortcut.
- [Core tests](windows/tests/OpenBoard.Core.Tests/) exercise the C# wrapper against the Rust
  library. The [UI test script](windows/tests/ui/run.ps1) uses WinApp CLI with
  `APP_STORE` under `%TEMP%`, `APP_SEED=1` for sample projects and `APP_SET` for settings.
  `APP_PICK_FILE` supplies a test file path.
- The [C ABI](core/src/ffi.rs) takes NUL-terminated UTF-8 strings. Optional arguments
  may be null. If supplied, the error output for `ob_store_open` needs writable space
  for one pointer. Close each handle once with `ob_store_close` and release each returned
  string once with `ob_string_free`.

## Appendix C — Platform-only features (no equivalent to compare)

- **macOS:** Liquid Glass material system with macOS 15 fallback (`Theme.swift`); Dock icon
  restyled at runtime in the chosen style/look; traffic lights repositioned to toolbar
  height and hidden with the sidebar; sidebar peek with 350ms grace; AppKit menus as
  fallback when SwiftUI sidebar context menus don't appear; Show in Finder for the data
  file, backups, and connector folders.
- **Windows:** Mica backdrop with theme wash/gradient/grain layering; separate Settings
  *window* (NavigationView) instead of a pane; Keyboard Shortcuts dialog (Ctrl+/); "tinted
  search and menus" experimental overlay tinting; runtime-generated multi-size `.ico` app
  icon; Settings buttons that copy `claude mcp add` commands for Windows and WSL; PATH
  install toggle; honours the Windows Animations setting and High Contrast; notes editor
  with its own 200-step undo/redo and plain-text paste; per-project board display settings
  (`boardPrefs` in `settings.json`); priority icons fade to neutral gray on done items;
  `AutomationId`s on nearly every interactive element (not the Add Link dialog's fields)
  driving the WinApp UI tests.
- **Linux:** compact mode under 1100px (panel replaces sidebar, Home stacks) for tiling
  compositors; Cairo-drawn 16px-grid UI icons with no icon-theme dependency (project
  symbols on a 256 grid from Phosphor paths); bundled Inter font registered process-only
  via fontconfig; `GSK_RENDERER=cairo` default with measured rationale; `ob-` CSS class
  namespacing so desktop themes can't restyle the app; first-run hicolor icon installation
  and a rootless `install.sh` (binary + desktop entry).
- **All platforms (by design):** no collaborators/members, no analytics, no notifications,
  no widgets — the apps are local-first and single-user.
