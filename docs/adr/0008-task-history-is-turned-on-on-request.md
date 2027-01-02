# ADR 0008: Task history is turned on at the user's request, by Windows' own tool

- Status: Accepted
- Date: 2027-01-01
- Amends: ADR 0005 (no elevation, fixed helper binaries)

## Context

Windows keeps the history of task runs in the event channel
`Microsoft-Windows-TaskScheduler/Operational`, which is turned off by default.
Without it Crontray only sees the last run of each task every 30 seconds, and
misses shorter runs. Every user may read the channel, but only an administrator
can turn it on. ADR 0005 forbids Crontray to ask for that and leaves the user to
find the setting. The project owner decided on 2027-01-01 that Crontray offers
to do it.

## Decision

- **One action only:** turning the channel on. Nothing else that Crontray does
  is elevated, and it still never runs or changes a task.
- It happens only in these cases, all of them started by the user:
  1. The user chooses it in the tray menu. The entry is there only while the
     history is off; Crontray never brings it up by itself.
  2. The user selects it during setup.
  3. The user started Crontray as administrator. It then turns the history on
     without asking, because the rights were already given.
- **Crontray itself is not elevated.** Windows is asked to run its own
  `wevtutil.exe`, by absolute path from the system directory, with fixed
  arguments, no shell, and a time limit. The prompt therefore names a program
  signed by Microsoft, and no file that the user's other programs could have
  replaced gets administrator rights. This adds one entry to the allow-list of
  helper binaries.
- Declining the prompt changes nothing and is not asked again until the user
  chooses the entry again.
- Crontray does not turn the history off, also not when it is uninstalled,
  because another program or the user may rely on it.

## Consequences

- Runs are observed as they happen, with their end and their result, also those
  from before Crontray was started.
- The code that elevates is in `src/admin/` only. A test fails if it appears
  anywhere else.
- Reading more with an elevated helper stays out (backlog DEF-03), as do
  changes to tasks (backlog DEF-02).
- To undo it, an administrator chooses "Disable All Tasks History" in Task
  Scheduler.
