# SECTION 3: CONTRACT - Performance and release

This contract proves the resource budgets, robustness under long runs and hostile input, release artifacts and their integrity, installation behavior, and documentation completeness.

```gherkin
Feature: Performance and release

  @CT-REL-01 @req:REQ-REL-001 @integration @linux
  Scenario: Resource budgets are met
    Given a release build on the reference machine with 500 synthetic tasks and 30 days of history
    When the measurement run completes
    Then idle memory is at most 40 MiB with the window closed and at most 120 MiB with it open
    And idle CPU averages below 0.5 % over 10 minutes
    And the tray icon appears within 1.5 seconds of launch
    And discovery of the 500 tasks completes within 2 seconds

  @CT-REL-02 @req:REQ-REL-002 @integration @linux
  Scenario: A day of activity does not leak memory
    Given a release build with synthetic tasks running every minute
    When it runs for 24 hours
    Then resident memory at the end is within 10 % of its value after the first hour
    And the process did not crash

  @CT-REL-03 @req:REQ-REL-012 @integration
  Scenario: Parsers survive fuzzing
    Given a fuzz target for each untrusted-input parser
    When each target runs for 10 minutes
    Then no target crashes, hangs, or exceeds its memory limit

  @CT-REL-04 @req:REQ-REL-004 @integration @linux
  Scenario Outline: Linux packages install and run
    Given a clean <distribution> system
    When the <format> package is installed
    Then "crontray --version" prints the release version
    And the application appears in the desktop menu

    Examples:
      | distribution  | format |
      | Debian 13     | deb    |
      | Ubuntu 24.04  | deb    |
      | Fedora 43     | rpm    |

  @CT-REL-05 @req:REQ-REL-004 @manual
  Scenario Outline: The Windows installer works without administrator rights
    Given a standard user on <os>
    When the user installs <artifact>
    Then installation completes without an administrator prompt
    And Crontray starts and shows its tray icon

    Examples:
      | os           | artifact        |
      | Windows 11   | the setup program for the current user |

  @CT-REL-06 @req:REQ-REL-005 @integration
  Scenario: A vulnerable or disallowed dependency blocks the release
    Given a release candidate that depends on a crate with a known vulnerability
    When the release pipeline runs
    Then the pipeline fails at the dependency check
    And no artifact is published

  @CT-REL-07 @req:REQ-REL-006 @integration @linux
  Scenario: Installing adds no autostart and uninstalling keeps user data
    Given Crontray has been installed, run once, and recorded history
    When the package is removed
    Then the application files are gone
    And no autostart entry was ever created by the package
    And the user's history log and settings still exist

  @CT-REL-08 @req:REQ-REL-013 @unit
  Scenario: Required documentation exists
    Given the repository at the release tag
    When the documentation check runs
    Then README, installation, building, architecture, capabilities, permissions, troubleshooting, and development guides exist
    And every internal link resolves

  @CT-REL-09 @req:REQ-REL-008 @unit
  Scenario: Every OS limitation is documented for users
    Given the limitations listed in the platform analysis
    When the documentation check runs
    Then each limitation is referenced in the user capability guide

  @CT-REL-10 @req:REQ-REL-009 @integration
  Scenario: The About version matches the tag
    Given the release tag "v1.0.0"
    When the release build's About information is read
    Then it shows version "1.0.0", the build target, and the commit of the tag

  @CT-REL-12 @req:REQ-REL-011 @unit
  Scenario: The project ships under the MIT license
    Given the repository and every release package
    When their license information is inspected
    Then each declares exactly "MIT" as the project license
    And each includes the full MIT license text

  @CT-REL-13 @req:REQ-REL-011 @unit
  Scenario Outline: A wrong project license stops the release
    Given one release package <problem>
    When the release check runs
    Then the release fails with a project license error

    Examples:
      | problem                                          |
      | declares "MIT OR Apache-2.0"                     |
      | declares "MIT" without the license text          |
      | declares no project license                      |
```

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| CT-REL-11 | Any declared project license | CT-REL-12 |

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-REL-01 | REQ-REL-001 | integration | `ct_rel_01_budgets` |
| CT-REL-02 | REQ-REL-002 | integration | `ct_rel_02_soak_no_leak` |
| CT-REL-03 | REQ-REL-012 | integration | `ct_rel_03_fuzz_clean` |
| CT-REL-04 | REQ-REL-004 | integration | `ct_rel_04_linux_packages` |
| CT-REL-05 | REQ-REL-004 | manual | manual: Windows 11 |
| CT-REL-06 | REQ-REL-005 | integration | `ct_rel_06_dependency_gate` |
| CT-REL-07 | REQ-REL-006 | integration | `ct_rel_07_install_uninstall` |
| CT-REL-08 | REQ-REL-013 | unit | `ct_rel_08_docs_exist` |
| CT-REL-09 | REQ-REL-008 | unit | `ct_rel_09_limitations_documented` |
| CT-REL-10 | REQ-REL-009 | integration | `ct_rel_10_version_matches_tag` |
| CT-REL-12 | REQ-REL-011 | unit | `ct_rel_12_mit_license_declared` |
| CT-REL-13 | REQ-REL-011 | unit | `ct_rel_13_wrong_license_stops_release` |
