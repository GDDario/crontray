# SECTION 3: CONTRACT - Execution history and logs

This contract proves history listing, filters, gap and change display, execution detail, on-demand scheduler log lines, the Logs page, unsaved history, and responsiveness.

```gherkin
Feature: Execution history and logs

  Background:
    Given the local time zone is "UTC"
    And stored history contains 120 executions of "backup", "report", and "logrotate" between 2026-02-01 and 2026-03-02

  @CT-HIS-01 @req:REQ-HIS-001 @contract
  Scenario: History lists newest first in pages of 50
    When the history page is opened
    Then 50 executions are listed, newest first
    And each shows time, task, scheduler, account, duration, result, and exit status

  @CT-HIS-02 @req:REQ-HIS-002 @contract
  Scenario: Filters combine
    Given the filters task "backup", result "failed", and date range "last 7 days"
    When the history page is computed
    Then only failed executions of "backup" from the last 7 days are listed

  @CT-HIS-03 @req:REQ-HIS-002 @unit
  Scenario: An inverted custom range is rejected
    Given the history is filtered to the last 7 days
    When the user sets a custom range from 2026-03-02 to 2026-02-20
    Then the range is rejected with an explanation
    And the last-7-days filter stays in effect

  @CT-HIS-04 @req:REQ-HIS-003 @contract
  Scenario: Monitoring gaps are shown in place
    Given a monitoring gap from 2026-02-20T22:00Z to 2026-02-21T07:30Z because Crontray was not running
    When the history page covering 2026-02-21 is computed
    Then a row "Not monitored from 2026-02-20 22:00 to 2026-02-21 07:30 (Crontray was not running)" appears between the executions before and after it

  @CT-HIS-16 @req:REQ-HIS-013 @contract
  Scenario Outline: Gaps in history itself are not shown as missing monitoring
    Given history has a gap at 2026-02-21T07:30Z because <cause>
    When the history page covering 2026-02-21 is computed
    Then a row at that time says "History incomplete" with reason "<reason>"
    And no row says "Not monitored"

    Examples:
      | cause                                        | reason               |
      | a history line was damaged                   | damaged history line |
      | an execution could not be saved              | not saved            |
      | an older copy was saved over the history log | history was edited   |

  @CT-HIS-05 @req:REQ-HIS-004 @contract
  Scenario: A task's history includes its changes
    Given "backup" had its schedule changed on 2026-02-15
    When the history of "backup" is shown
    Then it includes "Schedule changed" on 2026-02-15

  @CT-HIS-06 @req:REQ-HIS-005 @unit
  Scenario Outline: Failures are explained in words
    Given an execution of a <scheduler> task that ended with <ending>
    When its detail is shown
    Then the explanation reads "<explanation>"

    Examples:
      | scheduler     | ending                          | explanation                                  |
      | systemd timer | signal 9                        | Killed by signal 9 (SIGKILL)                 |
      | systemd timer | result timeout with status 0    | Stopped by the service manager after timeout |
      | cron          | exit status 127                 | Exited with status 127                       |
      | systemd timer | result oom-kill                 | Killed because the system ran out of memory  |

  @CT-HIS-07 @req:REQ-HIS-005 @unit
  Scenario: Detail shows attribution and origin
    Given an execution attributed ambiguously to "backup" and "backup-copy", read from history
    When its detail is shown
    Then it lists both candidate tasks
    And it says the execution was read from history, not observed live
    And it names the evidence source

  @CT-HIS-08 @req:REQ-HIS-006 @contract @linux
  Scenario: Log lines for a systemd run are fetched on demand and not stored
    Given an execution of "backup" with run identity "inv-9"
    And the journal holds 12 lines for run "inv-9"
    When the user opens the log lines of that execution
    Then the 12 lines are shown oldest first with local timestamps
    And none of the lines are written to Crontray's history log or diagnostic log

  @CT-HIS-09 @req:REQ-HIS-007 @unit
  Scenario: Long logs are capped and labelled
    Given the journal holds 1 200 lines for the execution
    When the user opens the log lines of that execution
    Then the newest 1 000 lines are shown
    And the viewer says "200 earlier lines not shown"
    And the viewer shows a notice that log lines may contain sensitive data

  @CT-HIS-10 @req:REQ-HIS-008 @contract
  Scenario Outline: Missing log lines are explained
    Given <situation>
    When the user opens the log lines of an execution of "report"
    Then the viewer says "<message>"
    And no lines are shown

    Examples:
      | situation                                          | message                                         |
      | the system journal is not readable by the user     | Log access requires the systemd-journal group   |
      | the journal no longer holds entries for that time  | The system no longer keeps these log entries    |

  @CT-HIS-11 @req:REQ-HIS-009 @contract
  Scenario: The Logs page shows scheduler lines and Crontray diagnostics separately
    Given trusted scheduler log lines exist for "backup" and "report"
    And the Logs page task filter is "report"
    When the Logs page is opened
    Then only scheduler lines for "report" are listed
    And a separate Crontray diagnostics view is available

  @CT-HIS-12 @req:REQ-HIS-010 @contract
  Scenario: Unsaved history still shows this session's executions
    Given history is not being saved because the disk is full
    And "backup" finished at 12:00Z during this session
    When the history page is opened
    Then a notice says history is not being saved and why
    And the 12:00Z execution of "backup" is listed and marked as not saved

  @CT-HIS-14 @req:REQ-HIS-012 @integration
  Scenario: History pages appear quickly on a full history
    Given 20 000 stored executions
    When the user scrolls to the 50th page
    Then the page appears within 200 milliseconds
    And the interface remained responsive while loading

  @CT-HIS-15 @req:REQ-HIS-002 @unit
  Scenario: A date filter covers a day of 25 hours
    Given the local time zone is "America/New_York", where 2026-11-01 lasts 25 hours
    And "archive" has executions that ended at 2026-11-01T04:30Z, 2026-11-02T04:30Z, and 2026-11-02T05:30Z
    When the history is filtered to the custom range 2026-11-01 to 2026-11-01
    Then only the executions of 2026-11-01T04:30Z and 2026-11-02T04:30Z are listed
```

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| CT-HIS-13 | Page time on 200 000 executions | CT-HIS-14 |

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-HIS-01 | REQ-HIS-001 | contract | `ct_his_01_newest_first_paged` |
| CT-HIS-02 | REQ-HIS-002 | contract | `ct_his_02_filters_combine` |
| CT-HIS-03 | REQ-HIS-002 | unit | `ct_his_03_inverted_range_rejected` |
| CT-HIS-04 | REQ-HIS-003 | contract | `ct_his_04_gaps_in_place` |
| CT-HIS-05 | REQ-HIS-004 | contract | `ct_his_05_task_changes_in_history` |
| CT-HIS-06 | REQ-HIS-005 | unit | `ct_his_06_failure_explanations` |
| CT-HIS-07 | REQ-HIS-005 | unit | `ct_his_07_attribution_and_origin` |
| CT-HIS-08 | REQ-HIS-006 | contract | `ct_his_08_log_lines_on_demand` |
| CT-HIS-09 | REQ-HIS-007 | unit | `ct_his_09_log_cap_and_notice` |
| CT-HIS-10 | REQ-HIS-008 | contract | `ct_his_10_missing_logs_explained` |
| CT-HIS-11 | REQ-HIS-009 | contract | `ct_his_11_logs_page` |
| CT-HIS-12 | REQ-HIS-010 | contract | `ct_his_12_unsaved_history_listed` |
| CT-HIS-14 | REQ-HIS-012 | integration | `ct_his_14_page_latency` |
| CT-HIS-15 | REQ-HIS-002 | unit | `ct_his_15_date_filter_25_hour_day` |
| CT-HIS-16 | REQ-HIS-013 | contract | `ct_his_16_history_gaps_are_not_monitoring_gaps` |
