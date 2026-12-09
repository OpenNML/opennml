//! Checks of an unpacked release folder.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::pe::read_pe;
use crate::release::Release;

/// System DLLs the exe may import (compared without case), plus every `api-ms-win-*.dll`.
pub const ALLOWED_IMPORTS: &[&str] = &[
    "kernel32.dll",
    "user32.dll",
    "gdi32.dll",
    "dxgi.dll",
    "dsound.dll",
    "mmdevapi.dll",
    "opengl32.dll",
    "ws2_32.dll",
    "setupapi.dll",
    "combase.dll",
    "ole32.dll",
    "oleaut32.dll",
    "shell32.dll",
    "uxtheme.dll",
    "dwmapi.dll",
    "imm32.dll",
    "advapi32.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "ntdll.dll",
    "comctl32.dll",
    "comdlg32.dll",
    "shlwapi.dll",
    "winmm.dll",
    "version.dll",
    "propsys.dll",
    "d3d12.dll",
    "d3dcompiler_47.dll",
];

/// One finding per imported DLL that is not allowed.
pub fn import_problems(imports: &[String]) -> Vec<String> {
    imports
        .iter()
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            let api_set = lower.starts_with("api-ms-win-") && lower.ends_with(".dll");
            !api_set && !ALLOWED_IMPORTS.contains(&lower.as_str())
        })
        .map(|name| format!("{name}: import is not an allowed system DLL"))
        .collect()
}

fn collect_files(root: &Path, dir: &Path, out: &mut BTreeSet<String>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_files(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
            out.insert(parts.join("/"));
        }
    }
    Ok(())
}

/// Checks that a text file is UTF-8 without BOM and has CRLF line ends only; returns the text when it is UTF-8.
fn check_encoding<'a>(name: &str, text: &'a [u8], findings: &mut Vec<String>) -> Option<&'a str> {
    let Ok(text) = std::str::from_utf8(text) else {
        findings.push(format!("{name}: not valid UTF-8"));
        return None;
    };
    if text.starts_with('\u{feff}') {
        findings.push(format!("{name}: starts with a UTF-8 BOM, expected none"));
    }
    let bytes = text.as_bytes();
    let bare_lf = bytes
        .iter()
        .enumerate()
        .any(|(i, &b)| b == b'\n' && (i == 0 || bytes[i - 1] != b'\r'));
    let bare_cr = bytes
        .iter()
        .enumerate()
        .any(|(i, &b)| b == b'\r' && bytes.get(i + 1) != Some(&b'\n'));
    if bare_lf || bare_cr {
        findings.push(format!("{name}: line endings are not all CRLF"));
    }
    Some(text)
}

/// Checks a readme: encoding, and that it names the version, the exe and every companion.
fn check_text(name: &str, text: &[u8], release: &Release, findings: &mut Vec<String>) {
    let Some(text) = check_encoding(name, text, findings) else {
        return;
    };
    if !text.contains(&release.version) {
        findings.push(format!(
            "{name}: does not mention version {}",
            release.version
        ));
    }
    let companions = release.companions.iter().map(|c| &c.exe);
    for exe in std::iter::once(&release.exe).chain(companions) {
        if !text.contains(exe.as_str()) {
            findings.push(format!("{name}: does not mention {exe}"));
        }
    }
}

/// Checks the version line of the exe: the text `OpenNML v<version>` must be there and, unless
/// `allow_dev_version` is set, no occurrence may be followed by `+`, the start of the build suffix of a local build.
///
/// The line is built with `concat!`, so it lies in `.rdata` without a terminating null; only the next byte is
/// checked, not the whole line.
pub fn version_line_problem(exe: &[u8], version: &str, allow_dev_version: bool) -> Option<String> {
    let needle = format!("OpenNML v{version}").into_bytes();
    let mut found = false;
    let mut suffixed = false;
    for (start, window) in exe.windows(needle.len()).enumerate() {
        if window == needle.as_slice() {
            found = true;
            suffixed |= exe.get(start + needle.len()) == Some(&b'+');
        }
    }
    if !found {
        return Some(format!(
            "does not contain the version line OpenNML v{version}"
        ));
    }
    if suffixed && !allow_dev_version {
        return Some("version line has a build suffix (not a release build)".into());
    }
    None
}

/// Checks an exe of the folder: a 64-bit GUI program that imports only allowed system DLLs, and with `version`
/// (version, `allow_dev_version`) its version line ([`version_line_problem`]).
fn check_exe(dir: &Path, exe: &str, version: Option<(&str, bool)>, findings: &mut Vec<String>) {
    let bytes = match fs::read(dir.join(exe)) {
        Ok(bytes) => bytes,
        Err(err) => {
            findings.push(format!("{exe}: cannot read: {err}"));
            return;
        }
    };
    if let Some((version, allow_dev_version)) = version
        && let Some(problem) = version_line_problem(&bytes, version, allow_dev_version)
    {
        findings.push(format!("{exe}: {problem}"));
    }
    match read_pe(&bytes) {
        Err(err) => findings.push(format!("{exe}: {err:#}")),
        Ok(info) => {
            if info.machine != 0x8664 {
                findings.push(format!(
                    "{exe}: machine is {:#06x}, expected 0x8664 (x86-64)",
                    info.machine
                ));
            }
            if info.subsystem != 2 {
                findings.push(format!(
                    "{exe}: subsystem is {}, expected 2 (Windows GUI)",
                    info.subsystem
                ));
            }
            findings.extend(
                import_problems(&info.imports)
                    .into_iter()
                    .map(|f| format!("{exe}: {f}")),
            );
        }
    }
}

/// Checks the folder against the release; returns one line per finding (empty when fine).
/// `allow_dev_version` accepts a build suffix on the version line of the exe (trial builds).
pub fn check_folder(dir: &Path, release: &Release, allow_dev_version: bool) -> Vec<String> {
    let mut findings = Vec::new();
    let mut present = BTreeSet::new();
    if let Err(err) = collect_files(dir, dir, &mut present) {
        return vec![format!("{}: cannot list folder: {err}", dir.display())];
    }
    let expected = release.expected_files();
    for name in &expected {
        if !present.contains(name) {
            findings.push(format!("{name}: file is missing"));
        }
    }
    for name in &present {
        if !expected.contains(name) {
            findings.push(format!("{name}: unexpected file"));
        }
    }

    if present.contains(&release.exe) {
        let version = Some((release.version.as_str(), allow_dev_version));
        check_exe(dir, &release.exe, version, &mut findings);
    }
    // The companions have no version line of their own.
    for companion in &release.companions {
        if present.contains(&companion.exe) {
            check_exe(dir, &companion.exe, None, &mut findings);
        }
    }

    for name in ["README.txt", "LIESMICH.txt"] {
        if present.contains(name) {
            match fs::read(dir.join(name)) {
                Ok(text) => check_text(name, &text, release, &mut findings),
                Err(err) => findings.push(format!("{name}: cannot read: {err}")),
            }
        }
    }
    let changelog = "CHANGELOG.txt";
    if present.contains(changelog) {
        match fs::read(dir.join(changelog)) {
            Ok(text) => {
                if let Some(text) = check_encoding(changelog, &text, &mut findings)
                    && !crate::changelog::has_section(text, &release.version)
                {
                    findings.push(format!("{changelog}: no section for v{}", release.version));
                }
            }
            Err(err) => findings.push(format!("{changelog}: cannot read: {err}")),
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn import_problems_flags_the_vc_runtime() {
        assert!(
            import_problems(&names(&["KERNEL32.dll", "api-ms-win-crt-heap-l1-1-0.dll"])).is_empty()
        );
        for bad in ["VCRUNTIME140.dll", "ucrtbase.dll", "foo.dll"] {
            let problems = import_problems(&names(&[bad]));
            assert_eq!(problems.len(), 1, "{bad}");
            assert!(problems[0].contains(bad));
        }
    }

    #[test]
    fn check_folder_reports_missing_and_extra_files() {
        let release = Release {
            package: "opennml-game".into(),
            version: "0.9.0".into(),
            exe: "OpenNML.exe".into(),
            pdb: "OpenNML.pdb".into(),
            manifest_path: Default::default(),
            workspace_root: Default::default(),
            companions: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("licenses")).unwrap();
        for name in release.expected_files() {
            let path = dir.path().join(&name);
            if name == release.exe {
                fs::copy(std::env::current_exe().unwrap(), path).unwrap();
            } else if name == "README.txt" {
                fs::write(path, "OpenNML 0.9.0\r\nOpenNML.exe\r\n").unwrap();
            } else if name == "CHANGELOG.txt" {
                fs::write(path, "## v0.9.0 - 2026-11-18\r\n").unwrap();
            } else if name != "LIESMICH.txt" {
                fs::write(path, "x\r\n").unwrap();
            }
        }
        fs::write(dir.path().join("extra.txt"), "x").unwrap();

        let findings = check_folder(dir.path(), &release, true);
        let has = |part: &str| findings.iter().any(|f| f.contains(part));
        assert!(has("LIESMICH.txt: file is missing"), "{findings:?}");
        assert!(has("extra.txt: unexpected file"), "{findings:?}");
        assert!(has("subsystem is 3"), "{findings:?}");
        assert!(!has("README.txt"), "{findings:?}");
    }

    fn text_findings(text: &[u8]) -> Vec<String> {
        let release = Release {
            package: "opennml-game".into(),
            version: "0.9.0".into(),
            exe: "OpenNML.exe".into(),
            pdb: "OpenNML.pdb".into(),
            manifest_path: Default::default(),
            workspace_root: Default::default(),
            companions: Vec::new(),
        };
        let mut findings = Vec::new();
        check_text("README.txt", text, &release, &mut findings);
        findings
    }

    #[test]
    fn check_text_reports_readme_problems() {
        assert!(text_findings(b"OpenNML 0.9.0 OpenNML.exe\r\nx\r\n").is_empty());

        let findings = text_findings(b"OpenNML 0.9.0 OpenNML.exe\nx\r\n");
        assert!(findings.iter().any(|f| f.contains("CRLF")), "{findings:?}");

        let findings = text_findings(b"OpenNML OpenNML.exe\r\n");
        assert!(
            findings.iter().any(|f| f.contains("version 0.9.0")),
            "{findings:?}"
        );

        let findings = text_findings(b"OpenNML 0.9.0\r\n");
        assert!(
            findings.iter().any(|f| f.contains("OpenNML.exe")),
            "{findings:?}"
        );

        let findings = text_findings("\u{feff}OpenNML 0.9.0 OpenNML.exe\r\n".as_bytes());
        assert!(findings.iter().any(|f| f.contains("BOM")), "{findings:?}");
    }

    #[test]
    fn version_line_problem_finds_missing_and_suffixed_lines() {
        assert_eq!(
            version_line_problem(b"..OpenNML v1.2.3\x00..", "1.2.3", false),
            None
        );
        let suffixed = b"..OpenNML v1.2.3+3f2a1c9..";
        let problem = version_line_problem(suffixed, "1.2.3", false).unwrap();
        assert!(problem.contains("build suffix"), "{problem}");
        assert_eq!(version_line_problem(suffixed, "1.2.3", true), None);
        let problem = version_line_problem(b"..OpenNML v1.2.4..", "1.2.3", false).unwrap();
        assert!(problem.contains("does not contain"), "{problem}");
        let two = b"OpenNML v1.2.3\x00 and OpenNML v1.2.3+abc";
        let problem = version_line_problem(two, "1.2.3", false).unwrap();
        assert!(problem.contains("build suffix"), "{problem}");
    }

    fn test_release() -> Release {
        Release {
            package: "opennml-game".into(),
            version: "7.7.7".into(),
            exe: "OpenNML.exe".into(),
            pdb: "OpenNML.pdb".into(),
            manifest_path: Default::default(),
            workspace_root: Default::default(),
            companions: Vec::new(),
        }
    }

    /// A folder with every expected file; the exe is this test binary plus `exe_tail`.
    fn folder(release: &Release, changelog: &str, exe_tail: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("licenses")).unwrap();
        for name in release.expected_files() {
            let path = dir.path().join(&name);
            if name == release.exe {
                let mut bytes = fs::read(std::env::current_exe().unwrap()).unwrap();
                bytes.extend_from_slice(exe_tail);
                fs::write(path, bytes).unwrap();
            } else if name == "CHANGELOG.txt" {
                fs::write(path, changelog).unwrap();
            } else if name == "README.txt" || name == "LIESMICH.txt" {
                fs::write(path, "OpenNML 7.7.7\r\nOpenNML.exe\r\n").unwrap();
            } else {
                fs::write(path, "x\r\n").unwrap();
            }
        }
        dir
    }

    #[test]
    fn check_folder_reports_a_changelog_without_section() {
        let release = test_release();
        let crlf = folder(&release, "## v1.2.2 - 2026-01-01\r\n- x (#1)\r\n", b"");
        let findings = check_folder(crlf.path(), &release, true);
        assert!(
            findings.contains(&"CHANGELOG.txt: no section for v7.7.7".to_string()),
            "{findings:?}"
        );
        assert!(!findings.iter().any(|f| f.contains("CRLF")), "{findings:?}");

        let lf = folder(&release, "## v1.2.2 - 2026-01-01\n- x (#1)\n", b"");
        let findings = check_folder(lf.path(), &release, true);
        assert!(
            findings.contains(&"CHANGELOG.txt: no section for v7.7.7".to_string()),
            "{findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| f.starts_with("CHANGELOG.txt") && f.contains("CRLF")),
            "{findings:?}"
        );

        let ok = folder(&release, "## v7.7.7 - 2026-01-01\r\n- x (#1)\r\n", b"");
        let findings = check_folder(ok.path(), &release, true);
        assert!(
            !findings.iter().any(|f| f.starts_with("CHANGELOG.txt")),
            "{findings:?}"
        );
    }

    #[test]
    fn check_folder_allows_the_suffix_only_with_the_switch() {
        let release = test_release();
        // Built at run time so that this test binary does not contain the text itself.
        let tail = format!("OpenNML v{}+3f2a1c9", release.version);
        let dir = folder(&release, "## v7.7.7 - 2026-01-01\r\n", tail.as_bytes());
        let version_findings = |allow| -> Vec<String> {
            check_folder(dir.path(), &release, allow)
                .into_iter()
                .filter(|f| f.contains("version line"))
                .collect()
        };
        let strict = version_findings(false);
        assert_eq!(strict.len(), 1, "{strict:?}");
        assert!(strict[0].contains("build suffix"), "{strict:?}");
        assert!(version_findings(true).is_empty());
    }

    #[test]
    fn check_folder_checks_the_companions() {
        let mut release = test_release();
        release.companions.push(crate::release::Companion {
            package: "opennml-editor".into(),
            exe: "opennml-editor.exe".into(),
            pdb: "opennml_editor.pdb".into(),
            manifest_path: Default::default(),
        });
        let dir = folder(&release, "## v7.7.7 - 2026-01-01\r\n", b"");
        let editor = dir.path().join("opennml-editor.exe");
        fs::copy(std::env::current_exe().unwrap(), &editor).unwrap();
        let findings = check_folder(dir.path(), &release, true);
        let has = |part: &str| findings.iter().any(|f| f.contains(part));
        // The test binary is a console program; a companion is checked like the exe of the release, except for the
        // version line.
        assert!(has("opennml-editor.exe: subsystem is 3"), "{findings:?}");
        assert!(!has("opennml-editor.exe: does not contain"), "{findings:?}");
        assert!(
            has("README.txt: does not mention opennml-editor.exe"),
            "{findings:?}"
        );
        assert!(
            has("LIESMICH.txt: does not mention opennml-editor.exe"),
            "{findings:?}"
        );

        fs::remove_file(&editor).unwrap();
        let readme = "OpenNML 7.7.7\r\nOpenNML.exe\r\nopennml-editor.exe\r\n";
        fs::write(dir.path().join("README.txt"), readme).unwrap();
        let findings = check_folder(dir.path(), &release, true);
        let has = |part: &str| findings.iter().any(|f| f.contains(part));
        assert!(has("opennml-editor.exe: file is missing"), "{findings:?}");
        assert!(!has("README.txt"), "{findings:?}");
    }
}
