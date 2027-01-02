# SECTION 3: CONTRACT - Windows Task Scheduler support

This contract proves Windows task discovery, result interpretation, event-based and fallback execution evidence, disclosure when history is disabled, and Windows desktop integration.

```gherkin
Feature: Windows Task Scheduler support

  Background:
    Given the current user is a standard user without administrator rights

  @CT-WIN-01 @req:REQ-WIN-001 @contract @windows
  Scenario: Tasks from all folders, including hidden ones, are listed
    Given task "\Vendor\Updater" (hidden, runs as SYSTEM) and task "\Backup" (runs as the current user) exist
    When Windows tasks are discovered
    Then both tasks are listed
    And "\Vendor\Updater" shows account "SYSTEM"

  @CT-WIN-02 @req:REQ-WIN-001 @contract @windows
  Scenario: Tasks the user may not see are disclosed
    Given Windows leaves the protected task "\Microsoft\Windows\Hidden\Scan" out of its lists without an error
    And the folder "\Vendor\Locked" reports that access is denied
    When Windows tasks are discovered
    Then the result says that tasks protected by the system may be missing, with reason "permission required"
    And "\Vendor\Locked" is reported unreadable with reason "permission required"
    And tasks from other folders are still listed

  @CT-WIN-03 @req:REQ-WIN-002 @unit
  Scenario: Task details are mapped
    Given task "\Backup" has a daily trigger at 02:30, an executable action "C:\Tools\backup.exe --key K1", last run 2026-03-01T02:30Z, next run 2026-03-02T02:30Z, and 0 missed runs
    When the task is mapped
    Then its schedule reads "Daily at 02:30"
    And its command is hidden by default
    And its last run, next run, and missed-run count are as reported

  @CT-WIN-04 @req:REQ-WIN-003 @unit
  Scenario Outline: Last results are interpreted, not assumed to be failures
    Given a task whose last result is <code>
    When the last result is interpreted
    Then it is <meaning>

    Examples:
      | code       | meaning                                       |
      | 0x0        | confirmed success of the last run             |
      | 0x41303    | never run                                     |
      | 0x41301    | currently running                             |
      | 0x41306    | stopped by a user                             |
      | 0x8004131F | skipped because an instance was already running |
      | 0x1        | failed with code 0x00000001                   |

  @CT-WIN-05 @req:REQ-WIN-004 @contract @windows
  Scenario: Runs are observed from the event channel
    Given the operational event channel is enabled and readable
    And the channel reported "\Backup" instance "{A1}" started at 02:30:00Z and its action completed with result 0x0
    When the channel reports "\Backup" instance "{A1}" completed at 02:31:10Z
    Then one execution of "\Backup" exists with start 02:30:00Z, end 02:31:10Z, and result confirmed success

  @CT-WIN-06 @req:REQ-WIN-004 @contract @windows
  Scenario: Event history from before the start is backfilled
    Given the channel holds two completed runs of "\Backup" from before Crontray started
    When Crontray starts
    Then both runs are known as backfill
    And no notification is shown for them

  @CT-WIN-07 @req:REQ-WIN-005 @contract @windows
  Scenario: Disabled task history is disclosed and the fallback is declared
    Given the operational event channel is disabled
    When Crontray starts
    Then the dashboard says task history is disabled, that only the last run and result are visible, and that an administrator can turn it on from the tray menu
    And the capability report declares runs as polled every 30 seconds

  @CT-WIN-08 @req:REQ-WIN-006 @contract @windows
  Scenario: In fallback mode a new last run becomes one execution with no invented end
    Given the operational event channel is disabled
    And "\Backup" last ran at 2026-03-01T02:30Z
    When a check finds its last run is 2026-03-02T02:30Z with last result 0x1
    Then one new execution exists with start 2026-03-02T02:30Z and result failed with code 0x00000001
    And its end is unavailable with reason "not provided"

  @CT-WIN-09 @req:REQ-WIN-007 @contract @windows
  Scenario: Missed runs reported by Task Scheduler are recorded
    Given "\Backup" reported 0 missed runs
    When Task Scheduler reports 2 missed runs for "\Backup"
    Then 2 missed executions of "\Backup" exist

  @CT-WIN-10 @req:REQ-WIN-008 @manual @windows
  Scenario: The notification area icon behaves like the Linux tray
    Given Crontray runs on Windows 11
    When a task fails
    Then the notification area icon shows the red cross status
    And clicking it opens the menu with the same entries as on Linux

  @CT-WIN-11 @req:REQ-WIN-009 @manual @windows
  Scenario: Toast notifications open the task
    Given failure notifications are enabled
    When "\Backup" fails live
    Then a toast names "\Backup" and the failure
    And activating the toast opens the detail of "\Backup"

  @CT-WIN-12 @req:REQ-WIN-010 @contract @windows
  Scenario: Crontray runs unelevated with private storage
    When Crontray starts as a standard user
    Then no elevation prompt appears
    And the folder "%USERPROFILE%\.crontray" and its "logs" folder grant access only to the current user and the system

  @CT-WIN-13 @req:REQ-WIN-011 @contract @windows
  Scenario: Start at login uses the user's own run registration
    When the user enables start at login
    Then a run entry for Crontray exists for the current user only
    And no machine-wide startup setting was changed
    And turning it off removes that entry
    And an entry of that name that starts another program is left as it is

  @CT-WIN-14 @req:REQ-WIN-012 @unit
  Scenario: Definition XML and credentials are not kept
    Given a task definition whose XML contains a password-bearing argument "ZZSECRET42"
    When the task is mapped and recorded
    Then no stored data contains the definition XML
    And no displayable or stored data contains "ZZSECRET42" unless the user reveals the command

  @CT-WIN-15 @req:REQ-WIN-013 @unit
  Scenario: Placeholder dates are not shown as dates
    Given task "\New" reports its last run as 1999-11-30, its last result as 0x41303, and its next run as 1899-12-30
    When the task is mapped
    Then its last run is unavailable with reason "not provided"
    And its next run is unavailable with reason "not provided"

  @CT-WIN-16 @req:REQ-WIN-014 @contract @windows
  Scenario: A failure from before Crontray started is visible
    Given "\Backup" last ran at 2026-03-01T02:30Z with last result 0x1
    When Windows tasks are discovered for the first time
    Then one backfilled execution of "\Backup" exists with start 2026-03-01T02:30Z and result failed with code 0x00000001
    And the status of "\Backup" is failed

  @CT-WIN-17 @req:REQ-WIN-015 @contract @windows
  Scenario: A second launch brings the running one forward
    Given Crontray is running
    When Crontray is launched again
    Then the second launch exits with status 0 within 2 seconds
    And the running Crontray is asked to come forward
    And only one Crontray is running

  @CT-WIN-18 @req:REQ-WIN-015 @contract @windows
  Scenario: Exit ends the process promptly
    Given Crontray is running
    When the user chooses Exit
    Then the process ends with status 0 within 3 seconds

  @CT-WIN-19 @req:REQ-WIN-016 @unit
  Scenario Outline: The menu offers task history only while it is off
    Given task history is <state>
    When the tray menu is opened
    Then an entry to turn on task history is <offered>

    Examples:
      | state | offered     |
      | off   | there       |
      | on    | not there   |

  @CT-WIN-20 @req:REQ-WIN-016 @contract @windows
  Scenario: Task history that was turned on is used without a restart
    Given Crontray checks runs every 30 seconds because task history is off
    When the user turns task history on from the tray menu
    Then the capability report declares runs as observed when they happen
    And the menu no longer offers it

  @CT-WIN-21 @req:REQ-WIN-016 @contract
  Scenario Outline: Not turning it on
    When the user chooses to turn on task history and <event>
    Then <outcome>
    And monitoring goes on as before

    Examples:
      | event                                | outcome                                            |
      | declines the prompt of Windows       | nothing is shown                                   |
      | the tool of Windows reports an error | a notification says that it could not be turned on |

  @CT-WIN-22 @req:REQ-WIN-017 @contract
  Scenario Outline: Started as administrator
    Given task history is <state>
    When Crontray starts <rights>
    Then task history is turned on before the first look: <turned on>

    Examples:
      | state | rights                       | turned on |
      | off   | with administrator rights    | yes       |
      | off   | without administrator rights | no        |
      | on    | with administrator rights    | no        |

  @CT-WIN-23 @req:REQ-WIN-018 @manual @windows
  Scenario Outline: The setup program offers both ways to install
    Given a user who starts the setup program
    When the user installs <for whom>
    Then <rights>
    And the option to turn on task history is <preselected>
    And removing Crontray keeps the user's settings

    Examples:
      | for whom              | rights                                       | preselected  |
      | for the current user  | no administrator prompt appears              | not selected |
      | for all users         | Windows asks for an administrator beforehand | selected     |

  @CT-WIN-24 @req:REQ-WIN-019 @unit
  Scenario Outline: The end of a run is told from its events
    Given the channel reported the start of a run of "\Backup"
    When the channel reports that <event>
    Then the result of the run is <result>

    Examples:
      | event                                             | result                                |
      | its action ended with exit code 3                 | failed with code 0x00000003           |
      | its program could not be found                    | could not start: a file was not found |
      | a user stopped it                                 | stopped                               |
      | it was ended because it exceeded its time limit   | timed out                             |
      | it completed, and no event tells its result       | result unknown                        |
      | nothing more, and the task is not running any more | result unknown                       |

  @CT-WIN-25 @req:REQ-WIN-019 @unit
  Scenario: A launch while the task is still running is skipped
    Given "\Backup" is running
    When the channel reports that another launch was ignored because of that
    Then a skipped execution of "\Backup" exists
    And "\Backup" is still running
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-WIN-01 | REQ-WIN-001 | contract | `ct_win_01_all_folders_hidden_tasks` |
| CT-WIN-02 | REQ-WIN-001 | contract | `ct_win_02_protected_tasks_disclosed` |
| CT-WIN-03 | REQ-WIN-002 | unit | `ct_win_03_task_mapping` |
| CT-WIN-04 | REQ-WIN-003 | unit | `ct_win_04_result_codes` |
| CT-WIN-05 | REQ-WIN-004 | contract | `ct_win_05_event_runs` |
| CT-WIN-06 | REQ-WIN-004 | contract | `ct_win_06_history_backfilled` |
| CT-WIN-07 | REQ-WIN-005 | contract | `ct_win_07_history_disabled_disclosed` |
| CT-WIN-08 | REQ-WIN-006 | contract | `ct_win_08_fallback_execution` |
| CT-WIN-09 | REQ-WIN-007 | contract | `ct_win_09_missed_runs` |
| CT-WIN-10 | REQ-WIN-008 | manual | manual: Windows 10 22H2, Windows 11 24H2 |
| CT-WIN-11 | REQ-WIN-009 | manual | manual: Windows 10 22H2, Windows 11 24H2 |
| CT-WIN-12 | REQ-WIN-010 | contract | `ct_win_12_unelevated_private_storage` |
| CT-WIN-13 | REQ-WIN-011 | contract | `ct_win_13_user_autostart` |
| CT-WIN-14 | REQ-WIN-012 | unit | `ct_win_14_no_xml_or_secrets` |
| CT-WIN-15 | REQ-WIN-013 | unit | `ct_win_15_placeholder_dates` |
| CT-WIN-16 | REQ-WIN-014 | contract | `ct_win_16_last_run_backfilled` |
| CT-WIN-17 | REQ-WIN-015 | contract | `ct_win_17_second_launch_activates` |
| CT-WIN-18 | REQ-WIN-015 | contract | `ct_win_18_exit_within_budget` |
| CT-WIN-19 | REQ-WIN-016 | unit | `ct_win_19_history_offered_while_off` |
| CT-WIN-20 | REQ-WIN-016 | contract | `ct_win_20_history_used_without_restart` |
| CT-WIN-21 | REQ-WIN-016 | contract | `ct_win_21_history_not_turned_on` |
| CT-WIN-22 | REQ-WIN-017 | contract | `ct_win_22_started_as_administrator` |
| CT-WIN-23 | REQ-WIN-018 | manual | manual: Windows 11 |
| CT-WIN-24 | REQ-WIN-019 | unit | `ct_win_24_endings` |
| CT-WIN-25 | REQ-WIN-019 | unit | `ct_win_25_ignored_launch_skipped` |
