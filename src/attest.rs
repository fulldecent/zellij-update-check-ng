//! Read a Sigstore sidecar and compare the local release with the fetched one.
//!
//! The sidecar is JSONL. Each line is a Sigstore bundle. The in-toto statement
//! is the base64 DSSE payload. This copy reads that statement. It does not
//! check the signature.

use base64::Engine;
use serde_json::Value;

pub const REFERENCE_PREDICATE: &str = "https://in-toto.io/attestation/reference/v0.1";
pub const LATEST_MANIFEST: &str = "latest-attestation-manifest";
pub const SLSA_PROVENANCE: &str = "https://slsa.dev/provenance/v1";
pub const GITHUB_WORKFLOW_BUILD: &str = "https://actions.github.io/buildtypes/workflow/v1";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attestation {
    pub version: Option<String>,
    pub sha256: Option<String>,
    pub latest_url: Option<String>,
    /// GitHub repository from the workflow provenance, when that statement is about this wasm.
    pub repository: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Checking,
    UpToDate,
    UpdateAvailable,
    LocalIsNewer,
    Mismatch,
    NoAttestation,
    NoVersion,
    NoLatestLink,
    CouldNotLoad(u16),
    Unreadable,
    Uncompared,
}

impl Status {
    pub fn label(&self) -> String {
        match self {
            Status::Checking => "checking".to_owned(),
            Status::UpToDate => "up to date".to_owned(),
            Status::UpdateAvailable => "update available".to_owned(),
            Status::LocalIsNewer => "local is newer".to_owned(),
            Status::Mismatch => "version mismatch".to_owned(),
            Status::NoAttestation => "no attestation".to_owned(),
            Status::NoVersion => "no version".to_owned(),
            Status::NoLatestLink => "no latest link".to_owned(),
            Status::CouldNotLoad(status) => format!("could not load ({status})"),
            Status::Unreadable => "could not read".to_owned(),
            Status::Uncompared => "could not compare".to_owned(),
        }
    }

    pub fn tone(&self) -> Tone {
        match self {
            Status::UpToDate => Tone::Good,
            Status::UpdateAvailable | Status::LocalIsNewer => Tone::Ready,
            Status::Mismatch | Status::CouldNotLoad(_) | Status::Unreadable => Tone::Bad,
            Status::Checking
            | Status::NoAttestation
            | Status::NoVersion
            | Status::NoLatestLink
            | Status::Uncompared => Tone::Plain,
        }
    }

    pub fn can_update(&self) -> bool {
        matches!(self, Status::UpdateAvailable | Status::Mismatch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Ready,
    Bad,
    Plain,
}

pub fn read_attestation(jsonl: &str, artifact: &str) -> Result<Attestation, String> {
    let mut attestation = Attestation::default();
    let mut any_statement = false;
    for line in jsonl.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(bundle) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(payload) = bundle
            .pointer("/dsseEnvelope/payload")
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(bytes) = decode_payload(payload) else {
            continue;
        };
        let Ok(statement) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        any_statement = true;
        apply_statement(&mut attestation, &statement, artifact);
    }
    if !any_statement {
        return Err("Could not read the attestation.".to_owned());
    }
    Ok(attestation)
}

fn apply_statement(attestation: &mut Attestation, statement: &Value, artifact: &str) {
    let Some(predicate_type) = statement.get("predicateType").and_then(Value::as_str) else {
        return;
    };
    if predicate_type == "urn:version" {
        if let Some(version) = statement
            .pointer("/predicate/version")
            .and_then(Value::as_str)
            .filter(|version| !version.is_empty())
        {
            attestation.version = Some(version.to_owned());
        }
        if let Some(sha256) = subject_sha256(statement, artifact) {
            attestation.sha256 = Some(sha256);
        }
        return;
    }
    if predicate_type == SLSA_PROVENANCE {
        // The repository is only a latest-release hint for this wasm.
        if subject_sha256(statement, artifact).is_none() {
            return;
        }
        if statement
            .pointer("/predicate/buildDefinition/buildType")
            .and_then(Value::as_str)
            != Some(GITHUB_WORKFLOW_BUILD)
        {
            return;
        }
        if let Some(repository) = statement
            .pointer("/predicate/buildDefinition/externalParameters/workflow/repository")
            .and_then(Value::as_str)
            .filter(|repository| !repository.is_empty())
        {
            attestation.repository = Some(repository.to_owned());
        }
        return;
    }
    if predicate_type != REFERENCE_PREDICATE {
        return;
    }
    let Some(references) = statement
        .pointer("/predicate/references")
        .and_then(Value::as_array)
    else {
        return;
    };
    for reference in references {
        if reference.get("name").and_then(Value::as_str) != Some(LATEST_MANIFEST) {
            continue;
        }
        if let Some(url) = reference.get("downloadLocation").and_then(Value::as_str) {
            attestation.latest_url = Some(url.to_owned());
        }
    }
}

fn subject_sha256(statement: &Value, artifact: &str) -> Option<String> {
    let subjects = statement.get("subject")?.as_array()?;
    let subject = subjects
        .iter()
        .find(|subject| subject.get("name").and_then(Value::as_str) == Some(artifact))?;
    subject
        .pointer("/digest/sha256")
        .and_then(Value::as_str)
        .filter(|sha256| !sha256.is_empty())
        .map(ToOwned::to_owned)
}

fn decode_payload(payload: &str) -> Option<Vec<u8>> {
    let compact: String = payload
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect();
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&compact) {
        return Some(bytes);
    }
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact) {
        return Some(bytes);
    }
    if let Ok(bytes) = base64::engine::general_purpose::URL_SAFE.decode(&compact) {
        return Some(bytes);
    }
    if let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&compact) {
        return Some(bytes);
    }
    None
}

pub fn judge(
    local_version: Option<&str>,
    local_hash: Option<&str>,
    latest_version: Option<&str>,
    latest_hash: Option<&str>,
) -> Status {
    let Some(latest_version) = latest_version.filter(|version| !version.is_empty()) else {
        return Status::Unreadable;
    };
    let Some(local_version) = local_version.filter(|version| !version.is_empty()) else {
        return Status::NoVersion;
    };
    let order = match (parse_version(local_version), parse_version(latest_version)) {
        (Some(local), Some(latest)) => local.cmp(&latest),
        _ if local_version == latest_version => std::cmp::Ordering::Equal,
        _ => return Status::Uncompared,
    };
    match order {
        std::cmp::Ordering::Less => Status::UpdateAvailable,
        std::cmp::Ordering::Greater => Status::LocalIsNewer,
        std::cmp::Ordering::Equal => match (local_hash, latest_hash) {
            (Some(local), Some(latest)) if !local.eq_ignore_ascii_case(latest) => Status::Mismatch,
            _ => Status::UpToDate,
        },
    }
}

fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_missing_link_is_not_an_error() {
        assert_eq!(Status::NoLatestLink.tone(), Tone::Plain);
        assert_eq!(Status::UpdateAvailable.tone(), Tone::Ready);
        assert_eq!(Status::UpToDate.tone(), Tone::Good);
        assert_eq!(Status::CouldNotLoad(404).tone(), Tone::Bad);
    }

    fn bundle(statement: &Value) -> String {
        let payload = base64::engine::general_purpose::STANDARD
            .encode(serde_json::to_vec(statement).unwrap());
        serde_json::to_string(&json!({
            "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
            "dsseEnvelope": {
                "payloadType": "application/vnd.in-toto+json",
                "payload": payload
            }
        }))
        .unwrap()
    }

    fn sample(version: &str, sha: &str, latest: Option<&str>) -> String {
        let artifact = "com.github.fulldecent.zellij-about-ng.wasm";
        let version_line = bundle(&json!({
            "_type": "https://in-toto.io/Statement/v1",
            "subject": [{
                "name": "other.wasm",
                "digest": { "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }
            }, {
                "name": artifact,
                "digest": { "sha256": sha }
            }],
            "predicateType": "urn:version",
            "predicate": { "version": version }
        }));
        let mut lines = vec![version_line];
        if let Some(latest) = latest {
            lines.push(bundle(&json!({
                "_type": "https://in-toto.io/Statement/v1",
                "subject": [{
                    "name": artifact,
                    "digest": { "sha256": sha }
                }],
                "predicateType": REFERENCE_PREDICATE,
                "predicate": {
                    "attester": { "id": "https://github.com/fulldecent/zellij-about-ng/.github/workflows/release.yml@refs/heads/main" },
                    "references": [{
                        "name": LATEST_MANIFEST,
                        "downloadLocation": latest,
                        "mediaType": "application/jsonl"
                    }]
                }
            })));
        }
        lines.join("\n")
    }

    #[test]
    fn reads_the_version_the_matching_digest_and_the_latest_link() {
        let jsonl = sample(
            "1.0.0",
            "47984fdb80683351a387d3a5a906987e65b6cf35fa8527216a72d52257c06deb",
            Some("https://github.com/fulldecent/zellij-about-ng/releases/latest/download/com.github.fulldecent.zellij-about-ng.wasm.sigstore.jsonl"),
        );
        let attestation =
            read_attestation(&jsonl, "com.github.fulldecent.zellij-about-ng.wasm").unwrap();
        assert_eq!(attestation.version.as_deref(), Some("1.0.0"));
        assert_eq!(
            attestation.sha256.as_deref(),
            Some("47984fdb80683351a387d3a5a906987e65b6cf35fa8527216a72d52257c06deb")
        );
        assert!(attestation
            .latest_url
            .unwrap()
            .ends_with("com.github.fulldecent.zellij-about-ng.wasm.sigstore.jsonl"));
    }

    #[test]
    fn a_provenance_line_does_not_hide_the_version() {
        let provenance = bundle(&json!({
            "_type": "https://in-toto.io/Statement/v1",
            "subject": [{ "name": "plugin.wasm", "digest": { "sha256": "abc" } }],
            "predicateType": "https://slsa.dev/provenance/v1",
            "predicate": { "buildDefinition": {}, "runDetails": {} }
        }));
        let version = bundle(&json!({
            "_type": "https://in-toto.io/Statement/v1",
            "subject": [{ "name": "plugin.wasm", "digest": { "sha256": "def" } }],
            "predicateType": "urn:version",
            "predicate": { "version": "0.2.1" }
        }));
        let attestation =
            read_attestation(&format!("{provenance}\n{version}\n"), "plugin.wasm").unwrap();
        assert_eq!(attestation.version.as_deref(), Some("0.2.1"));
        assert_eq!(attestation.sha256.as_deref(), Some("def"));
        assert_eq!(attestation.latest_url, None);
        assert_eq!(attestation.repository, None);
    }

    #[test]
    fn reads_the_github_repository_from_provenance() {
        let provenance = bundle(&json!({
            "_type": "https://in-toto.io/Statement/v1",
            "subject": [{ "name": "plugin.wasm", "digest": { "sha256": "abc" } }],
            "predicateType": SLSA_PROVENANCE,
            "predicate": {
                "buildDefinition": {
                    "buildType": GITHUB_WORKFLOW_BUILD,
                    "externalParameters": {
                        "workflow": { "repository": "https://github.com/fulldecent/zellij-about-ng" }
                    }
                },
                "runDetails": {}
            }
        }));
        let attestation = read_attestation(&provenance, "plugin.wasm").unwrap();
        assert_eq!(
            attestation.repository.as_deref(),
            Some("https://github.com/fulldecent/zellij-about-ng")
        );
        let other = read_attestation(&provenance, "other.wasm").unwrap();
        assert_eq!(other.repository, None);
    }

    #[test]
    fn rejects_a_file_with_no_statement() {
        assert!(read_attestation("not json\n", "plugin.wasm").is_err());
    }

    #[test]
    fn compares_version_and_digest() {
        let hash = Some("abc");
        assert_eq!(
            judge(Some("1.0.0"), hash, Some("1.0.0"), hash),
            Status::UpToDate
        );
        assert_eq!(
            judge(Some("1.0.0"), hash, Some("1.0.0"), None),
            Status::UpToDate
        );
        assert_eq!(
            judge(Some("1.1.1"), hash, Some("1.2.0"), Some("def")),
            Status::UpdateAvailable
        );
        assert_eq!(
            judge(Some("0.2.1"), hash, Some("0.2.0"), Some("def")),
            Status::LocalIsNewer
        );
        assert_eq!(
            judge(Some("1.0.0"), hash, Some("1.0.0"), Some("DEF")),
            Status::Mismatch
        );
        assert_eq!(judge(None, None, Some("1.0.0"), hash), Status::NoVersion);
        assert_eq!(judge(Some("1.0.0"), hash, None, None), Status::Unreadable);
        assert_eq!(
            judge(Some("1.0.0-rc.1"), hash, Some("1.0.0"), hash),
            Status::Uncompared
        );
    }
}
