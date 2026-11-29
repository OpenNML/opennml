//! Drafts a release section of `CHANGELOG.md` from the pull-request merge commits.

use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};

/// Format of `git log` for [`entries`]: subject, `\x1f`, body, `\x1e` per commit.
pub const GIT_LOG_FORMAT: &str = "%s%x1f%b%x1e";

const SAVEGAME_LINK: &str =
    "https://github.com/OpenNML/opennml/blob/main/docs/releasing.md#savegames";

/// One line `- <title> (#N)` per pull-request merge, in the order of the log. The title is the first line of the
/// merge body (the pull request title); without a body it is the branch, as in `OpenNML/<branch>`.
pub fn entries(log: &str) -> Vec<String> {
    log.split('\x1e')
        .filter_map(|record| {
            let (subject, body) = record.trim_start().split_once('\x1f')?;
            let rest = subject.strip_prefix("Merge pull request #")?;
            let (number, from) = rest.split_once(" from ")?;
            if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let title = body
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or(from.trim());
            Some(format!("- {title} (#{number})"))
        })
        .collect()
}

/// The section of a release: heading, optional savegame paragraph and the entries.
pub fn section(
    version: &str,
    date: &str,
    entries: &[String],
    savegame_break: Option<&str>,
) -> String {
    let mut text = format!("## v{version} - {date}\n");
    if let Some(old) = savegame_break {
        text.push_str(&format!(
            "\n**Savegames:** Savegames of {old} do not load any more. From this version on, every version loads the savegames\n\
             of all earlier versions with the same major number (see\n\
             [Savegames]({SAVEGAME_LINK})).\n"
        ));
    }
    if !entries.is_empty() {
        text.push('\n');
        for entry in entries {
            text.push_str(entry);
            text.push('\n');
        }
    }
    text
}

/// Whether `changelog` has the heading `## v<version>`, with or without a date.
pub fn has_section(changelog: &str, version: &str) -> bool {
    let heading = format!("## v{version}");
    let dated = format!("{heading} ");
    changelog
        .lines()
        .any(|line| line == heading || line.starts_with(&dated))
}

/// Puts `section` above the newest existing section (or at the end if there is none) and writes `\n` line ends.
/// Refuses if the version already has a section.
pub fn insert(changelog: &str, section: &str, version: &str) -> anyhow::Result<String> {
    if has_section(changelog, version) {
        bail!(
            "CHANGELOG.md already has a section for v{version}; edit it by hand \
             (or set the new version in Cargo.toml first)"
        );
    }
    let text = changelog.replace("\r\n", "\n");
    let mut offset = 0;
    let mut first = None;
    for line in text.split_inclusive('\n') {
        if line.starts_with("## ") {
            first = Some(offset);
            break;
        }
        offset += line.len();
    }
    let (head, rest) = text.split_at(first.unwrap_or(text.len()));
    let mut out = format!("{}\n\n{section}", head.trim_end());
    if !rest.is_empty() {
        out.push('\n');
        out.push_str(rest);
    }
    Ok(out)
}

/// Year, month and day of a day count since 1970-01-01 (proleptic Gregorian calendar).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Today's date in UTC as `YYYY-MM-DD`.
pub fn today_utc() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (year, month, day) = civil_from_days((seconds / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Whether `date` is written `YYYY-MM-DD` with a plausible month and day.
pub fn is_date(date: &str) -> bool {
    let parts: Vec<&str> = date.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    let digits = |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_digit());
    digits(year, 4)
        && digits(month, 2)
        && digits(day, 2)
        && (1..=12).contains(&month.parse::<u32>().unwrap_or(0))
        && (1..=31).contains(&day.parse::<u32>().unwrap_or(0))
}

/// The newest tag `v*` reachable from `HEAD`.
pub fn last_tag(dir: &Path) -> anyhow::Result<String> {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["describe", "--tags", "--abbrev=0", "--match", "v*", "HEAD"])
        .output()
        .context("running git describe")?;
    if !output.status.success() {
        bail!(
            "no tag `v*` found before HEAD ({}); pass the start of the range with `--since <tag>`",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The merge commits in `<since>..HEAD`, oldest first, in the format [`GIT_LOG_FORMAT`].
pub fn merge_log(dir: &Path, since: &str) -> anyhow::Result<String> {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["log", "--merges", "--reverse"])
        .arg(format!("--format={GIT_LOG_FORMAT}"))
        .arg(format!("{since}..HEAD"))
        .output()
        .context("running git log")?;
    if !output.status.success() {
        bail!(
            "git log {since}..HEAD failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release;

    fn record(subject: &str, body: &str) -> String {
        format!("{subject}\x1f{body}\x1e\n")
    }

    #[test]
    fn entries_turn_pull_request_merges_into_lines() {
        let log = [
            record(
                "Merge pull request #6 from OpenNML/netz",
                "Check game data before a network start\n",
            ),
            record(
                "Merge pull request #7 from OpenNML/saves",
                "Savegames: MessagePack with field names\n",
            ),
        ]
        .concat();
        assert_eq!(
            entries(&log),
            [
                "- Check game data before a network start (#6)",
                "- Savegames: MessagePack with field names (#7)",
            ]
        );
    }

    #[test]
    fn entries_skip_merges_that_are_not_pull_requests() {
        let log = [
            record("Merge branch 'main' into release-1.0.0", ""),
            record("Merge pull request #6 from OpenNML/netz", "Net check\n"),
            record("Merge remote-tracking branch 'origin/main'", ""),
        ]
        .concat();
        assert_eq!(entries(&log), ["- Net check (#6)"]);
    }

    #[test]
    fn entries_take_the_first_body_line() {
        let log = [
            record(
                "Merge pull request #5 from OpenNML/a",
                "Title\n\nMore text\n",
            ),
            record("Merge pull request #8 from OpenNML/zweig", ""),
        ]
        .concat();
        assert_eq!(entries(&log), ["- Title (#5)", "- OpenNML/zweig (#8)"]);
    }

    #[test]
    fn section_has_heading_break_line_and_entries() {
        let text = section(
            "1.0.0-rc.1",
            "2026-12-05",
            &["- A (#6)".into()],
            Some("0.9.0"),
        );
        assert_eq!(
            text,
            "## v1.0.0-rc.1 - 2026-12-05\n\
             \n\
             **Savegames:** Savegames of 0.9.0 do not load any more. From this version on, every version loads the savegames\n\
             of all earlier versions with the same major number (see\n\
             [Savegames](https://github.com/OpenNML/opennml/blob/main/docs/releasing.md#savegames)).\n\
             \n\
             - A (#6)\n"
        );
        assert_eq!(
            section("1.0.0", "2026-12-06", &["- A (#6)".into()], None),
            "## v1.0.0 - 2026-12-06\n\n- A (#6)\n"
        );
    }

    #[test]
    fn has_section_matches_the_exact_version() {
        let yes = |text: &str| has_section(text, "1.0.0");
        assert!(yes("# Changelog\n\n## v1.0.0\n"));
        assert!(yes("## v1.0.0 - 2026-12-05\n"));
        assert!(!yes("## v1.0.0-rc.1 - 2026-12-05\n"));
        assert!(!yes("### v1.0.0\n"));
        assert!(!yes(" ## v1.0.0\n"));
        assert!(!yes("## 1.0.0\n"));
    }

    const HEAD: &str = "# Changelog\n\nAll notable changes.\n";
    const OLD: &str = "## v0.9.0 - 2026-11-18\n\nTrial release.\n";

    #[test]
    fn insert_puts_the_section_above_the_previous_one() {
        let new = "## v1.0.0 - 2026-12-05\n\n- A (#6)\n";
        let text = insert(&format!("{HEAD}\n{OLD}"), new, "1.0.0").unwrap();
        assert_eq!(text, format!("{HEAD}\n{new}\n{OLD}"));
        let text = insert(HEAD, new, "1.0.0").unwrap();
        assert_eq!(text, format!("{HEAD}\n{new}"));
    }

    #[test]
    fn insert_refuses_an_existing_section() {
        let err = insert(&format!("{HEAD}\n{OLD}"), "## v0.9.0 - x\n", "0.9.0").unwrap_err();
        assert!(err.to_string().contains("v0.9.0"), "{err}");
    }

    #[test]
    fn insert_handles_crlf_input() {
        let crlf = format!("{HEAD}\n{OLD}").replace('\n', "\r\n");
        assert!(has_section(&crlf, "0.9.0"));
        let new = "## v1.0.0 - 2026-12-05\n\n- A (#6)\n";
        let text = insert(&crlf, new, "1.0.0").unwrap();
        assert_eq!(text, format!("{HEAD}\n{new}\n{OLD}"));
    }

    #[test]
    fn civil_from_days_converts_known_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(20_786), (2026, 11, 29));
    }

    /// The check on the pull request: the version in `Cargo.toml` has its section in `CHANGELOG.md`.
    #[test]
    fn changelog_has_a_section_for_the_workspace_version() {
        let r = release::load().unwrap();
        let text = std::fs::read_to_string(r.workspace_root.join("CHANGELOG.md")).unwrap();
        assert!(
            has_section(&text, &r.version),
            "CHANGELOG.md has no section `## v{}`",
            r.version
        );
    }
}
