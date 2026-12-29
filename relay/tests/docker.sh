#!/bin/bash
# Does what README.md says with Docker: start, look, back up, restore, restart. Leaves nothing behind.
set -euo pipefail
cd "$(dirname "$0")/.."
folder=$(mktemp -d)
MUGEN_RELAY_PASSWORD=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
export MUGEN_RELAY_PASSWORD
# Its own name, so it can't touch a relay that runs here.
compose() { docker compose --project-name "mugen-relay-test-$$" --env-file /dev/null "$@"; }
trap 'compose down --volumes --timeout 5 >/dev/null 2>&1; rm -rf "$folder"' EXIT

wait_for_it() {
    for _ in $(seq 50); do
        if [ "$(curl -s http://127.0.0.1:8787/health)" = '{"relay":1}' ]; then return; fi
        sleep 0.2
    done
    compose logs relay
    echo "It doesn't answer." >&2
    exit 1
}
check() { curl -s -o /dev/null -w '%{http_code}' -X POST -H "Mugen-Password: $1" http://127.0.0.1:8787/v1/check; }

compose build --quiet relay
compose up -d relay
wait_for_it
[ "$(check "$MUGEN_RELAY_PASSWORD")" = 200 ]
[ "$(check 'not the password')" = 403 ]
compose exec -T relay mugen-relay health
[ -z "$(compose exec -T relay mugen-relay projects)" ]
compose exec -T relay mugen-relay backup > "$folder/backup"
if compose exec -T relay mugen-relay restore < "$folder/backup"; then
    echo "It restored while it was running." >&2
    exit 1
fi
compose stop relay
compose run --rm -T relay restore < "$folder/backup"
compose start relay
wait_for_it
# It runs as nobody in particular, and can write only to its own data.
[ "$(docker inspect --format '{{.Config.User}} {{.HostConfig.ReadonlyRootfs}}' "$(compose ps -q relay)")" = "nonroot true" ] ||
    [ "$(docker inspect --format '{{.Config.User}} {{.HostConfig.ReadonlyRootfs}}' "$(compose ps -q relay)")" = "65532 true" ]
# Its log has nothing about who asked.
if compose logs --no-log-prefix relay | grep -E 'POST|GET|172\.|/v1'; then exit 1; fi
echo "The relay works with Docker."
