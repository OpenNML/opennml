//! Which packages and binaries are shipped, read from `cargo metadata`.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, bail};
use serde_json::Value;

pub struct Release {
    pub package: String,
    pub version: String,
    pub exe: String,
    pub pdb: String,
    pub manifest_path: PathBuf,
    pub workspace_root: PathBuf,
    /// Further programs in the archive, next to the exe `dist` builds.
    pub companions: Vec<Companion>,
}

/// Packages whose program the archive ships next to the exe of the release. The level editor is a preview (its window
/// title says so, and the readme files have a section on it).
pub const COMPANIONS: &[&str] = &["opennml-editor"];

/// A program shipped next to the exe of the release ([`COMPANIONS`]): `dist` builds only the one package with
/// `dist = true`, so `opennml-release build` builds these, and `dist` packs their exe and PDB as `include` files.
pub struct Companion {
    pub package: String,
    pub exe: String,
    pub pdb: String,
    pub manifest_path: PathBuf,
}

/// The name of the package and of its one `bin` target.
fn binary_of(package: &Value) -> anyhow::Result<(&str, &str)> {
    let name = package["name"].as_str().context("package has no name")?;
    let bins: Vec<&str> = package["targets"]
        .as_array()
        .map(|t| t.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|t| {
            t["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "bin"))
        })
        .filter_map(|t| t["name"].as_str())
        .collect();
    let [bin] = bins.as_slice() else {
        bail!(
            "package `{name}` has {} binary targets, expected one",
            bins.len()
        );
    };
    Ok((name, bin))
}

/// Name of the exe and of the PDB that rustc writes for the binary `bin` on Windows.
fn exe_and_pdb(bin: &str) -> (String, String) {
    (
        format!("{bin}.exe"),
        format!("{}.pdb", bin.replace('-', "_")),
    )
}

fn manifest_path(package: &Value) -> anyhow::Result<PathBuf> {
    Ok(package["manifest_path"]
        .as_str()
        .context("package has no manifest_path")?
        .into())
}

/// Finds the one package with `metadata.dist.dist == true` and its one `bin` target, and the packages named in
/// `companions`, each with its one `bin` target.
pub fn from_metadata(json: &Value, companions: &[&str]) -> anyhow::Result<Release> {
    let packages = json["packages"]
        .as_array()
        .context("metadata has no `packages`")?;
    let shipped: Vec<&Value> = packages
        .iter()
        .filter(|p| p["metadata"]["dist"]["dist"].as_bool() == Some(true))
        .collect();
    let package = match shipped.as_slice() {
        [one] => *one,
        [] => bail!("no package has `package.metadata.dist.dist = true`"),
        _ => bail!(
            "{} packages have `package.metadata.dist.dist = true`, expected one",
            shipped.len()
        ),
    };
    let (name, bin) = binary_of(package)?;
    let (exe, pdb) = exe_and_pdb(bin);
    let companions = companions
        .iter()
        .map(|&wanted| {
            let companion = packages
                .iter()
                .find(|p| p["name"].as_str() == Some(wanted))
                .with_context(|| format!("the workspace has no package `{wanted}` to ship"))?;
            let (package, bin) = binary_of(companion)?;
            let (exe, pdb) = exe_and_pdb(bin);
            Ok(Companion {
                package: package.to_string(),
                exe,
                pdb,
                manifest_path: manifest_path(companion)?,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok(Release {
        package: name.to_string(),
        version: package["version"]
            .as_str()
            .context("package has no version")?
            .to_string(),
        exe,
        pdb,
        manifest_path: manifest_path(package)?,
        workspace_root: json["workspace_root"]
            .as_str()
            .context("metadata has no workspace_root")?
            .into(),
        companions,
    })
}

/// Runs `cargo metadata` in the current directory.
pub fn load() -> anyhow::Result<Release> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .context("running cargo metadata")?;
    if !output.status.success() {
        bail!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let json: Value =
        serde_json::from_slice(&output.stdout).context("parsing cargo metadata output")?;
    from_metadata(&json, COMPANIONS)
}

impl Release {
    /// Paths of the files a release archive contains, with `/` separators.
    pub fn expected_files(&self) -> Vec<String> {
        let mut files = vec![self.exe.clone(), self.pdb.clone()];
        for companion in &self.companions {
            files.push(companion.exe.clone());
            files.push(companion.pdb.clone());
        }
        files.extend([
            "README.txt".into(),
            "LIESMICH.txt".into(),
            "LICENSE.txt".into(),
            "CHANGELOG.txt".into(),
            "licenses/COPYING.LGPLv2.1.txt".into(),
            "licenses/CC-BY-SA-4.0.txt".into(),
            "licenses/THIRD-PARTY.txt".into(),
        ]);
        files
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn package(name: &str, dist: bool, bin: &str) -> Value {
        let mut p = json!({
            "name": name,
            "version": "1.2.3",
            "manifest_path": format!("/w/{name}/Cargo.toml"),
            "targets": [{"kind": ["bin"], "name": bin}, {"kind": ["lib"], "name": name}],
            "metadata": null,
        });
        if dist {
            p["metadata"] = json!({"dist": {"dist": true}});
        }
        p
    }

    fn metadata(packages: Vec<Value>) -> Value {
        json!({"packages": packages, "workspace_root": "/w"})
    }

    #[test]
    fn from_metadata_finds_the_dist_binary() {
        let json = metadata(vec![
            package("opennml-game", true, "opennml-game"),
            package("opennml-viewer", false, "opennml-viewer"),
        ]);
        let r = from_metadata(&json, &[]).unwrap();
        assert_eq!(r.package, "opennml-game");
        assert_eq!(r.version, "1.2.3");
        assert_eq!(r.exe, "opennml-game.exe");
        assert_eq!(r.pdb, "opennml_game.pdb");
        assert_eq!(r.expected_files().len(), 9);
        assert!(r.expected_files().contains(&"CHANGELOG.txt".to_string()));

        let json = metadata(vec![package("opennml-game", true, "OpenNML")]);
        let r = from_metadata(&json, &[]).unwrap();
        assert_eq!(r.exe, "OpenNML.exe");
        assert_eq!(r.pdb, "OpenNML.pdb");

        assert!(r.companions.is_empty());

        assert!(from_metadata(&metadata(vec![package("a", false, "a")]), &[]).is_err());
        assert!(
            from_metadata(
                &metadata(vec![package("a", true, "a"), package("b", true, "b")]),
                &[]
            )
            .is_err()
        );
    }

    #[test]
    fn from_metadata_finds_the_companions() {
        let json = metadata(vec![
            package("opennml-game", true, "OpenNML"),
            package("opennml-editor", false, "opennml-editor"),
            package("opennml-viewer", false, "opennml-viewer"),
        ]);
        let r = from_metadata(&json, &["opennml-editor"]).unwrap();
        assert_eq!(r.companions.len(), 1);
        let editor = &r.companions[0];
        assert_eq!(editor.package, "opennml-editor");
        assert_eq!(editor.exe, "opennml-editor.exe");
        assert_eq!(editor.pdb, "opennml_editor.pdb");
        assert_eq!(
            editor.manifest_path,
            PathBuf::from("/w/opennml-editor/Cargo.toml")
        );
        let files = r.expected_files();
        assert_eq!(files.len(), 11);
        for name in ["OpenNML.exe", "opennml-editor.exe", "opennml_editor.pdb"] {
            assert!(files.contains(&name.to_string()), "{name}");
        }

        // A missing companion, and one with two binary targets, are errors.
        assert!(from_metadata(&json, &["opennml-missing"]).is_err());
        let mut two = package("x", false, "x");
        two["targets"] = json!([{"kind": ["bin"], "name": "a"}, {"kind": ["bin"], "name": "b"}]);
        assert!(from_metadata(&metadata(vec![package("g", true, "g"), two]), &["x"]).is_err());
    }

    #[test]
    fn metadata_of_this_workspace_ships_the_editor() {
        let r = load().unwrap();
        let exes: Vec<&str> = r.companions.iter().map(|c| c.exe.as_str()).collect();
        assert_eq!(exes, ["opennml-editor.exe"]);
    }

    #[test]
    fn metadata_of_this_workspace_has_one_dist_binary() {
        let r = load().unwrap();
        assert_eq!(r.version, env!("CARGO_PKG_VERSION"));
        assert!(r.exe.ends_with(".exe"));
    }

    fn read_toml(path: &std::path::Path) -> toml::Table {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
        text.parse()
            .unwrap_or_else(|e| panic!("parsing {}: {e}", path.display()))
    }

    /// The third-party overview accepts the licenses of `deny.toml` plus the LGPL of the video decoder. A license added
    /// to `deny.toml` alone would otherwise fail only when the release files are generated.
    #[test]
    fn about_accepted_matches_deny_allow() {
        let root = load().unwrap().workspace_root;
        let names = |table: &toml::Table, key: &str| -> std::collections::BTreeSet<String> {
            table[key]
                .as_array()
                .unwrap_or_else(|| panic!("`{key}` array"))
                .iter()
                .map(|v| v.as_str().expect("license is a string").to_owned())
                .collect()
        };
        let about = read_toml(&root.join("tools/opennml-release/about.toml"));
        let deny = read_toml(&root.join("deny.toml"));
        let mut expected = names(deny["licenses"].as_table().expect("`[licenses]`"), "allow");
        expected.insert("LGPL-2.1-or-later".to_owned());
        assert_eq!(names(&about, "accepted"), expected);
    }

    /// The archive `dist` packs must hold the PDB of the shipped binary, built with the `gui` feature.
    #[test]
    fn dist_config_matches_binary() {
        let r = load().unwrap();
        let config = read_toml(&r.workspace_root.join("dist-workspace.toml"));
        let dist = config["dist"].as_table().expect("`[dist]` table");

        let include: Vec<&str> = dist["include"]
            .as_array()
            .expect("`include` array")
            .iter()
            .map(|v| v.as_str().expect("`include` entry is a string"))
            .collect();
        // The companions lie where `opennml-release build` puts them: in the same profile and target folder.
        let built = |file: &str| format!("target/x86_64-pc-windows-msvc/dist/{file}");
        let mut expected = vec![
            "target/release-files/README.txt".to_string(),
            "target/release-files/LIESMICH.txt".into(),
            "target/release-files/LICENSE.txt".into(),
            "target/release-files/CHANGELOG.txt".into(),
            "target/release-files/licenses".into(),
            built(&r.pdb),
        ];
        for companion in &r.companions {
            expected.push(built(&companion.exe));
            expected.push(built(&companion.pdb));
        }
        assert_eq!(include, expected);
        assert_eq!(dist["cargo-dist-version"].as_str(), Some("0.34.0"));
        let targets: Vec<&str> = dist["targets"]
            .as_array()
            .expect("`targets` array")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(targets, ["x86_64-pc-windows-msvc"]);
        assert_eq!(dist["auto-includes"].as_bool(), Some(false));

        let manifest = read_toml(&r.manifest_path);
        let features = manifest["package"]["metadata"]["dist"]
            .get("features")
            .and_then(|f| f.as_array())
            .map(|f| f.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>());
        assert_eq!(features, Some(vec!["gui"]));
    }
}
