# SECTION 1: SPEC - Linux execution evidence

## One-line purpose
On Linux, Crontray observes when systemd timer services, cron jobs, and anacron jobs actually start, run, and finish — with exit status where the system records it — from trustworthy native sources, and says plainly what it cannot observe.

## Users and use cases
- As a Linux user, I want systemd timer runs shown live with exact start, end, and result, so that I see failures the moment they happen.
- As a Linux user, I want runs that happened while Crontray was not running to appear in history from the system journal.
- As a Linux user, I want cron job runs shown when the system log records them, with "result unknown" when cron does not record an exit status.
- As a Linux user without journal access, I want to be told that cron results need journal access and how to grant it.
- As a Linux user, I want forged log lines not to be accepted as real cron runs.

## Scope and exclusions
Execution evidence on Linux: systemd service lifecycle from the service manager, systemd and cron/anacron history from the journal, computer activity (boot, suspend, resume). Plain syslog files without journald are out of scope (backlog DEF-01). Showing log text is Feature 10. Deciding status is the engine's job (Feature 6).

## Requirements
1. REQ-LXE-001: For each timer-triggered service, the trigger, start, and finish of every run MUST be observed live from the service manager's notifications, including runs shorter than one second, and correlated by the service manager's run identity.
2. REQ-LXE-002: A finished service run MUST carry the exit status and the service manager's result; the result MUST be confirmed success only when the service manager reports success for that run. Results "exit-code", "signal", "core-dump", "timeout", "watchdog", "oom-kill", "start-limit-hit", and "resources" MUST map to failed with the corresponding reason.
3. REQ-LXE-003: Cron and anacron evidence MUST be accepted only from journal entries whose trusted, journal-assigned metadata identifies the cron or anacron daemon running as root; entries with matching text from any other origin MUST be ignored. REQ-LXE-016 covers start records whose origin the journal could not collect.
4. REQ-LXE-004: A cron job start record MUST produce a triggered-and-running observation with the logged account; the end of the cron session it belongs to (session close or end record) MUST produce a finished observation; an exit status MUST be attached only when the cron implementation logged it. Without an exit status the run MUST finish as result unknown.
5. REQ-LXE-005: Cron runs MUST be attributed to the discovered entry with the same account and command text. Several matching entries MUST give ambiguous attribution. A run for an account whose crontab is not readable MUST be recorded against an observed-only task for that account and command fingerprint, labelled as known only from the log and named as described by REQ-CRN-018.
6. REQ-LXE-006: Anacron job start and end records MUST produce observations for the anacron task with that job identifier; an exit status MUST be attached only when logged.
7. REQ-LXE-007: Runs of periodic directories executed as one batch MUST be attributed to the directory's batch run, and each script task in that directory MUST state that its individual runs are not observable.
8. REQ-LXE-008: On start, history MUST be read from the journal from shortly before the last saved position of each evidence source (REQ-PER-027), or for the last 7 days on first start, as backfill (not live).
9. REQ-LXE-009: When the saved position no longer exists in the journal (rotated or vacuumed), reading MUST continue from the first entry after the last known time, and a monitoring gap MUST be recorded for the unreadable interval.
10. REQ-LXE-010: Following the journal MUST be event-driven (wake on new entries) and MUST NOT poll on a timer.
11. REQ-LXE-011: When the system journal is not readable by the user, cron and anacron execution evidence and systemd history before Crontray started MUST be reported unavailable with reason "permission required" and the hint to join the journal reader group of the distribution (named per distribution); live systemd service evidence MUST still work.
12. REQ-LXE-012: Boot, suspend, and resume MUST be reported to the engine as computer activity, including the boot identity, so that runs and gaps across reboots are handled.
13. REQ-LXE-013: Journal message bodies MUST NOT be stored or logged; only parsed fields (time, process identity, account, command fingerprint, exit status, run identity) are kept, plus the journal position for later on-demand viewing.
14. REQ-LXE-014: When the journal is not available at all (no journald), cron and anacron execution evidence MUST be reported unavailable with reason "not supported" and the note that only systemd journal is supported.
15. REQ-LXE-015: The start and the end of a cron run MUST be linked by the cron session they belong to, and MUST NOT be expected to come from the same process. A start record belongs to the session whose system-assigned session number it carries.
16. REQ-LXE-016: A start record that root wrote, but whose program and session number the journal could not collect because the process had already ended, MUST be accepted only when a cron session of the same account was opened at most 2 seconds before it and has no start record of its own. When exactly one session fits, the record belongs to it. When several fit, the run MUST be recorded with its end unavailable and result unknown. When none fits, the record MUST be ignored.
17. REQ-LXE-017: A cron session that closes without any start record that fits it MUST be recorded as a run with result unknown and ambiguous attribution to the discovered cron tasks of that account, so that it is never taken for a missed run.

## Business rules
- **Trusted origin (owner: journal evidence filter).** Required trusted fields: `_UID=0`, and `_COMM` in {`cron`, `crond`, `anacron`} or `_SYSTEMD_UNIT` in {`cron.service`, `crond.service`, `anacron.service`}. `SYSLOG_IDENTIFIER` alone is not trusted (client-set). `_UID` is sent with the message and checked by the kernel, so an ordinary user cannot forge a root entry; the other fields are looked up afterwards and can be missing for short jobs.
- **Cron run identity.** The cron session: boot id + PID of the process that opened it + opening time. The session open and close share that PID; the start record is written by another process and is linked by session number (`_AUDIT_SESSION`), otherwise by REQ-LXE-016.
- **systemd run identity.** `InvocationID`; when absent, unit + `ExecMainStartTimestamp`.
- **Group hint (owner: distribution detector).** Debian/Ubuntu: `systemd-journal` or `adm`; Fedora/RHEL: `systemd-journal` or `wheel`; Arch: `systemd-journal` or `wheel` [VERIFY]; after joining, a new login is required.
- **Saved position (owner: Feature 8).** After a start, reading begins shortly before the last saved position (REQ-PER-027); entries already in history are ignored.
- **Live vs backfill.** Entries older than 5 minutes when read are backfill (Feature 6 rule).

## Edge cases
- A service run of 50 ms between two property reads → both start and end observed from the job-removed notification and the final properties of the same run identity.
- Timer triggers a service that is already running → systemd does not start it again; recorded as skipped "already running" if systemd reports it [VERIFY], otherwise nothing.
- PID or session number reused after a reboot → different boot id, no mismatch.
- Job of a few milliseconds → the start record often has no program or session number; linked by REQ-LXE-016.
- Cron logs a truncated command → attribution by prefix only if exactly one entry matches the prefix; otherwise ambiguous.
- Journal entry with invalid UTF-8 → parsed fields only; entry skipped if required fields are not decodable.
- Journal rotated while Crontray sleeps → gap recorded (REQ-LXE-009).
- System suspended during a run → run ends after resume; duration includes suspension; no special handling beyond the recorded activity.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-LXE-001 | CT-LXE-01, CT-LXE-02 |
| REQ-LXE-002 | CT-LXE-03 |
| REQ-LXE-003 | CT-LXE-04 |
| REQ-LXE-004 | CT-LXE-05, CT-LXE-06 |
| REQ-LXE-005 | CT-LXE-07, CT-LXE-08, CT-LXE-09 |
| REQ-LXE-006 | CT-LXE-10 |
| REQ-LXE-007 | CT-LXE-11 |
| REQ-LXE-008 | CT-LXE-12 |
| REQ-LXE-009 | CT-LXE-13 |
| REQ-LXE-010 | CT-LXE-14 |
| REQ-LXE-011 | CT-LXE-15 |
| REQ-LXE-012 | CT-LXE-16 |
| REQ-LXE-013 | CT-LXE-17 |
| REQ-LXE-014 | CT-LXE-18 |
| REQ-LXE-015 | CT-LXE-05 |
| REQ-LXE-016 | CT-LXE-19, CT-LXE-20, CT-LXE-21 |
| REQ-LXE-017 | CT-LXE-22 |
