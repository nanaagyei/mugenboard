# Building Mugen

Three native apps share one Rust core:

| Part | Folder | Written in | How it reaches the core |
| --- | --- | --- | --- |
| Core, and the `mugen` command | `core/` | Rust, SQLite | |
| Mac app | `mac/` | SwiftUI | Swift bindings made by UniFFI |
| Windows app | `windows/` | C#, WinUI 3 | JSON over a small C ABI (`core/src/ffi.rs`) |
| Linux app | `linux/` | Rust, GTK 4 | uses the crate directly |

Every rule lives in the core, so the apps only show and ask. The second half of [AGENTS.md](AGENTS.md) is the
map of the code, for people and agents. Before you send a change, read [CONTRIBUTING.md](CONTRIBUTING.md).

Get the code first. `dev` is the branch to build:

```bash
git clone https://github.com/nanaagyei/mugenboard
cd mugenboard
```

## Mac

You need macOS 15 or later, the Xcode Command Line Tools (`xcode-select --install`), and Rust 1.91 or later
(`brew install rustup && rustup default stable`). Xcode itself isn't needed.

```bash
mac/build.sh --open
```

This builds the core, makes the Swift bindings, builds the app, installs it to `~/Applications/Mugen.app`, and
links the command to `~/.local/bin/mugen`. `--dmg` also writes `dist/Mugen-<version>.dmg`, and `--clean`
removes all build output.

## Windows

You need Rust, the .NET 8 SDK, and Visual Studio 2022 Build Tools with the "Desktop development with C++"
workload and the Windows SDK. In a Developer PowerShell, from the root of the repository:

```powershell
Push-Location core
cargo build --release --locked --lib --bin openboard
Pop-Location
Push-Location windows
dotnet publish src/OpenBoard.App -c Release -r win-x64 -p:Platform=x64 -o ../dist/Mugen-windows-x64
Pop-Location
& .\dist\Mugen-windows-x64\Mugen.exe
```

Run `dotnet` from `windows/`: `global.json` there pins the SDK, and dotnet looks for it only in the current
folder and the ones above it.

## Linux

You need Rust ([rustup.rs](https://rustup.rs)) and GTK 4.12 or later. On Ubuntu 24.04 or later:

```bash
sudo apt install build-essential libgtk-4-dev
linux/install.sh
```

This installs `~/.local/bin/mugen`, a desktop entry, and the icon. `mugen` alone opens the app; with arguments
it is the command. The font and the app icons are inside the program.

It draws on the CPU. For this flat window the GPU costs more than it gives: on Ubuntu with an RTX 5060, a board
at rest took 206 MB and 0.5% CPU with it, and 69 MB and 0.1% CPU without. `GSK_RENDERER=gl mugen` uses the GPU
anyway.

## A build of your own and your real board

The apps and the command open your real data by default. To try things out, point them at another file:

```bash
mugen --store /tmp/try.sqlite projects                                             # the command, everywhere
OPENBOARD_STORE=/tmp/try.sqlite mugen                                              # the Linux app
APP_STORE=/tmp/try.sqlite ~/Applications/Mugen.app/Contents/MacOS/Mugen            # the Mac app
```

On Windows, set `APP_STORE` to a file in your temp folder before you start `Mugen.exe`.

A build from source has no version number, so it doesn't look for updates.

## Names in the code

People see the name Mugen. Inside the code, many names are still OpenBoard's (`OpenBoardCore`, `OPENBOARD_*`,
the `openboard` program Cargo builds). They stay that way so that fixes from there keep merging.
