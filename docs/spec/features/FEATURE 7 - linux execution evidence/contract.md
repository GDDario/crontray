# SECTION 3: CONTRACT - Linux execution evidence

This contract proves which Linux execution events are observed, from which trusted sources, with which result, and what is reported when sources are missing. Scenarios use fake service-manager and journal sources; real-system confirmation is in the ignored and manual tests listed in the plan.

```gherkin
Feature: Linux execution evidence

  Background:
    Given the system timer "backup.timer" triggers "backup.service"
    And the cron entry "30 2 * * * backup /usr/local/bin/backup.sh" exists in "/etc/cron.d/backup"
    And the system journal is readable unless stated otherwise

  @CT-LXE-01 @req:REQ-LXE-001 @contract @linux
  Scenario: A service run is observed live
    Given Crontray is monitoring
    When the service manager reports that "backup.service" run "inv-1" started at 02:00:01Z and finished at 02:04:10Z with result success and exit status 0
    Then an execution of "backup" with start 02:00:01Z, end 02:04:10Z, and result confirmed success exists
    And the execution's evidence names run "inv-1"

  @CT-LXE-02 @req:REQ-LXE-001 @contract @linux
  Scenario: A sub-second run is not lost
    Given Crontray is monitoring
    When the service manager reports in one notification burst that run "inv-2" started and finished within 40 milliseconds with exit status 0
    Then exactly one execution of "backup" for run "inv-2" exists with both start and end

  @CT-LXE-03 @req:REQ-LXE-002 @unit @linux
  Scenario Outline: Service manager results map to execution results
    Given a finished run of "backup.service" with result "<result>" and exit status <status>
    When the run is converted to an observation
    Then the execution result is <outcome>

    Examples:
      | result          | status | outcome                         |
      | success         | 0      | confirmed success               |
      | exit-code       | 2      | failed, reason non-zero exit    |
      | signal          | 15     | failed, reason signal           |
      | core-dump       | 11     | failed, reason core dump        |
      | timeout         | 0      | failed, reason timeout          |
      | oom-kill        | 9      | failed, reason out of memory    |
      | start-limit-hit | 0      | failed, reason launch failed    |

  @CT-LXE-04 @req:REQ-LXE-003 @unit @linux
  Scenario Outline: Only the cron daemon's own entries count as cron evidence
    Given a journal entry "(backup) CMD (/usr/local/bin/backup.sh)" written by <origin>
    When the journal entry is processed
    Then <outcome>

    Examples:
      | origin                                   | outcome                          |
      | an ordinary user's process via logger    | no observation is produced       |
      | a root process that is not cron          | no observation is produced       |
      | the cron daemon running as root          | a start observation is produced  |

  @CT-LXE-05 @req:REQ-LXE-004 @req:REQ-LXE-015 @unit @linux
  Scenario: A cron run without logged status finishes as result unknown
    Given process 4240 of the cron daemon opened session 7 for account "backup"
    And process 4242 of the cron daemon logged "(backup) CMD (/usr/local/bin/backup.sh)" in session 7 at 02:30:00Z
    When process 4240 logs the close of session 7 at 02:31:12Z
    Then an execution of the backup cron task exists with start 02:30:00Z and end 02:31:12Z
    And its result is result unknown with reason "not provided"
    And it is not confirmed success

  @CT-LXE-06 @req:REQ-LXE-004 @unit @linux
  Scenario: A cron failure record attaches the exit status
    Given Debian cron is configured to log failed jobs
    And the cron daemon logged the start of a job in session 7
    When the cron daemon logs that the job of session 7 failed with exit status 3
    Then the execution's result is failed with reason non-zero exit and exit status 3

  @CT-LXE-07 @req:REQ-LXE-005 @unit @linux
  Scenario: A cron run is attributed to the matching entry
    Given exactly one discovered entry for account "backup" has command "/usr/local/bin/backup.sh"
    When the cron daemon logs "(backup) CMD (/usr/local/bin/backup.sh)"
    Then the execution is attributed exactly to that entry's task

  @CT-LXE-08 @req:REQ-LXE-005 @unit @linux
  Scenario: Identical commands give ambiguous attribution
    Given two discovered entries for account "backup" both run "/usr/local/bin/backup.sh" at different times
    When the cron daemon logs "(backup) CMD (/usr/local/bin/backup.sh)"
    Then the execution is attributed ambiguously to both tasks
    And neither task's last result changes

  @CT-LXE-09 @req:REQ-LXE-005 @unit @linux
  Scenario: Runs of unreadable crontabs become observed-only tasks
    Given the crontab of account "bob" is not readable
    When the cron daemon logs "(bob) CMD (/home/bob/bin/sync)"
    Then an observed-only task for account "bob" exists, labelled as known only from the system log
    And its schedule is unavailable with reason "permission required"
    And its command is hidden by default

  @CT-LXE-10 @req:REQ-LXE-006 @unit @linux
  Scenario: Anacron job records produce observations
    Given the anacron job "cron.daily" exists
    And anacron logged "Job `cron.daily' started" at 07:35:00Z
    When anacron logs "Job `cron.daily' terminated" at 07:36:40Z
    Then an execution of the "cron.daily" anacron task exists with start 07:35:00Z and end 07:36:40Z
    And its result is result unknown

  @CT-LXE-11 @req:REQ-LXE-007 @unit @linux
  Scenario: Periodic scripts state that their individual runs are not observable
    Given the daily directory with scripts "logrotate" and "man-db" is run as one batch
    When the observation coverage of task "logrotate" is derived
    Then its triggered, running, and completed observations are reported as not individually observable
    And batch runs are recorded on the "cron.daily" task

  @CT-LXE-12 @req:REQ-LXE-008 @contract @linux
  Scenario: History since the last saved position is backfilled on start
    Given the saved journal position is at 2026-03-01T08:00Z
    And the journal records two "backup.service" runs after that position
    When Crontray starts
    Then both runs are in history as backfill
    And no notification candidate is emitted for them

  @CT-LXE-13 @req:REQ-LXE-009 @contract @linux
  Scenario: A lost journal position records a gap
    Given the saved journal position no longer exists because the journal was vacuumed
    And the oldest remaining entry is at 2026-03-02T00:00Z while the last known time is 2026-03-01T08:00Z
    When Crontray starts
    Then reading continues from 2026-03-02T00:00Z
    And a monitoring gap from 2026-03-01T08:00Z to 2026-03-02T00:00Z is recorded

  @CT-LXE-14 @req:REQ-LXE-010 @contract @linux
  Scenario: Following the journal needs no polling
    Given Crontray is following the journal and no new entries are written
    When 10 minutes pass
    Then the journal reader woke up 0 times

  @CT-LXE-15 @req:REQ-LXE-011 @contract @linux
  Scenario: An unreadable system journal is explained and does not stop live systemd evidence
    Given the system journal is not readable by the user on a Debian system
    When Crontray starts
    Then cron and anacron execution evidence is reported unavailable with reason "permission required"
    And the hint names the "systemd-journal" group and says a new login is required
    And systemd history before start is reported unavailable
    And live "backup.service" runs are still observed

  @CT-LXE-16 @req:REQ-LXE-012 @contract @linux
  Scenario Outline: Computer activity is reported
    Given Crontray is monitoring
    When the system <activity>
    Then the engine receives computer activity "<event>" with the current boot identity

    Examples:
      | activity                     | event   |
      | is about to suspend          | suspend |
      | has resumed from suspension  | resume  |

  @CT-LXE-17 @req:REQ-LXE-013 @unit @linux
  Scenario: Journal message bodies are not kept
    Given the cron daemon logged "(backup) CMD (/usr/local/bin/backup.sh --key=K9x)"
    When the entry is processed
    Then the stored execution and the diagnostic log do not contain "--key=K9x"
    And the stored execution keeps the journal position of the entry

  @CT-LXE-18 @req:REQ-LXE-014 @unit @linux
  Scenario: No journal means cron evidence is not supported
    Given the system has no systemd journal
    When the cron evidence capability is reported
    Then it is unavailable with reason "not supported"
    And the explanation says that only the systemd journal is supported

  @CT-LXE-19 @req:REQ-LXE-016 @unit @linux
  Scenario: The start of a very short job is linked to its session
    Given the cron daemon opened a session for account "backup" at 02:30:00.000Z
    And root logged "(backup) CMD (/usr/local/bin/backup.sh)" at 02:30:00.004Z, without a program or session number
    When the cron daemon logs the close of that session at 02:30:00.005Z
    Then one execution of the backup cron task exists with start 02:30:00.004Z and end 02:30:00.005Z
    And its result is result unknown

  @CT-LXE-20 @req:REQ-LXE-016 @unit @linux
  Scenario: A start that fits two sessions gets no end
    Given the cron daemon opened two sessions for account "backup" at 02:30:00Z, and neither has a start record of its own
    And root logged "(backup) CMD (/usr/local/bin/backup.sh)" one second later, without a program or session number
    When both sessions have closed
    Then one execution of the backup cron task exists with its end unavailable
    And its result is result unknown
    And no other execution is recorded for the two sessions

  @CT-LXE-21 @req:REQ-LXE-016 @unit @linux
  Scenario: A start without a cron session is ignored
    Given no cron session is open for account "backup"
    When root logs "(backup) CMD (/usr/local/bin/backup.sh)" without a program or session number
    Then no observation is produced

  @CT-LXE-22 @req:REQ-LXE-017 @unit @linux
  Scenario: A session without a start record is an unclear run
    Given the discovered cron tasks of account "backup" are "backup.sh" and "verify.sh"
    And the cron daemon opened a session for account "backup" at 02:30:00Z, and no start record fits it
    When the cron daemon logs the close of that session
    Then one execution with result unknown is attributed ambiguously to "backup.sh" and "verify.sh"
    And neither task's last result changes
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-LXE-01 | REQ-LXE-001 | contract | `ct_lxe_01_service_run_live` |
| CT-LXE-02 | REQ-LXE-001 | contract | `ct_lxe_02_sub_second_run` |
| CT-LXE-03 | REQ-LXE-002 | unit | `ct_lxe_03_result_mapping` |
| CT-LXE-04 | REQ-LXE-003 | unit | `ct_lxe_04_forged_lines_ignored` |
| CT-LXE-05 | REQ-LXE-004, REQ-LXE-015 | unit | `ct_lxe_05_cron_result_unknown` |
| CT-LXE-06 | REQ-LXE-004 | unit | `ct_lxe_06_cron_failure_status` |
| CT-LXE-07 | REQ-LXE-005 | unit | `ct_lxe_07_exact_attribution` |
| CT-LXE-08 | REQ-LXE-005 | unit | `ct_lxe_08_ambiguous_attribution` |
| CT-LXE-09 | REQ-LXE-005 | unit | `ct_lxe_09_observed_only_task` |
| CT-LXE-10 | REQ-LXE-006 | unit | `ct_lxe_10_anacron_records` |
| CT-LXE-11 | REQ-LXE-007 | unit | `ct_lxe_11_periodic_not_individual` |
| CT-LXE-12 | REQ-LXE-008 | contract | `ct_lxe_12_backfill_from_cursor` |
| CT-LXE-13 | REQ-LXE-009 | contract | `ct_lxe_13_cursor_lost_gap` |
| CT-LXE-14 | REQ-LXE-010 | contract | `ct_lxe_14_no_journal_polling` |
| CT-LXE-15 | REQ-LXE-011 | contract | `ct_lxe_15_journal_permission_explained` |
| CT-LXE-16 | REQ-LXE-012 | contract | `ct_lxe_16_host_activity` |
| CT-LXE-17 | REQ-LXE-013 | unit | `ct_lxe_17_message_body_not_kept` |
| CT-LXE-18 | REQ-LXE-014 | unit | `ct_lxe_18_no_journal_not_supported` |
| CT-LXE-19 | REQ-LXE-016 | unit | `ct_lxe_19_short_job_linked` |
| CT-LXE-20 | REQ-LXE-016 | unit | `ct_lxe_20_two_sessions_no_end` |
| CT-LXE-21 | REQ-LXE-016 | unit | `ct_lxe_21_start_without_session_ignored` |
| CT-LXE-22 | REQ-LXE-017 | unit | `ct_lxe_22_session_without_start` |
