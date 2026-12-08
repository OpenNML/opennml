//! Generates the readme and license files of the release archive.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, bail};

use crate::build::TARGET;
use crate::release::Release;

const README: &str = include_str!("../templates/README.txt");
const LIESMICH: &str = include_str!("../templates/LIESMICH.txt");
const ABOUT_TOML: &str = "tools/opennml-release/about.toml";
const INSTALL_HINT: &str = "cargo install --locked cargo-about --version 0.9.3 --features cli";

/// Converts every line ending (LF or CRLF) to CRLF.
fn to_crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Replaces `{version}`, `{commit}` (first 12 characters) and `{exe}`; any other `{...}` is an error.
/// The result has CRLF line endings.
pub fn fill_template(text: &str, release: &Release, commit: &str) -> anyhow::Result<String> {
    let Some(short) = commit.get(..12) else {
        bail!("commit hash `{commit}` has fewer than 12 characters");
    };
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(open) = rest.find(['{', '}']) {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let Some(inner) = tail.strip_prefix('{') else {
            bail!("unmatched `}}` in template");
        };
        let close = inner.find('}').context("unterminated `{` in template")?;
        let name = &inner[..close];
        match name {
            "version" => out.push_str(&release.version),
            "commit" => out.push_str(short),
            "exe" => out.push_str(&release.exe),
            other => bail!("unknown placeholder `{{{other}}}` in template"),
        }
        rest = &inner[close + 1..];
    }
    out.push_str(rest);
    Ok(to_crlf(&out))
}

fn cargo_about_installed() -> bool {
    Command::new("cargo")
        .args(["about", "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

const THIRD_PARTY_HEAD: &str = "THIRD-PARTY LICENSES
====================

OpenNML contains the following third-party Rust crates. Each crate is listed with its version and the license
under which it is used. The license texts follow below, each text once, with the crates it applies to.

OVERVIEW
--------

";

/// One license text and the crates under it.
struct LicenseText<'a> {
    id: &'a str,
    name: &'a str,
    text: &'a str,
    /// Crate id (sort key, as in the reports of `cargo about`), name, version, repository.
    used_by: BTreeMap<&'a str, (&'a str, &'a str, Option<&'a str>)>,
}

fn str_field<'a>(value: &'a serde_json::Value, key: &str) -> anyhow::Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("`{key}` missing in the report of cargo about"))
}

/// The list of third-party licenses from the JSON reports of `cargo about` (one per program of the archive): an
/// overview with one line per crate and all its license ids, then every license text once, sorted by license id and
/// text, with the crates of all reports under it, sorted by crate id (the order of `cargo about`). Line ends are LF.
pub fn third_party_text(reports: &[serde_json::Value]) -> anyhow::Result<String> {
    let mut licenses: BTreeMap<(&str, &str), LicenseText> = BTreeMap::new();
    for report in reports {
        let list = report["licenses"]
            .as_array()
            .context("`licenses` missing in the report of cargo about")?;
        for license in list {
            let id = str_field(license, "id")?;
            let text = str_field(license, "text")?;
            let entry = licenses.entry((id, text)).or_insert(LicenseText {
                id,
                name: str_field(license, "name")?,
                text,
                used_by: BTreeMap::new(),
            });
            let used_by = license["used_by"]
                .as_array()
                .context("`used_by` missing in the report of cargo about")?;
            for user in used_by {
                let krate = &user["crate"];
                let repository = krate["repository"].as_str().filter(|r| !r.is_empty());
                entry.used_by.insert(
                    str_field(krate, "id")?,
                    (
                        str_field(krate, "name")?,
                        str_field(krate, "version")?,
                        repository,
                    ),
                );
            }
        }
    }

    let mut overview: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for license in licenses.values() {
        for (name, version, _) in license.used_by.values() {
            overview
                .entry((*name, *version))
                .or_default()
                .insert(license.id);
        }
    }
    let mut out = String::from(THIRD_PARTY_HEAD);
    for ((name, version), ids) in &overview {
        let ids: Vec<&str> = ids.iter().copied().collect();
        out.push_str(&format!("{name} {version}  ({})\n", ids.join(", ")));
    }
    out.push_str("\nLICENSE TEXTS\n-------------\n");
    let rule = "=".repeat(80);
    for license in licenses.values() {
        out.push_str(&format!(
            "\n{rule}\n{} ({})\n{rule}\n\nUsed by:\n",
            license.name, license.id
        ));
        for (name, version, repository) in license.used_by.values() {
            out.push_str(&format!("  - {name} {version}"));
            if let Some(repository) = repository {
                out.push_str(&format!(" ({repository})"));
            }
            out.push('\n');
            // MPL-2.0 section 3.2: where the source code of the covered files is available.
            if license.id == "MPL-2.0" {
                out.push_str(&format!(
                    "    Source code: https://crates.io/crates/{name}/{version}\n"
                ));
            }
        }
        out.push_str(&format!("\n{}\n", license.text));
    }
    Ok(out)
}

/// The JSON report of `cargo about` for the program of `manifest` (built with `features`).
fn about_report(
    release: &Release,
    manifest: &Path,
    features: &[&str],
) -> anyhow::Result<serde_json::Value> {
    // cargo-about refuses to write to stdout when any parent process is PowerShell (the default shell of
    // Windows runners in GitHub Actions), so it writes to a file.
    let about_out =
        std::env::temp_dir().join(format!("opennml-release-about-{}.json", std::process::id()));
    let mut command = Command::new("cargo");
    command
        .current_dir(&release.workspace_root)
        .args([
            "about", "generate", "--format", "json", "--config", ABOUT_TOML,
        ])
        .arg("--manifest-path")
        .arg(manifest)
        .args(["--target", TARGET, "--fail", "--locked"]);
    if !features.is_empty() {
        command.args(["--features", &features.join(" ")]);
    }
    let output = command
        .arg("--output-file")
        .arg(&about_out)
        .output()
        .context("running cargo about generate")?;
    let bytes = fs::read(&about_out);
    let _ = fs::remove_file(&about_out);
    if !output.status.success() {
        bail!(
            "cargo about generate failed for {} ({}): {}",
            manifest.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let bytes = bytes.with_context(|| format!("reading {}", about_out.display()))?;
    serde_json::from_slice(&bytes).context("parsing the report of cargo about")
}

fn third_party(release: &Release) -> anyhow::Result<String> {
    // The exe of the release is built with the feature `gui`; the companions without features (build.rs).
    let mut reports = vec![about_report(release, &release.manifest_path, &["gui"])?];
    for companion in &release.companions {
        reports.push(about_report(release, &companion.manifest_path, &[])?);
    }
    let mut text = third_party_text(&reports)?;

    let rustc = Command::new("rustc")
        .current_dir(&release.workspace_root)
        .arg("--version")
        .output()
        .context("running rustc --version")?;
    if !rustc.status.success() {
        bail!("rustc --version failed");
    }
    let rustc = String::from_utf8_lossy(&rustc.stdout).trim().to_string();
    text.push_str(&format!(
        "\n\nRust standard library\n=====================\n\n\
         The programs are built with {rustc} and statically contain parts of its\n\
         standard library.\n\
         License: MIT OR Apache-2.0\n\
         Copyright: The Rust Project Developers\n\
         \n\nFFmpeg\n======\n\n\
         The video decoder `opennml-bink` is a port from FFmpeg (LGPL-2.1-or-later). The\n\
         license text is in licenses/COPYING.LGPLv2.1.txt; the origin is described in\n\
         crates/opennml-bink/README.md in the source code.\n"
    ));
    Ok(to_crlf(&text))
}

/// Refuses an output folder that would destroy something else: the workspace root, an ancestor of it, or an
/// existing non-empty folder that is not a previous output (contains `README.txt` and `licenses`).
fn check_out_dir(out: &Path, root: &Path) -> anyhow::Result<()> {
    if !out.exists() {
        return Ok(());
    }
    let canonical = |p: &Path| {
        p.canonicalize()
            .with_context(|| format!("resolving {}", p.display()))
    };
    let out_abs = canonical(out)?;
    if canonical(root)?.starts_with(&out_abs) {
        bail!(
            "refusing to clear {}: it is the workspace root or contains it",
            out.display()
        );
    }
    let empty = fs::read_dir(out)
        .with_context(|| format!("reading {}", out.display()))?
        .next()
        .is_none();
    let previous_output = out.join("README.txt").is_file() && out.join("licenses").is_dir();
    if !empty && !previous_output {
        bail!(
            "refusing to clear {}: it is not empty and not a previous output",
            out.display()
        );
    }
    Ok(())
}

/// Clears `out` after `check_out_dir`.
fn prepare_out_dir(out: &Path, root: &Path) -> anyhow::Result<()> {
    check_out_dir(out, root)?;
    if out.exists() {
        fs::remove_dir_all(out).with_context(|| format!("clearing {}", out.display()))?;
    }
    Ok(())
}

/// Writes the readme and license files into `out` (cleared first).
pub fn write_release_files(release: &Release, commit: &str, out: &Path) -> anyhow::Result<()> {
    let root = &release.workspace_root;
    check_out_dir(out, root)?;
    if !cargo_about_installed() {
        bail!("`cargo about` is not installed; run `{INSTALL_HINT}`");
    }
    let read =
        |rel: &str| fs::read_to_string(root.join(rel)).with_context(|| format!("reading {rel}"));
    let readme = fill_template(README, release, commit)?;
    let liesmich = fill_template(LIESMICH, release, commit)?;
    let license = to_crlf(&read("LICENSE")?);
    let changelog = to_crlf(&read("CHANGELOG.md")?);
    let lgpl = to_crlf(&format!(
        "This is the license of the video decoder opennml-bink, a port from FFmpeg.\n\n{}",
        read("crates/opennml-bink/COPYING.LGPLv2.1")?
    ));
    let cc = to_crlf(&read("LICENSE-CC-BY-SA-4.0")?);
    let third = third_party(release)?;

    prepare_out_dir(out, root)?;
    fs::create_dir_all(out.join("licenses"))
        .with_context(|| format!("creating {}", out.display()))?;
    let write = |rel: &str, text: &str| {
        fs::write(out.join(rel), text.as_bytes()).with_context(|| format!("writing {rel}"))
    };
    write("README.txt", &readme)?;
    write("LIESMICH.txt", &liesmich)?;
    write("LICENSE.txt", &license)?;
    write("CHANGELOG.txt", &changelog)?;
    write("licenses/COPYING.LGPLv2.1.txt", &lgpl)?;
    write("licenses/CC-BY-SA-4.0.txt", &cc)?;
    write("licenses/THIRD-PARTY.txt", &third)?;
    Ok(())
}

/// The commit hash of `HEAD` in `dir`.
pub fn git_commit(dir: &Path) -> anyhow::Result<String> {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .context("running git rev-parse HEAD")?;
    if !output.status.success() {
        bail!("git rev-parse HEAD failed");
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Release {
        Release {
            package: "opennml-game".into(),
            version: "0.9.0".into(),
            exe: "OpenNML.exe".into(),
            pdb: "OpenNML.pdb".into(),
            manifest_path: Default::default(),
            workspace_root: Default::default(),
            companions: Vec::new(),
        }
    }

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn fill_template_replaces_placeholders_and_uses_crlf() {
        let r = release();
        assert_eq!(
            fill_template("A {version}\nB {commit} {exe}\n", &r, COMMIT).unwrap(),
            "A 0.9.0\r\nB 0123456789ab OpenNML.exe\r\n"
        );
        assert_eq!(
            fill_template("A {version}\r\nB\r\n", &r, COMMIT).unwrap(),
            "A 0.9.0\r\nB\r\n"
        );
        assert!(fill_template("{foo}", &r, COMMIT).is_err());
        assert!(fill_template("{version", &r, COMMIT).is_err());
        assert!(fill_template("}", &r, COMMIT).is_err());
        assert!(fill_template("{commit}", &r, "0123").is_err());
    }

    #[test]
    fn templates_use_only_known_placeholders() {
        let r = release();
        for (name, template) in [("README.txt", README), ("LIESMICH.txt", LIESMICH)] {
            let text =
                fill_template(template, &r, COMMIT).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(text.contains("OpenNML.log"), "{name}");
            assert!(text.contains("%LOCALAPPDATA%\\OpenNML"), "{name}");
            assert!(text.contains("0.9.0"), "{name}");
            assert!(text.contains("OpenNML.exe"), "{name}");
            assert!(!text.contains("\r\r"), "{name}");
            assert!(!text.starts_with('\u{feff}'), "{name}");
        }
    }

    fn krate(name: &str, version: &str, repository: Option<&str>) -> serde_json::Value {
        serde_json::json!({"crate": {
            "id": format!("registry+https://github.com/rust-lang/crates.io-index#{name}@{version}"),
            "name": name,
            "version": version,
            "repository": repository,
        }})
    }

    fn license(
        id: &str,
        name: &str,
        text: &str,
        used_by: Vec<serde_json::Value>,
    ) -> serde_json::Value {
        serde_json::json!({"id": id, "name": name, "text": text, "used_by": used_by})
    }

    /// The overview of the game and the editor: each crate once, each license text once, with the crates of both.
    #[test]
    fn third_party_text_merges_the_reports_of_all_programs() {
        let game = serde_json::json!({"licenses": [
            license("MIT", "MIT License", "MIT text A\n", vec![
                krate("zstd", "0.13.5", Some("https://z")),
                krate("anyhow", "1.0.0", None),
            ]),
            license("MPL-2.0", "Mozilla Public License 2.0", "MPL text", vec![
                krate("symphonia", "0.6.1", Some("https://s")),
            ]),
        ]});
        let editor = serde_json::json!({"licenses": [
            license("MIT", "MIT License", "MIT text A\n", vec![
                krate("anyhow", "1.0.0", None),
                krate("egui", "0.36.2", Some("https://e")),
            ]),
            license("Apache-2.0", "Apache License 2.0", "Apache text\n", vec![
                krate("egui", "0.36.2", Some("https://e")),
            ]),
            license("OFL-1.1", "SIL Open Font License 1.1", "OFL text\n", vec![
                krate("epaint_default_fonts", "0.36.2", Some("")),
            ]),
        ]});
        let rule = "=".repeat(80);
        let expected = format!(
            "THIRD-PARTY LICENSES\n====================\n\n\
             OpenNML contains the following third-party Rust crates. Each crate is listed with its version and the license\n\
             under which it is used. The license texts follow below, each text once, with the crates it applies to.\n\n\
             OVERVIEW\n--------\n\n\
             anyhow 1.0.0  (MIT)\n\
             egui 0.36.2  (Apache-2.0, MIT)\n\
             epaint_default_fonts 0.36.2  (OFL-1.1)\n\
             symphonia 0.6.1  (MPL-2.0)\n\
             zstd 0.13.5  (MIT)\n\
             \nLICENSE TEXTS\n-------------\n\
             \n{rule}\nApache License 2.0 (Apache-2.0)\n{rule}\n\nUsed by:\n  - egui 0.36.2 (https://e)\n\nApache text\n\n\
             \n{rule}\nMIT License (MIT)\n{rule}\n\nUsed by:\n  - anyhow 1.0.0\n  - egui 0.36.2 (https://e)\n  - zstd 0.13.5 (https://z)\n\nMIT text A\n\n\
             \n{rule}\nMozilla Public License 2.0 (MPL-2.0)\n{rule}\n\nUsed by:\n  - symphonia 0.6.1 (https://s)\n    Source code: https://crates.io/crates/symphonia/0.6.1\n\nMPL text\n\
             \n{rule}\nSIL Open Font License 1.1 (OFL-1.1)\n{rule}\n\nUsed by:\n  - epaint_default_fonts 0.36.2\n\nOFL text\n\n"
        );
        assert_eq!(third_party_text(&[game, editor]).unwrap(), expected);
        assert!(third_party_text(&[serde_json::json!({"x": 1})]).is_err());
    }

    /// Headings of a readme: the lines above a line of `-` or `=`.
    fn headings(text: &str) -> Vec<&str> {
        let lines: Vec<&str> = text.lines().collect();
        lines
            .windows(2)
            .filter(|w| {
                !w[1].is_empty()
                    && (w[1].chars().all(|c| c == '-') || w[1].chars().all(|c| c == '='))
            })
            .map(|w| w[0])
            .collect()
    }

    /// Both readmes have the same sections, among them one on the editor, a preview, with its purpose, the user
    /// folder of the own levels and test play.
    #[test]
    fn readmes_describe_the_editor_preview() {
        assert_eq!(headings(README).len(), headings(LIESMICH).len());
        for (name, template, heading, words) in [
            (
                "README.txt",
                README,
                "Level editor (preview)",
                ["preview", "levels\\<name>\\", "Test play"],
            ),
            (
                "LIESMICH.txt",
                LIESMICH,
                "Level-Editor (Vorschau)",
                ["Vorschau", "levels\\<Name>\\", "Probespielen"],
            ),
        ] {
            assert!(headings(template).contains(&heading), "{name}");
            assert!(template.contains("opennml-editor.exe"), "{name}");
            for word in words {
                assert!(template.contains(word), "{name}: {word}");
            }
        }
    }

    #[test]
    fn out_dir_guard_protects_the_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("work").join("repo");
        fs::create_dir_all(&root).unwrap();

        // The workspace root and its ancestors are refused.
        assert!(prepare_out_dir(&root, &root).is_err());
        assert!(prepare_out_dir(&root.join(".."), &root).is_err());
        assert!(prepare_out_dir(tmp.path(), &root).is_err());
        assert!(root.exists());

        // A foreign non-empty folder is refused and left alone.
        let foreign = tmp.path().join("foreign");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("keep.txt"), "x").unwrap();
        assert!(prepare_out_dir(&foreign, &root).is_err());
        assert!(foreign.join("keep.txt").exists());

        // A previous output is cleared.
        let previous = root.join("target").join("release-files");
        fs::create_dir_all(previous.join("licenses")).unwrap();
        fs::write(previous.join("README.txt"), "x").unwrap();
        prepare_out_dir(&previous, &root).unwrap();
        assert!(!previous.exists());

        // An empty folder and a missing folder are fine.
        let empty = tmp.path().join("empty");
        fs::create_dir(&empty).unwrap();
        prepare_out_dir(&empty, &root).unwrap();
        prepare_out_dir(&tmp.path().join("missing"), &root).unwrap();
    }

    #[test]
    fn write_release_files_without_cargo_about_fails_cleanly() {
        if cargo_about_installed() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let err = write_release_files(&release(), COMMIT, dir.path()).unwrap_err();
        assert!(format!("{err:#}").contains(INSTALL_HINT), "{err:#}");
    }
}
