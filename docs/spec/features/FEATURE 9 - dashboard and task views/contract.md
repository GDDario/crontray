# SECTION 3: CONTRACT - Dashboard and task views

This contract proves dashboard figures, filtering and search, the Running and Failed views, task detail, command reveal, acknowledgement, live updates, and performance. UI wording and layout are verified by view-model tests and manual checks, not here.

```gherkin
Feature: Dashboard and task views

  Background:
    Given the current time is 2026-03-02T12:00:00Z and the local time zone is "UTC"
    And these tasks exist:
      | task      | scheduler     | account | enabled | status     | next run             |
      | backup    | systemd timer | root    | yes     | failed     | 2026-03-03T02:00:00Z |
      | logrotate | systemd timer | root    | yes     | succeeded  | 2026-03-03T00:00:00Z |
      | report    | cron          | ana     | yes     | running    | 2026-03-02T13:00:00Z |
      | cleanup   | cron          | root    | no      | disabled   | not available        |

  @CT-DSH-01 @req:REQ-DSH-001 @contract
  Scenario: The dashboard shows the current picture
    Given in the last 24 hours there were 5 confirmed successes, 1 failure, and 3 executions with result unknown
    And the most recent execution was "report" started at 11:59:00Z
    When the dashboard is shown
    Then it shows 4 total tasks, 3 active, 1 running, 5 successful, 1 failed, 3 unverified, and 1 requiring attention
    And the last execution is "report" at 11:59:00
    And the next scheduled execution is "report" at 13:00:00

  @CT-DSH-18 @req:REQ-DSH-002 @contract
  Scenario: Period counts are unavailable when history is unavailable
    Given history is unavailable because the history log was created by a newer version
    When the dashboard is shown
    Then the successful, failed, and unverified counts are shown as unavailable with reason "created by a newer version"
    And they are not shown as 0

  @CT-DSH-03 @req:REQ-DSH-003 @unit
  Scenario: Unverified executions are not counted as successes
    Given in the period there were 2 confirmed successes and 7 executions with result unknown
    When the dashboard summary is computed
    Then successful executions are 2
    And unverified executions are 7

  @CT-DSH-04 @req:REQ-DSH-004 @unit
  Scenario: Limitations are named on the dashboard
    Given cron execution evidence is unavailable because the journal is not readable
    And history is not being saved
    When the dashboard is shown
    Then a banner names "cron execution results unavailable: journal access required" and "history is not being saved"

  @CT-DSH-05 @req:REQ-DSH-005 @unit
  Scenario: Filters combine
    Given the filters scheduler "systemd timer" and account "root" are applied
    When the task list is computed
    Then the list shows "backup" and "logrotate"
    And it says "2 of 4 tasks"

  @CT-DSH-06 @req:REQ-DSH-005 @unit
  Scenario: Search matches any part of the name ignoring case
    Given the search text "ROT"
    When the task list is computed
    Then the list shows only "logrotate"

  @CT-DSH-07 @req:REQ-DSH-006 @unit
  Scenario Outline: Frequency is classified from the schedule
    Given a task with schedule "<schedule>"
    When its frequency is classified
    Then the frequency is "<class>"

    Examples:
      | schedule               | class               |
      | */5 * * * *            | more than hourly    |
      | 0 * * * *              | hourly              |
      | 30 2 * * *             | daily               |
      | 0 9 * * 1-5            | daily               |
      | 0 0 * * 0              | weekly              |
      | 0 0 1 * *              | monthly             |
      | 0 0 1 1 *              | less often          |
      | 0 0 29 2 *             | less often          |
      | 0 0 31 2 *             | irregular/unknown   |
      | @reboot                | at boot             |
      | OnBootSec=15min        | at boot             |

  @CT-DSH-08 @req:REQ-DSH-007 @unit
  Scenario: Running view shows elapsed time
    Given "report" started at 11:59:00Z and is still running
    When the Running view is shown at 12:00:30Z
    Then it lists "report" started at 11:59:00 with elapsed 1 min 30 s

  @CT-DSH-09 @req:REQ-DSH-008 @unit
  Scenario: Failed view lists unacknowledged failures
    Given the latest execution of "backup" failed at 02:04:10Z with exit status 2
    When the Failed view is shown
    Then it lists "backup" failed at 02:04:10 with reason "non-zero exit" and exit status 2
    And an Acknowledge action is offered

  @CT-DSH-10 @req:REQ-DSH-008 @contract
  Scenario: Acknowledging removes the failure from the Failed view and the tray
    Given "backup" is the only failed task and the tray is red
    When the user acknowledges the failure of "backup"
    Then the Failed view is empty
    And the tray is no longer red because of "backup"

  @CT-DSH-11 @req:REQ-DSH-009 @unit
  Scenario: Task detail shows everything, including what cannot be observed
    Given cron task "report" whose exit status is not observable
    When the detail of "report" is shown
    Then it shows every task field with labels for unavailable values
    And the observation coverage says exit status and confirmed success are not available
    And it lists its definition source, task change records, and up to 20 recent executions

  @CT-DSH-12 @req:REQ-DSH-010 @unit
  Scenario: Commands are hidden until revealed
    Given the command of "backup" is "restic backup --password-file /root/pw"
    When the detail of "backup" is shown
    Then the command is shown as hidden with a Reveal action
    And the text "restic backup" is not present in the detail

  @CT-DSH-13 @req:REQ-DSH-010 @unit
  Scenario: A revealed command hides itself again
    Given the user revealed the command of "backup" at 12:00:00Z
    When the time reaches 12:01:00Z
    Then the command is hidden again

  @CT-DSH-14 @req:REQ-DSH-011 @contract
  Scenario: Live updates keep the user's place
    Given the task list is filtered to scheduler "cron", sorted by next run, with "report" selected
    When "report" finishes and its status changes
    Then within 1 second the list shows the new status of "report"
    And the filter, sort order, and selection are unchanged

  @CT-DSH-15 @req:REQ-DSH-012 @integration
  Scenario: Filtering is fast on many tasks
    Given 2 000 tasks
    And the search text "back" with the status filter "failed"
    When the task list is computed
    Then the filtered list is computed within 100 milliseconds

  @CT-DSH-16 @req:REQ-DSH-013 @unit
  Scenario Outline: Task views sort by the chosen column
    Given the task list sorted by <column>
    When the task list is computed
    Then the first task is "<first>"

    Examples:
      | column   | first     |
      | name     | backup    |
      | next run | report    |

  @CT-DSH-17 @req:REQ-DSH-013 @manual @linux
  Scenario: The views are usable by keyboard and screen reader
    Given Orca is running on XFCE
    When the user navigates the dashboard and task views using only the keyboard
    Then every control is reachable and announces its name and state
    And every status is announced in words
```

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| CT-DSH-02 | Counts unavailable because of a damaged database | CT-DSH-18 |

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-DSH-01 | REQ-DSH-001 | contract | `ct_dsh_01_dashboard_picture` |
| CT-DSH-03 | REQ-DSH-003 | unit | `ct_dsh_03_unverified_not_success` |
| CT-DSH-04 | REQ-DSH-004 | unit | `ct_dsh_04_limitations_banner` |
| CT-DSH-05 | REQ-DSH-005 | unit | `ct_dsh_05_filters_combine` |
| CT-DSH-06 | REQ-DSH-005 | unit | `ct_dsh_06_search_case_insensitive` |
| CT-DSH-07 | REQ-DSH-006 | unit | `ct_dsh_07_frequency_classes` |
| CT-DSH-08 | REQ-DSH-007 | unit | `ct_dsh_08_running_elapsed` |
| CT-DSH-09 | REQ-DSH-008 | unit | `ct_dsh_09_failed_view` |
| CT-DSH-10 | REQ-DSH-008 | contract | `ct_dsh_10_acknowledge_end_to_end` |
| CT-DSH-11 | REQ-DSH-009 | unit | `ct_dsh_11_task_detail_complete` |
| CT-DSH-12 | REQ-DSH-010 | unit | `ct_dsh_12_command_hidden` |
| CT-DSH-13 | REQ-DSH-010 | unit | `ct_dsh_13_reveal_times_out` |
| CT-DSH-14 | REQ-DSH-011 | contract | `ct_dsh_14_live_update_keeps_place` |
| CT-DSH-15 | REQ-DSH-012 | integration | `ct_dsh_15_filter_performance` |
| CT-DSH-16 | REQ-DSH-013 | unit | `ct_dsh_16_sorting` |
| CT-DSH-17 | REQ-DSH-013 | manual | manual: XFCE + Orca |
| CT-DSH-18 | REQ-DSH-002 | contract | `ct_dsh_18_counts_unavailable_without_history` |
