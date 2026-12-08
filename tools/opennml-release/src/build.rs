//! Builds the companions of the release ([`crate::release::COMPANIONS`]) the way `dist` builds the exe of the release.

use std::process::Command;

use anyhow::{Context, bail};

use crate::release::{Companion, Release};

/// The one target of the release (`targets` in `dist-workspace.toml`).
pub const TARGET: &str = "x86_64-pc-windows-msvc";
/// The cargo profile `dist` builds with (`Cargo.toml`); the exe and PDB land in `target/<TARGET>/<PROFILE>/`.
pub const PROFILE: &str = "dist";
/// What `dist` adds to `RUSTFLAGS` for `msvc-crt-static = true`: the C runtime is linked statically.
const CRT_STATIC: &str = "-Ctarget-feature=+crt-static";

/// `cargo rustc` for the binary of `companion`: profile and target of the release, the C runtime linked statically
/// like `dist` does (appended to `rustflags`, the `RUSTFLAGS` of the environment), and linked for the Windows GUI
/// subsystem (no console window), which is what `#![windows_subsystem = "windows"]` asks of the MSVC linker. The
/// linker switches apply to the binary only, so the program's sources need no `gui` feature.
pub fn build_command(companion: &Companion, rustflags: Option<&str>) -> Command {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let bin = companion.exe.strip_suffix(".exe").unwrap_or(&companion.exe);
    let mut command = Command::new(cargo);
    command
        .args(["rustc", "--locked", "--package", &companion.package])
        .args(["--bin", bin, "--profile", PROFILE, "--target", TARGET])
        .args([
            "--",
            "-Clink-arg=/SUBSYSTEM:WINDOWS",
            "-Clink-arg=/ENTRY:mainCRTStartup",
        ]);
    let rustflags = match rustflags.map(str::trim).filter(|f| !f.is_empty()) {
        Some(flags) => format!("{flags} {CRT_STATIC}"),
        None => CRT_STATIC.to_string(),
    };
    command.env("RUSTFLAGS", rustflags);
    command
}

/// Builds every companion of `release` in the workspace root.
pub fn build_companions(release: &Release) -> anyhow::Result<()> {
    let rustflags = std::env::var("RUSTFLAGS").ok();
    for companion in &release.companions {
        let status = build_command(companion, rustflags.as_deref())
            .current_dir(&release.workspace_root)
            .status()
            .with_context(|| format!("running cargo rustc for {}", companion.package))?;
        if !status.success() {
            bail!("building {} failed ({status})", companion.package);
        }
        println!(
            "built target/{TARGET}/{PROFILE}/{} and {}",
            companion.exe, companion.pdb
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn editor() -> Companion {
        Companion {
            package: "opennml-editor".into(),
            exe: "opennml-editor.exe".into(),
            pdb: "opennml_editor.pdb".into(),
            manifest_path: Default::default(),
        }
    }

    fn args(command: &Command) -> Vec<&str> {
        command
            .get_args()
            .map(|a| a.to_str().expect("argument is UTF-8"))
            .collect()
    }

    fn rustflags(command: &Command) -> Option<&OsStr> {
        command
            .get_envs()
            .find(|(key, _)| *key == "RUSTFLAGS")
            .and_then(|(_, value)| value)
    }

    #[test]
    fn companion_builds_like_the_release_exe() {
        let command = build_command(&editor(), None);
        assert_eq!(
            args(&command),
            [
                "rustc",
                "--locked",
                "--package",
                "opennml-editor",
                "--bin",
                "opennml-editor",
                "--profile",
                "dist",
                "--target",
                "x86_64-pc-windows-msvc",
                "--",
                "-Clink-arg=/SUBSYSTEM:WINDOWS",
                "-Clink-arg=/ENTRY:mainCRTStartup",
            ]
        );
        assert_eq!(
            rustflags(&command),
            Some(OsStr::new("-Ctarget-feature=+crt-static"))
        );
    }

    #[test]
    fn companion_build_keeps_the_rustflags_of_the_environment() {
        let command = build_command(&editor(), Some("-Dwarnings"));
        assert_eq!(
            rustflags(&command),
            Some(OsStr::new("-Dwarnings -Ctarget-feature=+crt-static"))
        );
    }
}
