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

## What it does

### Plan the work

- **Board or list**, with a backlog and lanes you name yourself. Items have an id such as `WEB-12`, a type,
  priority, labels, a module, a due date, attachments, and links to what blocks them.
- **Home** gathers what is late, due this week, and in progress from every project.
- **Search and commands** in one place: <kbd>⌘K</kbd> or <kbd>Ctrl K</kbd>.
- **Quick Add** reads a whole item from one line: `Fix header #WEB !high tomorrow *Bug`. It is a small window in
  all three apps, and `mugen quick` in the command.
- **Notes in Markdown**, formatted as you type, with flowcharts, sequence diagrams, tables, and images
  drawn right in the note, also images on GitHub or elsewhere on the web.
- **Saved views** keep a filter under a name in the sidebar, for one project or all of them.
- **Reminders** each morning for what is due, or for a single item at a time you pick.
- **Repeating items** come back every day, week, or month, or some days after you finish them.
- **Subtasks** split an item up, and a line of a checklist can become one.
- **Dependencies** draws what waits for what, and marks the longest chain still open.
- **History** keeps every change to an item: what it was, what it became, and who did it. Any of them can be
  set back.
- **A look per project**: up to three colors, light or dark, grain, and an icon or emoji.

### Hand a card to an agent

- **Start with Agent** makes a branch in a folder of its own, opens your terminal, and starts Claude Code,
  Codex, or another tool you have installed. You read the brief it gets before it starts.
- **Follow it** on the Agents page and on the card: working, waiting for you, or done.
- **Review it** in Mugen: its summary, the changed lines, and your project's own checks. Then accept, ask for
  changes, or discard.
- **Planning helpers** break an item into subtasks, draft one from a rough line, tidy the backlog, write a weekly
  update, or answer a question about the board. They use the AI provider you choose, with your own key, or a model on your computer. You see
  the suggestion before anything is added, and they stay off in shared projects.
- **Claims** keep two agents off the same item. Agents read and change the board through the
  [`mugen` command or its MCP server](#the-mugen-command), and everything they do is in History.

### Work with GitHub

<img src="site/shared/shots/mugen-github.webp" alt="Mugen on Windows: an open item shows its GitHub issue, its pull request, its branch, and a button to start an agent." width="720">

- **Issues** come onto the board as items, new ones by themselves if you like, and the two stay in step:
  title, notes, labels, open or closed.
- **Start from a repository**: **Add from GitHub…** makes a project of it, with its issues on the board.
- **See who has an issue** on its card, and take one that nobody has: GitHub then shows you on it.
- **Someone else's repository** works too. Use the sign-in of GitHub's [`gh`](https://cli.github.com) command,
  or ask the owner to install Mugen's GitHub app.
- **Start Work** makes the branch from the card. The card then shows the state of its pull
  request, and moves to Done once the branch is merged.
- **Commits**: tie an item to a commit in your local repository, with its exact time.

### Share it with people you choose

- **Share a project** through a private Git repository of yours. Its changes are encrypted before they leave
  your computer, and only the people you let in can read them. Attached files up to 10 MB go along.
- **Or through a relay**, [a small server you run yourself](relay/README.md). People then need only your
  invitation, and changes arrive within seconds. It can't read them either.
- **Assign items, comment, and mention** people with `@`. The Inbox shows what is for you, and the Activity
  page what changed since you last looked.
- A board you use alone shows none of this.
- New to it? [Share your board with your team](#share-your-board-with-your-team) goes step by step.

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
| **Mac** | [Mugen.dmg](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen.dmg) | 6 MB | macOS 15 or later |
| **Windows** | [x64](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen-windows-x64.zip) or [ARM64](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen-windows-arm64.zip) | 70 MB | Windows 10 version 2004 or later |
| **Linux** | [x86_64](https://github.com/nanaagyei/mugenboard/releases/latest/download/Mugen-linux-x86_64.tar.gz) | 5 MB | GTK 4.12 or later, such as Ubuntu 24.04 |

- **Mac:** drag Mugen into Applications. It isn't notarized, so macOS stops it the first time: open System
  Settings › Privacy & Security, scroll down, and click **Open Anyway**. Once is enough.
- **Windows:** unzip it anywhere and run `Mugen.exe`. Nothing else has to be installed.
- **Linux:** unpack it and run `./install.sh` in the `Mugen` folder. It installs for you only, without root.

To look around with something on the board, import
[`samples/sample-data.json`](samples/sample-data.json) from the app.

**Updates:** Mugen asks once whether it may look for new versions, and tells you when one is out. You
download and install it yourself, and your data stays where it is.

## Share your board with your team

Mugen shows these steps too: **Sharing Guide** in the **File** menu on a Mac, in the **Help** menu on Windows, and in
the search (Ctrl+K) on Linux.

From download to a board you all work on. One person, the **owner**, has the board; everyone else joins it.

**Everyone, before you start**

1. Make sure you have the latest version of Mugen: [download it](#install) and install it. All of you need the
   same version.
2. Install [Git](https://git-scm.com/downloads) if `git --version` in a terminal doesn't answer.
3. Sign Git in to GitHub. The simplest way is GitHub's [`gh`](https://cli.github.com) command:
   run `gh auth login`, then `gh auth setup-git`.

**The owner, once**

4. Make a **new, empty, private** repository on GitHub, for example `team-board`, without a README.
   Don't use the repository of your code: this one only carries the board, encrypted.
5. Open the board in Mugen, open the project's menu (**⋯**, or right-click its icon), and choose
   **Share Project…**.
6. Choose **Git Repository**, enter your name as the others will see it, paste the address of the new
   repository, and click **Continue**.
7. Read what will be shared and click **Share Project**.

**The owner, for each teammate**

8. On GitHub, open the new repository › **Settings** › **Collaborators** › **Add people**, and add them.
   They have to accept GitHub's invitation first.
9. In Mugen, open the project's **People**, click **Invite Someone…**, and then **Copy Link**.
10. Send them the link. It is for one person, works once, and ends after 7 days.

**Each teammate**

11. Accept GitHub's invitation to the repository. It comes by email.
12. Open the link. If nothing opens, choose **Join a Shared Project…** in Mugen and paste it. That is in the
    **File** menu on a Mac and on Windows, and in the search (Ctrl+K) on Linux.
13. Enter your name and click **Ask to Join**. Mugen shows a code.
14. Tell the owner the code by phone or in person, not in the chat the link came through.

**The owner again**

15. Open **People**. The teammate is listed there as asking to join. Click **Let In…**, compare the code with
    the one they read to you, and let them in.

The board appears on their computer soon after. From then on everyone's changes arrive by themselves, about once
a minute while Mugen is open.

**If the board also follows a repository on GitHub**

- For now only **one** of you links the board to the repository with the code. If two do, each issue
  comes in twice.
- The others see the issues as items and can work on them. What they change reaches GitHub through the computer
  of the one who linked it, while Mugen is open there.

**If something doesn't work**

| What you see | What helps |
| --- | --- |
| The repository can't be reached | Run `git ls-remote ADDRESS` in a terminal. If that fails too, Git isn't signed in (step 3) or GitHub's invitation wasn't accepted (step 11). |
| The link doesn't work any more | It was used or is older than 7 days. Ask the owner for a new one. |
| The project doesn't appear after joining | The owner has to click **Let In…** (step 15), with Mugen open on both computers. |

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
- **Mac:** Settings › General › Command installs it.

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
online only for what you turn on, and for images in your notes that are on the web:

| When you | It talks to |
| --- | --- |
| connect GitHub | GitHub, about the repositories you link |
| share a project | the Git repository or relay you chose, with encrypted changes |
| allow update checks | GitHub, once a day, with nothing about you |
| use a planning helper | the AI provider you chose, with what the helper needs from your board |
| turn on a connector | whatever that connector is for |
| open notes with an image from the web | the site the image is on, which can see your internet address. Settings turns this off |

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
