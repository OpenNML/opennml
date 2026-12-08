//! Release helper: reads the shipped packages from `cargo metadata`, builds the companions and checks an unpacked
//! release folder.

mod build;
mod changelog;
mod check;
mod files;
mod pe;
mod release;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "Release helper for OpenNML")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print machine, subsystem and imports of an exe.
    Inspect { exe: PathBuf },
    /// Check an unpacked release folder; every output line is one finding.
    Check {
        dir: PathBuf,
        /// Allow a version line with a build suffix (trial builds).
        #[arg(long)]
        allow_dev_version: bool,
    },
    /// Build the programs the archive ships next to the exe of the release (the editor) in the profile and for the
    /// target of `dist`.
    Build,
    /// Generate the readme and license files of the release archive.
    Files {
        /// Output folder; it is cleared first. A relative path is relative to the workspace root, like `include` in
        /// `dist-workspace.toml`.
        #[arg(long, default_value = "target/release-files")]
        out: PathBuf,
    },
    /// Draft the section of the workspace version in CHANGELOG.md from the pull-request merges since the last tag.
    Changelog {
        /// Start of the range (exclusive); default is the newest tag `v*` before HEAD.
        #[arg(long)]
        since: Option<String>,
        /// Date of the section as `YYYY-MM-DD`; default is today (UTC).
        #[arg(long)]
        date: Option<String>,
        /// Add the savegame paragraph: savegames of this older version no longer load.
        #[arg(long, value_name = "VERSION")]
        savegame_break: Option<String>,
    },
}

/// A relative output folder lies in the workspace root (not in the current directory), an absolute one stays as given.
fn resolve_out(out: &Path, workspace_root: &Path) -> PathBuf {
    workspace_root.join(out)
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    match cli.command {
        Command::Inspect { exe } => {
            let bytes =
                std::fs::read(&exe).with_context(|| format!("reading {}", exe.display()))?;
            let info = pe::read_pe(&bytes).with_context(|| format!("{}", exe.display()))?;
            println!("machine: {:#06x}", info.machine);
            println!("subsystem: {}", info.subsystem);
            println!("imports:");
            for import in &info.imports {
                println!("  {import}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Build => {
            build::build_companions(&release::load()?)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Files { out } => {
            let release = release::load()?;
            let out = resolve_out(&out, &release.workspace_root);
            let commit = files::git_commit(&release.workspace_root)?;
            files::write_release_files(&release, &commit, &out)?;
            println!(
                "wrote {} for {} {}",
                out.display(),
                release.package,
                release.version
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Changelog {
            since,
            date,
            savegame_break,
        } => {
            let release = release::load()?;
            let date = match date {
                Some(date) if changelog::is_date(&date) => date,
                Some(date) => anyhow::bail!("--date `{date}` is not of the form YYYY-MM-DD"),
                None => changelog::today_utc(),
            };
            let root = &release.workspace_root;
            let since = match since {
                Some(since) => since,
                None => changelog::last_tag(root)?,
            };
            let entries = changelog::entries(&changelog::merge_log(root, &since)?);
            let section =
                changelog::section(&release.version, &date, &entries, savegame_break.as_deref());
            let path = root.join("CHANGELOG.md");
            let old = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let text = changelog::insert(&old, &section, &release.version)?;
            std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
            if entries.is_empty() {
                eprintln!("warning: no pull-request merges found since {since}");
            }
            println!(
                "wrote section v{} with {} entries to CHANGELOG.md; edit it before the release",
                release.version,
                entries.len()
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Check {
            dir,
            allow_dev_version,
        } => {
            let release = release::load()?;
            let findings = check::check_folder(&dir, &release, allow_dev_version);
            for finding in &findings {
                println!("{finding}");
            }
            Ok(if findings.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_out_lies_in_workspace_root() {
        let root = Path::new("C:/work/opennml");
        assert_eq!(
            resolve_out(Path::new("target/release-files"), root),
            root.join("target/release-files")
        );
    }

    #[test]
    fn absolute_out_stays_as_given() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("files");
        assert_eq!(resolve_out(&out, Path::new("elsewhere")), out);
    }
}
