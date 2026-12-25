# SECTION 3: CONTRACT - Application foundation

This contract proves process lifecycle, private storage locations, settings file semantics, logging hygiene, deterministic providers, and the project's automated guards. It does not cover any scheduler, tray, or window behavior.

```gherkin
Feature: Application foundation

  @CT-FND-01 @req:REQ-FND-001 @unit
  Scenario: The project builds a library and an executable
    Given the project source tree
    When the project is built
    Then a library exposing the application entry point is produced
    And an executable named crontray is produced

  @CT-FND-02 @req:REQ-FND-002 @contract @linux
  Scenario: A second launch hands control to the running instance
    Given Crontray is running in the current session
    When Crontray is launched again in the same session
    Then the running instance receives an activation request
    And the second process exits with status 0 within 2 seconds
    And exactly one Crontray instance remains running

  @CT-FND-03 @req:REQ-FND-002 @contract @linux
  Scenario: Simultaneous launches leave exactly one instance
    Given no Crontray instance is running in the session
    When two Crontray processes are started at the same moment
    Then exactly one instance remains running after 2 seconds
    And the other process has exited with status 0

  @CT-FND-04 @req:REQ-FND-003 @req:REQ-FND-004 @unit
  Scenario: Missing directories are created private to the user
    Given the home directory is "/home/ana" and "/home/ana/.crontray" does not exist
    When Crontray starts
    Then "/home/ana/.crontray" and "/home/ana/.crontray/logs" exist
    And each is accessible only by the current user
    And no directory under "/home/ana/.config", "/home/ana/.local/share", or "/home/ana/.local/state" was created
    And no permission warning is recorded

  @CT-FND-05 @req:REQ-FND-004 @unit
  Scenario: Over-broad permissions on owned directories are tightened
    Given the Crontray directory exists, is owned by the current user, and is readable by everyone
    When Crontray starts
    Then the Crontray directory is accessible only by the current user
    And a "permissions were too broad" warning naming the Crontray directory is recorded

  @CT-FND-06 @req:REQ-FND-004 @unit
  Scenario: Directories owned by someone else are not changed
    Given the Crontray directory exists, is owned by another user, and is readable by everyone
    When Crontray starts
    Then the Crontray directory's owner and permissions are unchanged
    And a "permissions could not be repaired" warning naming the Crontray directory is recorded
    And startup continues

  @CT-FND-07 @req:REQ-FND-005 @unit
  Scenario: Diagnostic logs stay within their size bound
    Given the log directory already holds 3 full log files of 5 MiB
    When another 6 MiB of diagnostic events are written
    Then the log directory holds at most 3 log files
    And no log file exceeds 5 MiB
    And the log files total at most 15 MiB

  @CT-FND-08 @req:REQ-FND-005 @unit
  Scenario Outline: The log level follows the documented precedence
    Given the settings file sets the log level to "<file>"
    And the log level environment override is "<env>"
    When Crontray starts
    Then the effective log level is "<effective>"
    And an invalid-override warning is recorded: <warning>

    Examples:
      | file  | env     | effective | warning |
      | info  |         | info      | no      |
      | info  | debug   | debug     | no      |
      | warn  | verbose | warn      | yes     |

  @CT-FND-09 @req:REQ-FND-006 @unit
  Scenario: Logging call sites never include sensitive values
    Given a source file with a log call that interpolates a command line into its message
    When the logging hygiene check runs
    Then the check fails and names the file and line
    And a source file whose log calls use fixed messages and allowed fields passes the check

  @CT-FND-10 @req:REQ-FND-007 @contract
  Scenario: Exit stops everything promptly
    Given Crontray is running with background work in progress
    When the user chooses Exit
    Then all background work has stopped within 3 seconds
    And the process ends with status 0

  @CT-FND-11 @req:REQ-FND-008 @unit
  Scenario: A missing settings file yields defaults silently
    Given no settings file exists
    When settings are loaded
    Then the default settings are in effect
    And no settings warning is recorded
    And no settings file is created until settings are saved

  @CT-FND-12 @req:REQ-FND-008 @unit
  Scenario: An invalid settings file is kept intact
    Given the settings file contains "log_level = [unclosed"
    When settings are loaded
    Then the default settings are in effect
    And a "settings invalid" warning is recorded
    And the settings file content is byte-for-byte unchanged

  @CT-FND-13 @req:REQ-FND-008 @unit
  Scenario: Saving settings preserves unknown keys
    Given the settings file contains a key "future_option = 7" that this version does not know
    And the in-memory settings have log level "debug"
    When settings are saved
    Then the settings file contains log_level "debug"
    And the settings file still contains "future_option = 7"
    And the file is readable and writable only by the current user

  @CT-FND-14 @req:REQ-FND-009 @unit
  Scenario: Time and identifiers are deterministic under test providers
    Given a fixed clock set to 2026-03-01T10:00:00Z and a sequential identifier provider
    When two identifiers and the current time are requested
    Then the current time is 2026-03-01T10:00:00Z
    And the identifiers are the first two of the sequence, in order

  @CT-FND-15 @req:REQ-FND-010 @unit
  Scenario: A forbidden module dependency fails the architecture check
    Given a domain module that refers to the storage module
    When the architecture check runs
    Then the check fails and names the forbidden dependency

  @CT-FND-16 @req:REQ-FND-011 @unit
  Scenario: A contract scenario without a bound test fails the coverage check
    Given a contract declares scenario CT-XYZ-01 without a manual tag
    And no test name starts with ct_xyz_01
    When the contract coverage check runs
    Then the check fails and names CT-XYZ-01

  @CT-FND-17 @req:REQ-FND-012 @manual
  Scenario: Continuous integration rejects a lint warning
    Given a pull request introduces code with a lint warning
    When continuous integration runs
    Then the lint job fails
    And formatting, test, and dependency policy jobs also run

  @CT-FND-18 @req:REQ-FND-013 @contract
  Scenario: No usable data location stops startup clearly
    Given no home directory and no platform data location can be resolved
    When Crontray starts
    Then the process exits with a non-zero status
    And standard error explains that no data location is available
    And no directory or file has been created
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-FND-01 | REQ-FND-001 | unit | `ct_fnd_01_library_and_binary_build` |
| CT-FND-02 | REQ-FND-002 | contract | `ct_fnd_02_second_launch_hands_off` |
| CT-FND-03 | REQ-FND-002 | contract | `ct_fnd_03_simultaneous_launches_single_survivor` |
| CT-FND-04 | REQ-FND-003, REQ-FND-004 | unit | `ct_fnd_04_missing_dirs_created_private` |
| CT-FND-05 | REQ-FND-004 | unit | `ct_fnd_05_broad_owned_dir_tightened` |
| CT-FND-06 | REQ-FND-004 | unit | `ct_fnd_06_foreign_dir_untouched` |
| CT-FND-07 | REQ-FND-005 | unit | `ct_fnd_07_log_rotation_bounded` |
| CT-FND-08 | REQ-FND-005 | unit | `ct_fnd_08_log_level_precedence` |
| CT-FND-09 | REQ-FND-006 | unit | `ct_fnd_09_logging_hygiene_detects_interpolation` |
| CT-FND-10 | REQ-FND-007 | contract | `ct_fnd_10_exit_within_three_seconds` |
| CT-FND-11 | REQ-FND-008 | unit | `ct_fnd_11_missing_settings_defaults` |
| CT-FND-12 | REQ-FND-008 | unit | `ct_fnd_12_invalid_settings_untouched` |
| CT-FND-13 | REQ-FND-008 | unit | `ct_fnd_13_save_preserves_unknown_keys` |
| CT-FND-14 | REQ-FND-009 | unit | `ct_fnd_14_fixed_clock_and_sequential_ids` |
| CT-FND-15 | REQ-FND-010 | unit | `ct_fnd_15_architecture_violation_detected` |
| CT-FND-16 | REQ-FND-011 | unit | `ct_fnd_16_unbound_scenario_detected` |
| CT-FND-17 | REQ-FND-012 | manual | manual: GitHub Actions |
| CT-FND-18 | REQ-FND-013 | contract | `ct_fnd_18_no_data_location_fails_cleanly` |
