# SECTION 3: CONTRACT - Linux cron and anacron discovery

This contract proves discovery of cron and anacron definitions, schedule semantics, next-run computation, limits, privacy, and change detection on fixture file systems. It does not prove execution monitoring (Feature 7).

```gherkin
Feature: Linux cron and anacron discovery

  Background:
    Given the system time zone is "Europe/Berlin"
    And the installed cron implementation is Debian cron unless stated otherwise

  @CT-CRN-01 @req:REQ-CRN-001 @unit @linux
  Scenario: A system crontab line becomes a system task owned by its user field
    Given the system crontab contains "17 * * * * root cd / && run-parts --report /etc/cron.hourly"
    When cron tasks are discovered
    Then one system task exists with owner "root" and schedule "17 * * * *"

  @CT-CRN-02 @req:REQ-CRN-002 @unit @linux
  Scenario: Drop-in files contribute tasks
    Given the drop-in file "backup" contains "30 2 * * 1-5 backup /usr/local/bin/backup.sh"
    When cron tasks are discovered
    Then one task exists with owner "backup", source "/etc/cron.d/backup", and schedule "30 2 * * 1-5"

  @CT-CRN-03 @req:REQ-CRN-002 @unit @linux
  Scenario: Drop-in files ignored by cron's naming rules are reported, not monitored
    Given the drop-in file "backup.dpkg-old" contains a valid job line
    When cron tasks are discovered
    Then no task comes from "backup.dpkg-old"
    And "backup.dpkg-old" is reported as ignored by the cron naming rules

  @CT-CRN-04 @req:REQ-CRN-003 @contract @linux
  Scenario: The own crontab is obtained through the listing tool when the spool is private
    Given the per-user crontab location is not readable
    And the crontab listing tool returns "0 8 * * * /home/ana/bin/report" for the current user "ana"
    When cron tasks are discovered
    Then one user task exists with owner "ana" and schedule "0 8 * * *"
    And the listing tool was invoked only with the fixed listing argument

  @CT-CRN-05 @req:REQ-CRN-003 @contract @linux
  Scenario: No own crontab is not an error
    Given the crontab listing tool reports that there is no crontab for the current user
    When cron tasks are discovered
    Then no user task exists
    And no discovery error or unreadable location is reported for the own crontab

  @CT-CRN-06 @req:REQ-CRN-003 @contract @linux
  Scenario: A hanging listing tool does not block discovery
    Given the crontab listing tool does not respond
    When cron tasks are discovered
    Then discovery completes within 6 seconds
    And the own crontab is reported as unavailable for this cycle
    And system tasks are still listed

  @CT-CRN-07 @req:REQ-CRN-004 @unit @linux
  Scenario: Hidden crontabs of other users are reported
    Given the per-user crontab location is not readable
    When cron tasks are discovered
    Then the per-user crontab location is reported unreadable with reason "permission required"
    And the report includes a hint describing what access would reveal other users' crontabs

  @CT-CRN-08 @req:REQ-CRN-005 @unit @linux
  Scenario: Daily scripts run by anacron are anacron tasks
    Given the anacron table contains "1 5 cron.daily run-parts --report /etc/cron.daily"
    And the daily directory contains executable "logrotate"
    When tasks are discovered
    Then a task "logrotate" exists with scheduler kind anacron, period 1 day, and delay 5 minutes

  @CT-CRN-09 @req:REQ-CRN-005 @unit @linux
  Scenario: Hourly scripts run by the system crontab are cron tasks
    Given the system crontab runs the hourly directory at minute 17
    And the hourly directory contains executable "fstrim-check"
    When tasks are discovered
    Then a task "fstrim-check" exists with scheduler kind cron and schedule "17 * * * *"

  @CT-CRN-10 @req:REQ-CRN-005 @unit @linux
  Scenario Outline: Scripts the runner would skip are shown disabled with a reason
    Given the daily directory contains "<file>" that is <state>
    When tasks are discovered
    Then the task "<file>" is disabled with reason "<reason>"

    Examples:
      | file         | state          | reason                    |
      | cleanup      | not executable | not executable            |
      | logrotate.sh | executable     | name rejected by run-parts |

  @CT-CRN-11 @req:REQ-CRN-006 @unit @linux
  Scenario: Anacron last run comes from its date record
    Given the anacron table contains "7 10 cron.weekly run-parts --report /etc/cron.weekly"
    And anacron's record for "cron.weekly" contains "20260310"
    When tasks are discovered
    Then the anacron task "cron.weekly" has last run on 2026-03-10 with day granularity

  @CT-CRN-12 @req:REQ-CRN-006 @unit @linux
  Scenario: Missing anacron record means last run unavailable
    Given the anacron table contains a job "cron.monthly"
    And no anacron record exists for "cron.monthly"
    When tasks are discovered
    Then the task "cron.monthly" has last run unavailable with reason "not provided"
    And its last run is not shown as a date

  @CT-CRN-13 @req:REQ-CRN-007 @unit
  Scenario Outline: Standard schedule syntax is understood
    Given the schedule "<schedule>"
    When the next run after <from> local time is computed
    Then the next run is <next> local time

    Examples:
      | schedule        | from                | next                |
      | */15 * * * *    | 2026-03-02 10:07:00 | 2026-03-02 10:15:00 |
      | 0 9 * * mon-fri | 2026-03-06 09:30:00 | 2026-03-09 09:00:00 |
      | 0 0 1 jan,jul * | 2026-03-02 00:00:00 | 2026-07-01 00:00:00 |
      | @weekly         | 2026-03-04 12:00:00 | 2026-03-08 00:00:00 |
      | 5 4 * * 7       | 2026-03-02 00:00:00 | 2026-03-08 04:05:00 |

  @CT-CRN-14 @req:REQ-CRN-007 @unit
  Scenario: Day-of-month and day-of-week match either way when both are restricted
    Given the schedule "0 12 13 * fri"
    When the next run after 2026-03-02 00:00:00 local time is computed
    Then the next run is 2026-03-06 12:00:00 local time

  @CT-CRN-15 @req:REQ-CRN-008 @unit
  Scenario Outline: Invalid schedules are listed, not dropped
    Given the user crontab contains "<line>"
    When cron tasks are discovered
    Then one task exists with schedule kind unknown and reason "<reason>"
    And its next run is unavailable

    Examples:
      | line                      | reason                  |
      | 60 * * * * /bin/true      | minute out of range     |
      | */0 * * * * /bin/true     | step of zero            |
      | @every_5m /bin/true       | unsupported macro       |

  @CT-CRN-16 @req:REQ-CRN-008 @unit
  Scenario: Comments, blank lines, and environment lines are not tasks
    Given the user crontab contains a comment line, a blank line, "MAILTO=ops@example.org", and "# 0 1 * * * /bin/old"
    When cron tasks are discovered
    Then no task exists

  @CT-CRN-17 @req:REQ-CRN-009 @unit
  Scenario: Cron time zone is honored where the implementation supports it
    Given the installed cron implementation is cronie
    And the user crontab contains "CRON_TZ=UTC" followed by "0 6 * * * /bin/job"
    When the next run after 2026-03-02T00:00:00Z is computed
    Then the next run is 2026-03-02T06:00:00Z

  @CT-CRN-18 @req:REQ-CRN-009 @unit
  Scenario: Next runs across a daylight-saving gap are approximate
    Given the schedule "30 2 * * *"
    When the next run after 2026-03-28 12:00:00 local time is computed
    Then the next run is marked approximate

  @CT-CRN-19 @req:REQ-CRN-009 @unit
  Scenario: Reboot jobs have no next run
    Given the user crontab contains "@reboot /usr/bin/mount-backup"
    When cron tasks are discovered
    Then the task has schedule kind boot
    And its next run is unavailable with reason "not supported"

  @CT-CRN-20 @req:REQ-CRN-010 @unit
  Scenario: Oversized crontab files are skipped with a reason
    Given a drop-in file of 2 MiB
    When cron tasks are discovered
    Then no task comes from that file
    And the file is reported as skipped for exceeding the size limit
    And tasks from other drop-in files are listed

  @CT-CRN-21 @req:REQ-CRN-010 @unit
  Scenario: A malformed line affects only itself
    Given a drop-in file with a valid line, a line of random bytes, and another valid line
    When cron tasks are discovered
    Then two valid tasks and one invalid-schedule task come from that file

  @CT-CRN-22 @req:REQ-CRN-011 @unit @linux
  Scenario: Symbolic links to files not owned by root are skipped
    Given the drop-in directory contains a link "evil" to a file owned by a regular user
    When cron tasks are discovered
    Then no task comes from "evil"
    And "evil" is reported as skipped because its target is not owned by root
    And no content of the target appears anywhere in Crontray

  @CT-CRN-23 @req:REQ-CRN-012 @unit
  Scenario: Environment values and standard input are not exposed
    Given the user crontab contains "API_KEY=s3cret" and "0 1 * * * /bin/upload%password123"
    When cron tasks are discovered
    Then the task's environment names include "API_KEY"
    And no displayable or stored part of the task contains "s3cret" or "password123"

  @CT-CRN-24 @req:REQ-CRN-013 @contract @linux
  Scenario Outline: Changes to system cron files are reflected promptly
    Given Crontray is monitoring cron
    When the drop-in file "backup" <change>
    Then within 2 seconds the task list shows the task as <outcome>

    Examples:
      | change                                 | outcome |
      | is created with one valid job line     | added   |
      | is deleted                             | removed |
      | has its job's schedule edited          | removed and a new task added |

  @CT-CRN-25 @req:REQ-CRN-017 @contract @linux
  Scenario: Own crontab changes are found by the 60-second check
    Given Crontray is monitoring cron with the default check interval
    And the own crontab contains a job line that was absent at the previous check
    When 60 seconds pass
    Then the new job is listed as an added task
    And the listing tool was not invoked more than twice in that period

  @CT-CRN-26 @req:REQ-CRN-015 @unit @linux
  Scenario: No cron implementation means not installed
    Given no cron daemon is installed
    And no system crontab exists
    When the cron provider reports its health
    Then the health is "not installed"
    And it is not reported as a failure

  @CT-CRN-27 @req:REQ-CRN-015 @unit @linux
  Scenario: A stopped cron service puts cron tasks in attention
    Given cron is installed and its service is reported stopped
    And the system crontab contains one job line
    When cron tasks are discovered
    Then the task requires attention with reason "scheduler not running"

  @CT-CRN-28 @req:REQ-CRN-016 @req:REQ-CRN-017 @unit
  Scenario: The cron capability report is honest
    Given the cron provider with the default check interval
    When its capabilities are reported
    Then system task listing is event-driven
    And own task listing is polled every 60 seconds
    And triggered, running, completed, and exit status are unavailable from definitions and attributed to an evidence source

  @CT-CRN-29 @req:REQ-CRN-017 @unit
  Scenario: The capability report shows the interval in effect
    Given the own-crontab check interval is set to 120 seconds
    When the capabilities of the cron provider are reported
    Then own task listing is polled every 120 seconds

  @CT-CRN-30 @req:REQ-CRN-018 @unit
  Scenario Outline: A derived name reveals only the program
    Given a cron entry whose command is <command>
    When cron tasks are discovered
    Then the task's name is based on "<name>" and marked as derived
    And no stored part of the task contains "s3cret"

    Examples:
      | command                                   | name     |
      | /usr/bin/pg_dump --password=s3cret prod   | pg_dump  |
      | TOKEN=s3cret /opt/sync/run.sh             | run.sh   |
      | "/opt/s3cret tool/run now"                | cron job |
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-CRN-01 | REQ-CRN-001 | unit | `ct_crn_01_system_crontab_line_task` |
| CT-CRN-02 | REQ-CRN-002 | unit | `ct_crn_02_drop_in_task` |
| CT-CRN-03 | REQ-CRN-002 | unit | `ct_crn_03_ignored_drop_in_reported` |
| CT-CRN-04 | REQ-CRN-003 | contract | `ct_crn_04_own_crontab_via_tool` |
| CT-CRN-05 | REQ-CRN-003 | contract | `ct_crn_05_no_own_crontab_not_error` |
| CT-CRN-06 | REQ-CRN-003 | contract | `ct_crn_06_hanging_tool_bounded` |
| CT-CRN-07 | REQ-CRN-004 | unit | `ct_crn_07_hidden_spool_reported` |
| CT-CRN-08 | REQ-CRN-005 | unit | `ct_crn_08_daily_via_anacron` |
| CT-CRN-09 | REQ-CRN-005 | unit | `ct_crn_09_hourly_via_crontab` |
| CT-CRN-10 | REQ-CRN-005 | unit | `ct_crn_10_skipped_scripts_disabled` |
| CT-CRN-11 | REQ-CRN-006 | unit | `ct_crn_11_anacron_last_run_date` |
| CT-CRN-12 | REQ-CRN-006 | unit | `ct_crn_12_anacron_missing_record` |
| CT-CRN-13 | REQ-CRN-007 | unit | `ct_crn_13_schedule_syntax` |
| CT-CRN-14 | REQ-CRN-007 | unit | `ct_crn_14_dom_dow_or_rule` |
| CT-CRN-15 | REQ-CRN-008 | unit | `ct_crn_15_invalid_schedule_listed` |
| CT-CRN-16 | REQ-CRN-008 | unit | `ct_crn_16_non_job_lines_ignored` |
| CT-CRN-17 | REQ-CRN-009 | unit | `ct_crn_17_cron_tz_cronie` |
| CT-CRN-18 | REQ-CRN-009 | unit | `ct_crn_18_dst_gap_approximate` |
| CT-CRN-19 | REQ-CRN-009 | unit | `ct_crn_19_reboot_no_next_run` |
| CT-CRN-20 | REQ-CRN-010 | unit | `ct_crn_20_oversized_file_skipped` |
| CT-CRN-21 | REQ-CRN-010 | unit | `ct_crn_21_malformed_line_isolated` |
| CT-CRN-22 | REQ-CRN-011 | unit | `ct_crn_22_untrusted_symlink_skipped` |
| CT-CRN-23 | REQ-CRN-012 | unit | `ct_crn_23_env_and_stdin_hidden` |
| CT-CRN-24 | REQ-CRN-013 | contract | `ct_crn_24_system_file_changes` |
| CT-CRN-25 | REQ-CRN-017 | contract | `ct_crn_25_own_crontab_poll` |
| CT-CRN-26 | REQ-CRN-015 | unit | `ct_crn_26_not_installed` |
| CT-CRN-27 | REQ-CRN-015 | unit | `ct_crn_27_stopped_service_attention` |
| CT-CRN-28 | REQ-CRN-016, REQ-CRN-017 | unit | `ct_crn_28_capability_report` |
| CT-CRN-29 | REQ-CRN-017 | unit | `ct_crn_29_interval_in_effect_reported` |
| CT-CRN-30 | REQ-CRN-018 | unit | `ct_crn_30_derived_name_program_only` |
