use gateway_plugin_sdk::{Capability, Manifest, PROTOCOL_VERSION, Stage};
use semver::Version;

#[test]
fn host_manifest_requires_cpr_370_rc3_middleware() {
    let manifest = Manifest::from_author_slice(include_bytes!("../../plugin.json")).unwrap();
    assert_eq!(PROTOCOL_VERSION, 7);
    assert_eq!(manifest.manifest_version, 2);
    let middleware = &manifest.contributes[&Capability::Middleware];
    assert_eq!(middleware.version, 7);
    assert_eq!(middleware.stages, [Stage::Attempt]);
    let requirement = manifest.engines.codex_proxy_rs;
    for supported in ["3.70.0-rc.3", "3.70.0-rc.10000", "3.70.0+build.1", "3.70.0"] {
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
        "3.70.1",
    ] {
        assert!(
            !requirement.matches(&Version::parse(unsupported).unwrap()),
            "{unsupported}"
        );
    }
}
