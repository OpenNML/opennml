//! Suffix of the version line: which source state the program was built from.
//!
//! The form follows SemVer build metadata (`+` and dot-separated parts of `[0-9A-Za-z-]`), so the text is still a valid
//! version:
//!
//! - `+<7 hex>`: a build of a clean working tree at that commit;
//! - `+<7 hex>.dirty`: the working tree has uncommitted changes;
//! - `+unknown`: no readable Git state;
//! - empty: a release build. Only `OPENNML_RELEASE=1` in the environment of the build makes one; the release
//!   workflow sets it for the tag run, so the shipped program shows the bare version number.
//!
//! Used by `build.rs` (via `#[path]`, it sets `NML_VERSION_SUFFIX`) and, for its tests, by `main.rs`.

/// Suffix for `head` (output of `git rev-parse HEAD`, if readable), `dirty` (changes against `HEAD`) and `release`.
pub fn version_suffix(head: Option<&str>, dirty: bool, release: bool) -> String {
    if release {
        return String::new();
    }
    let short = head
        .map(str::trim)
        .filter(|h| h.len() >= 7 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|h| h[..7].to_ascii_lowercase());
    match short {
        Some(short) if dirty => format!("+{short}.dirty"),
        Some(short) => format!("+{short}"),
        None => "+unknown".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::version_suffix;

    const HEAD: &str = "3F2A1C9D4E5B60718293A4B5C6D7E8F901234567";

    #[test]
    fn release_has_no_suffix() {
        assert_eq!(version_suffix(Some(HEAD), false, true), "");
        assert_eq!(version_suffix(None, true, true), "");
    }

    #[test]
    fn clean_commit_gives_seven_lowercase_hex() {
        assert_eq!(version_suffix(Some(HEAD), false, false), "+3f2a1c9");
    }

    #[test]
    fn dirty_tree_adds_dirty() {
        assert_eq!(version_suffix(Some(HEAD), true, false), "+3f2a1c9.dirty");
    }

    #[test]
    fn no_git_gives_unknown() {
        assert_eq!(version_suffix(None, false, false), "+unknown");
        assert_eq!(version_suffix(Some("xyz"), false, false), "+unknown");
        assert_eq!(version_suffix(Some("3f2a1c"), false, false), "+unknown");
    }

    #[test]
    fn suffix_is_semver_build_metadata() {
        let results = [
            version_suffix(Some(HEAD), false, true),
            version_suffix(None, true, true),
            version_suffix(Some(HEAD), false, false),
            version_suffix(Some(HEAD), true, false),
            version_suffix(None, false, false),
            version_suffix(Some("xyz"), false, false),
            version_suffix(Some("3f2a1c"), false, false),
        ];
        for suffix in results {
            if suffix.is_empty() {
                continue;
            }
            let meta = suffix.strip_prefix('+').expect("starts with +");
            for part in meta.split('.') {
                assert!(!part.is_empty(), "{suffix}");
                assert!(
                    part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
                    "{suffix}"
                );
            }
        }
    }
}
