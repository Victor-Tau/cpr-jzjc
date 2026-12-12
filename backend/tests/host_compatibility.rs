use semver::{Version, VersionReq};
use serde_json::Value;

#[test]
fn host_manifest_reserves_the_current_rc_series() {
    let manifest: Value = serde_json::from_str(include_str!("../../plugin.json")).unwrap();
    let requirement = VersionReq::parse(manifest["engines"]["codex-proxy-rs"].as_str().unwrap())
        .expect("the host uses Rust semver to parse this requirement");
    for supported in [
        "3.54.0",
        "3.63.0",
        "3.64.0",
        "3.64.1-rc.1",
        "3.64.1-rc.2",
        "3.64.1-rc.10000",
    ] {
        assert!(
            requirement.matches(&Version::parse(supported).unwrap()),
            "{supported}"
        );
    }
    for unsupported in [
        "3.53.1",
        "3.63.1-rc.2",
        "3.64.1-rc0",
        "3.64.1",
        "3.64.2-rc.1",
        "3.65.0-rc.1",
    ] {
        assert!(
            !requirement.matches(&Version::parse(unsupported).unwrap()),
            "{unsupported}"
        );
    }
}
