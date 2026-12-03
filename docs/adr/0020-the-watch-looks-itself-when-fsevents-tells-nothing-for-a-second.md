# The watch looks for a change itself when FSEvents tells nothing for a second

0019 has `wxread watch` read a change when FSEvents tells of it, and nothing else. FSEvents can tell late: in a whole-workspace test run, its tests, which grow a WAL and wait for the line, took 19.7–23.0 s each, against 5.0 s for the same tests run alone; under a coverage run they passed their 20 s limit. A reader beside a person answering in WeChat would see a message as late.

## Decision

- **With nothing told for one second, the watch looks itself** (`watch::POLL`): it does what a change told by FSEvents makes it do, a stat of each message database and its WAL, and a read of what changed. A change is read within about a second, whatever FSEvents' latency; FSEvents still makes it sooner when it is on time.
- The settling read after a change told (`watch::SETTLE`, 0019) stays as it was.

## Considered

- **FSEvents alone**, as 0019 had it: its latency is not bounded, and the watch had no read of its own.
- **Polling alone** (0019's Considered): it answers late by the interval even when FSEvents is on time. Here the poll is only the bound.
- **A shorter interval.** A second is well inside what a person waits for, and a stat a second of each database is nothing beside a read.

## Consequences

- An idle watch wakes once a second to stat the account's message databases.
- The watch's tests no longer depend on how soon FSEvents delivers.
