#!/bin/zsh
# Opens the installed app on a fresh sample store in /tmp, saves a light and a
# dark PNG of every page to /tmp/Mugen-shots, then quits.
set -euo pipefail
name=Mugen
store_dir=/tmp/$name-snap
shots=/tmp/$name-shots

rm -rf "$store_dir" "$shots"
# A crashed run leaves saved window state, and the next launch then blocks on a "reopen windows?" alert.
rm -rf "$HOME/Library/Saved Application State/io.github.nanaagyei.mugen.savedState"

APP_STORE="$store_dir/store.sqlite" APP_SEED=1 APP_SNAPSHOT="$shots" \
  APP_CONNECTOR_SAMPLES="${0:A:h:h:h}/samples/connector" \
  "$HOME/Applications/$name.app/Contents/MacOS/$name"
