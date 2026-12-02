# ADR-0013: Server-side automation runner

- Status: accepted (E28.2)
- Date: 2026-12-01

## Context

Wave 1 (plan M22) adds behaviour that has to happen whether or not anyone has the console open: share limits stop or remove torrents, watched folders add them, finished downloads move out of the incomplete folder. rtorrent can do some of this itself (ratio groups, `schedule2` watches), but not with per-label rules, inactivity limits, error reporting or a preview. The server already enforces one rule of its own, the alt-speed schedule, in a hand-written loop. Each new rule written that way would repeat the same concerns: not blocking the poller, going through the audited command path, not repeating an action after a restart, and showing what would happen before settings are saved.

## Decision

1. **Rules propose, the runner acts.** A rule (`internal/automation.Rule`) has a name and an `Evaluate` that receives the time, an engine snapshot and its own memory, and returns actions. It never changes rtorrent. An action is an engine command or an `Effect` function (moving data, adding a torrent), plus the hashes it concerns and a one-sentence reason.
2. **One runner per daemon.** It evaluates every 10 seconds, and after an engine event (a completion, a command result) no sooner than 2 seconds after the last evaluation. Nudges coalesce. Rules read `Engine.Snapshot()`, so the poller is never blocked for longer than the snapshot copy.
3. **The same command path.** Commands go through `Engine.QueueCommand` as the user `automation`, with an audit line like a REST action. Each torrent's event log records "Automation (rule): reason". A command counts as failed if any torrent in it failed.
4. **Idempotency by key.** Every action has a key; once it succeeds the key is remembered and the action never runs again. Rules put whatever makes a repeat legitimate into the key, such as a torrent's completion time. Keys are forgotten after 30 days.
5. **Persistence in the state file.** The fired keys and each rule's memory (for example, when a torrent was last active) are saved in the server's existing state file under `automation`, after any evaluation that changed them. A restarted server doesn't repeat actions.
6. **Failures retry with backoff.** A failed action is retried after 1 minute, doubling up to 1 hour. The first failure for a key is written to the torrent's event log; later attempts only to the server log.
7. **Queue ownership.** Actions that start torrents are held back, with a reason, while the queue is on and another client holds the queue lease (E26.3).
8. **Dry run.** `GET /api/v1/automation/preview` evaluates every rule on a copy of its memory and lists the actions that would run now, and why any are waiting. Nothing is executed or saved.

## Consequences

- New rules (share limits, watched folders, the incomplete folder) are small: an `Evaluate` and its tests with a fake clock and engine, as in `internal/automation/runner_test.go`.
- Reading a snapshot costs about 2.7 ms and 14 MB of short-lived allocation at 50k torrents (`BenchmarkSnapshot50k`), paid at most every 2 seconds and normally every 10. If that ever matters, the engine can offer a narrower read.
- A rule that wants something to happen again after it once succeeded must change its key; the runner won't repeat a key.
- Actions run with the server's permissions; effects that touch files must use the same guards as the REST API (`fsops.Roots`).
- The alt-speed schedule stays in its own loop for now; it can move onto the runner when it next changes.
