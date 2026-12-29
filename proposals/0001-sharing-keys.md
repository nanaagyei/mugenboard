# Proposal 1: Sharing: keys, invitations, and removing people

Status: **proposal, not reviewed.** Nobody with a background in encryption has checked it yet. Mugen is being built from it in the meantime, so that there is something to review and to try.

It covers issue #32 and rests on the privacy boundary (#31, `core/src/share/scope.rs`).

Until someone has reviewed it, don't rely on it for anything that would hurt if it got out.

**If you can review it: please do.** Mistakes in this part are quiet, because a board with a broken lock looks the same as one with a good lock. The [questions for a reviewer](#questions-for-a-reviewer) are where we're least sure. Open an issue, or for a way in, follow [SECURITY.md](../SECURITY.md).

## In short

- Each computer has its own keys for each shared project. Every change it sends is signed and encrypted.
- Who is in the project is written in a **member list**: a chain of signed entries. Each names the one before it, so the place that stores it can't add a person or change the past.
- An invitation link lets someone **ask** to join. An owner presses Let In, and only then does the new computer get the project key.
- Removing someone makes a new project key in the same step, so they can't read anything sent after it.

## What we protect against

| Who | What they can do | What they can't do |
|---|---|---|
| The place that stores it: relay, Git host, or anyone who copies the repository | See sizes, times, how many people and computers, and which one sent what. Hold things back or delete them | Read titles, notes, or names. Change or invent anything unnoticed |
| Someone who finds an invitation link | Ask to join while it's open | Read anything before an owner lets them in |
| A member | Edit the project, and copy anything out of it | Sign as someone else, add or remove people, or touch your other projects |
| Someone who was removed | Keep what they already have | Read anything newer, or change the project |
| An owner | Everything a member can, plus let people in and remove anyone, other owners included | Touch your other projects |

Not covered:

- Someone who controls your unlocked computer can do what you can.
- A stolen computer's keys open everything it already had access to, until it's removed.
- If the storing place shows different people different versions, we can notice it. We can't prevent it.

## Two changes from the issue

**1. The link no longer contains access.** In the issue, the project key is stored next to the project, locked with the secret in the link. Links stay in chat histories for years, and a Git repository never forgets a file. Anyone who later got both could read the project, even after the invitation ended or was cancelled.

Here the link only proves that someone was invited. The key is locked for the new computer itself, after an owner lets it in.

The cost: the new person waits until an owner opens Mugen. In return, a leaked or used link is worthless, and cancelling an invitation is instant and needs no new key.

**2. Member changes happen one at a time.** The issue asks what happens when two owners remove each other at the same moment. Merging such changes afterwards takes complicated rules, and complicated rules are where security bugs hide.

Both of our routes can refuse a write that isn't based on the newest state: `git push` does already, and the relay can. So the member list is a single line. Whoever is stored first wins. The other computer fetches, sees the new list, and tries again or finds it no longer may.

The cost: inviting and removing need a connection. Editing the board still works offline.

## Keys

| Key | One for each | Used for | Kept |
|---|---|---|---|
| Signing key | computer and project | Proving who sent something | Private half on that computer only |
| Receiving key | computer and project | Getting the project key | Private half on that computer only |
| Project key | project, new after each removal | Encrypting changes and the starting copy | Each member's computers |
| Invitation key | invitation | Proving someone has the link | Made from the secret in the link |
| Storage key | computer | Locking the keys above in Mugen's data file | The system's password store |

One storage key, instead of putting every key in the password store, has two reasons. Windows allows only 2,560 bytes per item, and connector secrets already share one. It also means one access prompt instead of many.

A copy of the data file is then useless without the password store. After moving to a new computer, you join again as a second computer. On Linux without a password store, the storage key goes in a file only you can read, as connector secrets do today, and the app says so.

### Libraries

No cryptography of our own, only these parts put together. Versions looked up on 27 December 2026.

| For | Choice | Notes |
|---|---|---|
| Signing | Ed25519, `ed25519-dalek` 3.0 | Always `verify_strict`, which refuses weak keys. Never batch verification |
| Locking a key for one computer | HPKE (RFC 9180), `hpke` 0.15: X25519, HKDF-SHA256, ChaCha20-Poly1305 | **No paid audit.** Its authors point to a review Cloudflare did of version 0.8 |
| Encrypting changes | XChaCha20-Poly1305, `chacha20poly1305` 0.11 | Audited by NCC Group. Its long random nonces are safe to pick at random |
| Hashes and derived keys | SHA-256, `sha2`; HKDF only inside HPKE | |
| Random numbers | The system's, `getrandom` | |

`curve25519-dalek`, which two of these use, must be 5.1.0 or newer. Older versions can calculate wrongly on some processors ([RUSTSEC-2026-0620](https://rustsec.org/advisories/RUSTSEC-2026-0620.html)). `dependencies.yml` already checks for advisories.

Considered and left out:

- **MLS (`openmls`)**, the standard for group messaging. It changes keys often, so a stolen key opens less. It's also much larger, and needs a newer Rust than ours (1.94, we use 1.91). It fits chats better than a board where new people should get everything that's there.
- **`age`**. It's good for files, but we'd still need our own signatures and member list around it.
- **`crypto_box`**. It does the same job as HPKE, but its last stable release is from 2023.

## The member list

Entries are numbered from 0. Each holds the hash of the entry before it, the signing computer, what changed, and a signature.

| Entry | Who may sign it | What it does |
|---|---|---|
| `start` | The computer that shares the project | Makes the project number and the first owner. Its hash identifies the project |
| `invite` | An owner, or a member for a computer of their own | Adds the public half of an invitation key, for whom it is, and its end date |
| `cancel` | An owner, or whoever made the invitation | Closes an invitation |
| `add` | An owner, or a member for a computer of their own | Adds a computer to a new or existing person, with the project key locked for it |
| `remove` | An owner, or anyone for themselves or their own computer | Removes a person with all their computers, or one computer. Carries a new project key, except when someone leaves by themselves |
| `key` | An owner | Makes a new project key, after someone left |
| `owner` | An owner | Makes someone an owner, or takes it back |

Rules every computer checks, on every entry:

1. The number and the hash follow the entry before. Two different entries with the same number mean something is wrong: **stop sending, and tell the person.**
2. The signer was in the project, with the right to do this, just before this entry.
3. There is always at least one owner. The last one can't leave or step down without naming another.
4. No computer id or key is used twice, and a removed computer never comes back. It gets new keys and is added again.
5. The signature covers the exact stored bytes. They're never read and written again before checking.

The storing place sees this list, so it holds random numbers and public keys only. Names and pictures travel encrypted with the other changes.

## A batch of changes

```text
header     format, project number, member list entry, computer, batch number, hash of this computer's last batch
contents   change lines from scope.rs, encrypted with the project key of that entry
signature  over the header and the encrypted contents
```

- The header is also bound into the encryption, so contents can't be put under another header.
- The project number in it stops a batch from being replayed in another project. The batch number and the hash stop one from being repeated, dropped, or reordered unnoticed.
- Every signature starts with what it's for (`mugen share batch v1`, `mugen share entry v1`, `mugen share join v1`), so one kind can never pass as another.
- The receiver checks in this order: size, signature, membership, batch number, decryption, `scope::coming_in`. Nothing is parsed before the signature is checked.

The project key could be a trap: a dishonest signer might lock different keys for different people, who would then see different contents. So each entry that carries a key also carries a fingerprint of it, and each computer compares.

## Inviting

```mermaid
sequenceDiagram
  actor Ama
  participant A as Ama's Mugen
  participant S as Repository or relay
  participant B as Ben's Mugen
  actor Ben
  Ama->>A: Invite Ben
  A->>S: Entry: invite (public half, end date)
  A-->>Ama: Invitation link
  Ama->>Ben: Sends the link herself
  Ben->>B: Opens it, enters his name
  B->>S: Request: Ben's public keys and name, signed with the invitation key
  S->>A: The request
  A-->>Ama: Ben's MacBook wants to join, code K7QM-2XRD-9FTB
  B-->>Ben: Same code
  Ama->>A: Let In
  A->>S: Entry: add, with the project key locked for Ben's computer
  A->>S: Starting copy, encrypted
  S->>B: The project appears
```

The link is `mugen://join#...` and holds the address of the repository or relay, the project number, the hash of entry 0, and a random 32-byte secret. With that hash, Ben's computer can't be shown a made-up project. There's no web page in between that could see the secret, and the text can also be pasted into Mugen.

It also carries the project's name and who invited, so Ben sees what he is asked to join before he does anything. Nothing proves those two: they're only words, shown as plain text and cut at 80 characters. Whoever sees the link sees them, so the link isn't quite worthless to a reader of the chat it was sent in. Opening it never joins by itself.

- **It works once and for 7 days.** The owner's computer decides that when letting someone in, so nobody else's clock matters.
- **Two requests for one invitation** show a warning: someone else has the link.
- **The request** is also signed with Ben's own key. His name in it is locked for the computers in the project, so the storing place can't read it.
- **The code** comes from the public keys of Ben's computer, the invitation, and entry 0, which stands for Ama's side. It has 12 characters (60 bits). With a shorter one, an attacker could try keys until the codes match. Comparing it is optional, but it's the only thing that catches a stolen link when Ben hasn't asked yet.
- **Only an owner's copy counts,** or for a second computer, one from the same person. The copy says which batches are in it already, and it must be for the project that entry 0 names.
- **What Ben gets** is the project as it is now, not older versions of it. He gets no older project keys either.
- **Your own second computer** joins the same way. You let it in yourself, owner or not. The apps show each person only the requests and invitations they can answer.

## Removing someone

One entry does it all: it names who goes, the last batch we accept from each of their computers, and a new project key locked for every computer that stays. There's no moment where someone is out but the old key is still in use.

1. Mugen fetches everything first, then writes the entry. If something new was stored meanwhile, it starts over, so "the last batch" is the same for everyone.
2. Everyone else sends with the new key from then on. A computer that was offline gets the entries in order, also after several removals, and encrypts its waiting changes with the newest key.
3. On the relay, the person's requests are refused, except for the list up to that entry. On the Git route, Mugen reminds the owner to take away repository access too.

Someone who leaves by themselves would know any key they made. So their entry has none, and the next owner's computer that sees it adds a `key` entry by itself. Until then the person could still read along if they get at the stored files, and the app says so.

Words before removing, from #36: "Ben keeps what's already on his computer, but gets nothing new."

## When things go wrong

| What | Then |
|---|---|
| A computer is lost or stolen | Remove it from another of your computers, or ask an owner. That makes a new key |
| Your only computer is gone | An owner invites you again. You stay the same person in History, once they pick your name |
| The only owner is gone | Nobody can invite or remove. Everyone still has the project and can share their copy as a new one |
| Everyone's computers are gone | The stored copy can't be read by anyone. Exports are the backup |
| Mugen's data is restored from an old backup | Its next batch number was used already, so others would refuse it. It notices, makes new keys, and asks to join again |
| The list or a batch doesn't add up | Sending stops for that project, with the reason in plain words. The board stays usable |

## What changes in #31's code

The boundary treats who sent something as already proven. Now that it can be, three things get stricter:

1. **Who made a change comes from the signature.** Today `coming_in` accepts any member of the project as the author.
2. **People who joined are changed only by themselves**, and only their name, picture, and color. Whether they're in comes from the member list, never from a change line. People who were only typed in, without a computer, stay editable by everyone.
3. **Each project gets its own computer id**, made from the signing key, in lines and in clocks. That closes the known limit of #31: today two projects can be compared to see that they're on one computer. The order of two edits must come out the same everywhere, so this needs its own test with edits made in the same millisecond.
4. **A comment is its author's alone.** Only a computer of whoever wrote it can add, edit, or delete it, so nobody passes on a comment for someone else. The one exception is the starting copy, where the person who makes it is trusted for everything in it. A change to a comment that isn't here yet waits for it, and a comment from before its task came into the project isn't sent.

It also has to cover edits older than the sharing, which can carry the ids of your other computers.

The sync engine (`share/sync.rs`) needs its routes to refuse writes based on an old member list, for entries and for batches. Otherwise someone who hasn't seen a removal could still send with the old key. `git push` works this way already; the relay has to check.

## Sending and getting

A route stores entries, batches, one starting copy, and requests to join. It can read none of it. One round reads the member list, then the batches, hands out a starting copy to someone this computer let in, makes a new key if one is due, and sends. A round can stop anywhere, and the next one goes on.

- **A batch says which batches its sender had from everyone else,** inside the encrypted part. It waits until those are here. So a change never arrives before what it builds on, even if the route keeps only the batches of one computer in order. A route that holds one back is noticed as soon as someone builds on it.
- **A damaged or forged batch is passed over, with the reason.** One from a newer Mugen, or one that waits for another, keeps its place and is read again.
- **An answer that got lost is never guessed at.** The same batch goes out again, and the others recognize it.
- **A list that got shorter where it's stored stops sending.**

Two people can change the same thing while neither sees the other. Every computer has to end with the same board, whatever came first:

| At the same time | Everyone ends with |
|---|---|
| Two edits of one field | The newest. The other is in History, and the task offers both to compare |
| A task is edited and deleted | It's archived, with the edit. Whoever deleted it doesn't have it, until someone restores it |
| A label or module is used and deleted | It's deleted |
| A task is put in a lane that is deleted | It's in the backlog |
| Two tasks get one number | The older keeps it. The computer that gave out the other number changes it |
| Two orders of a lane | The newest. Tasks it doesn't name follow by age |

**Who is told that two edits met.** `share/clash.rs` compares while a batch comes in, and keeps what it finds on this computer only. It notices an edit of yours that won over someone's, and one that lost before it was sent. If yours had been sent already, only the other computer notices. Nothing gets lost then either: both values are in History everywhere.

## Attached files

A file doesn't fit in a batch, so it travels beside them. The change that names it goes first, and everyone sees the attachment as "On its way" until the file is there.

- **Each file has a key of its own**, made at random, and is stored under a random name. Both are in the change, which is encrypted. So someone who joins later can open files from before, although the project's key has changed, and the same file attached twice looks like two.
- **The change says what the file is**: its length and its SHA-256. Everyone in the project has the key and could store something else under that name, so both are checked after opening it. The encryption is also bound to the project's number and the file's name.
- **Up to 10 MB.** A larger one stays on the computer it was attached on, and the task says so.
- **Anyone may remove an attachment**, and it goes from everyone's computer. The encrypted file stays in the repository, because Git keeps everything. Someone who is taken out keeps what they had, as with everything else.
- **Whoever stores it sees** how large each file is, about when it came, and which computer sent it.
- **Attachments from before this was built stay home**, because people were told so when they shared the project.

A file from someone else is a file from the internet:

- Its name is cleaned: no path, and no characters that turn the reading direction around. Its ending has to be the one it's stored with.
- It can't take the place of a file that is here already.
- One that could run as a program is never opened by Mugen, only shown in its folder. macOS and Windows are told that it was downloaded, so they ask too.

## Through a Git repository

The first way to travel is a private repository, on GitHub or anywhere else, with each person's own `git` and sign-in. Its files are named by random numbers and counts, and commits carry no one's name.

- **It's never checked out.** Mugen keeps a bare copy and reads only files with the names and sizes it expects. Links, hooks, filters, and submodules in it do nothing.
- **An address from an invitation can't start a program.** Only `https`, `ssh`, and a folder on this computer are allowed, without a password in them.
- **Files that disappear or are changed by hand are put back** by the next computer that syncs. A member list with other entries in it is not: that stops the project, with the reason.
- **Being able to push isn't being in.** Someone who can push and isn't in the project can still get in the way, for example by taking the place of the next entry. They can't read or invent anything.
- **History isn't tidied.** Measured with 25,000 changes of 1.5 KB, about a year for five busy people, the repository is 47 MB, and someone who joins gets 29 MB.
- **A repository everyone can see on GitHub is refused** when a project is shared or someone is invited. If it's made public later, it shows only encrypted files, and how often each computer sends.

## Through a relay

The second way to travel is a small server that someone runs themselves (`relay/`). It stores the same entries, batches, starting copy, requests, and files, and tells whoever waits when something is new. It has no key. It uses the same code as the apps for the member list and signatures, so it can refuse what the others would refuse anyway.

- **Every request is signed** by the computer's key for that project: the method, the path, the time, and the hash of what is sent. So a request can't be changed or sent somewhere else, and an old one is refused after five minutes. Sending one again within that time does nothing new: whatever is stored is recognized.
- **The relay says what time it has** when a computer's clock is off, and Mugen signs with that. Only someone whose signature is right hears it.
- **Whoever isn't in a project hears the same as for one that doesn't exist.** So nobody can try numbers to find projects. How long the answer takes is made alike too, by checking a signature either way, but not exactly the same: reading a project's list the first time takes longer.
- **Someone with a link** can read the member list, signed with the invitation key, and ask to join. The list has only random numbers and public keys. Once the invitation is used or cancelled, that ends.
- **Someone who was removed** can read the list up to the entry that removed them, so their Mugen can say so. Nothing after it.
- **A batch or entry based on an old list is refused**, in the same step that would store it.
- **The password** only lets someone make a project there. It isn't kept in Mugen, isn't in the invitation, and gives no access to any project.
- **Whoever runs it can delete a project or hold it back**, as with a repository. The last person in a project takes it off the relay when they stop sharing.
- **A relay set back to an older copy** of its data is noticed: a computer that sent more than the relay has stops sending, and says so. Sharing it again is the way out for now.
- **HTTPS only**, except to the same computer. It hides from others on the way who asks for which project.

## The code

All of this is built, with its tests. `mugen share` and the three apps use it:

1. `share/chain.rs`: the member list and its rules, as a pure function from entries to who is in.
2. `share/keys.rs`: making, storing, and locking keys.
3. `share/batch.rs`: signing and encrypting.
4. `share/invite.rs`: links, requests, and the code.
5. `share/circle.rs`: all of it together, for one project on one computer.
6. The three changes to `scope.rs`.
7. `share/sync.rs`: the engine, and what a way to travel has to offer.
8. `share/git.rs`: the Git repository. `share/hub.rs`: what a person does, for the command and the apps.
9. `share/files.rs`: attached files.
10. `share/relay.rs`: the relay, seen from a computer. `share/wire.rs`: how its requests are signed. `relay/`: the relay itself.
11. `share/watch.rs`: the sync while an app is open. `share/app.rs`: what the screens show. `share/clash.rs`: two edits that met.

Before a project is shared, the app tries the repository without leaving anything in it: whether it's there, empty, not public, and may be written to. It asks a relay whether the password is right and there is room.

`share/crypto.rs` is the only file that calls the libraries. Start there.

Tests, besides the ones in the issue:

- Every byte of an entry, a batch, and a link flipped once: always refused, never a crash.
- An entry from a member, a removed owner, and a computer of another project.
- Random orders of inviting, adding, and removing. In every state, someone who is out can open none of the newer batches.
- Fixed examples of each encryption step, so a later version still reads what this one wrote. The same for a whole entry and a whole batch.
- Three boards with random edits, lost and doubled batches, and restarts: always identical at the end.
- Every rule was taken out once to see a test fail.

Private keys and links have no `Debug` output, so they can't end up in a log, and errors never say why something didn't open.

## Questions for a reviewer

1. Is signing the encrypted contents together with the header enough here, with the key's fingerprint in the member list?
2. Is `hpke` acceptable without a paid audit? If not, what would you build on instead?
3. Someone who left keeps the current key until an owner's computer is next online. Should every member's computer be allowed to make the new key instead?
4. Clients notice when the storing place shows two versions of the list, but not when it simply holds back a removal. Should the app warn if no owner has been seen for some time?
5. What in the header could be hidden from the storing place without making the relay's checks impossible?

## Decided

1. **Owners let people in by hand,** with one press.
2. **Any owner can remove any other owner,** the person who started the project included. Only make someone an owner if you'd trust them with the whole project.
3. **No recovery code at first.** Every member's copy is a backup.
4. **Built before it's reviewed.** The app says so where people share a project, until a review is done. The format has a version number, so a review can still change it.

## Repeating work

A task shares its repeat rule, the day to return to after a short month, and a token derived
from the previous task. The token carries no title or project name. The finishing computer
creates the next task with an id derived from the old id and the next date. Two offline
completions for that date name the same task. Initial values, including labels and assignment,
use clocks ordered below ordinary edits. A later delivery cannot reset an edited or finished
occurrence. Receiving a move does not itself create another task.

When completions straddle midnight or start from different due dates, they can
produce two dates. The source token identifies the competing occurrences within
one project. Keep the first by creation time and id, preferring finished work,
and archive the extra open copy with its edits intact.

## Dependencies

A card's saved position travels as one task field. Both coordinates come from
the same edit. Tidy Up clears that field on moved cards. The newest edit per
card wins. Pan, zoom and the selection stay on the computer.
