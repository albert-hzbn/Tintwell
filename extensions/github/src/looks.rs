//! Turns what GitHub says into words, colors and lines.

use std::time::{SystemTime, UNIX_EPOCH};

use extension::{
    board::{Part, Row},
    form::Ink,
};
use serde_json::Value;

/// The color that GitHub has for what is merged or solved.
pub const DONE: Ink = Ink::Rgb([0x9a, 0x6f, 0xe0]);
/// Nobody reads more in a window that is not made for it.
pub const MOST_LINES: usize = 5000;

pub fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

pub fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value[name].as_array().map_or(&[], Vec::as_slice)
}

/// Who did something. Accounts that are gone have no name.
pub fn author(value: &Value) -> &str {
    let name = text(&value["author"], "login");
    if name.is_empty() { "ghost" } else { name }
}

/// Seconds since 1970 of a time such as `2026-12-31T13:42:28Z`.
fn seconds(time: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| time.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    // Years that begin in March have their extra day at the end.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let days = days + (month * 153 + 2) / 5 + day - 1 - 719_468;
    Some(((days * 24 + hour) * 60 + minute) * 60 + second)
}

fn since(time: &str, now: i64) -> String {
    let Some(then) = seconds(time) else { return String::new() };
    let past = (now - then).max(0);
    let (count, name) = match past {
        0..60 => return "just now".into(),
        60..3600 => (past / 60, "minute"),
        3600..86400 => (past / 3600, "hour"),
        86400..2_592_000 => (past / 86400, "day"),
        2_592_000..31_536_000 => (past / 2_592_000, "month"),
        _ => (past / 31_536_000, "year"),
    };
    format!("{count} {name}{} ago", if count == 1 { "" } else { "s" })
}

/// How long ago a time was.
pub fn ago(time: &str) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    since(time, now as i64)
}

/// The color and the word for a pull request or an issue.
pub fn state(value: &Value) -> (Ink, &'static str) {
    match text(value, "state") {
        "OPEN" if value["isDraft"] == true => (Ink::Faint, "draft"),
        "OPEN" => (Ink::Good, "open"),
        "MERGED" => (DONE, "merged"),
        // An issue that is closed is solved, and a pull request was not taken.
        "CLOSED" if value.get("isDraft").is_none() => (DONE, "closed"),
        _ => (Ink::Bad, "closed"),
    }
}

/// The color and the word for something that Actions did, in small or capital letters.
pub fn outcome(status: &str, conclusion: &str) -> (Ink, String) {
    let conclusion = conclusion.to_lowercase();
    match conclusion.as_str() {
        "success" => (Ink::Good, "passed".into()),
        "failure" | "timed_out" | "startup_failure" | "error" => (Ink::Bad, "failed".into()),
        "" => (Ink::Careful, status.to_lowercase().replace('_', " ")),
        "pending" | "expected" => (Ink::Careful, "waiting".into()),
        other => (Ink::Faint, other.replace('_', " ")),
    }
}

/// The checks of a pull request: those that failed or still run, and how many there are of the others.
pub fn checks(all: &[Value]) -> Vec<Part> {
    let mut rows = vec![];
    let (mut passed, mut others) = (0, 0);
    for check in all {
        // Other services than Actions have a state and a context.
        let conclusion = if check["state"].is_string() { "state" } else { "conclusion" };
        let (mark, label) = outcome(text(check, "status"), text(check, conclusion));
        match mark {
            Ink::Good => passed += 1,
            Ink::Faint => others += 1,
            _ => {
                let name = [text(check, "name"), text(check, "context")].concat();
                let id =
                    run_of(text(check, "detailsUrl")).map(|run| format!("run {run}")).unwrap_or_default();
                let about = text(check, "workflowName").to_owned();
                rows.push((mark != Ink::Bad, Row { id, mark, name, about, label }));
            }
        }
    }
    rows.sort_by_key(|(waits, _)| *waits);
    let mut rows: Vec<_> = rows.into_iter().map(|(_, row)| Part::Row(row)).collect();
    let counts = [(passed, "passed"), (others, "skipped or neutral")];
    let counts = counts.iter().filter(|(count, _)| *count > 0).map(|(count, word)| format!("{count} {word}"));
    let name = counts.collect::<Vec<_>>().join(", ");
    if !name.is_empty() {
        let mark = if passed > 0 { Ink::Good } else { Ink::Faint };
        rows.push(Part::Row(Row { mark, name, ..Row::default() }));
    }
    rows
}

/// The run of Actions that an address leads to.
fn run_of(address: &str) -> Option<u64> {
    let (_, rest) = address.strip_prefix("https://github.com/")?.split_once("/actions/runs/")?;
    rest.split(['/', '?']).next()?.parse().ok()
}

fn cut(count: usize) -> Part {
    let text = format!("… {count} more lines are on GitHub. Press \"Open in Browser\" to see them.");
    Part::Lines(vec![(Ink::Careful, text)])
}

/// A comparison as Git writes it, with a heading for each file.
pub fn comparison(diff: &str) -> Vec<Part> {
    let mut parts = vec![];
    let mut lines = vec![];
    let mut is_inside = false;
    let end = |lines: &mut Vec<(Ink, String)>, parts: &mut Vec<Part>| {
        if !lines.is_empty() {
            parts.push(Part::Lines(std::mem::take(lines)));
        }
    };
    for line in diff.lines().take(MOST_LINES) {
        if let Some(names) = line.strip_prefix("diff --git ") {
            end(&mut lines, &mut parts);
            let name = names.rsplit_once(" b/").map_or(names, |(_, name)| name);
            parts.push(Part::Heading(name.to_owned()));
            is_inside = false;
            continue;
        }
        is_inside |= line.starts_with("@@");
        let ink = match line.as_bytes().first() {
            Some(b'@') => Ink::Accent,
            _ if !is_inside => Ink::Faint,
            Some(b'+') => Ink::Good,
            Some(b'-') => Ink::Bad,
            Some(b'\\') => Ink::Faint,
            _ => Ink::Text,
        };
        // The heading says it already.
        if is_inside || !["index ", "--- ", "+++ "].iter().any(|start| line.starts_with(start)) {
            lines.push((ink, line.to_owned()));
        }
    }
    end(&mut lines, &mut parts);
    parts.extend(diff.lines().count().checked_sub(MOST_LINES + 1).map(|more| cut(more + 1)));
    parts
}

/// A line of a log without what colors it in a terminal.
fn plain(line: &str) -> String {
    let mut text = String::new();
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\u{1b}' => {
                if letters.next() == Some('[') {
                    letters.by_ref().find(|letter| ('@'..='~').contains(letter));
                }
            }
            '\u{feff}' | '\r' => {}
            letter => text.push(letter),
        }
    }
    text
}

/// The log of jobs that failed, with a heading for each step. Its end matters most.
pub fn log(log: &str) -> Vec<Part> {
    let count = log.lines().count();
    let mut parts = vec![];
    if let Some(more) = count.checked_sub(MOST_LINES).filter(|more| *more > 0) {
        parts.push(cut(more));
    }
    let mut step = String::new();
    for line in log.lines().skip(count.saturating_sub(MOST_LINES)) {
        let mut columns = line.splitn(3, '\t');
        let (job, name, said) = match (columns.next(), columns.next(), columns.next()) {
            (Some(job), Some(name), Some(said)) => (job, name, said),
            _ => ("", "", line),
        };
        let heading = if job.is_empty() { step.clone() } else { format!("{job}: {name}") };
        if heading != step {
            parts.push(Part::Heading(heading.clone()));
            step = heading;
        }
        let said = said.trim_start_matches('\u{feff}');
        // Each line starts with its time.
        let said = match said.split_once(' ') {
            Some((time, rest)) if time.ends_with('Z') && seconds(time).is_some() => rest,
            None if said.ends_with('Z') && seconds(said).is_some() => "",
            _ => said,
        };
        let said = plain(said);
        let (ink, said) = match said.strip_prefix("##[error]") {
            Some(error) => (Ink::Bad, error.to_owned()),
            None if said.starts_with("##[") || said.starts_with("[command]") => (Ink::Faint, said),
            None => (Ink::Text, said),
        };
        match parts.last_mut() {
            Some(Part::Lines(lines)) => lines.push((ink, said)),
            _ => parts.push(Part::Lines(vec![(ink, said)])),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn times_are_told_as_people_do() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2000-02-29T12:00:01Z"), Some(951_825_601));
        assert_eq!(seconds("2026-12-31T13:42:28Z"), Some(1_798_724_548));
        let now = seconds("2026-12-31T13:42:28Z").unwrap();
        for (time, words) in [
            ("2026-12-31T13:42:20Z", "just now"),
            ("2026-12-31T13:41:00Z", "1 minute ago"),
            ("2026-12-31T10:00:00Z", "3 hours ago"),
            ("2026-12-01T10:00:00Z", "1 month ago"),
            ("2020-12-01T10:00:00Z", "6 years ago"),
            ("2030-01-01T00:00:00Z", "just now"),
            ("", ""),
            ("0001-é1-01", ""),
        ] {
            assert_eq!(since(time, now), words, "{time}");
        }
    }

    #[test]
    fn a_comparison_has_a_heading_for_each_file() {
        let diff = "diff --git a/a b.rs b/a b.rs\nindex 1..2 100644\n--- a/a b.rs\n+++ b/a b.rs\n@@ -1,2 +1,2 @@\n same\n--- a comment\n+new\ndiff --git a/p.png b/p.png\nnew file mode 100644\nBinary files differ\n";
        let parts = comparison(diff);
        let line = |ink, text: &str| (ink, text.to_owned());
        assert_eq!(
            parts,
            [
                Part::Heading("a b.rs".into()),
                Part::Lines(vec![
                    line(Ink::Accent, "@@ -1,2 +1,2 @@"),
                    line(Ink::Text, " same"),
                    line(Ink::Bad, "--- a comment"),
                    line(Ink::Good, "+new"),
                ]),
                Part::Heading("p.png".into()),
                Part::Lines(vec![
                    line(Ink::Faint, "new file mode 100644"),
                    line(Ink::Faint, "Binary files differ")
                ]),
            ]
        );
        assert!(comparison("").is_empty());
        let long = format!("diff --git a/a b/a\n@@\n{}", "+x\n".repeat(MOST_LINES));
        assert!(
            matches!(comparison(&long).last(), Some(Part::Lines(lines)) if lines[0].1.contains(" 2 more"))
        );
    }

    #[test]
    fn logs_lose_their_times_and_colors() {
        let text = "build\tRun it\t\u{feff}2026-12-31T13:42:28.1234567Z \u{1b}[31mred\u{1b}[0m x\nbuild\tRun it\t2026-12-31T13:42:29.1Z ##[error]It broke\nodd line\n";
        assert_eq!(
            log(text),
            [
                Part::Heading("build: Run it".into()),
                Part::Lines(vec![
                    (Ink::Text, "red x".into()),
                    (Ink::Bad, "It broke".into()),
                    (Ink::Text, "odd line".into()),
                ]),
            ]
        );
    }

    #[test]
    fn checks_that_failed_come_first() {
        let all = [
            json!({ "name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS" }),
            json!({ "name": "slow", "status": "IN_PROGRESS", "conclusion": "" }),
            json!({ "name": "skip", "status": "COMPLETED", "conclusion": "SKIPPED" }),
            json!({ "context": "other/ci", "state": "SUCCESS" }),
            json!({ "name": "test", "status": "COMPLETED", "conclusion": "FAILURE",
                "detailsUrl": "https://github.com/a/b/actions/runs/12/job/34" }),
        ];
        let rows = checks(&all);
        let rows = rows.iter().map(|part| match part {
            Part::Row(row) => (row.name.as_str(), row.label.as_str(), row.id.as_str()),
            _ => panic!("a row"),
        });
        assert_eq!(
            rows.collect::<Vec<_>>(),
            [
                ("test", "failed", "run 12"),
                ("slow", "in progress", ""),
                ("2 passed, 1 skipped or neutral", "", "")
            ]
        );
    }
}
