use std::collections::{HashMap, HashSet};

use chrono::DateTime;

use super::turn_changes::absolute;

/// Recorded facts for one completed tool call, in the Workspace's order for its Turn.
#[derive(Default)]
pub struct TurnScreenshotStep {
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub edited_files: Vec<String>,
    pub screenshots: Vec<TurnScreenshot>,
}

impl TurnScreenshotStep {
    pub fn edit_time(
        started_at: Option<&str>,
        duration_ms: Option<i64>,
    ) -> (Option<i64>, Option<i64>) {
        let start = started_at
            .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
            .map(|time| time.timestamp_millis());
        let end = start
            .zip(duration_ms.filter(|duration| *duration >= 0))
            .and_then(|(start, duration)| start.checked_add(duration));
        (start, end)
    }
}

pub struct TurnScreenshot {
    pub id: String,
    pub observed: bool,
    pub page_id: Option<String>,
    pub viewport: Option<[u16; 2]>,
    pub theme: Option<String>,
    pub captured_at_ms: Option<i64>,
}

#[derive(Debug)]
pub struct TurnScreenshotReport {
    pub pictures: Vec<String>,
    pub before: Option<String>,
    pub after: String,
    pub changed_since: usize,
}

impl TurnScreenshot {
    fn same_page(&self, other: &Self) -> bool {
        self.page_id.is_some()
            && self.page_id == other.page_id
            && self.viewport.is_some()
            && self.viewport == other.viewport
            && self.theme.is_some()
            && self.theme == other.theme
    }
}

/// Before and After are a claim about both capture identity and the Turn's edit order.
pub fn turn_screenshots(
    folder: &str,
    steps: &[TurnScreenshotStep],
) -> Option<TurnScreenshotReport> {
    let mut seen = HashSet::new();
    let looks: Vec<_> = steps
        .iter()
        .enumerate()
        .flat_map(|(order, step)| step.screenshots.iter().map(move |picture| (order, picture)))
        .filter(|(_, picture)| seen.insert(picture.id.as_str()))
        .collect();
    let observed: Vec<_> = looks
        .iter()
        .copied()
        .filter(|(_, picture)| picture.observed)
        .collect();
    let &(last_order, last) = observed.last()?;
    let folder_key = file_key("", folder);
    let mut changes = HashMap::new();
    let mut first_edit = None;
    for (order, step) in steps.iter().enumerate() {
        for path in step.edited_files.iter().filter(|path| !path.is_empty()) {
            first_edit.get_or_insert(order);
            let key = file_key(folder, path);
            let local = key
                .strip_prefix(folder_key.trim_end_matches('/'))
                .and_then(|path| path.strip_prefix('/'))
                .unwrap_or(&key);
            if !test_path(local) {
                changes.insert(key, order);
            }
        }
    }
    let times = observed.iter().filter_map(|(_, shot)| shot.captured_at_ms);
    let chronological = times
        .clone()
        .zip(times.skip(1))
        .all(|(first, second)| first <= second);
    let before = first_edit
        .filter(|_| chronological)
        .filter(|first| {
            *first < last_order && looks.last().is_some_and(|(_, shot)| shot.id == last.id)
        })
        .and_then(|first| {
            observed
                .iter()
                .rev()
                .filter(|(order, _)| *order < first)
                .find(|(order, shot)| {
                    shot.same_page(last) && certain_order(steps, *order, shot, last_order, last)
                })
                .map(|(_, picture)| picture.id.clone())
        });
    Some(TurnScreenshotReport {
        pictures: observed
            .into_iter()
            .map(|(_, picture)| picture.id.clone())
            .collect(),
        before,
        after: last.id.clone(),
        changed_since: changes
            .values()
            .filter(|&&order| order > last_order)
            .count(),
    })
}

fn certain_order(
    steps: &[TurnScreenshotStep],
    before_order: usize,
    before: &TurnScreenshot,
    after_order: usize,
    after: &TurnScreenshot,
) -> bool {
    let before_time = before.captured_at_ms.or(steps[before_order].started_at);
    let after_time = after.captured_at_ms.or(steps[after_order].started_at);
    if before_time
        .zip(after_time)
        .is_some_and(|(before, after)| before > after)
        || before
            .captured_at_ms
            .zip(after.captured_at_ms)
            .is_some_and(|(before, after)| before >= after)
    {
        return false;
    }
    steps
        .iter()
        .enumerate()
        .filter(|(_, step)| !step.edited_files.is_empty())
        .all(|(order, edit)| {
            if order < after_order {
                // When the camera supplied a timestamp, an unknown edit end cannot prove that the camera followed it.
                (after.captured_at_ms.is_none() || edit.ended_at.is_some())
                    && (before.captured_at_ms.is_none() || edit.started_at.is_some())
                    && edit
                        .ended_at
                        .zip(after_time)
                        .is_none_or(|(end, after)| end < after)
                    && before_time
                        .zip(edit.started_at)
                        .is_none_or(|(before, start)| before < start)
            } else {
                edit.started_at
                    .zip(after_time)
                    .is_none_or(|(start, after)| after < start)
            }
        })
}

fn file_key(folder: &str, path: &str) -> String {
    let path = absolute(path, folder).replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." if parts
                .last()
                .is_some_and(|&part| !matches!(part, "" | "..") && !part.ends_with(':')) =>
            {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn test_path(path: &str) -> bool {
    let named_test = |part: &str| {
        matches!(
            part.to_ascii_lowercase().as_str(),
            "test" | "tests" | "spec" | "specs"
        )
    };
    path.split('/').any(|name| {
        name.eq_ignore_ascii_case("__tests__")
            || name.split(['.', '-', '_']).any(named_test)
            || name.rsplit_once('.').is_some_and(|(stem, extension)| {
                !extension.is_empty()
                    && ["Test", "Tests", "Spec", "Specs"]
                        .iter()
                        .any(|suffix| stem.ends_with(suffix))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(id: &str, at: Option<i64>) -> TurnScreenshotStep {
        TurnScreenshotStep {
            screenshots: vec![TurnScreenshot {
                id: id.to_owned(),
                observed: true,
                page_id: Some("page".to_owned()),
                viewport: Some([640, 360]),
                theme: Some("light".to_owned()),
                captured_at_ms: at,
            }],
            ..TurnScreenshotStep::default()
        }
    }

    fn edit(path: &str, start: i64, end: Option<i64>) -> TurnScreenshotStep {
        TurnScreenshotStep {
            started_at: Some(start),
            ended_at: end,
            edited_files: vec![path.to_owned()],
            ..TurnScreenshotStep::default()
        }
    }

    #[test]
    fn turn_screenshots_pair_verified_looks_and_count_canonical_non_test_paths() {
        let report = turn_screenshots(
            "C:/test/project",
            &[
                look("before", Some(100)),
                edit("tests/setup.ts", 110, Some(120)),
                look("after", Some(130)),
                edit("src/app.ts", 140, Some(150)),
                edit(r"src\.\app.ts", 160, Some(170)),
                edit("src/../src/app.ts", 180, Some(190)),
                edit("tests/app.ts", 200, Some(210)),
                edit("src/AppTest.ts", 220, Some(230)),
            ],
        )
        .unwrap();
        assert_eq!(report.pictures, ["before", "after"]);
        assert_eq!(report.before.as_deref(), Some("before"));
        assert_eq!(report.after, "after");
        assert_eq!(report.changed_since, 1);
    }

    #[test]
    fn turn_screenshots_keep_fallbacks_when_capture_time_cannot_prove_order() {
        for (before, after, end) in [
            (100, 80, Some(120)),
            (100, 115, Some(120)),
            (100, 120, Some(120)),
            (100, 130, None),
            (115, 130, Some(120)),
        ] {
            let report = turn_screenshots(
                "/project",
                &[
                    look("before", Some(before)),
                    edit("app.ts", 110, end),
                    look("after", Some(after)),
                ],
            )
            .unwrap();
            assert!(
                report.before.is_none(),
                "accepted {before} -> {after}, edit end {end:?}"
            );
            assert_eq!(report.pictures, ["before", "after"]);
        }
    }

    #[test]
    fn turn_screenshots_do_not_replace_the_last_look_to_make_a_pair() {
        let mut unknown = look("unknown", None);
        unknown.screenshots[0].observed = false;
        let report = turn_screenshots(
            "",
            &[
                look("before", None),
                edit("app.ts", 100, None),
                look("after", None),
                unknown,
            ],
        )
        .unwrap();
        assert!(report.before.is_none());
        assert_eq!(report.after, "after");
    }
}
