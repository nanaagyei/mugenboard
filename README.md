<div align="center">

<img src="site/shared/icons/mugen-dark.png" alt="" width="96" height="96">

# Mugen

**A project board that lives on your computer.<br>
Work alone, invite a few people, or hand a card to an AI agent and review what it did.**

[![Latest version](https://img.shields.io/github/v/release/nanaagyei/mugenboard?label=version&color=46a758)](https://github.com/nanaagyei/mugenboard/releases/latest)
[![Quality checks](https://github.com/nanaagyei/mugenboard/actions/workflows/quality.yml/badge.svg?branch=dev)](https://github.com/nanaagyei/mugenboard/actions/workflows/quality.yml?query=branch%3Adev)

A free, native app for Mac, Windows, and Linux.<br>
There is no account and no Mugen server: a board is a file you own.

[Install](#install) · [What it does](#what-it-does) · [The `mugen` command](#the-mugen-command) ·
[Your data](#your-data) · [Website](https://nanaagyei.github.io/mugenboard/)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/shared/shots/mugen-dark.webp">
  <img src="site/shared/shots/mugen-light.webp" alt="A board for a night market in Mugen on Linux: lanes with work items, saved views and modules in the sidebar, and an open item with its details and a flowchart in its notes.">
</picture>

</div>

> [!NOTE]
> The download is still 0.3.0. What is marked **new** below was added after it and comes with the next
> release. To use it today, [build Mugen from source](BUILDING.md).

## What it does

### Plan the work

- **Board or list**, with a backlog and lanes you name yourself. Items have an id such as `WEB-12`, a type,
  priority, labels, a module, a due date, attachments, and links to what blocks them.
- **Home** gathers what is late, due this week, and in progress from every project.
- **Search and commands** in one place: <kbd>⌘K</kbd> or <kbd>Ctrl K</kbd>.
- **Quick Add** reads a whole item from one line: `Fix header #WEB !high tomorrow *Bug`. It is a small window on
  Windows and Linux, and `mugen quick` on all three. **new**
- **Notes in Markdown**, formatted as you type. The Mac and Linux apps also draw flowcharts, sequence
  diagrams, tables, and images right in the note. **new**
- **Saved views** keep a filter under a name in the sidebar, for one project or all of them. **new**
- **Reminders** each morning for what is due, or for a single item at a time you pick. **new**
- **Repeating items** come back every day, week, or month, or some days after you finish them. **new**
- **Subtasks** split an item up, and a line of a checklist can become one. **new**
- **Dependencies** draws what waits for what, and marks the longest chain still open. **new**
- **History** keeps every change to an item: what it was, what it became, and who did it. Any of them can be
  set back.
- **A look per project**: up to three colors, light or dark, grain, and an icon or emoji.

### Hand a card to an agent

- **Start with Agent** makes a branch in a folder of its own, opens your terminal, and starts Claude Code,
  Codex, or another tool you have installed. You read the brief it gets before it starts. **new**
- **Follow it** on the Agents page and on the card: working, waiting for you, or done. **new**
- **Review it** in Mugen: its summary, the changed lines, and your project's own checks. Then accept, ask for
  changes, or discard. **new**
- **Planning helpers** break an item into subtasks, draft one from a rough line, tidy the backlog, write a weekly
  update, or answer a question about the board. They use the AI provider you choose, with your own key, or a model on your computer. You see
  the suggestion before anything is added, and they stay off in shared projects. **new**
- **Claims** keep two agents off the same item. Agents read and change the board through the
  [`mugen` command or its MCP server](#the-mugen-command), and everything they do is in History.

### Work with GitHub

<img src="site/shared/shots/mugen-github.webp" alt="Mugen on Windows: an open item shows its GitHub issue, its pull request, its branch, and a button to start an agent." width="720">

- **Issues** come onto the board as items, and the two stay in step: title, notes, labels, open or
  closed. **new**
- **Start Work** makes the branch from the card. The card then shows the state of its pull
  request, and moves to Done once the branch is merged. **new**
- **Commits**: tie an item to a commit in your local repository, with its exact time.

### Share it with people you choose

- **Share a project** through a private Git repository of yours. Its changes are encrypted before they leave
  your computer, and only the people you let in can read them. Attached files up to 10 MB go along. **new**
- **Or through a relay**, [a small server you run yourself](relay/README.md). People then need only your
  invitation, and changes arrive within seconds. It can't read them either. **new**
- **Assign items, comment, and mention** people with `@`. The Inbox shows what is for you, and the Activity
  page what changed since you last looked. **new**
- A board you use alone shows none of this.

> [!WARNING]
> No security specialist has reviewed the encryption yet. Don't share anything that would do harm if it
> leaked.

### Connect the rest

[Connectors](CONNECTORS.md) are small programs in any language that sync a board with something else. Two come
with the code: [S3 Sync](samples/connector/s3/), which keeps your own computers in step through a bucket you own,
and a [text file inbox](samples/connector/inbox/).

The three apps share one core and nearly all of this, but not every detail.
[Feature parity](FEATURE_PARITY.md) lists what each one has, with its shortcuts.

## Install

| | Download | Size | Needs |
| --- | --- | --- | --- |
| **Mac** | [Mugen.dmg](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen.dmg) | 4 MB | macOS 15 or later |
| **Windows** | [x64](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen-windows-x64.zip) or [ARM64](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen-windows-arm64.zip) | 70 MB | Windows 10 version 2004 or later |
| **Linux** | [x86_64](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen-linux-x86_64.tar.gz) | 3 MB | GTK 4.12 or later, such as Ubuntu 24.04 |

- **Mac:** drag Mugen into Applications. It isn't notarized, so macOS stops it the first time: open System
  Settings › Privacy & Security, scroll down, and click **Open Anyway**. Once is enough.
- **Windows:** unzip it anywhere and run `Mugen.exe`. Nothing else has to be installed.
- **Linux:** unpack it and run `./install.sh` in the `Mugen` folder. It installs for you only, without root.

To look around with something on the board, import
[`samples/sample-data.json`](samples/sample-data.json) from the app.

**Updates:** Mugen asks once whether it may look for new versions, and tells you when one is out **(new)**. You
download and install it yourself, and your data stays where it is.

## The `mugen` command

The app comes with a command that follows the same rules. Changes show in the open window within a second.

```bash
mugen projects                             # what is there
mugen add WEB "Fix the footer links" --label Bug --due 2027-01-15
mugen next WEB                             # what to do now
mugen claim WEB-12 --agent claude          # no other agent can take it
mugen help                                 # all of it, for people and agents
```

It is also an MCP server. To give it to Claude Code:

```bash
claude mcp add mugen -- mugen mcp
```

Other MCP clients need the command `mugen` with the argument `mcp`. [AGENTS.md](AGENTS.md) is the full guide.

**Getting the command**

- **Linux:** `install.sh` puts it in `~/.local/bin`.
- **Windows:** turn on Settings › General › Add mugen to PATH, or use the full path of `bin\mugen.exe`.
- **Mac:** Settings › General › Command installs it **(new)**. In 0.3.0 it is at
  `/Applications/Mugen.app/Contents/Helpers/mugen`.

<details>
<summary><b>Using the Windows app from WSL</b></summary>

<br>

Run the Windows program from WSL. Don't install the Linux one there:

```bash
claude mcp add mugen -- /mnt/c/path/to/Mugen/bin/mugen.exe mcp
```

The Linux program would keep a board of its own that the Windows app never shows. Pointing it at the Windows
file under `/mnt/c` isn't safe either, because SQLite's locking doesn't work across that border.

</details>

## Your data

Everything is in one SQLite file, with attachments in a folder beside it:

| | |
| --- | --- |
| Mac | `~/Library/Application Support/Mugen/Mugen.sqlite` |
| Windows | `%APPDATA%\Mugen\Mugen.sqlite` |
| Linux | `~/.local/share/Mugen/Mugen.sqlite` |

Mugen makes a backup every day, and exports everything or one project as JSON. It has no telemetry. It goes
online only for what you turn on:

| When you | It talks to |
| --- | --- |
| connect GitHub | GitHub, about the repositories you link |
| share a project | the Git repository or relay you chose, with encrypted changes |
| allow update checks | GitHub, once a day, with nothing about you |
| use a planning helper | the AI provider you chose, with what the helper needs from your board |
| turn on a connector | whatever that connector is for |

An agent you start is a program of its own and uses the network the way it always does.

## Take part

| | |
| --- | --- |
| [Building](BUILDING.md) | build each app from source, and how the code is laid out |
| [Contributing](CONTRIBUTING.md) | how to report a bug, pick something to work on, and send a change |
| [Roadmap](https://github.com/nanaagyei/mugenboard/issues/9) | what is planned, and what is only an idea |
| [Security](SECURITY.md) | how to report a vulnerability in private |

## Where it comes from

Mugen started as a fork of [OpenBoard](https://github.com/igorsyrbu/openboard) by igorsyrbu and its
[contributors](https://github.com/igorsyrbu/openboard/graphs/contributors). The core and all three apps were
theirs first, and fixes still come from there. The two apps keep their data apart; Export and Import move a
board between them. The command also answers to `openboard`, unless OpenBoard itself is installed.

[MIT license](LICENSE)
