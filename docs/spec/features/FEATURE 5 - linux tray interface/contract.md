# SECTION 3: CONTRACT - Linux tray interface

This contract proves overall status derivation, icon/tooltip/menu content, window routing, refresh behavior, plain-text rendering, and the no-tray-host fallback. Visual integration on real desktops is proven manually.

```gherkin
Feature: Linux tray interface

  @CT-TRY-01 @req:REQ-TRY-001 @unit
  Scenario Outline: Overall status follows the precedence rule
    Given <situation>
    When the overall status is derived
    Then the status is <status>

    Examples:
      | situation                                                                     | status |
      | monitoring is paused and one task failed                                      | gray   |
      | Crontray is still starting                                                    | gray   |
      | every scheduler integration is unavailable or not installed                   | gray   |
      | one task failed unacknowledged and one task is running                        | red    |
      | one task is running and none failed                                           | yellow |
      | one task requires attention because its scheduler is not running              | yellow |
      | all tasks are idle, disabled, never run, or have result unknown               | green  |
      | integrations are active and no tasks exist                                    | green  |

  @CT-TRY-02 @req:REQ-TRY-001 @unit
  Scenario: A later success clears red
    Given task "backup" had a failed execution followed by a confirmed successful execution
    And no other task failed or is running
    When the overall status is derived
    Then the status is green

  @CT-TRY-03 @req:REQ-TRY-002 @unit
  Scenario: Degraded monitoring is stated without changing the color
    Given all tasks are healthy
    And cron execution results are unavailable because the journal is not readable
    When the overall status is derived
    Then the status is green
    And the status lists cron as degraded

  @CT-TRY-04 @req:REQ-TRY-003 @unit
  Scenario: Each status has its own shape at every size
    Given the four statuses gray, red, yellow, and green
    When their icons are prepared
    Then each status uses a different mark (dash, cross, clock, check)
    And each icon exists at 16, 22, 24, 32, and 48 pixels

  @CT-TRY-05 @req:REQ-TRY-004 @unit
  Scenario: The tooltip states counts and limitations in words
    Given 2 failed tasks "backup" and "sync", 1 running task, and cron degraded
    When the tooltip is prepared
    Then the tooltip says the status is failed
    And it says 2 failed and 1 running
    And it names "backup" and "sync"
    And it says cron monitoring is limited

  @CT-TRY-06 @req:REQ-TRY-005 @contract
  Scenario: The icon follows status changes within a second
    Given the tray shows green
    When a task's execution fails
    Then the tray shows red within 1 second

  @CT-TRY-07 @req:REQ-TRY-005 @contract
  Scenario: Unchanged status is not re-sent
    Given the tray shows green with a given tooltip
    When the application state changes in a way that does not alter status, counts, or tooltip
    Then nothing is sent to the tray host

  @CT-TRY-08 @req:REQ-TRY-006 @unit
  Scenario: The menu lists all entries in order when all pages exist
    Given every page and pausing have been delivered
    And monitoring is active
    When the menu is built
    Then the entries are: summary, Dashboard, All scheduled tasks, Currently running tasks, Failed tasks, Execution history, Logs, separator, Pause monitoring, Refresh, Settings, About, separator, Exit
    And the summary entry is not selectable

  @CT-TRY-09 @req:REQ-TRY-006 @unit
  Scenario: Entries for pages not yet delivered are omitted
    Given only the All scheduled tasks and About pages have been delivered
    When the menu is built
    Then the menu has no Dashboard, Currently running tasks, Failed tasks, Execution history, Logs, Pause monitoring, or Settings entry
    And Refresh, About, and Exit are present

  @CT-TRY-10 @req:REQ-TRY-007 @contract @linux
  Scenario: A page entry opens the window on that page
    Given the main window is closed
    When the user chooses "All scheduled tasks" in the tray menu
    Then the main window is shown on the All scheduled tasks page

  @CT-TRY-11 @req:REQ-TRY-007 @contract @linux
  Scenario: Closing the window keeps Crontray in the tray
    Given the main window is open
    When the user closes the main window
    Then Crontray is still running
    And the tray icon is still registered

  @CT-TRY-12 @req:REQ-TRY-008 @contract
  Scenario: Refresh is single-flight
    Given a refresh is in progress
    When the user chooses Refresh again
    Then the Refresh entry reads "Refreshing…" and is not selectable
    And only one resynchronization runs

  @CT-TRY-13 @req:REQ-TRY-009 @unit
  Scenario Outline: Scheduler text is never interpreted as markup
    Given a failed task named "R&amp;D &lt;nightly&gt;"
    When the <surface> is prepared
    Then it shows the literal text "R&amp;D &lt;nightly&gt;"

    Examples:
      | surface   |
      | tooltip   |
      | task list |

  @CT-TRY-14 @req:REQ-TRY-010 @contract @linux
  Scenario: No tray host opens the window with an explanation
    Given no tray host is available on the session
    When Crontray starts
    Then the main window is open
    And a notice explains that no compatible tray area was found and how to add one on XFCE and GNOME

  @CT-TRY-15 @req:REQ-TRY-010 @contract @linux
  Scenario: A tray host appearing later gets the icon
    Given Crontray started without a tray host
    When a tray host becomes available
    Then the Crontray icon is registered within 2 seconds
    And Crontray was not restarted

  @CT-TRY-16 @req:REQ-TRY-011 @unit
  Scenario: The task list shows every task with honest values
    Given discovered tasks "logrotate" (systemd timer, next run known) and "report" (cron, last run not provided)
    And the per-user crontab location is unreadable
    When the All scheduled tasks page is prepared in time zone "America/Sao_Paulo"
    Then both tasks are listed with name, scheduler, owner, schedule, next run, last run, and status
    And times are shown in the local time zone
    And "report" shows its last run as not provided by the scheduler
    And the page lists the per-user crontab location as not readable

  @CT-TRY-17 @req:REQ-TRY-012 @unit
  Scenario: About shows version and integration health
    Given cron is degraded, systemd timers are active, and anacron is not installed
    When the About page is prepared
    Then it shows the product name, version, license, and build target
    And it lists cron as degraded, systemd timers as active, and anacron as not installed

  @CT-TRY-18 @req:REQ-TRY-013 @manual @linux
  Scenario Outline: The tray works on supported desktops
    Given a session of <desktop>
    When Crontray is started
    Then the icon appears in the panel with the correct status shape
    And a primary click opens the menu
    And every menu entry performs its action

    Examples:
      | desktop                                  |
      | XFCE 4.18 with the Status Tray plugin    |
      | XFCE 4.20 with the Status Tray plugin    |
      | KDE Plasma 6                             |
      | GNOME with an AppIndicator extension     |
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-TRY-01 | REQ-TRY-001 | unit | `ct_try_01_overall_status_precedence` |
| CT-TRY-02 | REQ-TRY-001 | unit | `ct_try_02_later_success_clears_red` |
| CT-TRY-03 | REQ-TRY-002 | unit | `ct_try_03_degraded_keeps_color` |
| CT-TRY-04 | REQ-TRY-003 | unit | `ct_try_04_distinct_shapes_all_sizes` |
| CT-TRY-05 | REQ-TRY-004 | unit | `ct_try_05_tooltip_content` |
| CT-TRY-06 | REQ-TRY-005 | contract | `ct_try_06_icon_updates_within_second` |
| CT-TRY-07 | REQ-TRY-005 | contract | `ct_try_07_no_redundant_updates` |
| CT-TRY-08 | REQ-TRY-006 | unit | `ct_try_08_menu_order` |
| CT-TRY-09 | REQ-TRY-006 | unit | `ct_try_09_undelivered_pages_omitted` |
| CT-TRY-10 | REQ-TRY-007 | contract | `ct_try_10_entry_opens_page` |
| CT-TRY-11 | REQ-TRY-007 | contract | `ct_try_11_close_keeps_tray` |
| CT-TRY-12 | REQ-TRY-008 | contract | `ct_try_12_refresh_single_flight` |
| CT-TRY-13 | REQ-TRY-009 | unit | `ct_try_13_plain_text_rendering` |
| CT-TRY-14 | REQ-TRY-010 | contract | `ct_try_14_no_tray_host_notice` |
| CT-TRY-15 | REQ-TRY-010 | contract | `ct_try_15_late_tray_host` |
| CT-TRY-16 | REQ-TRY-011 | unit | `ct_try_16_task_list_honest_values` |
| CT-TRY-17 | REQ-TRY-012 | unit | `ct_try_17_about_health` |
| CT-TRY-18 | REQ-TRY-013 | manual | manual: XFCE 4.18, XFCE 4.20, KDE Plasma 6, GNOME + extension |
