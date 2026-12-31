//! Turns what Task Scheduler says about a task into the common model. Reads
//! nothing itself.

use jiff::{SignedDuration, civil::date, tz::TimeZone};

use super::result_codes::interpret;
use crate::{
    core::clock::UtcTimestamp,
    scheduler::models::{
        Availability, DefinitionFingerprint, EnabledState, InvalidTaskId, NextRun,
        PlatformMetadata, Schedule, ScheduleKind, ScheduledTask, SchedulerKind, SensitiveText,
        SourceLocation, TaskId, TaskName, TaskScope, Unavailable, WinMeta,
    },
};

/// A task as Task Scheduler reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskFacts {
    /// From the root folder, such as `\Vendor\Updater`.
    pub path: String,
    pub name: String,
    pub enabled: bool,
    pub running: bool,
    /// Days since 1899-12-30 on the local clock, as are all its dates.
    pub last_run: f64,
    pub next_run: f64,
    pub last_result: u32,
    pub missed_runs: u32,
    /// `None` when the user may see the task but not its definition.
    pub definition: Option<DefinitionFacts>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefinitionFacts {
    pub description: String,
    pub author: String,
    /// The user or group it runs as.
    pub account: String,
    pub hidden: bool,
    pub triggers: Vec<TriggerFacts>,
    pub actions: Vec<ActionFacts>,
    /// Of the whole definition, which itself is not kept.
    pub fingerprint: DefinitionFingerprint,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TriggerFacts {
    pub kind: TriggerKind,
    /// ISO 8601, on the local clock unless it names an offset. May be empty.
    pub start: String,
    pub enabled: bool,
    /// ISO 8601 duration between repetitions. Empty without any.
    pub repeat_every: String,
}

/// Days and months are bits, starting with Sunday, the 1st and January.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TriggerKind {
    Once,
    Daily { every: i16 },
    Weekly { every: i16, days: i16 },
    Monthly { days: i32, months: i16 },
    MonthlyByWeekday,
    Boot,
    Logon,
    Idle,
    Event,
    Registration,
    SessionChange,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActionFacts {
    Program {
        path: SensitiveText,
        arguments: SensitiveText,
    },
    /// Anything else, by the name to show.
    Other(&'static str),
}

/// Tasks from every folder are in one tree, which belongs to the system.
pub fn task_id(path: &str) -> Result<TaskId, InvalidTaskId> {
    TaskId::new(SchedulerKind::WindowsTaskScheduler, "system", path)
}

/// `zone` is the zone of the computer.
pub fn map_task(facts: TaskFacts, zone: &TimeZone) -> Result<ScheduledTask, InvalidTaskId> {
    let id = task_id(&facts.path)?;
    let restricted = || Unavailable::PermissionRequired { hint: None };
    let folder = facts
        .path
        .rsplit_once('\\')
        .map_or("", |(folder, _)| folder);
    let source = SourceLocation(if folder.is_empty() { "\\" } else { folder }.into());

    let mut task = ScheduledTask {
        id,
        kind: SchedulerKind::WindowsTaskScheduler,
        scope: TaskScope::System,
        name: TaskName {
            text: facts.name,
            derived: false,
        },
        description: Availability::Unavailable(restricted()),
        owner: Availability::Unavailable(restricted()),
        command: Availability::Unavailable(restricted()),
        arguments: Availability::Unavailable(restricted()),
        environment_names: Vec::new(),
        schedule: Schedule {
            expression: "Permission required".into(),
            kind: ScheduleKind::Unknown,
            time_zone: Availability::not_provided(),
        },
        enabled: Availability::Known(if facts.enabled {
            EnabledState::Enabled
        } else {
            EnabledState::Disabled
        }),
        last_run: instant(facts.last_run, zone).into(),
        next_run: instant(facts.next_run, zone)
            .map(|at| NextRun {
                at,
                approximate: false,
            })
            .into(),
        source,
        fingerprint: DefinitionFingerprint::of([]),
        metadata: PlatformMetadata::Mock,
    };
    let mut meta = WinMeta {
        path: facts.path,
        author: Availability::Unavailable(restricted()),
        hidden: false,
        missed_runs: facts.missed_runs,
        other_actions: Vec::new(),
        last_result: interpret(facts.last_result),
    };

    if let Some(definition) = facts.definition {
        let text = |text: String| Availability::from(Some(text).filter(|text| !text.is_empty()));
        task.description = text(definition.description);
        task.owner = text(definition.account);
        task.schedule = schedule(&definition.triggers, zone);
        task.fingerprint = definition.fingerprint;
        meta.author = text(definition.author);
        meta.hidden = definition.hidden;

        let mut programs = Vec::new();
        for action in definition.actions {
            match action {
                ActionFacts::Program { path, arguments } => programs.push((path, arguments)),
                ActionFacts::Other(kind) => meta.other_actions.push(kind),
            }
        }
        // The arguments keep the other programs of the task, in order.
        let mut programs = programs.into_iter();
        let first = programs.next();
        let mut arguments: Vec<_> = first.iter().map(|(_, args)| args.clone()).collect();
        arguments.extend(programs.flat_map(|(path, args)| [path, args]));
        arguments.retain(|text| !text.reveal().is_empty());
        task.command = first.map(|(path, _)| path).into();
        task.arguments = Availability::Known(arguments);
    }
    task.metadata = PlatformMetadata::Windows(meta);

    Ok(task)
}

/// The instant of a date on the clock of `zone`. `None` for the placeholders of
/// a task that never ran (1999-11-30) and of one without a next run
/// (1899-12-30): both are before this version of Task Scheduler existed.
///
/// When clocks are set back, an hour happens twice and the date does not say
/// which one it means; this takes the first.
pub fn instant(days: f64, zone: &TimeZone) -> Option<UtcTimestamp> {
    /// 2000-01-01.
    const FIRST_REAL_DAY: f64 = 36526.0;
    const SECONDS_PER_DAY: f64 = 86400.0;

    // Neither holds for a value that is not a number.
    let days = Some(days).filter(|days| *days >= FIRST_REAL_DAY)?;
    let seconds = SignedDuration::try_from_secs_f64((days * SECONDS_PER_DAY).round()).ok()?;
    let local = date(1899, 12, 30)
        .at(0, 0, 0, 0)
        .checked_add(seconds)
        .ok()?;
    let zoned = local.to_zoned(zone.clone()).ok()?;

    Some(UtcTimestamp::new(zoned.timestamp()))
}

fn schedule(triggers: &[TriggerFacts], zone: &TimeZone) -> Schedule {
    let text: Vec<_> = triggers.iter().map(describe).collect();

    Schedule {
        expression: if text.is_empty() {
            "On demand".into()
        } else {
            text.join("; ")
        },
        kind: triggers
            .first()
            .map_or(ScheduleKind::OnDemand, |trigger| match trigger.kind {
                TriggerKind::Once
                | TriggerKind::Daily { .. }
                | TriggerKind::Weekly { .. }
                | TriggerKind::Monthly { .. }
                | TriggerKind::MonthlyByWeekday => ScheduleKind::Calendar,
                TriggerKind::Boot => ScheduleKind::Boot,
                TriggerKind::Logon
                | TriggerKind::Idle
                | TriggerKind::Event
                | TriggerKind::Registration
                | TriggerKind::SessionChange
                | TriggerKind::Other => ScheduleKind::OnDemand,
            }),
        time_zone: zone.iana_name().map(str::to_owned).into(),
    }
}

/// A trigger in words.
fn describe(trigger: &TriggerFacts) -> String {
    let at = clock_time(&trigger.start);
    let mut text = match trigger.kind {
        TriggerKind::Once => match trigger.start.get(..10) {
            Some(day) => format!("Once on {day}{at}"),
            None => "Once".into(),
        },
        TriggerKind::Daily { every: ..=1 } => format!("Daily{at}"),
        TriggerKind::Daily { every } => format!("Every {every} days{at}"),
        TriggerKind::Weekly { every, days } => {
            const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let days = selected(days.into(), DAYS).join(", ");
            match every {
                ..=1 => format!("Weekly on {days}{at}"),
                _ => format!("Every {every} weeks on {days}{at}"),
            }
        }
        TriggerKind::Monthly { days, months } => {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let days: [_; 31] = std::array::from_fn(|day| {
                let set = days & (1 << day) != 0;
                set.then(|| (day + 1).to_string())
            });
            let days: Vec<_> = days.into_iter().flatten().collect();
            let days = if days.is_empty() {
                "the last day".into()
            } else {
                format!("day {}", days.join(", "))
            };
            let months = selected(months.into(), MONTHS);
            if months.len() == MONTHS.len() {
                format!("Monthly on {days}{at}")
            } else {
                format!("On {days} of {}{at}", months.join(", "))
            }
        }
        TriggerKind::MonthlyByWeekday => format!("Monthly on certain weekdays{at}"),
        TriggerKind::Boot => "At startup".into(),
        TriggerKind::Logon => "At sign-in".into(),
        TriggerKind::Idle => "When the computer is idle".into(),
        TriggerKind::Event => "On an event".into(),
        TriggerKind::Registration => "When created or changed".into(),
        TriggerKind::SessionChange => "On lock, unlock or connection".into(),
        TriggerKind::Other => "On a system trigger".into(),
    };
    if !trigger.repeat_every.is_empty() {
        text += &format!(", then every {}", duration(&trigger.repeat_every));
    }
    if !trigger.enabled {
        text += " (off)";
    }

    text
}

/// ` at 02:30`, or nothing when the start names no time.
fn clock_time(start: &str) -> String {
    match start.get(11..16) {
        Some(time) if start.ends_with('Z') => format!(" at {time} UTC"),
        Some(time) => format!(" at {time}"),
        None => String::new(),
    }
}

fn selected<const N: usize>(bits: i32, names: [&'static str; N]) -> Vec<&'static str> {
    names
        .into_iter()
        .enumerate()
        .filter(|(bit, _)| bits & (1 << bit) != 0)
        .map(|(_, name)| name)
        .collect()
}

/// `PT1H30M` as `1h 30m`. What cannot be read is shown as it is.
fn duration(iso: &str) -> String {
    match iso.parse::<jiff::Span>() {
        Ok(span) => format!("{span:#}"),
        Err(_) => iso.into(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::scheduler::models::{ResultMeaning, tests::instant as utc};

    /// 2026-03-01 is day 46082 of these dates.
    pub(crate) const FIRST_OF_MARCH: f64 = 46082.0;
    /// 02:30, in parts of a day.
    pub(crate) const HALF_PAST_TWO: f64 = 2.5 / 24.0;

    pub(crate) fn definition() -> DefinitionFacts {
        DefinitionFacts {
            description: String::new(),
            author: "Ana".into(),
            account: "SYSTEM".into(),
            hidden: false,
            triggers: vec![trigger(TriggerKind::Daily { every: 1 })],
            actions: vec![ActionFacts::Program {
                path: SensitiveText::new(r"C:\Tools\backup.exe"),
                arguments: SensitiveText::new("--key K1"),
            }],
            fingerprint: DefinitionFingerprint::of(["definition"]),
        }
    }

    /// `\Backup`, which succeeded on 2026-03-01 at 02:30 and runs daily.
    pub(crate) fn backup() -> TaskFacts {
        TaskFacts {
            path: r"\Backup".into(),
            name: "Backup".into(),
            enabled: true,
            running: false,
            last_run: FIRST_OF_MARCH + HALF_PAST_TWO,
            next_run: FIRST_OF_MARCH + 1.0 + HALF_PAST_TWO,
            last_result: 0,
            missed_runs: 0,
            definition: Some(definition()),
        }
    }

    fn trigger(kind: TriggerKind) -> TriggerFacts {
        TriggerFacts {
            kind,
            start: "2026-01-05T02:30:00".into(),
            enabled: true,
            repeat_every: String::new(),
        }
    }

    fn windows(task: &ScheduledTask) -> &WinMeta {
        match &task.metadata {
            PlatformMetadata::Windows(meta) => meta,
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn ct_win_03_task_mapping() {
        let task = map_task(backup(), &TimeZone::UTC).unwrap();

        assert_eq!(task.id.as_str(), r"windows_task:system:\Backup");
        assert_eq!(task.schedule.expression, "Daily at 02:30");
        assert!(!format!("{task:?}").contains("backup.exe"));
        assert_eq!(task.owner, Availability::Known("SYSTEM".into()));
        assert_eq!(task.description, Availability::not_provided());
        assert_eq!(
            task.last_run,
            Availability::Known(utc("2026-03-01T02:30:00Z"))
        );
        let next = task.next_run.known().unwrap();
        assert_eq!(next.at, utc("2026-03-02T02:30:00Z"));
        assert_eq!(windows(&task).missed_runs, 0);
        assert_eq!(windows(&task).last_result.meaning, ResultMeaning::Success);
    }

    #[test]
    fn ct_win_14_no_xml_or_secrets() {
        let secret = ActionFacts::Program {
            path: SensitiveText::new("tool.exe"),
            arguments: SensitiveText::new("/password ZZSECRET42"),
        };
        let facts = TaskFacts {
            definition: Some(DefinitionFacts {
                actions: vec![secret.clone(), secret],
                ..definition()
            }),
            ..backup()
        };
        assert!(!format!("{facts:?}").contains("ZZSECRET42"));

        let task = map_task(facts, &TimeZone::UTC).unwrap();

        for output in [format!("{task:?}"), toml::to_string(&task).unwrap()] {
            assert!(!output.contains("ZZSECRET42"), "{output}");
            assert!(!output.contains("<Task"), "{output}");
        }
        let arguments = task.arguments.known().unwrap();
        assert_eq!(arguments[0].reveal(), "/password ZZSECRET42");
    }

    #[test]
    fn ct_win_15_placeholder_dates() {
        let facts = TaskFacts {
            last_run: 36494.0,
            last_result: 0x41303,
            next_run: 0.0,
            ..backup()
        };

        let task = map_task(facts, &TimeZone::UTC).unwrap();

        assert_eq!(task.last_run, Availability::not_provided());
        assert_eq!(task.next_run, Availability::not_provided());
        assert_eq!(windows(&task).last_result.meaning, ResultMeaning::NeverRun);
    }

    #[test]
    fn dates_are_on_the_clock_of_the_computer() {
        let zone = TimeZone::get("America/Sao_Paulo").unwrap();

        let at = instant(FIRST_OF_MARCH + HALF_PAST_TWO, &zone);

        assert_eq!(at, Some(utc("2026-03-01T05:30:00Z")));
        assert_eq!(instant(f64::NAN, &zone), None);
        assert_eq!(instant(f64::INFINITY, &zone), None);
    }

    #[test]
    fn a_task_without_a_readable_definition_says_so() {
        let facts = TaskFacts {
            definition: None,
            ..backup()
        };

        let task = map_task(facts, &TimeZone::UTC).unwrap();

        let restricted = Unavailable::PermissionRequired { hint: None };
        assert_eq!(task.owner, Availability::Unavailable(restricted));
        assert!(task.last_run.known().is_some());
    }

    #[test]
    fn triggers_in_words() {
        let every_month = 0b1111_1111_1111;
        for (kind, expected) in [
            (TriggerKind::Once, "Once on 2026-01-05 at 02:30"),
            (TriggerKind::Daily { every: 3 }, "Every 3 days at 02:30"),
            (
                TriggerKind::Weekly {
                    every: 1,
                    days: 0b10_1010,
                },
                "Weekly on Mon, Wed, Fri at 02:30",
            ),
            (
                TriggerKind::Monthly {
                    days: 0b100_0000_0000_0001,
                    months: every_month,
                },
                "Monthly on day 1, 15 at 02:30",
            ),
            (
                TriggerKind::Monthly { days: 0, months: 1 },
                "On the last day of Jan at 02:30",
            ),
            (TriggerKind::Boot, "At startup"),
            (TriggerKind::Logon, "At sign-in"),
        ] {
            assert_eq!(describe(&trigger(kind)), expected);
        }

        let repeated = TriggerFacts {
            repeat_every: "PT1H30M".into(),
            enabled: false,
            ..trigger(TriggerKind::Daily { every: 1 })
        };
        assert_eq!(
            describe(&repeated),
            "Daily at 02:30, then every 1h 30m (off)"
        );
        assert_eq!(schedule(&[], &TimeZone::UTC).expression, "On demand");
    }
}
