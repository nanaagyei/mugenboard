#!/bin/zsh
# TEMPORARY: does this Mac's icon service answer, what does it do when it doesn't, and does a restart help?
# Usage: icon_check.sh FILE FILE, a different one for each try, so that no answer is a kept one.
set -uo pipefail
probe=/tmp/icon-probe
[[ -x $probe ]] || swiftc "${0:A:h}/icon_probe.swift" -o $probe || exit 0
ps -axo pid,etime,time,user,comm | grep -i '[i]conservices'
$probe "$1" && exit 0
# By the whole path: the name alone is cut after 16 letters.
services=($(pgrep -f 'iconservices(agent|d)'))
for pid in $services; do
  echo "ICONS sample of $(ps -o comm= -p $pid) $pid"
  sudo sample $pid 2 -file /tmp/icon-sample.txt >/dev/null 2>&1
  sudo sed -n '/Call graph/,/Total number/p' /tmp/icon-sample.txt | cut -c1-260 | head -150
done
echo "ICONS log"
log show --last 5m --style compact --predicate 'process BEGINSWITH "iconservices"' 2>&1 | tail -60 | cut -c1-300
(( $#services )) && sudo kill -9 $services
sleep 3
echo "ICONS after a restart"
$probe "$2"
exit 0
