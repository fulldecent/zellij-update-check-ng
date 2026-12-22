use plugin::attest::read_attestation;
use plugin::catalog::{latest_feed, parse_listing, Catalog, LIST_PLUGINS};

#[test]
fn the_local_plugins_folder_parses_when_it_exists() {
    let output = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(LIST_PLUGINS)
        .output()
        .expect("list script");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("utf-8 listing");
    match parse_listing(&stdout).expect("listing") {
        Catalog::MissingFolder | Catalog::Empty => {}
        Catalog::Plugins(plugins) => {
            assert!(!plugins.is_empty());
            for plugin in plugins {
                let Some(sidecar) = plugin.sidecar else {
                    continue;
                };
                let attestation = read_attestation(&sidecar, &plugin.file_name)
                    .unwrap_or_else(|error| panic!("{}: {error}", plugin.file_name));
                assert!(
                    attestation.version.is_some(),
                    "{} has no version",
                    plugin.file_name
                );
                assert!(
                    latest_feed(
                        attestation.latest_url.as_deref(),
                        attestation.repository.as_deref(),
                        &plugin.file_name
                    )
                    .is_some(),
                    "{} has no latest link",
                    plugin.file_name
                );
            }
        }
    }
}
