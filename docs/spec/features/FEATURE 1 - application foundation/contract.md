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

  @CT-FND-02 @req:REQ-FND-014 @contract @linux
  Scenario: A second launch hands control to the running instance
    Given Crontray is running in the current session
    When Crontray is launched again in the same session
    Then the running instance receives an activation request
    And the second process exits with status 0 within 2 seconds
    And exactly one Crontray instance remains running

  @CT-FND-03 @req:REQ-FND-014 @contract @linux
  Scenario: Simultaneous launches leave exactly one instance
    Given no Crontray instance is running in the session
    When two Crontray processes are started at the same moment
    Then exactly one instance remains running after 2 seconds
    And the other process has exited with status 0

  @CT-FND-21 @req:REQ-FND-015 @req:REQ-FND-004 @unit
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

  @CT-FND-33 @req:REQ-FND-004 @unit
  Scenario: A log directory owned by someone else is not changed
    Given the log directory exists, is owned by another user, and is readable by everyone
    When Crontray starts
    Then the log directory's owner and permissions are unchanged
    And a "permissions could not be repaired" warning naming the log directory is recorded
    And startup continues

  @CT-FND-25 @req:REQ-FND-017 @unit
  Scenario: Diagnostic logs stay within their size bound
    Given the log directory already holds 3 full log files of 5 MiB
    When another 6 MiB of diagnostic events are written
    Then the log directory holds at most 3 log files
    And no log file exceeds 5 MiB
    And the log files total at most 15 MiB

  @CT-FND-08 @req:REQ-FND-017 @unit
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

  @CT-FND-10 @req:REQ-FND-018 @contract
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
  Scenario: A finished scenario without a bound test fails the coverage check
    Given a contract declares scenario CT-XYZ-01 without a manual tag
    And every plan task that lists CT-XYZ-01 is complete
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

  @CT-FND-19 @req:REQ-FND-014 @contract @linux
  Scenario: A launch from another graphical session does not start a second Crontray
    Given Crontray is running in one graphical session of "ana"
    When "ana" launches Crontray in a second graphical session
    Then the second process reports that Crontray is already running
    And it exits with status 0 within 2 seconds
    And the first Crontray keeps running

  @CT-FND-20 @req:REQ-FND-014 @contract
  Scenario: A crash does not block the next launch
    Given Crontray was killed without a chance to clean up
    When Crontray is launched
    Then it runs as the only instance

  @CT-FND-32 @req:REQ-FND-014 @req:REQ-FND-004 @req:REQ-FND-013 @req:REQ-FND-016 @contract
  Scenario Outline: Crontray does not run when it cannot hold its lock
    Given <object> is <problem>
    When Crontray starts
    Then the process exits with a nonzero status
    And standard error names <object> and says why it cannot be used
    And <object> is unchanged

    Examples:
      | object                 | problem                       |
      | the Crontray directory | owned by another user         |
      | the Crontray directory | a link to another directory   |
      | the lock file          | owned by another user         |
      | the lock file          | a link to another file        |
      | the lock file          | a file that cannot be opened  |

  @CT-FND-34 @req:REQ-FND-014 @contract @linux
  Scenario Outline: A lost lock file is taken again
    Given Crontray is running
    When its lock file is <change>
    Then Crontray holds the lock file at the usual place again within 2 seconds
    And a warning naming the lock file is recorded
    And a second launch reports that Crontray is already running

    Examples:
      | change                        |
      | deleted                       |
      | replaced by another empty file |

  @CT-FND-37 @req:REQ-FND-014 @contract @linux
  Scenario Outline: The lock is kept safe without file notifications
    Given Crontray is running and the system gives it no file notifications
    When <event>
    Then <result>

    Examples:
      | event                                     | result                                                |
      | its lock file is deleted                  | Crontray holds the lock file again within 2 seconds   |
      | the Crontray directory is moved elsewhere | the process ends with a nonzero status within 5 seconds |

  @CT-FND-35 @req:REQ-FND-014 @contract @linux
  Scenario Outline: Crontray closes when it cannot take its lock again
    Given Crontray is running with history waiting to be saved
    When <event>
    Then the process ends with a nonzero status within 5 seconds
    And standard error says why Crontray closed
    And the waiting history is <history>

    Examples:
      | event                                                             | history                                     |
      | the Crontray directory is deleted                                 | given its attempt to be saved               |
      | the Crontray directory is moved elsewhere                         | given its attempt to be saved               |
      | the lock file is replaced by one that another Crontray has locked | not written, and reported as not saved      |

  @CT-FND-28 @req:REQ-FND-013 @unit
  Scenario: A file in place of the Crontray directory stops startup
    Given "/home/ana/.crontray" is a regular file
    When Crontray starts
    Then the process exits with a nonzero status
    And standard error names "/home/ana/.crontray"
    And that file is unchanged

  @CT-FND-22 @req:REQ-FND-016 @unit
  Scenario: An existing file with broad permissions is made private before use
    Given the diagnostic log is owned by the current user and readable by everyone
    When Crontray starts
    Then the diagnostic log is readable and writable only by the current user
    And a "permissions were too broad" warning naming the diagnostic log is recorded

  @CT-FND-23 @req:REQ-FND-016 @unit
  Scenario Outline: A file that is not safely Crontray's own is not used
    Given the diagnostic log is <object>
    When Crontray starts
    Then the content and permissions of that file are unchanged
    And a warning naming the diagnostic log is recorded
    And startup continues

    Examples:
      | object                                |
      | a link to another file of the user    |
      | a file owned by another user          |

  @CT-FND-24 @req:REQ-FND-016 @unit
  Scenario: A linked settings file is followed when the user owns its target
    Given the settings file is a link to "/home/ana/dotfiles/crontray.toml", owned by the current user, with log level "debug"
    When Crontray starts
    Then the effective log level is "debug"
    And the settings file is still that link

  @CT-FND-36 @req:REQ-FND-015 @req:REQ-FND-016 @unit
  Scenario: Saving a linked settings file writes where the link leads
    Given the settings file is a link to "/home/ana/dotfiles/crontray.toml", owned by the current user and readable by everyone
    When settings with log level "debug" are saved
    Then "/home/ana/dotfiles/crontray.toml" contains log_level "debug" and is still readable by everyone
    And the settings file is still that link
    And no other file remains in "/home/ana/dotfiles"

  @CT-FND-26 @req:REQ-FND-018 @contract
  Scenario Outline: Waiting history is saved at exit
    Given a finished execution of "backup" is waiting to be saved and the disk is writable
    When <request>
    Then the execution is in the history log
    And the process ends with status 0

    Examples:
      | request                        |
      | the user chooses Exit          |
      | a termination signal arrives   |

  @CT-FND-27 @req:REQ-FND-018 @contract
  Scenario: Unsaved history is reported at exit
    Given a finished execution of "backup" cannot be saved because the disk is full
    When the user chooses Exit
    Then the process ends within 3 seconds with a nonzero status
    And standard error says that history was not saved

  @CT-FND-29 @req:REQ-FND-011 @unit
  Scenario: A scenario of an unfinished task does not fail the coverage check
    Given a contract declares scenario CT-XYZ-02 without a manual tag
    And a plan task that lists CT-XYZ-02 has an open checklist item
    And no test name starts with ct_xyz_02
    When the contract coverage check runs
    Then the check passes

  @CT-FND-30 @req:REQ-FND-011 @unit
  Scenario: A scenario that no task lists fails the coverage check
    Given a contract declares scenario CT-XYZ-03 without a manual tag
    And no plan task lists CT-XYZ-03
    When the contract coverage check runs
    Then the check fails and names CT-XYZ-03

  @CT-FND-31 @req:REQ-FND-011 @unit
  Scenario: A test for an unknown scenario fails the coverage check
    Given a test name starts with ct_xyz_99
    And no contract declares scenario CT-XYZ-99
    When the contract coverage check runs
    Then the check fails and names CT-XYZ-99
```

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| CT-FND-04 | Creation of three separate directories | CT-FND-21 |
| CT-FND-06 | Startup continues with a Crontray directory of another user | CT-FND-32, CT-FND-33 |
| CT-FND-07 | Diagnostic logs of 5 files | CT-FND-25 |

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-FND-01 | REQ-FND-001 | unit | `ct_fnd_01_library_and_binary_build` |
| CT-FND-02 | REQ-FND-014 | contract | `ct_fnd_02_second_launch_hands_off` |
| CT-FND-03 | REQ-FND-014 | contract | `ct_fnd_03_simultaneous_launches_single_survivor` |
| CT-FND-05 | REQ-FND-004 | unit | `ct_fnd_05_broad_owned_dir_tightened` |
| CT-FND-08 | REQ-FND-017 | unit | `ct_fnd_08_log_level_precedence` |
| CT-FND-09 | REQ-FND-006 | unit | `ct_fnd_09_logging_hygiene_detects_interpolation` |
| CT-FND-10 | REQ-FND-018 | contract | `ct_fnd_10_exit_within_three_seconds` |
| CT-FND-11 | REQ-FND-008 | unit | `ct_fnd_11_missing_settings_defaults` |
| CT-FND-12 | REQ-FND-008 | unit | `ct_fnd_12_invalid_settings_untouched` |
| CT-FND-13 | REQ-FND-008 | unit | `ct_fnd_13_save_preserves_unknown_keys` |
| CT-FND-14 | REQ-FND-009 | unit | `ct_fnd_14_fixed_clock_and_sequential_ids` |
| CT-FND-15 | REQ-FND-010 | unit | `ct_fnd_15_architecture_violation_detected` |
| CT-FND-16 | REQ-FND-011 | unit | `ct_fnd_16_unbound_scenario_detected` |
| CT-FND-17 | REQ-FND-012 | manual | manual: GitHub Actions |
| CT-FND-18 | REQ-FND-013 | contract | `ct_fnd_18_no_data_location_fails_cleanly` |
| CT-FND-19 | REQ-FND-014 | contract | `ct_fnd_19_other_session_reports_and_closes` |
| CT-FND-20 | REQ-FND-014 | contract | `ct_fnd_20_crash_does_not_block_launch` |
| CT-FND-21 | REQ-FND-015, REQ-FND-004 | unit | `ct_fnd_21_missing_dirs_created_private` |
| CT-FND-22 | REQ-FND-016 | unit | `ct_fnd_22_broad_file_tightened` |
| CT-FND-23 | REQ-FND-016 | unit | `ct_fnd_23_unsafe_file_not_used` |
| CT-FND-24 | REQ-FND-016 | unit | `ct_fnd_24_linked_settings_followed` |
| CT-FND-25 | REQ-FND-017 | unit | `ct_fnd_25_log_rotation_bounded` |
| CT-FND-26 | REQ-FND-018 | contract | `ct_fnd_26_waiting_history_saved_at_exit` |
| CT-FND-27 | REQ-FND-018 | contract | `ct_fnd_27_unsaved_history_reported` |
| CT-FND-28 | REQ-FND-013 | unit | `ct_fnd_28_file_in_place_of_directory` |
| CT-FND-29 | REQ-FND-011 | unit | `ct_fnd_29_unfinished_task_not_due` |
| CT-FND-30 | REQ-FND-011 | unit | `ct_fnd_30_scenario_without_task_detected` |
| CT-FND-31 | REQ-FND-011 | unit | `ct_fnd_31_unknown_scenario_detected` |
| CT-FND-32 | REQ-FND-014, REQ-FND-004, REQ-FND-013, REQ-FND-016 | contract | `ct_fnd_32_no_start_without_lock` |
| CT-FND-33 | REQ-FND-004 | unit | `ct_fnd_33_foreign_log_dir_untouched` |
| CT-FND-34 | REQ-FND-014 | contract | `ct_fnd_34_lost_lock_file_taken_again` |
| CT-FND-35 | REQ-FND-014 | contract | `ct_fnd_35_closes_without_lock` |
| CT-FND-36 | REQ-FND-015, REQ-FND-016 | unit | `ct_fnd_36_save_through_link` |
| CT-FND-37 | REQ-FND-014 | contract | `ct_fnd_37_lock_kept_without_notifications` |
