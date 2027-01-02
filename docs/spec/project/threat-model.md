# Threat Model

Scope: the Crontray desktop application on Linux and Windows, as
specified through Feature 15. Crontray has no network access and no
administrative operations in its first release.

## Assets

* Confidentiality of scheduled command lines, arguments, and environment
  values (they often contain tokens, passwords, connection strings, hostnames).
* Confidentiality of process output and log lines visible through journals and
  event logs.
* Integrity of the user's scheduled tasks (Crontray must never alter them).
* Integrity and truthfulness of the execution history Crontray records.
* The user's account privileges (Crontray must never be a path to
  elevation).

## Trust boundaries

1. Crontray process ↔ native scheduler definitions (files, D-Bus, COM) — all untrusted input.
2. Crontray process ↔ evidence sources (journal, event log) —
   untrusted text, possibly attacker-influenced (any local user can write to
   the journal via `logger`).
3. Crontray process ↔ its own directory `~/.crontray/` (history log, settings, diagnostic log).
4. Crontray process ↔ the desktop session (D-Bus session bus, tray host,
   notification server).
5. Source repository and CI ↔ contributors and third-party crates/actions.

## Threats and mitigations

| Threat | Mitigation | Requirement |
| --- | --- | --- |
| Crontray displays or stores secrets embedded in commands | `SensitiveText` redaction by default; reveal on explicit action only; commands never persisted; fingerprints only | REQ-SCH-008, REQ-PER-004, REQ-PRM-006 |
| Environment values leak (crontab `VAR=value`, unit `Environment=`, task XML) | Store names only, values never read into long-lived state | REQ-SCH-009, REQ-PRM-006 |
| Application logs leak commands or output | Fixed-string messages, field allow-list, hygiene test | REQ-FND-006 |
| Forged log line (`logger "(root) CMD (backup)"`) fakes a cron execution | Accept cron evidence only from entries whose trusted journal fields identify the cron daemon (`_COMM`, `_EXE`, `_UID=0`, `_SYSTEMD_UNIT=cron.service`/`crond.service`), never by message text alone. A start record whose origin the journal could not collect counts only when root wrote it and it fits an open session of the cron daemon | REQ-LXE-003, REQ-LXE-016 |
| Forged notification spam via crafted evidence | Notification policy dedupe + rate limits | REQ-NTF-004 |
| Hostile crontab/unit content exhausts memory or crashes parser | Size limits per file, line length limits, no recursion, fuzzed parsers, parse failures isolated per file | REQ-CRN-010 |
| Symlink in a watched directory points to a sensitive file | Do not follow symlinks outside the scheduler's directories; never display content of non-scheduler files | REQ-CRN-011 |
| Crontray executes a scheduled command | No code path spawns commands from task data; only fixed allow-listed binaries with fixed arguments (`crontab -l`, `wevtutil set-log`) via absolute paths, no shell | REQ-PRM-001, REQ-PRM-002 |
| Silent privilege elevation | No setuid, no polkit actions, no `sudo`/`pkexec`; restrictions explained instead. The one exception is turning on the task history of Windows at the user's request (ADR 0008): only Windows' own `wevtutil.exe` is elevated, by absolute path and with fixed arguments, never Crontray; the code is in `src/admin/` only, which a test checks | REQ-PRM-003, REQ-WIN-016, REQ-WIN-017 |
| A program that the user installed without an administrator, and that other programs of the user can change, is run as administrator | Crontray and its setup for one user never ask for their own elevation; the prompt of Windows names a program of Microsoft | REQ-WIN-016, REQ-WIN-018 |
| Another local user reads Crontray's history log or diagnostic log | Owner-only directories and files, checked before use; links and foreign files are not used | REQ-FND-004, REQ-FND-016 |
| Record injection via task names (a name containing a newline or `result=…` forges a history record or field) | Every value escaped by one encoder; property test that no encoded value contains a line break; reader skips unreadable lines | REQ-PER-017, REQ-PER-019 |
| Damaged or hand-edited history log misreported as real executions | Per-line checksum; unreadable lines skipped, counted, and shown as gaps, never guessed; a skipped line never leaves a false success; unsupported files left untouched and reported | REQ-PER-018, REQ-PER-019, REQ-PER-020 |
| Tray menu or notification text injection (markup) | Escape or plain-text all external strings rendered in tray, notifications, and GTK labels | REQ-TRY-009, REQ-NTF-007 |
| Misleading monitoring hides a real failure | Truthfulness rules; degraded monitoring always visible | Constitution §4 |
| Vulnerable or malicious dependency | `cargo deny` advisories/licenses/sources, lockfile committed, minimal dependency set | REQ-REL-005 |

## Residual risks (accepted)

* Line checksums detect accidental damage only. A deleted line, or an edit that
  recomputes the checksum, is not detected.
* Malware running as the same OS user can read everything Crontray can read
  and can tamper with its history log; Crontray cannot defend a compromised
  account.
* Definition fingerprints (SHA-256) of low-entropy commands could be
  brute-forced by someone who can read the history log; the same person can
  normally read the definitions themselves.
* Evidence from syslog-style sources is only as trustworthy as the source's
  own metadata; on systems without journald trusted fields, cron evidence is
  not accepted (reported as unavailable).
* The history log contains the program names of cron jobs (for example
  `pg_dump`), because they are the tasks' names. Paths, arguments, and variable
  values are not included (REQ-CRN-018).
* If the user reveals a command in the UI, it is on screen and may be
  captured by screenshots.
