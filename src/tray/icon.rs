//! The icon and the tooltip of each status.

use crate::{
    monitor::{state::MonitorSnapshot, status::StatusLevel},
    scheduler::models::TaskStatus,
    ui::labels,
};

/// How many failed tasks the tooltip names.
const NAMED_FAILURES: usize = 3;
/// Samples per side of a pixel, for smooth edges.
const SAMPLES: u32 = 4;

/// Points of a line, in parts of the icon's size.
type Line = &'static [(f32, f32)];

/// What tells the statuses apart without their color.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mark {
    Dash,
    Cross,
    Clock,
    Check,
}

impl Mark {
    pub fn of(level: StatusLevel) -> Self {
        match level {
            StatusLevel::Gray => Self::Dash,
            StatusLevel::Red => Self::Cross,
            StatusLevel::Yellow => Self::Clock,
            StatusLevel::Green => Self::Check,
        }
    }

    fn lines(self) -> &'static [Line] {
        match self {
            Self::Dash => &[&[(0.28, 0.5), (0.72, 0.5)]],
            Self::Cross => &[&[(0.33, 0.33), (0.67, 0.67)], &[(0.67, 0.33), (0.33, 0.67)]],
            Self::Clock => &[&[(0.5, 0.22), (0.5, 0.52), (0.7, 0.64)]],
            Self::Check => &[&[(0.27, 0.52), (0.44, 0.69), (0.74, 0.35)]],
        }
    }
}

/// The colors of the disc and of the mark on it.
fn colors(level: StatusLevel) -> ([u8; 3], [u8; 3]) {
    const WHITE: [u8; 3] = [255, 255, 255];
    match level {
        StatusLevel::Gray => ([110, 118, 129], WHITE),
        StatusLevel::Red => ([209, 36, 47], WHITE),
        StatusLevel::Yellow => ([240, 180, 20], [40, 30, 0]),
        StatusLevel::Green => ([38, 140, 60], WHITE),
    }
}

/// Draws the icon as rows of red, green, blue and alpha, from the top, so that
/// it is sharp at every size.
pub fn render(level: StatusLevel, size: u32) -> Vec<u8> {
    let (disc, mark) = colors(level);
    let lines = Mark::of(level).lines();
    let all = SAMPLES * SAMPLES;
    let at = |pixel: u32, sample: u32| {
        (pixel as f32 + (sample as f32 + 0.5) / SAMPLES as f32) / size as f32
    };

    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut inside, mut marked) = (0, 0);
            for sample in 0..all {
                let point = (at(x, sample % SAMPLES), at(y, sample / SAMPLES));
                if distance(point, (0.5, 0.5)) <= 0.49 {
                    inside += 1;
                    marked += u32::from(is_on(lines, point));
                }
            }
            for channel in 0..3 {
                let (disc, mark) = (u32::from(disc[channel]), u32::from(mark[channel]));
                let mixed = (disc * (inside - marked) + mark * marked).checked_div(inside);
                pixels.push(mixed.unwrap_or(0) as u8);
            }
            pixels.push((inside * 255 / all) as u8);
        }
    }

    pixels
}

fn is_on(lines: &[Line], point: (f32, f32)) -> bool {
    /// Half of the width of a line.
    const HALF_WIDTH: f32 = 0.065;

    lines
        .iter()
        .flat_map(|line| line.windows(2))
        .any(|ends| distance_to_segment(point, ends[0], ends[1]) <= HALF_WIDTH)
}

fn distance(one: (f32, f32), other: (f32, f32)) -> f32 {
    (one.0 - other.0).hypot(one.1 - other.1)
}

fn distance_to_segment(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let along = ((point.0 - from.0) * dx + (point.1 - from.1) * dy) / (dx * dx + dy * dy);
    let along = along.clamp(0.0, 1.0);

    distance(point, (from.0 + along * dx, from.1 + along * dy))
}

/// The status in words. The names of tasks come last, as a host may cut the
/// text.
pub fn tooltip(monitor: &MonitorSnapshot) -> String {
    let overall = &monitor.overall;
    let mut lines = vec![format!("Crontray: {}", labels::overall(overall))];
    lines.extend(labels::counts(&overall.counts));
    lines.extend(labels::limitations(overall));

    let failed: Vec<_> = monitor
        .tasks
        .iter()
        .filter(|view| view.status == TaskStatus::LastFailed)
        .map(|view| view.entry.task.name.text.as_str())
        .collect();
    if !failed.is_empty() {
        let mut names = failed[..failed.len().min(NAMED_FAILURES)].join(", ");
        if failed.len() > NAMED_FAILURES {
            names += &format!(" and {} more", failed.len() - NAMED_FAILURES);
        }
        lines.push(names);
    }

    lines.join("\n")
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{collections::HashSet, sync::Arc};

    use super::*;
    use crate::{
        monitor::{
            state::TaskView,
            status::{
                MonitorFlags, OverallStatus,
                tests::{provider, view},
            },
        },
        scheduler::capabilities::{Capability, ProviderHealth},
    };

    pub(crate) fn degraded(tasks: Vec<TaskView>) -> MonitorSnapshot {
        let providers = provider(ProviderHealth::Degraded {
            missing: vec![Capability::ExitStatus],
        });

        MonitorSnapshot {
            overall: OverallStatus::derive(&tasks, &providers, MonitorFlags::default()),
            tasks: Arc::from(tasks),
            providers,
            refreshing: false,
        }
    }

    #[test]
    fn ct_try_04_distinct_shapes_all_sizes() {
        const LEVELS: [StatusLevel; 4] = [
            StatusLevel::Gray,
            StatusLevel::Red,
            StatusLevel::Yellow,
            StatusLevel::Green,
        ];
        assert_eq!(
            LEVELS.map(Mark::of),
            [Mark::Dash, Mark::Cross, Mark::Clock, Mark::Check]
        );

        for size in [16, 22, 24, 32, 48] {
            // Which pixels belong to the mark, whatever its color.
            let shapes: HashSet<Vec<bool>> = LEVELS
                .map(|level| {
                    let pixels = render(level, size);
                    assert_eq!(pixels.len(), (size * size * 4) as usize);
                    let (_, mark) = colors(level);
                    pixels.chunks(4).map(|p| p[..3] == mark).collect()
                })
                .into();
            assert_eq!(shapes.len(), LEVELS.len(), "{size}");
            assert!(shapes.iter().all(|shape| shape.contains(&true)), "{size}");
        }
    }

    #[test]
    fn ct_try_05_tooltip_content() {
        let monitor = degraded(vec![
            view("backup", TaskStatus::LastFailed),
            view("sync", TaskStatus::LastFailed),
            view("report", TaskStatus::Running),
        ]);

        let text = tooltip(&monitor);

        assert_eq!(
            text,
            "Crontray: failed\n2 failed · 1 running\nLimited: Mock scheduler\nbackup, sync"
        );
    }

    #[test]
    fn a_long_list_of_failures_is_cut() {
        let names = ["a", "b", "c", "d", "e"];
        let failed = names.map(|name| view(name, TaskStatus::LastFailed));

        let text = tooltip(&degraded(failed.into()));

        assert!(text.ends_with("\na, b, c and 2 more"), "{text}");
    }

    #[test]
    fn ct_try_13_plain_text_rendering() {
        let name = "R&amp;D &lt;nightly&gt;";
        let monitor = degraded(vec![view(name, TaskStatus::LastFailed)]);

        assert!(tooltip(&monitor).contains(name));
    }
}
