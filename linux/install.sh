#!/bin/sh
# Installs Mugen for this user: the `mugen` executable (the app, and the agent command when given
# arguments), a desktop entry, and the icon. Nothing needs root.
#
# From a release download: run ./install.sh in the unpacked folder; it installs the binary beside it.
# From the source: it builds first. Needs Rust (rustup) and the GTK 4 headers:
#   sudo apt install build-essential libgtk-4-dev
# The font and the other app icons are inside the binary.
set -eu
cd "$(dirname "$0")"

if [ -x ./mugen ] && [ -f ./mugen.png ]; then
  binary=./mugen icon=./mugen.png
else
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Rust's cargo is required to build Mugen. Install the stable toolchain from https://rustup.rs and try again." >&2
    exit 1
  fi
  if ! command -v pkg-config >/dev/null 2>&1 || ! pkg-config --atleast-version=4.12 gtk4; then
    echo "GTK 4.12 development files are required to build Mugen." >&2
    echo "Install libgtk-4-dev (Ubuntu/Debian), gtk4 (Arch), or gtk4-devel (Fedora)." >&2
    exit 1
  fi
  # Keeps the name of the home folder out of the executable, in case it's passed on.
  CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --locked
  binary=target/release/openboard icon=../site/shared/icons/mugen-dark.png
fi

bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
id=io.github.nanaagyei.Mugen

install -Dm755 "$binary" "$bin/mugen"
# The command's first name keeps working, unless OpenBoard itself is installed under it.
if [ ! -e "$bin/openboard" ] || "$bin/openboard" help 2>/dev/null | grep -q "Mugen"; then
  ln -sf mugen "$bin/openboard"
else
  echo "note: left $bin/openboard alone, it isn't Mugen's"
fi
# An icon already chosen in Settings stays.
[ -f "$data/icons/hicolor/256x256/apps/$id.png" ] || install -Dm644 "$icon" "$data/icons/hicolor/256x256/apps/$id.png"
mkdir -p "$data/applications"
# The full path: launchers don't always have ~/.local/bin on their PATH.
cat > "$data/applications/$id.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Mugen
Comment=Plan. Organize. Execute.
Exec=$bin/mugen %u
Icon=$id
Categories=Office;ProjectManagement;
StartupWMClass=$id
MimeType=x-scheme-handler/mugen;
DESKTOP
# Invitations to shared projects are mugen:// links. Without these they can still be pasted.
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q "$data/applications" || true
fi
if command -v xdg-mime >/dev/null 2>&1; then
  xdg-mime default "$id.desktop" x-scheme-handler/mugen || true
fi

echo "installed $bin/mugen"
