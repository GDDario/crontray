# SECTION 3: CONTRACT - Permissions and read-only safety

This contract proves that Crontray cannot run scheduled commands, cannot elevate beyond the one action of ADR 0008, cannot modify schedulers, explains restrictions, and copes with permission changes at runtime.

```gherkin
Feature: Permissions and read-only safety

  @CT-PRM-01 @req:REQ-PRM-001 @unit
  Scenario: Process creation outside the command runner is rejected
    Given a source file outside the command runner that starts a process
    When the process-creation guard runs
    Then the guard fails and names the file and line
    And the real source tree passes the guard

  @CT-PRM-02 @req:REQ-PRM-002 @unit
  Scenario Outline: The command runner enforces its limits
    Given an allow-listed helper that <behavior>
    When the command runner runs it
    Then <outcome>

    Examples:
      | behavior                                    | outcome                                             |
      | never exits                                 | it is stopped after 5 seconds and reported timed out |
      | prints 3 MiB                                | output is cut at 1 MiB and reported truncated       |
      | prints its environment                      | only the fixed locale variable is present            |

  @CT-PRM-03 @req:REQ-PRM-002 @unit
  Scenario: A helper resolved outside its system directory is refused
    Given the crontab helper path is a symbolic link to a file in the user's home directory
    When the command runner is asked to list the own crontab
    Then nothing is started
    And the own crontab capability is unavailable with reason "helper not trusted"

  @CT-PRM-04 @req:REQ-PRM-003 @unit
  Scenario: Elevation mechanisms are absent from the code
    Given a source file outside the administrative module that invokes a privilege elevation tool
    When the elevation guard runs
    Then the guard fails and names the file and line
    And the real source tree passes the guard

  @CT-PRM-05 @req:REQ-PRM-004 @unit
  Scenario: Scheduler files are never opened for writing
    Given an adapter source file that opens a crontab for writing
    When the read-only guard runs
    Then the guard fails and names the file and line
    And the real source tree passes the guard

  @CT-PRM-06 @req:REQ-PRM-004 @unit
  Scenario: Only read-only service manager methods can be called
    Given the service manager client
    When an adapter attempts to call the method that starts a unit
    Then the call is refused before reaching the bus
    And the refusal is reported as a programming error

  @CT-PRM-07 @req:REQ-PRM-005 @contract
  Scenario: The permissions page explains what is hidden and how to reveal it
    Given on a Debian system the journal is not readable and other users' crontabs are not readable
    When the permissions page is shown
    Then cron lists "execution results" as hidden because journal access is required
    And the action says to add the user to the "systemd-journal" group, that a new login is required, and that Crontray will not do this
    And cron lists "other users' crontabs" as hidden with the action "requires administrator access; not available in this version"

  @CT-PRM-08 @req:REQ-PRM-006 @unit
  Scenario: Missing values caused by permissions link to the explanation
    Given the schedule of an observed-only cron task is unavailable for permission reasons
    When the task detail is shown
    Then the schedule reads "Permission required"
    And it links to the cron entry of the permissions page

  @CT-PRM-09 @req:REQ-PRM-007 @contract
  Scenario: Running as root is warned about and stays read-only
    Given Crontray is started by the root account
    When the main window is shown
    Then a persistent warning says elevated rights are not needed
    And no scheduler file was opened for writing

  @CT-PRM-10 @req:REQ-PRM-008 @contract @linux
  Scenario: Gained access is used without restart
    Given cron execution results are hidden because the journal was not readable
    And the journal has become readable
    When the user chooses Refresh
    Then cron execution evidence becomes available
    And the permissions page no longer lists it as hidden

  @CT-PRM-11 @req:REQ-PRM-008 @contract
  Scenario: Lost access degrades only the affected capability
    Given "/etc/cron.d/backup" was readable and its task is listed
    And "/etc/cron.d/backup" has become unreadable
    When the cron provider re-reads its definitions
    Then the task "backup" is still listed with details marked "Permission required"
    And it is not reported as removed
    And systemd timers continue to be monitored

  @CT-PRM-12 @req:REQ-PRM-009 @contract
  Scenario: Repeated access errors are logged once
    Given the own crontab helper fails with permission denied on every check
    When 10 checks happen
    Then the diagnostic log has exactly one entry for that failure
    And Crontray is still running

  @CT-PRM-13 @req:REQ-PRM-010 @unit
  Scenario: The dashboard banner leads to the permissions page
    Given cron execution evidence is unavailable because the journal is not readable
    When the dashboard is shown
    Then its limitations banner links to the permissions page

  @CT-PRM-14 @req:REQ-PRM-011 @contract
  Scenario Outline: Problems with Crontray's own operation are shown
    Given Crontray is running with its main window open
    And <problem>
    When the window is updated
    Then a notice names <subject>
    And the notice stays while the problem lasts
    And the diagnostic log and the notice contain no text of the internal error

    Examples:
      | problem                                             | subject             |
      | the lock file was deleted and taken again           | the lock file       |
      | the diagnostic log can no longer be written         | the diagnostic log  |
      | the background task that reads cron ended by a panic | cron monitoring    |
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-PRM-01 | REQ-PRM-001 | unit | `ct_prm_01_no_process_spawn_guard` |
| CT-PRM-02 | REQ-PRM-002 | unit | `ct_prm_02_runner_limits` |
| CT-PRM-03 | REQ-PRM-002 | unit | `ct_prm_03_untrusted_helper_refused` |
| CT-PRM-04 | REQ-PRM-003 | unit | `ct_prm_04_no_elevation_guard` |
| CT-PRM-05 | REQ-PRM-004 | unit | `ct_prm_05_read_only_guard` |
| CT-PRM-06 | REQ-PRM-004 | unit | `ct_prm_06_method_allow_list` |
| CT-PRM-07 | REQ-PRM-005 | contract | `ct_prm_07_permissions_page` |
| CT-PRM-08 | REQ-PRM-006 | unit | `ct_prm_08_permission_label_links` |
| CT-PRM-09 | REQ-PRM-007 | contract | `ct_prm_09_root_warning` |
| CT-PRM-10 | REQ-PRM-008 | contract | `ct_prm_10_gained_access` |
| CT-PRM-11 | REQ-PRM-008 | contract | `ct_prm_11_lost_access_degrades` |
| CT-PRM-12 | REQ-PRM-009 | contract | `ct_prm_12_errors_logged_once` |
| CT-PRM-13 | REQ-PRM-010 | unit | `ct_prm_13_banner_links_to_permissions` |
| CT-PRM-14 | REQ-PRM-011 | contract | `ct_prm_14_own_problems_shown` |
