# SECTION 3: CONTRACT - Execution monitoring engine

This contract proves the engine's decisions from scripted observations: lifecycle, status, missed runs, interruptions, changes, coverage, pause/resume, acknowledgement, resilience, and publication. All scenarios run against the mock scheduler with controlled time.

```gherkin
Feature: Execution monitoring engine

  Background:
    Given the mock scheduler provides an enabled task "backup" scheduled daily at 02:00 UTC
    And trigger, start, finish, and exit status are observable for "backup"
    And the computer has been running without suspension since 2026-03-01T00:00:00Z

  @CT-MON-01 @req:REQ-MON-001 @unit
  Scenario: The same observations always give the same result
    Given a recorded sequence of 200 observations
    When the sequence is processed twice from the same initial state
    Then both runs end in identical state
    And both runs produce identical effects

  @CT-MON-02 @req:REQ-MON-002 @unit
  Scenario: A run progresses through its lifecycle
    Given "backup" was triggered at 02:00:00Z
    And "backup" started at 02:00:01Z
    When "backup" finishes at 02:03:00Z with exit status 0
    Then one execution of "backup" exists with trigger 02:00:00Z, start 02:00:01Z, end 02:03:00Z
    And its result is confirmed success

  @CT-MON-03 @req:REQ-MON-002 @unit
  Scenario: Evidence from two sources for the same run is merged
    Given the scheduler reported "backup" started at 02:00:01Z with run identity "inv-7"
    When the evidence source reports "backup" run "inv-7" finished at 02:03:00Z with exit status 1
    Then exactly one execution of "backup" exists
    And its result is failed with reason non-zero exit

  @CT-MON-04 @req:REQ-MON-002 @unit
  Scenario: A finish without earlier evidence does not invent a start time
    Given no trigger or start evidence exists for "backup"
    When "backup" is reported finished at 02:03:00Z with exit status 0
    Then one execution exists with end 02:03:00Z
    And its start is unavailable with reason "not provided"
    And its result is confirmed success

  @CT-MON-05 @req:REQ-MON-003 @unit
  Scenario Outline: Task status is derived from its executions and conditions
    Given "backup" <condition>
    When the task status is derived
    Then the status of "backup" is <status>

    Examples:
      | condition                                                          | status      |
      | is disabled and its latest execution failed                        | disabled    |
      | has an execution in progress and its previous execution failed     | running     |
      | has a latest execution that failed and is not acknowledged         | failed      |
      | has a latest execution that failed and is acknowledged             | idle        |
      | has a missed run as its latest concluded execution                 | attention   |
      | has no executions and no last run                                  | never run   |
      | has a latest execution with result unknown                         | unverified  |
      | has only an ambiguous execution that names it as a candidate       | unverified  |
      | has a confirmed success and a newer ambiguous execution naming it  | unverified  |
      | has an unacknowledged failure and a newer ambiguous one naming it  | failed      |
      | has a latest execution that is confirmed successful                | succeeded   |

  @CT-MON-06 @req:REQ-MON-004 @unit
  Scenario: A run that should have happened under full observation is missed
    Given trigger evidence for "backup" has been available continuously since 01:50Z
    And no trigger evidence for "backup" arrived
    When the time reaches 02:05:00Z
    Then an execution of "backup" with result missed and expected time 02:00:00Z exists
    And the status of "backup" is attention

  @CT-MON-07 @req:REQ-MON-004 @unit
  Scenario: No miss is claimed across a suspension
    Given the computer was suspended from 01:59Z to 02:30Z
    And no trigger evidence for "backup" arrived
    When the time reaches 02:35:00Z
    Then no missed execution of "backup" exists

  @CT-MON-08 @req:REQ-MON-004 @unit
  Scenario: No miss is claimed across a monitoring gap
    Given the trigger evidence source was unavailable from 01:58Z to 02:01Z
    And no trigger evidence for "backup" arrived
    When the time reaches 02:10:00Z
    Then no missed execution of "backup" exists

  @CT-MON-09 @req:REQ-MON-004 @unit
  Scenario: Catch-up schedulers are not missed while they can still catch up
    Given "backup" is a persistent timer that catches up after downtime
    And the computer was off from 01:00Z to 03:00Z
    And "backup" was triggered at 03:00:20Z
    When the time reaches 03:10:00Z
    Then no missed execution of "backup" exists
    And one execution of "backup" triggered at 03:00:20Z exists

  @CT-MON-10 @req:REQ-MON-004 @unit
  Scenario: A miss reported by the scheduler is recorded
    Given the scheduler reports "backup" missed its 02:00Z run
    When the report is processed
    Then an execution of "backup" with result missed exists

  @CT-MON-11 @req:REQ-MON-005 @unit
  Scenario Outline: Abnormal endings are unexpected terminations
    Given "backup" started at 02:00:01Z
    When "backup" ends at 02:01:00Z by <ending>
    Then its execution is failed with reason <reason>
    And the execution is flagged as an unexpected termination

    Examples:
      | ending                 | reason        |
      | signal 9               | signal        |
      | a core dump            | core dump     |
      | an out-of-memory kill  | out of memory |
      | a watchdog timeout     | watchdog      |

  @CT-MON-12 @req:REQ-MON-006 @unit
  Scenario: A run that loses its observer ends as result unknown
    Given "backup" started at 02:00:01Z
    And the finish evidence source became unavailable at 02:01Z and recovered at 02:30Z without reporting the run's end
    When the recovery is processed
    Then the execution ends as result unknown with reason "monitoring interrupted"
    And the execution is not confirmed success and not failed
    And the status of "backup" is attention

  @CT-MON-13 @req:REQ-MON-007 @unit
  Scenario Outline: Definition changes are recorded without content
    Given task "backup" with schedule "0 2 * * *" and a command
    When a resynchronization shows that <change>
    Then a task change record "<record>" with time of observation exists
    And the record contains no command text

    Examples:
      | change                                      | record                   |
      | the schedule became "0 3 * * *"            | changed: schedule        |
      | the task was disabled                       | changed: enabled state   |
      | the task no longer exists                   | removed                  |

  @CT-MON-14 @req:REQ-MON-008 @unit
  Scenario: An unchanged resynchronization changes nothing
    Given state with 40 tasks
    When a resynchronization reports the same 40 tasks unchanged
    Then no task change record is created
    And no execution is created
    And no new state is published

  @CT-MON-15 @req:REQ-MON-009 @unit
  Scenario: Observation coverage reflects the task's sources
    Given cron task "report" whose start evidence comes from the system log and whose exit status is not provided
    When the observation coverage of "report" is derived
    Then triggered, running, and completed are observable
    And exit status and confirmed success are unavailable with reason "not provided"

  @CT-MON-16 @req:REQ-MON-010 @contract
  Scenario: Pausing stops monitoring and records a gap
    Given monitoring is active
    When the user pauses monitoring at 10:00Z
    Then no integration is running
    And the overall status is gray
    And a monitoring gap starting at 10:00Z is recorded

  @CT-MON-17 @req:REQ-MON-010 @contract
  Scenario: Resuming backfills quietly and closes the gap
    Given monitoring was paused at 10:00Z
    And "backup" failed at 10:20Z according to the evidence source
    When the user resumes monitoring at 10:30Z
    Then the monitoring gap is closed at 10:30Z
    And the failed execution at 10:20Z is in history
    And no notification candidate is emitted for it

  @CT-MON-18 @req:REQ-MON-011 @unit
  Scenario: Acknowledging a failure clears failed status but keeps the record
    Given the latest execution of "backup" failed
    When the user acknowledges that execution
    Then the status of "backup" is not failed
    And the execution's recorded result is still failed

  @CT-MON-19 @req:REQ-MON-012 @contract
  Scenario: A crashing integration is isolated and restarted
    Given two integrations are running
    And one integration fails every time it starts
    When 10 seconds pass
    Then the other integration kept delivering observations
    And the failing integration is reported unavailable
    And its restart attempts were spaced 1, 2, and 4 seconds apart

  @CT-MON-20 @req:REQ-MON-013 @contract
  Scenario: Queue overflow triggers resynchronization, not silent loss
    Given an integration's observation queue holds 1024 unprocessed observations
    When the integration produces one more observation
    Then a resynchronization of that integration is requested
    And a coverage gap for that integration is recorded

  @CT-MON-21 @req:REQ-MON-014 @contract
  Scenario: Bursts are published once and promptly
    Given monitoring is active
    When 30 state-changing observations arrive within 100 milliseconds
    Then a new application state is published within 250 milliseconds of the first observation
    And at most 2 states are published for the burst

  @CT-MON-22 @req:REQ-MON-015 @contract
  Scenario: The engine sleeps when nothing is due
    Given monitoring is active, nothing is running, and the next expected run is in 6 hours
    When 1 hour passes without observations
    Then the engine performed no periodic wake-ups in that hour

  @CT-MON-23 @req:REQ-MON-016 @contract
  Scenario Outline: Live events produce notification candidates
    Given monitoring is active
    When <event> is observed 3 seconds after it happened
    Then a notification candidate of type "<type>" is emitted

    Examples:
      | event                                         | type                   |
      | a failure of "backup"                         | failure                |
      | a termination of "backup" by signal 9         | unexpected termination |
      | a missed run of "backup"                      | missed run             |
      | the systemd integration becoming unavailable  | scheduler error        |

  @CT-MON-24 @req:REQ-MON-016 @contract
  Scenario: Backfilled history produces no notification candidates
    Given monitoring is active
    When a failure of "backup" that happened 3 hours ago is read from history
    Then the failed execution is recorded
    And no notification candidate is emitted

  @CT-MON-25 @req:REQ-MON-003 @unit
  Scenario: An older run read late does not change the task status
    Given the latest execution of "backup" ended at 02:10Z as a confirmed success
    When a failure of "backup" that ended at 02:01Z is read from history
    Then the status of "backup" is still succeeded

  @CT-MON-26 @req:REQ-MON-004 @req:REQ-MON-003 @unit
  Scenario: No miss is claimed when an ambiguous run may be the expected one
    Given trigger evidence for "backup" has been available continuously since 01:50Z
    And an execution triggered at 02:00:01Z names "backup" and "backup-copy" as candidates
    When the time reaches 02:05:00Z
    Then no missed execution of "backup" exists
    And the status of "backup" is unverified

  @CT-MON-27 @req:REQ-MON-004 @unit
  Scenario: No miss is claimed for an approximate expected time
    Given the expected run of "backup" at 02:00:00Z is marked approximate
    And trigger evidence for "backup" has been available continuously since 01:50Z
    And no trigger evidence for "backup" arrived
    When the time reaches 02:05:00Z
    Then no missed execution of "backup" exists

  @CT-MON-28 @req:REQ-MON-003 @unit
  Scenario: A run dated in the future does not hide the runs after it
    Given a confirmed success of "backup" with the end time 05:30Z was read at 02:40Z
    When a failure of "backup" that ended at 03:00Z is read at 03:00Z
    Then the status of "backup" is failed
    And the earlier execution still shows the end time 05:30Z
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-MON-01 | REQ-MON-001 | unit (property) | `ct_mon_01_deterministic` |
| CT-MON-02 | REQ-MON-002 | unit | `ct_mon_02_lifecycle` |
| CT-MON-03 | REQ-MON-002 | unit | `ct_mon_03_merge_by_run_identity` |
| CT-MON-04 | REQ-MON-002 | unit | `ct_mon_04_finish_only_no_start_invented` |
| CT-MON-05 | REQ-MON-003 | unit | `ct_mon_05_task_status_table` |
| CT-MON-06 | REQ-MON-004 | unit | `ct_mon_06_missed_under_full_observation` |
| CT-MON-07 | REQ-MON-004 | unit | `ct_mon_07_no_miss_across_suspend` |
| CT-MON-08 | REQ-MON-004 | unit | `ct_mon_08_no_miss_across_gap` |
| CT-MON-09 | REQ-MON-004 | unit | `ct_mon_09_catch_up_not_missed` |
| CT-MON-10 | REQ-MON-004 | unit | `ct_mon_10_scheduler_reported_miss` |
| CT-MON-11 | REQ-MON-005 | unit | `ct_mon_11_unexpected_termination` |
| CT-MON-12 | REQ-MON-006 | unit | `ct_mon_12_interrupted_result_unknown` |
| CT-MON-13 | REQ-MON-007 | unit | `ct_mon_13_change_records` |
| CT-MON-14 | REQ-MON-008 | unit | `ct_mon_14_unchanged_resync_noop` |
| CT-MON-15 | REQ-MON-009 | unit | `ct_mon_15_observation_coverage` |
| CT-MON-16 | REQ-MON-010 | contract | `ct_mon_16_pause` |
| CT-MON-17 | REQ-MON-010 | contract | `ct_mon_17_resume_backfills_quietly` |
| CT-MON-18 | REQ-MON-011 | unit | `ct_mon_18_acknowledge` |
| CT-MON-19 | REQ-MON-012 | contract | `ct_mon_19_integration_isolated_restart` |
| CT-MON-20 | REQ-MON-013 | contract | `ct_mon_20_overflow_resync` |
| CT-MON-21 | REQ-MON-014 | contract | `ct_mon_21_publish_coalesced` |
| CT-MON-22 | REQ-MON-015 | contract | `ct_mon_22_no_periodic_wakeups` |
| CT-MON-23 | REQ-MON-016 | contract | `ct_mon_23_live_notification_candidates` |
| CT-MON-24 | REQ-MON-016 | contract | `ct_mon_24_backfill_no_candidates` |
| CT-MON-25 | REQ-MON-003 | unit | `ct_mon_25_late_older_run_keeps_status` |
| CT-MON-26 | REQ-MON-004, REQ-MON-003 | unit | `ct_mon_26_ambiguous_run_not_missed` |
| CT-MON-27 | REQ-MON-004 | unit | `ct_mon_27_approximate_time_not_missed` |
| CT-MON-28 | REQ-MON-003 | unit | `ct_mon_28_future_run_does_not_hide_later_ones` |
