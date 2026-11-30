# SECTION 3: CONTRACT - SQLite persistence

This contract proves what is stored, what is never stored, idempotence, migrations, retention, failure behavior, restore, and query performance. All scenarios use a real SQLite database in a temporary directory.

```gherkin
Feature: SQLite persistence

  @CT-PER-01 @req:REQ-PER-001 @unit
  Scenario: A finished execution is stored completely
    Given a failed execution of "backup" on Linux by account "root" with start 02:00:01Z, end 02:04:10Z, exit status 2, and scheduler result "exit-code"
    When the execution is round-tripped through storage
    Then every field equals the original, including task name, scheduler kind, account, source system, start, end, exit status, result, and error information
    And its duration is 249 seconds

  @CT-PER-02 @req:REQ-PER-001 @unit
  Scenario: Unavailable values keep their reason through storage
    Given an execution whose start is unavailable with reason "not provided" and whose account is unavailable with reason "permission required"
    When the execution is round-tripped through storage
    Then its start is unavailable with reason "not provided"
    And its account is unavailable with reason "permission required"
    And its duration is unavailable

  @CT-PER-03 @req:REQ-PER-002 @unit
  Scenario: A progressing execution is updated in place
    Given a stored execution of "backup" that is in progress
    When it is stored again finished with exit status 0
    Then exactly one execution with that identifier exists
    And its stored result is confirmed success

  @CT-PER-04 @req:REQ-PER-003 @unit
  Scenario: Task snapshots, changes, gaps, and positions are stored
    Given a task snapshot, a task change "changed: schedule", a monitoring gap from 10:00Z to 10:30Z, and a journal position "s=abc" have been stored
    When the store is reopened
    Then all four are read back unchanged

  @CT-PER-05 @req:REQ-PER-004 @unit
  Scenario: Secrets never reach the database file
    Given tasks and executions whose commands, environment values, and log bodies contain the marker "ZZSECRET42" have been recorded
    When the database is closed
    Then no table contains "ZZSECRET42"
    And the database file bytes do not contain "ZZSECRET42"

  @CT-PER-06 @req:REQ-PER-005 @unit
  Scenario: The same evidence recorded twice creates one execution
    Given an execution recorded from journal position "s=abc"
    When an execution with the same journal position is recorded again with a new identifier
    Then exactly one execution exists for that evidence
    And the second recording reports a duplicate

  @CT-PER-07 @req:REQ-PER-006 @unit
  Scenario: Task names that look like SQL are stored literally
    Given a task named "x'); DROP TABLE executions;--"
    When an execution of that task is round-tripped through storage
    Then the task name is read back exactly
    And the executions table still exists

  @CT-PER-08 @req:REQ-PER-007 @unit
  Scenario: A new database gets the current schema
    Given no database file exists
    When the store opens
    Then the database has the current schema version
    And the file is readable and writable only by the current user

  @CT-PER-09 @req:REQ-PER-007 @unit
  Scenario: A newer database is left untouched
    Given a database file whose schema version is newer than this application supports
    When the store opens
    Then the file content is byte-for-byte unchanged
    And history is reported unavailable with reason "created by a newer version"
    And monitoring continues

  @CT-PER-10 @req:REQ-PER-007 @unit
  Scenario: A corrupted database is left untouched
    Given a database file that fails the integrity check
    When the store opens
    Then the file content is byte-for-byte unchanged
    And history is reported unavailable with reason "database damaged"

  @CT-PER-11 @req:REQ-PER-008 @unit
  Scenario: Retention removes old records but protects current ones
    Given a retention age of 30 days
    And task "backup" whose only concluded execution ended 45 days ago
    And task "sync" with executions ended 45 days ago and 2 days ago
    And an execution of "report" in progress since 40 days ago
    When retention runs
    Then the execution of "sync" from 45 days ago is removed
    And the execution of "backup" from 45 days ago is kept as its latest concluded execution
    And the in-progress execution of "report" is kept

  @CT-PER-12 @req:REQ-PER-008 @unit
  Scenario: Retention caps the number of executions oldest first
    Given a maximum of 1 000 executions and 1 200 stored concluded executions across 10 tasks
    When retention runs
    Then 1 000 or fewer executions remain plus the protected latest execution of each task
    And the removed executions are the oldest

  @CT-PER-13 @req:REQ-PER-009 @contract
  Scenario: Storage failure does not stop monitoring
    Given the database becomes unwritable
    When a task execution finishes
    Then the execution appears in the live state
    And history is reported as not being saved with the reason

  @CT-PER-17 @req:REQ-PER-009 @contract
  Scenario: Saving resumes when storage recovers
    Given history is not being saved because the database was unwritable
    And one finished execution is waiting to be saved
    When the database becomes writable again
    Then the waiting execution is stored within 60 seconds
    And history is reported available

  @CT-PER-14 @req:REQ-PER-010 @unit
  Scenario: Acknowledgements survive restart
    Given the failed execution of "backup" was acknowledged
    When the store is reopened and state is restored
    Then the execution is still acknowledged

  @CT-PER-15 @req:REQ-PER-011 @integration
  Scenario: History pages are fast on a large history
    Given 200 000 stored executions across 500 tasks
    When a page of 50 executions filtered by result "failed" and the last 30 days is requested
    Then the page is returned within 100 milliseconds

  @CT-PER-16 @req:REQ-PER-012 @contract
  Scenario: Startup restores state and closes interrupted runs
    Given storage holds an execution of "backup" in progress from before the previous shutdown
    And no evidence of how it ended is available
    When Crontray starts
    Then the execution ends as result unknown with reason "monitoring interrupted"
    And the latest concluded executions of all tasks are restored
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-PER-01 | REQ-PER-001 | unit | `ct_per_01_execution_round_trip` |
| CT-PER-02 | REQ-PER-001 | unit | `ct_per_02_unavailable_reasons_round_trip` |
| CT-PER-03 | REQ-PER-002 | unit | `ct_per_03_update_in_place` |
| CT-PER-04 | REQ-PER-003 | unit | `ct_per_04_snapshots_changes_gaps_positions` |
| CT-PER-05 | REQ-PER-004 | unit | `ct_per_05_no_secrets_in_file` |
| CT-PER-06 | REQ-PER-005 | unit | `ct_per_06_duplicate_evidence` |
| CT-PER-07 | REQ-PER-006 | unit | `ct_per_07_sql_like_name_literal` |
| CT-PER-08 | REQ-PER-007 | unit | `ct_per_08_fresh_schema_private` |
| CT-PER-09 | REQ-PER-007 | unit | `ct_per_09_newer_schema_untouched` |
| CT-PER-10 | REQ-PER-007 | unit | `ct_per_10_corrupt_untouched` |
| CT-PER-11 | REQ-PER-008 | unit | `ct_per_11_retention_age_protects` |
| CT-PER-12 | REQ-PER-008 | unit | `ct_per_12_retention_cap` |
| CT-PER-13 | REQ-PER-009 | contract | `ct_per_13_storage_failure_continues` |
| CT-PER-17 | REQ-PER-009 | contract | `ct_per_17_saving_resumes` |
| CT-PER-14 | REQ-PER-010 | unit | `ct_per_14_ack_survives_restart` |
| CT-PER-15 | REQ-PER-011 | integration | `ct_per_15_page_query_fast` |
| CT-PER-16 | REQ-PER-012 | contract | `ct_per_16_restore_and_close_interrupted` |
