# SECTION 3: CONTRACT - Linux systemd timer discovery

This contract proves that systemd timers are discovered from the system and user service managers with systemd's own values, and kept current from change notifications. It does not prove service execution monitoring (Feature 7).

```gherkin
Feature: Linux systemd timer discovery

  Background:
    Given systemd is the init system
    And the current user is "ana"

  @CT-SYD-01 @req:REQ-SYD-001 @contract @linux
  Scenario: Loaded system timers are listed
    Given the system service manager has loaded timers "logrotate.timer" and "fstrim.timer"
    When timers are discovered
    Then system tasks "logrotate" and "fstrim" exist

  @CT-SYD-02 @req:REQ-SYD-001 @contract @linux
  Scenario: Installed but unloaded timers are listed
    Given the unit file "archive.timer" is installed and disabled and not loaded
    When timers are discovered
    Then a system task "archive" exists and is disabled with reason "inactive"

  @CT-SYD-03 @req:REQ-SYD-002 @contract @linux
  Scenario: User timers are listed for the current user
    Given the user service manager of "ana" has the timer "sync-notes.timer"
    When timers are discovered
    Then a user task "sync-notes" owned by "ana" exists

  @CT-SYD-04 @req:REQ-SYD-002 @contract @linux
  Scenario: An unreachable user manager does not hide system timers
    Given the user service manager is not reachable
    And the system service manager has the timer "logrotate.timer"
    When timers are discovered
    Then the system task "logrotate" exists
    And user timers are reported unavailable with the reason that the user service manager is not reachable

  @CT-SYD-05 @req:REQ-SYD-003 @unit @linux
  Scenario: Timer details are reported in systemd's notation
    Given the timer "backup.timer" triggers "backup.service" on calendar "Mon..Fri *-*-* 02:30:00", is persistent, has accuracy 1 minute and randomized delay 10 minutes, and its unit file is enabled
    When timers are discovered
    Then the task "backup" shows triggered unit "backup.service", schedule "Mon..Fri *-*-* 02:30:00", persistent, accuracy 1 minute, randomized delay 10 minutes, and unit file state enabled

  @CT-SYD-06 @req:REQ-SYD-013 @unit @linux
  Scenario: Next run is systemd's next elapse
    Given systemd reports the next elapse of "backup.timer" as 2026-03-03T01:30:00Z
    When timers are discovered
    Then the task "backup" has next run 2026-03-03T01:30:00Z

  @CT-SYD-08 @req:REQ-SYD-005 @unit @linux
  Scenario: A timer that never triggered has no last run
    Given systemd reports no last trigger for "archive.timer"
    When timers are discovered
    Then the task "archive" has last run unavailable with reason "not provided"
    And its last run is not shown as a date

  @CT-SYD-09 @req:REQ-SYD-006 @unit @linux
  Scenario Outline: Enabled state follows active state and unit file state
    Given a timer whose active state is "<active>" and unit file state is "<file>"
    When timers are discovered
    Then the task is <enabled>

    Examples:
      | active   | file     | enabled                        |
      | active   | enabled  | enabled                        |
      | active   | static   | enabled                        |
      | inactive | enabled  | enabled                        |
      | inactive | disabled | disabled with reason inactive  |
      | inactive | masked   | disabled with reason masked    |

  @CT-SYD-10 @req:REQ-SYD-007 @unit @linux
  Scenario Outline: The execution account follows the triggered service
    Given a <scope> timer triggering a service whose configured user is "<user>"
    When timers are discovered
    Then the task's execution account is "<account>"

    Examples:
      | scope  | user     | account  |
      | system | postgres | postgres |
      | system |          | root     |
      | user   |          | ana      |

  @CT-SYD-11 @req:REQ-SYD-008 @contract @linux
  Scenario Outline: Timer changes are reflected from notifications
    Given Crontray is monitoring systemd timers
    When systemd announces that <change>
    Then within 2 seconds the task list shows <outcome>
    And no periodic query of systemd took place

    Examples:
      | change                                        | outcome                         |
      | a new timer "report.timer" was loaded         | the task "report" added         |
      | the timer "fstrim.timer" was removed          | the task "fstrim" removed       |
      | the next elapse of "logrotate.timer" changed  | the new next run for "logrotate" |

  @CT-SYD-12 @req:REQ-SYD-008 @contract @linux
  Scenario: A burst of reload notifications causes one resynchronization
    Given Crontray is monitoring systemd timers
    When systemd emits 50 unit-file-change notifications within 300 milliseconds
    Then exactly one full timer listing is requested
    And the task list reflects the final state

  @CT-SYD-13 @req:REQ-SYD-009 @contract @linux
  Scenario: Lost connection degrades, reconnects, and resynchronizes
    Given Crontray is monitoring systemd timers
    And the system bus connection is lost and returns after 4 seconds
    When the connection is restored
    Then the systemd provider was reported unavailable while disconnected
    And reconnection attempts were spaced 1, 2, and 4 seconds apart
    And a full resynchronization happened after reconnecting
    And the provider is reported active again

  @CT-SYD-14 @req:REQ-SYD-010 @unit @linux
  Scenario: Service command and environment values stay private
    Given "backup.service" runs "/usr/bin/restic backup --password-file /root/pw" with environment "RESTIC_PASSWORD=hunter2"
    When timers are discovered
    Then the task's command is hidden by default
    And the task lists environment name "RESTIC_PASSWORD"
    And no displayable or stored part of the task contains "hunter2"

  @CT-SYD-15 @req:REQ-SYD-011 @unit @linux
  Scenario: Non-systemd systems report the provider as not installed
    Given systemd is not the init system
    When the systemd provider reports its health
    Then the health is "not installed"
    And it is not reported as a failure

  @CT-SYD-16 @req:REQ-SYD-012 @unit @linux
  Scenario: The systemd capability report is honest
    Given the systemd provider
    When its capabilities are reported
    Then listing system and own timers, next run, last trigger, and definition changes are event-driven
    And listing other users' timers is unavailable with reason "not supported"

  @CT-SYD-17 @req:REQ-SYD-013 @unit @linux
  Scenario: A relative next elapse is shown as an approximate time
    Given the timer "tmpfiles.timer" has only the triggers "OnBootSec=15min" and "OnUnitActiveSec=1d"
    And systemd reports its next elapse as 1 hour from now, relative to the computer's running time
    When timers are discovered at 2026-03-03T10:00:00Z
    Then the task "tmpfiles" has next run 2026-03-03T11:00:00Z, marked approximate
    And its schedule shows "OnBootSec=15min" and "OnUnitActiveSec=1d"

  @CT-SYD-18 @req:REQ-SYD-013 @unit @linux
  Scenario: A timer without a next elapse has no next run
    Given the inactive timer "warmup.timer" has only the trigger "OnBootSec=15min"
    And systemd reports no next elapse for it
    When timers are discovered
    Then the task "warmup" has next run unavailable with reason "not provided"
    And its schedule shows "OnBootSec=15min"

  @CT-SYD-19 @req:REQ-SYD-013 @contract @linux
  Scenario: Suspension moves a relative next run
    Given the next run of "tmpfiles" is 2026-03-03T11:00:00Z, marked approximate
    And the computer was suspended from 10:10:00Z to 10:40:00Z
    When the computer resumes
    Then the task "tmpfiles" has next run 2026-03-03T11:30:00Z, marked approximate

  @CT-SYD-20 @req:REQ-SYD-013 @unit @linux
  Scenario: The earliest next elapse wins
    Given systemd reports for "motd.timer" a calendar elapse at 2026-03-03T12:00:00Z and a relative elapse that falls at 2026-03-03T10:05:00Z
    When timers are discovered at 2026-03-03T10:00:00Z
    Then the task "motd" has next run 2026-03-03T10:05:00Z, marked approximate
```

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| CT-SYD-07 | No next run for a timer with only monotonic triggers | CT-SYD-17, CT-SYD-18 |

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-SYD-01 | REQ-SYD-001 | contract | `ct_syd_01_loaded_system_timers` |
| CT-SYD-02 | REQ-SYD-001 | contract | `ct_syd_02_unloaded_installed_timer` |
| CT-SYD-03 | REQ-SYD-002 | contract | `ct_syd_03_user_timers` |
| CT-SYD-04 | REQ-SYD-002 | contract | `ct_syd_04_user_manager_unreachable` |
| CT-SYD-05 | REQ-SYD-003 | unit | `ct_syd_05_timer_details` |
| CT-SYD-06 | REQ-SYD-013 | unit | `ct_syd_06_next_run_from_systemd` |
| CT-SYD-08 | REQ-SYD-005 | unit | `ct_syd_08_never_triggered` |
| CT-SYD-09 | REQ-SYD-006 | unit | `ct_syd_09_enabled_state` |
| CT-SYD-10 | REQ-SYD-007 | unit | `ct_syd_10_execution_account` |
| CT-SYD-11 | REQ-SYD-008 | contract | `ct_syd_11_changes_from_signals` |
| CT-SYD-12 | REQ-SYD-008 | contract | `ct_syd_12_reload_burst_coalesced` |
| CT-SYD-13 | REQ-SYD-009 | contract | `ct_syd_13_reconnect_and_resync` |
| CT-SYD-14 | REQ-SYD-010 | unit | `ct_syd_14_command_env_private` |
| CT-SYD-15 | REQ-SYD-011 | unit | `ct_syd_15_not_systemd` |
| CT-SYD-16 | REQ-SYD-012 | unit | `ct_syd_16_capability_report` |
| CT-SYD-17 | REQ-SYD-013 | unit | `ct_syd_17_relative_elapse_converted` |
| CT-SYD-18 | REQ-SYD-013 | unit | `ct_syd_18_no_next_elapse` |
| CT-SYD-19 | REQ-SYD-013 | contract | `ct_syd_19_resume_recalculates` |
| CT-SYD-20 | REQ-SYD-013 | unit | `ct_syd_20_earliest_elapse` |
