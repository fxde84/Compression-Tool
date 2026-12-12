use semver::Version;

fn newer_stable(current: &Version, tag: &str) -> Option<Version> {
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
    (version.pre.is_empty() && version.cmp_precedence(current).is_gt()).then_some(version)
}

#[tauri::command]
pub(crate) fn newer_release_version(app: tauri::AppHandle, tag: String) -> Option<String> {
    newer_stable(&app.package_info().version, &tag).map(|version| version.to_string())
}

#[tauri::command]
pub(crate) fn open_release_page(app: tauri::AppHandle, tag: String) -> bool {
    // Only a SemVer tag for this repository can become part of a browser URL.
    newer_stable(&app.package_info().version, &tag).is_some()
        && crate::startup::open_web_page(&format!(
            "https://github.com/fxde84/FX-Compress-and-Convert/releases/tag/{tag}"
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_offer_the_matching_stable_release() {
        for version in ["0.2.0-dev.11", "0.2.0-rc.1"] {
            let current = Version::parse(version).unwrap();
            assert!(newer_stable(&current, "v0.1.1").is_none());
            assert!(newer_stable(&current, "v0.2.0-rc.2").is_none());
            assert_eq!(
                newer_stable(&current, "v0.2.0"),
                Some(Version::new(0, 2, 0))
            );
        }
    }

    #[test]
    fn offers_only_newer_stable_versions() {
        let current = Version::new(1, 2, 9);
        for tag in ["v1.2.10", "1.10.0", "v2.0.0+windows"] {
            assert!(newer_stable(&current, tag).is_some(), "{tag}");
        }
        for tag in [
            "v1.2.9",
            "1.2.9+build2",
            "v1.2.8",
            "v2.0.0-beta.1",
            "nightly",
            "v1.3.0/extra",
            "https://example.com",
            "",
        ] {
            assert!(newer_stable(&current, tag).is_none(), "{tag}");
        }
        let preview = Version::parse("1.3.0-beta.1").unwrap();
        assert_eq!(
            newer_stable(&preview, "v1.3.0"),
            Some(Version::new(1, 3, 0))
        );
    }
}
