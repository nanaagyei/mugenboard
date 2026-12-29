# mugen-relay

A small server for sharing Mugen projects without a Git repository. People need only an invitation: no
account anywhere, and changes arrive within seconds.

It stores what each computer sends and hands it to the others. All of it is encrypted before it leaves a
computer, and the relay has no key.

| The relay sees | It can't see |
|---|---|
| How many projects, people, and computers there are | Titles, notes, comments, files, or names |
| How much each computer sends, and when | What was changed |
| The network address each request comes from, while it's answered | |

It can hold changes back or lose them. It can't change or invent any without everyone's Mugen noticing.

> No security specialist has reviewed the encryption yet. Don't share anything that would do harm if someone
> who can open the relay could read it.

## Set it up

You need a computer that is always on, with [Docker](https://docs.docker.com/engine/install/) and Git, and a
name for it on the internet such as `relay.example.org`.

1. Get the files:

   ```sh
   git clone --depth 1 https://github.com/nanaagyei/mugenboard.git
   cd mugenboard/relay
   ```

2. Make a file `.env` with a random password and your name for the relay. Whoever has the password can make
   projects on it; the people they invite don't need it.

   ```sh
   echo "MUGEN_RELAY_PASSWORD=$(openssl rand -hex 24)" > .env
   echo "RELAY_DOMAIN=relay.example.org" >> .env
   chmod 600 .env
   ```

3. Point that name at the computer (an A or AAAA record where you manage the domain), and let ports 80 and
   443 through to it.

4. Start it. The first time takes a few minutes, because it's built on your computer.

   ```sh
   docker compose --profile https up -d
   ```

5. Open `https://relay.example.org/health`. It says `{"relay":1}`.

In Mugen, choose **Share Project**, then **Relay**, and enter `https://relay.example.org` and the password
from `.env`. Or on the command line: `mugen share start WEB --relay https://relay.example.org`.

### With another HTTPS proxy

Leave out `--profile https`. The relay then listens on `127.0.0.1:8787`, and any proxy that adds HTTPS can
stand in front of it. Three things matter:

- It has to let a request wait for a minute, and take 32 MB in one.
- It has to pass on the path as it came. A path in front, as in `https://example.org/relay`, works if the
  proxy takes it off again.
- Turn off its access log if you don't want a list of who asked for what.

Tailscale Funnel should work too (`tailscale funnel 8787`). Nobody has tried it with this yet.

Mugen refuses a relay without HTTPS, except on the same computer.

## Look after it

**Back up.** This writes a whole copy, also while the relay runs:

```sh
docker compose exec -T relay mugen-relay backup > "relay-$(date +%F).sqlite"
```

To put one back, stop the relay first. What was there before is kept beside it.

```sh
docker compose stop relay
docker compose run --rm -T relay restore < relay-2026-12-29.sqlite
docker compose start relay
```

**Update.**

```sh
git pull
docker compose --profile https up -d --build
```

**See what's on it.** A number, a size, and days since the last change for each project. Nobody can tell
from it whose project it is.

```sh
docker compose exec relay mugen-relay projects
docker compose exec relay mugen-relay remove NUMBER
```

A project goes by itself when the last person in it stops sharing.

**Change the password.** Put a new one in `.env`, then `docker compose --profile https up -d`. Projects
that are there go on as before.

## If its data is lost

Everyone still has the whole project on their own computers. Nothing on a board is lost.

After you put back an older backup, projects that didn't change since go on. In the others, Mugen says that
the relay no longer has all that was sent, and stops sending there. An owner then stops sharing that project
and shares it again. The same goes for a relay that starts empty.

## Settings

| In `.env` | Usual | |
|---|---|---|
| `MUGEN_RELAY_PASSWORD` | | For new projects. 16 characters or more |
| `MUGEN_RELAY_PROJECTS` | 50 | How many projects there may be |
| `MUGEN_RELAY_PROJECT_MB` | 1024 | How large one may get |
| `MUGEN_RELAY_TOTAL_MB` | 10240 | How large all of them may get |

Without Docker there are three more: `MUGEN_RELAY_DATA`, the folder for its data (`.`),
`MUGEN_RELAY_LISTEN`, where it listens (`127.0.0.1:8787`), and `MUGEN_RELAY_CONNECTIONS`, how many it
answers at one time (256). Each open Mugen keeps one waiting for every project it shares here.

It prints no addresses and no project numbers.

## Build it without Docker

```sh
cd relay
cargo build --release      # target/release/mugen-relay, about 3 MB
cargo test
```

`src/server.rs` begins with a list of all requests. How they are signed is in
[`core/src/share/wire.rs`](../core/src/share/wire.rs), and why it's built this way in
[Proposal 1](../proposals/0001-sharing-keys.md).
