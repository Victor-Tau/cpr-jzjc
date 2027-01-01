use gateway_plugin_sdk::{Capability, Manifest, PROTOCOL_VERSION, Stage};
use semver::Version;

#[test]
fn host_manifest_requires_cpr_372_rc2_rpc_v9() {
    let manifest = Manifest::from_author_slice(include_bytes!("../../plugin.json")).unwrap();
    assert_eq!(PROTOCOL_VERSION, 9);
    assert_eq!(manifest.manifest_version, 2);
    let middleware = &manifest.contributes[&Capability::Middleware];
    assert_eq!(middleware.version, 7);
    assert_eq!(middleware.stages, [Stage::Attempt]);
    let requirement = manifest.engines.codex_proxy_rs;
    assert_eq!(manifest.contributes[&Capability::Scheduler].version, 6);
    for supported in ["3.72.0-rc.2", "3.72.0-rc.2+build.1"] {
        assert!(
            requirement.matches(&Version::parse(supported).unwrap()),
            "{supported}"
        );
    }
    for unsupported in [
        "3.68.0-rc.2",
        "3.68.1",
        "3.69.0-beta.1",
        "3.69.0-rc.3",
        "3.69.1-rc.1",
        "3.69.0",
        "3.70.0-beta.1",
        "3.70.0-rc",
        "3.70.0-rc.1",
        "3.70.0-rc.2",
        "3.70.0-rc.3",
        "3.70.0-rc.4",
        "3.70.0",
        "3.70.1-rc.2",
        "3.70.1",
        "3.70.2-rc.1",
        "3.71.0",
        "3.72.0-rc.1",
        "3.72.0",
        "3.72.0-rc.3",
    ] {
        assert!(
            !requirement.matches(&Version::parse(unsupported).unwrap()),
            "{unsupported}"
        );
    }
}
