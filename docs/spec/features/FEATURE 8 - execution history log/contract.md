# SECTION 3: CONTRACT - Execution history log

This contract proves what is written to the history log, what is never written, how records are encoded and read back, idempotence, version and damage handling, compaction and retention, failure behavior, restore, and performance. All scenarios use a real history log file in a temporary directory. It does not prove how history is browsed (Feature 10).

```gherkin
Feature: Execution history log

  @CT-PER-01 @req:REQ-PER-001 @unit
  Scenario: A finished execution is written completely
    Given a failed execution of "backup" on Linux by account "root" with start 02:00:01Z, end 02:04:10Z, exit status 2, and scheduler result "exit-code"
    When the execution is written to the history log and read back
    Then every field equals the original, including task name, scheduler kind, account, source system, start, end, exit status, result, and error information
    And its duration is 249 seconds

  @CT-PER-02 @req:REQ-PER-001 @unit
  Scenario: Unavailable values keep their reason in the history log
    Given an execution whose start is unavailable with reason "not provided" and whose account is unavailable with reason "permission required"
    When the execution is written to the history log and read back
    Then its start is unavailable with reason "not provided"
    And its account is unavailable with reason "permission required"
    And its duration is unavailable

  @CT-PER-03 @req:REQ-PER-002 @unit
  Scenario: The records of one execution combine into its latest state
    Given the history log holds a record of execution "E1" of "backup" in progress
    And a later record of "E1" finished with exit status 0
    When the history log is read
    Then exactly one execution with identifier "E1" exists
    And its result is confirmed success

  @CT-PER-04 @req:REQ-PER-003 @unit
  Scenario: Task snapshots, changes, gaps, and positions are read back
    Given a task snapshot, a task change "changed: schedule", a monitoring gap from 10:00Z to 10:30Z, and a journal position "s=abc" have been written
    When the history log is read
    Then all four are read back unchanged

  @CT-PER-14 @req:REQ-PER-003 @unit
  Scenario: Acknowledgements survive restart
    Given the failed execution of "backup" was acknowledged
    When the history log is read at the next start
    Then the execution is still acknowledged

  @CT-PER-05 @req:REQ-PER-004 @unit
  Scenario: Secrets never reach the history log
    Given tasks and executions whose commands, environment values, and log bodies contain the marker "ZZSECRET42" have been recorded
    When the history log is closed
    Then the history log file bytes do not contain "ZZSECRET42"

  @CT-PER-06 @req:REQ-PER-005 @unit
  Scenario: The same evidence recorded twice creates one execution
    Given an execution recorded from journal position "s=abc" is in the history log
    When an execution with the same journal position is recorded again with a new identifier after a restart
    Then exactly one execution exists for that evidence
    And the second recording reports a duplicate

  @CT-PER-07 @req:REQ-PER-006 @unit
  Scenario Outline: Task names cannot break or forge records
    Given a task named <name>
    When an execution of that task is written to the history log and read back
    Then the task name is read back exactly as <name>
    And the history log holds exactly one execution record and its header

    Examples:
      | name                                                  |
      | "backup\n2026-11-30T00:00:00Z execution result=ok"    |
      | "nightly result=confirmed_success"                    |
      | "quote \" and backslash \\"                           |
      | "tab\there"                                           |

  @CT-PER-18 @req:REQ-PER-006 @unit
  Scenario: The history log is plain text with one record per line
    Given a failed execution of "backup" with exit status 2 ended at 2026-11-30T02:04:10Z
    When the execution is written to the history log
    Then the last line of the file starts with "2026-11-30T02:04:10.000000Z execution "
    And that line contains "result=failed" and "exit=code:2"

  @CT-PER-08 @req:REQ-PER-007 @unit
  Scenario: A new history log gets a header and private permissions
    Given no history log exists
    When the history writer opens
    Then the first line of the history log is "# crontray history v1"
    And the file is readable and writable only by the current user

  @CT-PER-09 @req:REQ-PER-007 @unit
  Scenario Outline: An unsupported history log is left untouched
    Given a history log whose first line is <first line>
    When the history writer opens
    Then the file content is byte-for-byte unchanged
    And history is reported unavailable with reason <reason>
    And monitoring continues

    Examples:
      | first line              | reason                          |
      | "# crontray history v9" | "created by a newer version"    |
      | "hello world"           | "not a Crontray history file"   |

  @CT-PER-10 @req:REQ-PER-008 @unit
  Scenario: Unreadable lines are skipped and counted
    Given a history log with 10 valid execution records, one line "garbage ==", and an incomplete last line
    When the history log is read
    Then exactly 10 executions are restored
    And history reports "2 history lines could not be read"

  @CT-PER-11 @req:REQ-PER-009 @unit
  Scenario: Retention removes old records but protects current ones
    Given a retention age of 30 days
    And task "backup" whose only concluded execution ended 45 days ago
    And task "sync" with executions ended 45 days ago and 2 days ago
    And an execution of "report" in progress since 40 days ago
    When compaction runs
    Then the execution of "sync" from 45 days ago is removed
    And the execution of "backup" from 45 days ago is kept as its latest concluded execution
    And the in-progress execution of "report" is kept

  @CT-PER-12 @req:REQ-PER-009 @unit
  Scenario: Compaction caps executions oldest first and writes one record each
    Given a maximum of 1 000 executions and 1 200 concluded executions across 10 tasks, each written as 3 records
    When compaction runs
    Then 1 000 or fewer executions remain plus the protected latest execution of each task
    And the removed executions are the oldest
    And each remaining execution has exactly one record

  @CT-PER-19 @req:REQ-PER-010 @unit
  Scenario Outline: Interrupted compaction never damages the history log
    Given a history log with 1 200 executions
    And compaction is interrupted <when>
    When the history log is read
    Then it holds either all 1 200 executions or the complete compacted result
    And no line could not be read

    Examples:
      | when                                   |
      | before the new file is complete        |
      | after the new file is complete         |
      | while the old file is being replaced   |

  @CT-PER-13 @req:REQ-PER-011 @contract
  Scenario: A write failure does not stop monitoring
    Given the history log becomes unwritable
    When a task execution finishes
    Then the execution appears in the live state
    And history is reported as not being saved with the reason

  @CT-PER-17 @req:REQ-PER-011 @contract
  Scenario: Saving resumes when the history log is writable again
    Given history is not being saved because the history log was unwritable
    And one finished execution is waiting to be written
    When the history log becomes writable again
    Then the waiting execution is in the history log within 60 seconds
    And history is reported available

  @CT-PER-16 @req:REQ-PER-012 @contract
  Scenario: Startup restores state and closes interrupted runs
    Given the history log holds an execution of "backup" in progress from before the previous shutdown
    And no evidence of how it ended is available
    When Crontray starts
    Then the execution ends as result unknown with reason "monitoring interrupted"
    And that ending is appended to the history log
    And the latest concluded executions of all tasks are restored

  @CT-PER-15 @req:REQ-PER-013 @integration
  Scenario: Restoring a full history log is fast
    Given a history log holding 20 000 executions across 500 tasks
    When Crontray restores it
    Then the restore completes within 1 second

  @CT-PER-20 @req:REQ-PER-013 @integration
  Scenario: History pages are fast on a full history
    Given 20 000 restored executions across 500 tasks
    When a page of 50 executions filtered by result "failed" and the last 30 days is requested
    Then the page is returned within 20 milliseconds
```

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-PER-01 | REQ-PER-001 | unit | `ct_per_01_execution_round_trip` |
| CT-PER-02 | REQ-PER-001 | unit | `ct_per_02_unavailable_reasons_round_trip` |
| CT-PER-03 | REQ-PER-002 | unit | `ct_per_03_records_combine_latest_wins` |
| CT-PER-04 | REQ-PER-003 | unit | `ct_per_04_snapshots_changes_gaps_positions` |
| CT-PER-14 | REQ-PER-003 | unit | `ct_per_14_ack_survives_restart` |
| CT-PER-05 | REQ-PER-004 | unit | `ct_per_05_no_secrets_in_file` |
| CT-PER-06 | REQ-PER-005 | unit | `ct_per_06_duplicate_evidence_across_restart` |
| CT-PER-07 | REQ-PER-006 | unit | `ct_per_07_names_cannot_forge_records` |
| CT-PER-18 | REQ-PER-006 | unit | `ct_per_18_plain_text_line_format` |
| CT-PER-08 | REQ-PER-007 | unit | `ct_per_08_new_file_header_private` |
| CT-PER-09 | REQ-PER-007 | unit | `ct_per_09_unsupported_file_untouched` |
| CT-PER-10 | REQ-PER-008 | unit | `ct_per_10_unreadable_lines_skipped_counted` |
| CT-PER-11 | REQ-PER-009 | unit | `ct_per_11_retention_age_protects` |
| CT-PER-12 | REQ-PER-009 | unit | `ct_per_12_compaction_cap_one_record_each` |
| CT-PER-19 | REQ-PER-010 | unit | `ct_per_19_interrupted_compaction_safe` |
| CT-PER-13 | REQ-PER-011 | contract | `ct_per_13_write_failure_continues` |
| CT-PER-17 | REQ-PER-011 | contract | `ct_per_17_saving_resumes` |
| CT-PER-16 | REQ-PER-012 | contract | `ct_per_16_restore_and_close_interrupted` |
| CT-PER-15 | REQ-PER-013 | integration | `ct_per_15_restore_fast` |
| CT-PER-20 | REQ-PER-013 | integration | `ct_per_20_page_query_fast` |
