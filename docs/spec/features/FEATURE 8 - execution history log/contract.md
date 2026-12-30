# SECTION 3: CONTRACT - Execution history log

This contract proves what is written to the history log, what is never written, how records are encoded and read back, idempotence, version and damage handling, compaction and retention, safe positions, failure behavior, a history log changed by something else, restore, and performance. All scenarios use a real history log file in a temporary directory. It does not prove how history is browsed (Feature 10).

```gherkin
Feature: Execution history log

  @CT-PER-01 @req:REQ-PER-014 @unit
  Scenario: A finished execution is written completely
    Given a failed execution of "backup" on Linux by account "root" with start 02:00:01Z, end 02:04:10Z, exit status 2, and scheduler result "exit-code"
    When the execution is written to the history log and read back
    Then every field equals the original, including task name, scheduler kind, account, source system, start, end, exit status, result, and error information
    And its duration is 249 seconds

  @CT-PER-02 @req:REQ-PER-014 @unit
  Scenario: Unavailable values keep their reason in the history log
    Given an execution whose start is unavailable with reason "not provided" and whose account is unavailable with reason "permission required"
    When the execution is written to the history log and read back
    Then its start is unavailable with reason "not provided"
    And its account is unavailable with reason "permission required"
    And its duration is unavailable

  @CT-PER-21 @req:REQ-PER-014 @req:REQ-PER-016 @unit
  Scenario Outline: A value that is not known yet is not reported as unavailable
    Given <record> whose <value> is not known yet
    When it is written to the history log and read back
    Then its <value> is still not known yet
    And its <value> is not unavailable

    Examples:
      | record                                     | value       |
      | an execution of "backup" still in progress | end         |
      | an execution of "backup" still in progress | exit status |
      | a journal gap that is still open           | end         |

  @CT-PER-22 @req:REQ-PER-015 @unit
  Scenario: The records of one execution combine into its latest state
    Given the history log holds a record of execution "E1" of "backup.timer" in progress
    And a later record of "E1" that systemd reported as finished successfully
    When the history log is read
    Then exactly one execution with identifier "E1" exists
    And its result is confirmed success

  @CT-PER-23 @req:REQ-PER-015 @unit
  Scenario: A failure with exit status 0 stays a failure after a restart
    Given the history log holds an execution of "backup.timer" with exit status 0 that systemd ended with a timeout
    When the history log is read at the next start
    Then the result of the execution is failed with reason "timeout"

  @CT-PER-24 @req:REQ-PER-015 @unit
  Scenario: A recorded success without proof is not accepted
    Given a history record with a matching checksum says "backup.timer" was a confirmed success
    And its exit status and its systemd result are both unavailable
    When the history log is read
    Then the record is counted as a line that could not be read
    And no successful execution of "backup.timer" exists

  @CT-PER-04 @req:REQ-PER-016 @unit
  Scenario: Task snapshots, changes, gaps, and positions are read back
    Given a task snapshot, a task change "changed: schedule", a monitoring gap from 10:00Z to 10:30Z, and a journal position "s=abc" have been written
    When the history log is read
    Then all four are read back unchanged

  @CT-PER-14 @req:REQ-PER-016 @unit
  Scenario: Acknowledgements survive restart
    Given the failed execution of "backup" was acknowledged
    When the history log is read at the next start
    Then the execution is still acknowledged

  @CT-PER-25 @req:REQ-PER-016 @unit
  Scenario: A later record closes an open gap
    Given the history log holds the open journal gap "G1" from 10:00Z
    And a later record of "G1" that ends at 10:30Z
    When the history log is read
    Then exactly one journal gap exists, from 10:00Z to 10:30Z

  @CT-PER-26 @req:REQ-PER-017 @unit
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

  @CT-PER-27 @req:REQ-PER-017 @unit
  Scenario Outline: Text that equals a marker stays text
    Given an execution whose account is named "<text>"
    When the execution is written to the history log and read back
    Then its account is the text "<text>"

    Examples:
      | text                    |
      | -                       |
      | unavailable:hidden      |

  @CT-PER-18 @req:REQ-PER-017 @req:REQ-PER-022 @unit
  Scenario: The history log is plain text with one record per line
    Given a failed execution of "backup" with exit status 2 ended at 2026-11-30T02:04:10Z
    When the execution is written to the history log
    Then the last line of the file starts with "2026-11-30T02:04:10.000000Z execution "
    And that line contains "result=failed" and "exit=code:2"

  @CT-PER-28 @req:REQ-PER-018 @unit
  Scenario: A new history log gets a header and private permissions
    Given no history log exists
    When the history writer opens
    Then the first line of the history log is "# crontray history v1"
    And the file is readable and writable only by the current user

  @CT-PER-29 @req:REQ-PER-018 @unit
  Scenario: An interrupted creation leaves no unusable history log
    Given Crontray was killed while it was creating the first history log
    When Crontray starts again
    Then the first line of the history log is "# crontray history v1"
    And history is available

  @CT-PER-30 @req:REQ-PER-018 @unit
  Scenario: Creating the history log never replaces an existing file
    Given a file with the text "keep me" appears as the history log while Crontray is creating a new one
    When Crontray puts the new file in place
    Then the file with the text "keep me" is unchanged

  @CT-PER-31 @req:REQ-PER-018 @unit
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

  @CT-PER-59 @req:REQ-PER-018 @contract
  Scenario: A linked history log is not used
    Given the history log is a link to another file of the user
    When Crontray starts
    Then the other file is unchanged
    And history is reported unavailable with the reason
    And monitoring continues

  @CT-PER-32 @req:REQ-PER-019 @unit
  Scenario: Unreadable lines are skipped and counted
    Given a history log with 10 valid execution records, one line "garbage ==", and an incomplete last line
    When the history log is read
    Then exactly 10 executions are restored
    And history reports "2 history lines could not be read"

  @CT-PER-33 @req:REQ-PER-019 @unit
  Scenario: A careless edit of a line is detected
    Given a failed execution of "backup" whose saved result was changed to a success in a text editor
    When the history log is read
    Then the line is counted as a line that could not be read
    And no successful execution of "backup" exists

  @CT-PER-34 @req:REQ-PER-019 @contract
  Scenario: A damaged line is shown as a gap
    Given the history log holds a damaged line that starts with the time 2026-11-30T02:04:10Z
    When Crontray starts
    Then history shows a gap at 2026-11-30T02:04:10Z with reason "damaged history line"

  @CT-PER-35 @req:REQ-PER-020 @unit
  Scenario: A damaged later record takes back a success
    Given the history log holds execution "E1" of "backup" as a confirmed success
    And a later damaged line still names "E1"
    When the history log is read
    Then the result of "E1" is result unknown with reason "damaged history line"

  @CT-PER-36 @req:REQ-PER-020 @contract
  Scenario: An older success does not stand in for a damaged newer record
    Given "backup" and "sync" each have a confirmed success from 2026-11-29
    And a damaged line from 2026-11-30 still names the task "backup"
    When Crontray starts
    Then the latest result of "backup" is result unknown
    And the latest result of "sync" is confirmed success

  @CT-PER-37 @req:REQ-PER-021 @unit
  Scenario: A very long name is saved visibly shortened
    Given a task whose name is 20 000 letters long
    When an execution of that task is written to the history log and read back
    Then the name keeps its beginning and ends with "… (shortened)"
    And no line of the history log is longer than 16 KiB

  @CT-PER-38 @req:REQ-PER-021 @unit
  Scenario: Tasks whose shortened names are equal stay apart
    Given two tasks whose 20 000-letter names differ only in the last letter, each with one execution
    When the history log is read
    Then each of the two tasks has exactly one execution

  @CT-PER-39 @req:REQ-PER-022 @unit
  Scenario: A run recorded late takes its place by event time
    Given an execution of "backup" that ended on 2026-12-01 is in history
    And an execution of "backup" that ended on 2026-11-30 was recorded after it, on 2026-12-05
    When the history of "backup" is requested
    Then the execution of 2026-12-01 is listed before the execution of 2026-11-30

  @CT-PER-40 @req:REQ-PER-022 @unit
  Scenario: Executions that ended at the same time have a fixed order
    Given executions "E1" and "E2", with "E2" the greater identifier, both ended at 02:00:00Z
    And "E1" was recorded after "E2"
    When the history is requested
    Then "E2" is listed before "E1"

  @CT-PER-11 @req:REQ-PER-023 @unit
  Scenario: Retention removes old records but protects current ones
    Given a retention age of 30 days
    And task "backup" whose only concluded execution ended 45 days ago
    And task "sync" with executions ended 45 days ago and 2 days ago
    And an execution of "report" in progress since 40 days ago
    When compaction runs
    Then the execution of "sync" from 45 days ago is removed
    And the execution of "backup" from 45 days ago is kept as its latest concluded execution
    And the in-progress execution of "report" is kept

  @CT-PER-41 @req:REQ-PER-023 @unit
  Scenario: The oldest executions are trimmed as soon as the target is exceeded by 10 %
    Given a target of 20 000 executions and 22 000 stored concluded executions across 10 tasks
    When one more execution concludes
    Then exactly 20 000 executions remain
    And the removed executions are the 2 001 oldest

  @CT-PER-42 @req:REQ-PER-023 @unit
  Scenario: Latest conclusions are kept above the target
    Given a target of 1 000 executions and 1 200 current tasks with one concluded execution each
    When compaction runs
    Then all 1 200 executions remain

  @CT-PER-43 @req:REQ-PER-023 @unit
  Scenario: Compaction leaves one record per execution
    Given the history log holds 3 records of execution "E1", the last one failed
    When compaction runs
    Then the history log holds exactly one record of "E1", with result failed

  @CT-PER-44 @req:REQ-PER-023 @unit
  Scenario: A gap that stays open does not stop retention
    Given a retention age of 90 days and a journal gap open for 120 days
    And an execution of a removed task that ended 100 days ago
    When compaction runs
    Then the execution is removed
    And the journal gap is kept and still open

  @CT-PER-45 @req:REQ-PER-023 @unit
  Scenario: Compaction keeps the records that current state needs
    Given an acknowledged failure, a task change, and a saved journal position, all from yesterday
    When compaction runs
    Then the failure is still acknowledged
    And the task change and the journal position are still in the history log

  @CT-PER-19 @req:REQ-PER-024 @unit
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

  @CT-PER-46 @req:REQ-PER-024 @unit
  Scenario: The temporary file of an interrupted compaction is removed
    Given a compaction was interrupted and left its temporary file next to the history log
    When Crontray starts
    Then the temporary file no longer exists
    And every execution in the history log is restored

  @CT-PER-13 @req:REQ-PER-025 @contract
  Scenario: A write failure does not stop monitoring
    Given the history log becomes unwritable
    When a task execution finishes
    Then the execution appears in the live state
    And history is reported as not being saved with the reason

  @CT-PER-17 @req:REQ-PER-025 @contract
  Scenario: Saving resumes when the history log is writable again
    Given history is not being saved because the history log was unwritable
    And one finished execution is waiting to be written
    When the history log becomes writable again
    Then the waiting execution is in the history log within 60 seconds
    And history is reported available

  @CT-PER-47 @req:REQ-PER-025 @contract
  Scenario: A partial write does not damage the next record
    Given the disk became full halfway through saving execution "E1"
    When saving is retried after the disk has free space again
    Then "E1" and an execution "E2" that finished meanwhile are both read back from the history log
    And no line could not be read

  @CT-PER-48 @req:REQ-PER-025 @contract
  Scenario: The oldest waiting record is dropped at the limit
    Given the history log is unwritable and 10 000 records are waiting to be written
    When one more execution finishes
    Then 10 000 records are waiting, including the newest
    And history reports 1 dropped record

  @CT-PER-49 @req:REQ-PER-026 @contract
  Scenario: A crash cannot skip evidence that was not saved
    Given the saved journal position is at 02:00Z
    And Crontray was killed before it could save a run of "backup" that the journal reported at 03:00Z
    When Crontray starts again
    Then the run of 03:00Z is in history

  @CT-PER-50 @req:REQ-PER-026 @contract
  Scenario: Dropped evidence leaves a gap before the position moves on
    Given a journal run of "backup" from 02:00Z was dropped while the history log was unwritable
    When saving resumes with a journal position later than 02:00Z
    Then history shows a journal gap covering 02:00Z with reason "not saved"

  @CT-PER-51 @req:REQ-PER-027 @contract
  Scenario: Evidence damaged by a power cut is read again
    Given a power cut damaged the line of a "backup" run in the last saved batch
    And the position at the end of that batch is still readable
    And the journal still holds that run
    When Crontray starts
    Then the run of "backup" is in history exactly once

  @CT-PER-06 @req:REQ-PER-028 @unit
  Scenario: The same evidence recorded twice creates one execution
    Given an execution recorded from journal position "s=abc" is in the history log
    When an execution with the same journal position is recorded again with a new identifier after a restart
    Then exactly one execution exists for that evidence
    And the second recording reports a duplicate

  @CT-PER-52 @req:REQ-PER-029 @contract
  Scenario Outline: A deleted, emptied, or replaced history log is not refilled
    Given 40 executions are in history and the history log was <change> while Crontray runs
    When an execution of "backup" finishes
    Then the only execution in the history log is that one
    And the user is told that a new history log was started

    Examples:
      | change                   |
      | deleted                  |
      | emptied                  |
      | replaced by another file |

  @CT-PER-53 @req:REQ-PER-029 @contract
  Scenario: Old runs do not come back at the next start
    Given the history log was deleted while Crontray was running, and Crontray started a new one
    And the journal still holds runs of "backup" from before the deletion
    When Crontray starts again
    Then none of those runs is in history

  @CT-PER-54 @req:REQ-PER-031 @contract
  Scenario: The file found in place of the history log is kept
    Given the history log was replaced by a file with the text "my backup" while Crontray runs
    When an execution of "backup" finishes
    Then a file with the unchanged text "my backup" still exists in the Crontray directory
    And the user is told its name

  @CT-PER-55 @req:REQ-PER-030 @contract
  Scenario: Startup closes a run that was interrupted
    Given the history log holds an execution of "backup" in progress from before the previous shutdown
    And no evidence of how it ended is available
    When Crontray starts
    Then the execution ends as result unknown with reason "monitoring interrupted"
    And that ending is appended to the history log

  @CT-PER-56 @req:REQ-PER-030 @contract
  Scenario: Startup restores the latest result of each task
    Given the history log holds a failure of "backup" followed by a confirmed success, and a failure of "sync"
    When Crontray starts
    Then the latest result of "backup" is confirmed success
    And the latest result of "sync" is failed

  @CT-PER-57 @req:REQ-PER-013 @integration
  Scenario: Restoring a full history log is fast
    Given a history log holding 20 000 executions across 500 tasks
    When Crontray restores it
    Then the restore completes within 1 second

  @CT-PER-20 @req:REQ-PER-013 @integration
  Scenario: History pages are fast on a full history
    Given 20 000 restored executions across 500 tasks
    When a page of 50 executions filtered by result "failed" and the last 30 days is requested
    Then the page is returned within 20 milliseconds

  @CT-PER-60 @req:REQ-PER-014 @unit
  Scenario: A missed run needs no evidence reference
    Given a missed run of "backup" that was expected at 02:00:00Z and for which no evidence exists
    When it is written to the history log and read back
    Then its result is missed with expected time 02:00:00Z
    And it has no start and no evidence reference

  @CT-PER-61 @req:REQ-PER-020 @unit
  Scenario: A damaged earlier record does not take back a success
    Given a damaged line still names execution "E1" of "backup", from when it was in progress
    And a later readable record says "E1" is a confirmed success
    When the history log is read
    Then the result of "E1" is confirmed success
    And the latest result of "backup" is confirmed success

  @CT-PER-62 @req:REQ-PER-020 @unit
  Scenario: A damaged line that is not an execution changes no result
    Given the latest result of "backup" is a confirmed success from 2026-11-29
    And a damaged task change line from 2026-11-30 still names "backup"
    When the history log is read
    Then the latest result of "backup" is confirmed success

  @CT-PER-63 @req:REQ-PER-025 @contract
  Scenario: An incomplete last line does not damage the next record
    Given the history log ends in an incomplete line and could not be compacted when Crontray started
    When an execution of "backup" finishes after the history log can be compacted again
    Then that execution is read back from the history log
    And only 1 history line could not be read

  @CT-PER-64 @req:REQ-PER-027 @contract
  Scenario: Evidence damaged by two power cuts in a row is read again
    Given a power cut damaged a "backup" run in the last saved batch
    And a second power cut damaged the same run after it had been read and saved again
    And the journal still holds that run
    When Crontray starts
    Then the run of "backup" is in history exactly once

  @CT-PER-65 @req:REQ-PER-028 @unit
  Scenario: The same run reported by another source after a restart is not repeated
    Given the history log holds run "inv-7" of "backup.timer", recorded from the service manager
    When the journal reports run "inv-7" after a restart
    Then exactly one execution exists for run "inv-7"

  @CT-PER-66 @req:REQ-PER-029 @contract
  Scenario: Records waiting to be saved survive a deleted history log
    Given the disk is full and a finished execution of "backup" is waiting to be saved
    When the user deletes the history log to free space
    Then the execution of "backup" is in the new history log

  @CT-PER-67 @req:REQ-PER-032 @contract
  Scenario: An edited history log is read again
    Given 40 executions are in history while Crontray runs
    And the user broke the line of one of them with a program that keeps the file
    When an execution of "backup" finishes
    Then the other 39 executions and the new one are in history
    And history reports "1 history line could not be read"
    And no new history log was started

  @CT-PER-68 @req:REQ-PER-032 @contract
  Scenario: A line the user removed is not written back
    Given the user removed the line of a "sync" run from the history log with a program that keeps the file, while Crontray runs
    When an execution of "backup" finishes
    Then the run of "sync" is not in history
    And the run of "sync" is not in the history log

  @CT-PER-69 @req:REQ-PER-020 @contract
  Scenario: A damaged line still hides no failure after compaction
    Given "backup" has a confirmed success from 2026-11-29 and a damaged execution line from 2026-11-30 that names it
    And the history log was compacted at an earlier start
    When Crontray starts again
    Then the latest result of "backup" is result unknown

  @CT-PER-70 @req:REQ-PER-032 @contract
  Scenario: A result changed by an edit is shown without a restart
    Given the latest result of "backup" is a failure, after an older confirmed success, while Crontray runs
    And the user broke the line of that failure with a program that keeps the file
    When an execution of "sync" finishes
    Then the latest result of "backup" is result unknown

  @CT-PER-71 @req:REQ-PER-032 @contract
  Scenario: A run in progress stays in progress when the file is read again
    Given "backup" is running and the user edited the history log with a program that keeps the file
    When an execution of "sync" finishes
    Then "backup" is still running
    And no execution of "backup" is result unknown

  @CT-PER-72 @req:REQ-PER-032 @contract
  Scenario: Runs lost by saving an old copy leave a gap
    Given an editor opened the history log when its last journal position was at 02:00Z
    And a failure of "backup" and the journal position 03:00Z were saved after that
    And the editor then saved its old text in the same file
    When an execution of "sync" finishes
    Then history shows a closed journal gap from 02:00Z to 03:00Z with reason "history was edited"

  @CT-PER-73 @req:REQ-PER-018 @unit
  Scenario: An empty history log is replaced at startup
    Given the history log is a completely empty file
    When Crontray starts
    Then the first line of the history log is "# crontray history v1"
    And history is available

  @CT-PER-74 @req:REQ-PER-032 @contract
  Scenario: An edit made long ago does not prevent saving at exit
    Given the history log was edited with a program that keeps the file, 5 minutes ago
    And an execution of "backup" is waiting to be saved
    When the user chooses Exit
    Then the execution of "backup" is in the history log
    And the process ends with status 0

  @CT-PER-75 @req:REQ-PER-018 @req:REQ-PER-032 @contract
  Scenario: A file that lost its header while Crontray runs is left untouched
    Given the user replaced the text of the history log with "my notes" using a program that keeps the file
    When an execution of "backup" finishes
    Then the file still holds only "my notes"
    And history is reported unavailable with reason "not a Crontray history file"
    And the execution of "backup" appears in the live state

  @CT-PER-58 @req:REQ-PER-004 @unit
  Scenario: Secrets never reach the history log
    Given tasks and executions whose commands, environment values, and log bodies contain the marker "ZZSECRET42" have been recorded
    When the history log is closed
    Then the history log file bytes do not contain "ZZSECRET42"
```

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| CT-PER-03 | An execution updated in place | CT-PER-22 |
| CT-PER-05 | No secrets in database tables | CT-PER-58 |
| CT-PER-07 | Task names that look like SQL | CT-PER-26 |
| CT-PER-08 | A new database schema | CT-PER-28 |
| CT-PER-09 | A newer database | CT-PER-31 |
| CT-PER-10 | A corrupted database; later, unreadable lines | CT-PER-32 |
| CT-PER-12 | A maximum number of executions | CT-PER-41, CT-PER-42, CT-PER-43 |
| CT-PER-15 | Query time on a large database; later, restore time | CT-PER-20, CT-PER-57 |
| CT-PER-16 | Interrupted runs closed in a database | CT-PER-55, CT-PER-56 |

## Coverage
| Scenario | Requirements | Level | Test |
| --- | --- | --- | --- |
| CT-PER-01 | REQ-PER-014 | unit | `ct_per_01_execution_round_trip` |
| CT-PER-02 | REQ-PER-014 | unit | `ct_per_02_unavailable_reasons_round_trip` |
| CT-PER-21 | REQ-PER-014, REQ-PER-016 | unit | `ct_per_21_not_known_yet_is_not_unavailable` |
| CT-PER-22 | REQ-PER-015 | unit | `ct_per_22_records_combine_latest_wins` |
| CT-PER-23 | REQ-PER-015 | unit | `ct_per_23_timeout_with_exit_zero_stays_failed` |
| CT-PER-24 | REQ-PER-015 | unit | `ct_per_24_success_without_proof_rejected` |
| CT-PER-04 | REQ-PER-016 | unit | `ct_per_04_snapshots_changes_gaps_positions` |
| CT-PER-14 | REQ-PER-016 | unit | `ct_per_14_ack_survives_restart` |
| CT-PER-25 | REQ-PER-016 | unit | `ct_per_25_gap_closed_by_identifier` |
| CT-PER-26 | REQ-PER-017 | unit | `ct_per_26_names_cannot_forge_records` |
| CT-PER-27 | REQ-PER-017 | unit | `ct_per_27_marker_text_stays_text` |
| CT-PER-18 | REQ-PER-017, REQ-PER-022 | unit | `ct_per_18_plain_text_line_format` |
| CT-PER-28 | REQ-PER-018 | unit | `ct_per_28_new_file_header_private` |
| CT-PER-29 | REQ-PER-018 | unit | `ct_per_29_interrupted_creation` |
| CT-PER-30 | REQ-PER-018 | unit | `ct_per_30_creation_never_replaces` |
| CT-PER-31 | REQ-PER-018 | unit | `ct_per_31_unsupported_file_untouched` |
| CT-PER-59 | REQ-PER-018 | contract | `ct_per_59_linked_file_not_used` |
| CT-PER-32 | REQ-PER-019 | unit | `ct_per_32_unreadable_lines_skipped_counted` |
| CT-PER-33 | REQ-PER-019 | unit | `ct_per_33_edited_line_detected` |
| CT-PER-34 | REQ-PER-019 | contract | `ct_per_34_damaged_line_shown_as_gap` |
| CT-PER-35 | REQ-PER-020 | unit | `ct_per_35_damaged_revision_is_not_success` |
| CT-PER-36 | REQ-PER-020 | contract | `ct_per_36_damaged_line_hides_no_failure` |
| CT-PER-37 | REQ-PER-021 | unit | `ct_per_37_long_name_visibly_shortened` |
| CT-PER-38 | REQ-PER-021 | unit | `ct_per_38_similar_long_names_stay_apart` |
| CT-PER-39 | REQ-PER-022 | unit | `ct_per_39_late_backfill_keeps_event_order` |
| CT-PER-40 | REQ-PER-022 | unit | `ct_per_40_equal_times_ordered_by_identifier` |
| CT-PER-11 | REQ-PER-023 | unit | `ct_per_11_retention_age_protects` |
| CT-PER-41 | REQ-PER-023 | unit | `ct_per_41_trimmed_when_target_exceeded` |
| CT-PER-42 | REQ-PER-023 | unit | `ct_per_42_latest_conclusions_above_target` |
| CT-PER-43 | REQ-PER-023 | unit | `ct_per_43_one_record_per_execution` |
| CT-PER-44 | REQ-PER-023 | unit | `ct_per_44_open_gap_does_not_stop_retention` |
| CT-PER-45 | REQ-PER-023 | unit | `ct_per_45_current_state_survives_compaction` |
| CT-PER-19 | REQ-PER-024 | unit | `ct_per_19_interrupted_compaction_safe` |
| CT-PER-46 | REQ-PER-024 | unit | `ct_per_46_leftover_temporary_file_removed` |
| CT-PER-13 | REQ-PER-025 | contract | `ct_per_13_write_failure_continues` |
| CT-PER-17 | REQ-PER-025 | contract | `ct_per_17_saving_resumes` |
| CT-PER-47 | REQ-PER-025 | contract | `ct_per_47_partial_write_repaired_before_retry` |
| CT-PER-48 | REQ-PER-025 | contract | `ct_per_48_waiting_records_bounded` |
| CT-PER-49 | REQ-PER-026 | contract | `ct_per_49_position_never_passes_unsaved_evidence` |
| CT-PER-50 | REQ-PER-026 | contract | `ct_per_50_dropped_evidence_leaves_gap` |
| CT-PER-51 | REQ-PER-027 | contract | `ct_per_51_damaged_last_batch_read_again` |
| CT-PER-06 | REQ-PER-028 | unit | `ct_per_06_duplicate_evidence_across_restart` |
| CT-PER-52 | REQ-PER-029 | contract | `ct_per_52_deleted_or_replaced_starts_new_log` |
| CT-PER-53 | REQ-PER-029 | contract | `ct_per_53_new_log_not_refilled_from_sources` |
| CT-PER-54 | REQ-PER-031 | contract | `ct_per_54_found_file_kept` |
| CT-PER-55 | REQ-PER-030 | contract | `ct_per_55_interrupted_run_closed` |
| CT-PER-56 | REQ-PER-030 | contract | `ct_per_56_latest_conclusions_restored` |
| CT-PER-57 | REQ-PER-013 | integration | `ct_per_57_restore_fast` |
| CT-PER-20 | REQ-PER-013 | integration | `ct_per_20_page_query_fast` |
| CT-PER-60 | REQ-PER-014 | unit | `ct_per_60_missed_run_without_evidence` |
| CT-PER-61 | REQ-PER-020 | unit | `ct_per_61_damaged_earlier_record_keeps_success` |
| CT-PER-62 | REQ-PER-020 | unit | `ct_per_62_damaged_change_line_changes_no_result` |
| CT-PER-63 | REQ-PER-025 | contract | `ct_per_63_incomplete_last_line_repaired` |
| CT-PER-64 | REQ-PER-027 | contract | `ct_per_64_batch_damaged_twice_read_again` |
| CT-PER-65 | REQ-PER-028 | unit | `ct_per_65_same_run_from_other_source` |
| CT-PER-66 | REQ-PER-029 | contract | `ct_per_66_waiting_records_survive_deletion` |
| CT-PER-67 | REQ-PER-032 | contract | `ct_per_67_edited_file_read_again` |
| CT-PER-68 | REQ-PER-032 | contract | `ct_per_68_removed_line_not_written_back` |
| CT-PER-69 | REQ-PER-020 | contract | `ct_per_69_damaged_line_survives_compaction` |
| CT-PER-70 | REQ-PER-032 | contract | `ct_per_70_edited_result_shown_at_once` |
| CT-PER-71 | REQ-PER-032 | contract | `ct_per_71_running_execution_survives_reread` |
| CT-PER-72 | REQ-PER-032 | contract | `ct_per_72_lost_tail_leaves_gap` |
| CT-PER-73 | REQ-PER-018 | unit | `ct_per_73_empty_file_replaced_at_startup` |
| CT-PER-74 | REQ-PER-032 | contract | `ct_per_74_old_edit_saved_at_exit` |
| CT-PER-75 | REQ-PER-018, REQ-PER-032 | contract | `ct_per_75_lost_header_left_untouched` |
| CT-PER-58 | REQ-PER-004 | unit | `ct_per_58_no_secrets_in_file` |
