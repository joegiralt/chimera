<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0354. `ed since` keeps two clients over one copy

- **Status:** Accepted (2026-11-30)
- **Deciders:** firmware (private #1133)
- **Supersedes in part:** ADR 0337 (§ 3: only the number last issued clears
  the refusals; a second client forces whole answers). The rest stands.

## Context
`ed since <n>` compares the box with one copy of what it last reported, and
knows one number, the last it issued. A second console client (`chimera-usb`
beside the editor) moves both: the editor's next ask carries a stale number
and is answered whole, and so is the other's, each lap.

## Decision
- **Two clients, told apart by the number they hold** (`since::clients`). A
  number is the next after the last given to either, so no two clients hold
  the same one. A client holding its last number is answered a diff; one
  holding the number before lost an answer and is answered whole, in its own
  place; any other number (0 among them) is answered whole and takes the
  place not answered last. A third client trades whole answers with the
  second, as the second did with the first.
- **One copy of the values.** A copy a client is about 5 KB, and ITCM has 2 KB
  over its margin. An answer that brings the copy up to date marks what moved
  as not yet told to the other client: a bit a value (`Unsaid`), and a bit a
  line for SETTINGS' project, Sound, engine, toast and listing lines. The
  other's next answer says those beside what has moved since.
- **Anything else that moved** (a Part or engine, a panel, ROUTES, MAP,
  ORBIT's song, slots and notes, a section's texts' context) owes that section
  whole to the other client: `Pass::Beside` counts those lines before the
  answer is kept.
- **Each client has its refusals**, dropped by an answer to its own number. A
  new client takes on those the client answered last wasn't told (it may be that
  client's reloaded page) and drops the place's own: an old refusal is never said
  as new. With two clients a takeover can drop refusals nobody was told: those a
  page that reloads after the other was answered last, or a client that lost two
  answers running, was evicted or lapsed, had not heard yet. A refusal waits
  while its client is owed PART whole, which says none.
- **A place lapses** once the other client has been given 1,800 numbers since it
  last asked, about a minute of an editor's polling. A page left behind then
  costs nothing; a client that comes back later is answered whole, as a new one.
- **Bank 2 makes `ed`'s state** (`EdDoor::make`, `bank2::ed_make`), so it may
  grow without growing bank 1's copy of its constructor. Closed at the port's
  connect, there is none and `ed` answers as it did; the install that opens the
  door restarts the unit.
- The wire protocol does not change.

## Alternatives considered
- A copy a client: no room (above).
- A generation stamp a value: any number of clients, but 1 to 2 B a value, over
  1 KB, and every line and section needs one too.
- Hashes as the second copy: a collision hides a change for good.

## Consequences
`EdState` grows 512 B of ITCM (1.5 KB left over the margin) and its constructor leaves bank 1,
which gives back about 260 B. With one client
nothing is measured or marked beyond a test a section, but for the minute until a
left page's place lapses. With two, each change heard by one first in ROUTES, MAP
or ORBIT's song, slots and notes costs the other that section whole: ORBIT's,
each time, while drift runs under two pollers.

## Sources
ADR 0276, 0285, 0289, 0337; `chimera-core/src/console/ed/since/`,
`chimera-core/tests/console_ed_clients_test.rs`.
