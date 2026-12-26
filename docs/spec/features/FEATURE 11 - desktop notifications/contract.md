# SECTION 3: CONTRACT - Desktop notifications

This contract proves which events notify, preference handling, anti-flooding, content, privacy, plain-text safety, activation, and resilience to a missing notification service.

```gherkin
Feature: Desktop notifications

  Background:
    Given monitoring is active and was started at 08:00Z
    And all notification types are enabled
    And the notification service supports actions

  @CT-NTF-01 @req:REQ-NTF-001 @contract
  Scenario Outline: Live problems produce notifications
    When a live <event> for "backup" is observed at 10:00Z
    Then one notification about "backup" is shown

    Examples:
      | event                                  |
      | failure                                |
      | unexpected termination                 |
      | missed run                             |

  @CT-NTF-02 @req:REQ-NTF-002 @unit
  Scenario: A disabled event type does not notify
    Given failure notifications are disabled
    When a live failure of "backup" is observed
    Then no notification is shown

  @CT-NTF-03 @req:REQ-NTF-002 @unit
  Scenario: A muted task does not notify
    Given task "backup" is muted
    When a live failure of "backup" is observed
    Then no notification is shown

  @CT-NTF-04 @req:REQ-NTF-003 @unit
  Scenario Outline: Non-problems never notify
    When <event> is observed
    Then no notification is shown

    Examples:
      | event                                                 |
      | a live execution of "report" with result unknown      |
      | a live confirmed success of "backup"                  |
      | a failure of "backup" read from 3-hour-old history    |
      | a failure of "backup" while monitoring is paused      |

  @CT-NTF-05 @req:REQ-NTF-004 @unit
  Scenario: Repeated failures of one task are folded
    Given a notification about the failure of "backup" was shown at 10:00Z
    And "backup" failed again at 10:01Z, 10:02Z, and 10:03Z
    When "backup" fails at 10:15Z
    Then exactly one new notification is shown at 10:15Z
    And it says "backup" failed 4 times since 10:00

  @CT-NTF-06 @req:REQ-NTF-004 @unit
  Scenario: A burst of failures is capped with a summary
    When 40 different tasks fail live within the same minute
    Then 5 individual notifications are shown in that minute
    And 1 summary notification says "35 more problems"

  @CT-NTF-07 @req:REQ-NTF-005 @unit
  Scenario: A failure notification explains what happened
    When "backup" (systemd timer) fails live at 10:00Z killed by signal 9
    Then the notification names "backup" and "systemd timer"
    And it shows the time 10:00
    And it says "Killed by signal 9 (SIGKILL)"

  @CT-NTF-08 @req:REQ-NTF-006 @unit
  Scenario: Notifications never contain commands or log lines
    Given "backup" runs a command containing "ZZSECRET42" and its last log line contains "ZZLOG42"
    When "backup" fails live
    Then the notification does not contain "ZZSECRET42"
    And the notification does not contain "ZZLOG42"

  @CT-NTF-09 @req:REQ-NTF-007 @unit
  Scenario: Markup in task names is escaped
    Given a task named "R&D <nightly>"
    When it fails live
    Then the notification text shows "R&D <nightly>" literally
    And the text sent to the notification service contains no unescaped markup

  @CT-NTF-10 @req:REQ-NTF-008 @contract
  Scenario: Activating a notification opens the task
    Given a failure notification for "backup" is shown
    When the user activates the notification
    Then the main window shows the detail of "backup"

  @CT-NTF-11 @req:REQ-NTF-009 @contract
  Scenario: A missing notification service is tolerated and retried
    Given the notification service is not available
    When a live failure of "backup" is observed
    Then Crontray keeps running
    And the dashboard names unavailable notifications as a limitation

  @CT-NTF-13 @req:REQ-NTF-009 @contract
  Scenario: Notifications resume when the service appears
    Given the notification service was unavailable and has just become available
    When a live failure of "backup" is observed
    Then one notification about "backup" is shown
    And the dashboard no longer names notifications as a limitation

  @CT-NTF-12 @req:REQ-NTF-010 @contract
  Scenario: Pre-existing problems do not notify at startup
    Given "backup" had failed before Crontray started
    When Crontray starts
    Then no notification is shown
    And the tray shows "backup" as failed
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-NTF-01 | REQ-NTF-001 | contract | `ct_ntf_01_live_problems_notify` |
| CT-NTF-02 | REQ-NTF-002 | unit | `ct_ntf_02_disabled_type` |
| CT-NTF-03 | REQ-NTF-002 | unit | `ct_ntf_03_muted_task` |
| CT-NTF-04 | REQ-NTF-003 | unit | `ct_ntf_04_non_problems_silent` |
| CT-NTF-05 | REQ-NTF-004 | unit | `ct_ntf_05_fold_repeats` |
| CT-NTF-06 | REQ-NTF-004 | unit | `ct_ntf_06_burst_summary` |
| CT-NTF-07 | REQ-NTF-005 | unit | `ct_ntf_07_failure_content` |
| CT-NTF-08 | REQ-NTF-006 | unit | `ct_ntf_08_no_command_or_log` |
| CT-NTF-09 | REQ-NTF-007 | unit | `ct_ntf_09_markup_escaped` |
| CT-NTF-10 | REQ-NTF-008 | contract | `ct_ntf_10_activation_opens_task` |
| CT-NTF-11 | REQ-NTF-009 | contract | `ct_ntf_11_service_missing_retry` |
| CT-NTF-13 | REQ-NTF-009 | contract | `ct_ntf_13_notifications_resume` |
| CT-NTF-12 | REQ-NTF-010 | contract | `ct_ntf_12_no_startup_notifications` |
