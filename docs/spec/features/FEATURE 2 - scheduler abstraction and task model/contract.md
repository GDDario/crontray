# SECTION 3: CONTRACT - Scheduler abstraction and task model

This contract proves the normalized model's guarantees: complete fields, explicit unavailability, evidence-backed results, stable identity, redaction, capability and health reporting, and the test-only mock. It does not prove any real scheduler integration.

```gherkin
Feature: Scheduler abstraction and task model

  @CT-SCH-01 @req:REQ-SCH-001 @req:REQ-SCH-015 @unit
  Scenario: A task keeps common fields and scheduler-specific detail
    Given a systemd timer "backup.timer" that triggers "backup.service" with persistence enabled
    When it is represented as a scheduled task
    Then the task has a name, scheduler kind "systemd timer", schedule expression, enabled state, last run, next run, status, source location, and fingerprint
    And the scheduler-specific detail records that the timer is persistent
    And no common field holds the persistence flag

  @CT-SCH-02 @req:REQ-SCH-002 @unit
  Scenario: An execution carries its full record
    Given evidence that task "cron:system:/etc/cron.d/rotate#a1" started at 02:00:00Z and finished at 02:00:07Z with exit code 0 under account "root" on Linux
    When the execution is represented
    Then the execution has an identifier, task identifier, scheduler kind, account "root", source system Linux, start, end, duration 7 seconds, exit code 0, result, and the evidence it is based on

  @CT-SCH-03 @req:REQ-SCH-003 @unit
  Scenario Outline: Unavailable values are never confused with real values
    Given a task whose <field> is unavailable because "<reason>"
    When the value is inspected
    Then it reports unavailable with reason "<reason>"
    And it is not equal to <confusable>

    Examples:
      | field       | reason              | confusable          |
      | description | not provided        | an empty text       |
      | next run    | not supported       | the epoch timestamp |
      | owner       | permission required | an empty text       |
      | command     | hidden              | an empty text       |
      | enabled     | not provided        | disabled            |

  @CT-SCH-04 @req:REQ-SCH-003 @unit
  Scenario: Not supported takes precedence over permission required
    Given a value is both unsupported by the scheduler and behind a permission
    When its unavailability reason is determined
    Then the reason is "not supported"

  @CT-SCH-05 @req:REQ-SCH-004 @unit
  Scenario: Confirmed success cannot exist without success evidence
    Given only trigger evidence for an execution
    When code outside the model tries to mark the execution as confirmed success
    Then the program does not compile

  @CT-SCH-06 @req:REQ-SCH-004 @unit
  Scenario: No sequence of non-success evidence yields confirmed success
    Given any sequence of trigger, start, and end evidence without exit status or scheduler success
    When the execution result is derived
    Then the result is never confirmed success

  @CT-SCH-07 @req:REQ-SCH-004 @unit
  Scenario Outline: Finished executions get the result their evidence supports
    Given an execution that has finished with <evidence>
    When the execution result is derived
    Then the result is <result>

    Examples:
      | evidence                                 | result                         |
      | exit code 0                              | confirmed success              |
      | the scheduler's explicit success result  | confirmed success              |
      | exit code 3                              | failed, reason non-zero exit   |
      | termination by signal 9                  | failed, reason signal          |
      | no exit status and no scheduler result   | result unknown                 |
      | exit code 0 and a scheduler timeout      | failed, reason timeout         |

  @CT-SCH-08 @req:REQ-SCH-004 @unit
  Scenario: A started execution without end is in progress
    Given an execution with start evidence and no end evidence
    When the execution result is derived
    Then the result is in progress
    And it is not confirmed success

  @CT-SCH-09 @req:REQ-SCH-005 @unit
  Scenario: Duration requires both ends
    Given an execution with a known end at 03:10:00Z and a start the scheduler did not provide
    When its duration is requested
    Then the duration is unavailable with reason "not provided"
    And the duration is not zero

  @CT-SCH-22 @req:REQ-SCH-016 @req:REQ-SCH-005 @unit
  Scenario: The end of a run in progress is not known yet
    Given an execution of "backup" that started at 02:00:01Z and has not finished
    When its end and duration are inspected
    Then both are not known yet
    And neither is unavailable

  @CT-SCH-10 @req:REQ-SCH-006 @unit
  Scenario: Task identity is stable across discoveries
    Given the cron entry "15 3 * * * /usr/local/bin/sync --token=abc" in "/etc/cron.d/sync"
    When the entry is discovered twice in separate runs
    Then both discoveries produce the same task identifier
    And the identifier does not contain "sync --token=abc"

  @CT-SCH-11 @req:REQ-SCH-006 @unit
  Scenario: Identical tasks from different schedulers have different identities
    Given a systemd timer named "backup" and a Windows scheduled task named "backup"
    When both are represented as tasks
    Then their identifiers differ

  @CT-SCH-12 @req:REQ-SCH-007 @unit
  Scenario: A provider declares support for every capability
    Given a provider declaring triggered as event-driven, exit status as unavailable for permission reasons with a hint, and next run as derived
    When its capabilities are inspected
    Then every capability in the capability list has exactly one declared support level
    And the exit status entry includes the hint that would grant access
    And a capability the provider did not declare is reported as unavailable, not supported

  @CT-SCH-13 @req:REQ-SCH-008 @unit
  Scenario Outline: Commands are hidden in every textual form by default
    Given a task named "nightly export" whose command is "pg_dump --password=s3cret prod"
    When the task is <rendered>
    Then the output does not contain "s3cret"
    And the output does not contain "pg_dump"

    Examples:
      | rendered                  |
      | formatted for debugging   |
      | formatted for display     |
      | serialized for storage    |

  @CT-SCH-14 @req:REQ-SCH-008 @unit
  Scenario: A command is revealed only on explicit request
    Given a task whose command is "pg_dump --password=s3cret prod"
    When the command is explicitly revealed for that task
    Then the revealed text is "pg_dump --password=s3cret prod"

  @CT-SCH-15 @req:REQ-SCH-009 @unit
  Scenario: Environment values are not retained
    Given a definition with environment assignments "API_KEY=xyz123" and "PATH=/usr/bin"
    When it is represented as a task
    Then the task lists environment names "API_KEY" and "PATH"
    And no part of the task contains "xyz123"

  @CT-SCH-16 @req:REQ-SCH-010 @unit
  Scenario Outline: Provider health distinguishes absence from failure
    Given a provider whose situation is <situation>
    When its health is reported
    Then the health is <health>
    And it counts as a failure: <failure>

    Examples:
      | situation                               | health        | failure |
      | the scheduler is not installed          | not installed | no      |
      | all capabilities are available          | active        | no      |
      | exit status requires a permission       | degraded      | no      |
      | its interface cannot be reached         | unavailable   | yes     |

  @CT-SCH-17 @req:REQ-SCH-011 @unit
  Scenario: Partial discovery reports what could not be read
    Given a provider that lists 3 tasks and cannot read "/var/spool/cron/crontabs" because permission is required
    When discovery completes
    Then the result has 3 tasks
    And it reports "/var/spool/cron/crontabs" as unreadable with reason "permission required"

  @CT-SCH-18 @req:REQ-SCH-012 @unit
  Scenario: Ambiguous attribution does not set a task's last result
    Given two tasks with the same command for the same account
    And an execution attributed ambiguously to both
    When the execution is recorded as failed
    Then the execution lists both tasks as candidates
    And neither task's last result changes

  @CT-SCH-19 @req:REQ-SCH-013 @unit
  Scenario: Timestamps are UTC and schedules keep their zone
    Given a cron schedule "0 9 * * *" evaluated in time zone "America/Sao_Paulo"
    When its next run after 2026-05-01T11:00:00Z is represented
    Then the next run is the instant 2026-05-01T12:00:00Z
    And the schedule records time zone "America/Sao_Paulo"

  @CT-SCH-20 @req:REQ-SCH-014 @contract
  Scenario: The mock scheduler replays its script
    Given a mock scheduler scripted with 2 tasks and the events "task 1 started", "task 1 exited 0"
    When monitoring of the mock scheduler starts
    Then discovery returns the 2 tasks
    And the 2 scripted events are emitted in order
    And no other events are emitted

  @CT-SCH-21 @req:REQ-SCH-014 @unit
  Scenario: Release builds cannot include the mock scheduler
    Given a release build configuration
    When the list of available schedulers is built
    Then the mock scheduler is not among them
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-SCH-01 | REQ-SCH-001, REQ-SCH-015 | unit | `ct_sch_01_task_keeps_common_and_specific_fields` |
| CT-SCH-02 | REQ-SCH-002 | unit | `ct_sch_02_execution_full_record` |
| CT-SCH-03 | REQ-SCH-003 | unit | `ct_sch_03_unavailable_not_confusable` |
| CT-SCH-04 | REQ-SCH-003 | unit | `ct_sch_04_not_supported_wins` |
| CT-SCH-05 | REQ-SCH-004 | unit (compile-fail) | `ct_sch_05_success_proof_private` |
| CT-SCH-06 | REQ-SCH-004 | unit (property) | `ct_sch_06_no_success_without_evidence` |
| CT-SCH-07 | REQ-SCH-004 | unit | `ct_sch_07_result_from_evidence` |
| CT-SCH-08 | REQ-SCH-004 | unit | `ct_sch_08_started_is_in_progress` |
| CT-SCH-09 | REQ-SCH-005 | unit | `ct_sch_09_duration_requires_both_ends` |
| CT-SCH-10 | REQ-SCH-006 | unit | `ct_sch_10_stable_identity_without_command` |
| CT-SCH-11 | REQ-SCH-006 | unit | `ct_sch_11_identity_unique_across_kinds` |
| CT-SCH-12 | REQ-SCH-007 | unit | `ct_sch_12_capabilities_complete` |
| CT-SCH-13 | REQ-SCH-008 | unit | `ct_sch_13_command_redacted_everywhere` |
| CT-SCH-14 | REQ-SCH-008 | unit | `ct_sch_14_command_revealed_explicitly` |
| CT-SCH-15 | REQ-SCH-009 | unit | `ct_sch_15_env_names_only` |
| CT-SCH-16 | REQ-SCH-010 | unit | `ct_sch_16_health_levels` |
| CT-SCH-17 | REQ-SCH-011 | unit | `ct_sch_17_partial_discovery_reported` |
| CT-SCH-18 | REQ-SCH-012 | unit | `ct_sch_18_ambiguous_attribution_no_last_result` |
| CT-SCH-19 | REQ-SCH-013 | unit | `ct_sch_19_utc_with_schedule_zone` |
| CT-SCH-20 | REQ-SCH-014 | contract | `ct_sch_20_mock_replays_script` |
| CT-SCH-21 | REQ-SCH-014 | unit | `ct_sch_21_mock_excluded_from_release` |
| CT-SCH-22 | REQ-SCH-016, REQ-SCH-005 | unit | `ct_sch_22_end_not_known_yet` |
