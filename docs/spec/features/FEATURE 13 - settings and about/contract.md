# SECTION 3: CONTRACT - Settings and about

This contract proves the settings model, validation, live application and saving, retention confirmation, pause/resume, start at login on Linux, reset, and About information.

```gherkin
Feature: Settings and about

  @CT-SET-01 @req:REQ-SET-001 @unit
  Scenario: Defaults are as specified
    Given no settings file exists
    When settings are loaded
    Then retention is 90 days, maximum executions 20 000, all notification types on, own-crontab interval 60 seconds, monitoring not paused, and start at login off

  @CT-SET-02 @req:REQ-SET-002 @unit
  Scenario Outline: Out-of-range values are rejected
    Given retention is 90 days and the own-crontab interval is 60 seconds
    When the user sets <setting> to <value>
    Then the change is rejected with a message naming the range <range>
    And the previous value stays in effect

    Examples:
      | setting               | value | range       |
      | retention days        | 0     | 1–3 650     |
      | own-crontab interval  | 5     | 30–600      |

  @CT-SET-03 @req:REQ-SET-003 @contract
  Scenario: A valid change applies immediately and is saved
    Given the own-crontab interval is 60 seconds
    When the user sets it to 120 seconds
    Then the next own-crontab check happens 120 seconds after the previous one
    And the settings file contains the interval 120

  @CT-SET-04 @req:REQ-SET-003 @contract
  Scenario: A failed save keeps the change for the session and says so
    Given the settings file cannot be written
    When the user disables missed-run notifications
    Then missed-run notifications are disabled for this session
    And the page says the settings could not be saved

  @CT-SET-05 @req:REQ-SET-004 @contract
  Scenario: Lowering retention states the impact before removing
    Given 3 400 stored executions are older than 30 days and retention is 90 days
    When the user sets retention to 30 days
    Then a confirmation says 3 400 executions will be removed
    And nothing is removed until the user confirms

  @CT-SET-06 @req:REQ-SET-005 @contract
  Scenario: Pausing from the tray
    Given monitoring is active
    When the user chooses "Pause monitoring" in the tray menu
    Then the tray is gray
    And the menu entry now reads "Resume monitoring"
    And the settings page shows monitoring as paused

  @CT-SET-07 @req:REQ-SET-005 @contract
  Scenario: Paused state survives a restart
    Given monitoring was paused when Crontray exited
    When Crontray starts
    Then the tray is gray immediately
    And no scheduler integration is started

  @CT-SET-08 @req:REQ-SET-006 @contract @linux
  Scenario: Enabling start at login creates the user's autostart entry
    Given no Crontray autostart entry exists
    When the user enables start at login
    Then the user's autostart directory contains a Crontray entry that starts Crontray in the background from its absolute path
    And no system-wide autostart file was changed

  @CT-SET-09 @req:REQ-SET-006 @contract @linux
  Scenario: A foreign autostart entry with the same name is left alone
    Given the user's autostart directory has an entry with Crontray's name that starts a different program
    When the user enables start at login
    Then the existing entry is unchanged
    And the page explains that an autostart entry with this name already exists

  @CT-SET-10 @req:REQ-SET-007 @unit
  Scenario: Reset restores defaults and keeps unknown keys
    Given retention is 10 days and the settings file has the unknown key "future_option = 7"
    When the user confirms reset to defaults
    Then retention is 90 days
    And the settings file still contains "future_option = 7"

  @CT-SET-11 @req:REQ-SET-008 @unit
  Scenario: About shows where data is kept
    Given the state directory is "/home/ana/.local/state/crontray"
    When the About page is prepared
    Then it shows the history log path "/home/ana/.local/state/crontray/history.log" and the settings and diagnostic log paths
    And it links to the documentation
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-SET-01 | REQ-SET-001 | unit | `ct_set_01_defaults` |
| CT-SET-02 | REQ-SET-002 | unit | `ct_set_02_out_of_range_rejected` |
| CT-SET-03 | REQ-SET-003 | contract | `ct_set_03_apply_and_save` |
| CT-SET-04 | REQ-SET-003 | contract | `ct_set_04_failed_save_reported` |
| CT-SET-05 | REQ-SET-004 | contract | `ct_set_05_retention_preview` |
| CT-SET-06 | REQ-SET-005 | contract | `ct_set_06_pause_from_tray` |
| CT-SET-07 | REQ-SET-005 | contract | `ct_set_07_pause_persists` |
| CT-SET-08 | REQ-SET-006 | contract | `ct_set_08_autostart_created` |
| CT-SET-09 | REQ-SET-006 | contract | `ct_set_09_foreign_autostart_untouched` |
| CT-SET-10 | REQ-SET-007 | unit | `ct_set_10_reset_keeps_unknown` |
| CT-SET-11 | REQ-SET-008 | unit | `ct_set_11_about_paths` |
