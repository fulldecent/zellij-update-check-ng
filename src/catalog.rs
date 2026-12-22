//! List wasm files in the Zellij plugins folder and read each sidecar.
//!
//! A plugin cannot read that folder itself. The host runs the script below.

use base64::Engine;

/// Byte length, not a sentinel. Attestation text can contain the word PLUGIN.
pub const LIST_PLUGINS: &str = r#"
export LC_ALL=C
if [ -z "${HOME:-}" ] || [ ! -d "${HOME}/.config/zellij/plugins" ]; then
  printf 'NODIR\n'
  exit 0
fi
cd "${HOME}/.config/zellij/plugins" || {
  printf 'NODIR\n'
  exit 0
}
found=0
for wasm in *.wasm; do
  if [ ! -f "$wasm" ]; then
    continue
  fi
  found=1
  printf 'PLUGIN %s\n' "$wasm"
  side="${wasm}.sigstore.jsonl"
  if [ -f "$side" ]; then
    size=$(wc -c < "$side" | tr -d '[:space:]')
    printf 'SIDECAR %s\n' "$size"
    cat "$side"
  else
    printf 'NOSIDECAR\n'
  fi
done
if [ "$found" -eq 0 ]; then
  printf 'EMPTY\n'
fi
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub file_name: String,
    pub sidecar: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Catalog {
    MissingFolder,
    Empty,
    Plugins(Vec<Listed>),
}

pub fn parse_listing(stdout: &str) -> Result<Catalog, String> {
    if stdout == "NODIR" || stdout == "NODIR\n" {
        return Ok(Catalog::MissingFolder);
    }
    let bytes = stdout.as_bytes();
    let mut index = 0usize;
    let mut plugins = Vec::new();
    let mut empty = false;
    while index < bytes.len() {
        let rest = &stdout[index..];
        if rest == "EMPTY" || rest == "EMPTY\n" {
            empty = true;
            break;
        }
        let Some(line_end) = rest.find('\n') else {
            return Err("The plugin list was cut off.".to_owned());
        };
        let line = &rest[..line_end];
        index += line_end + 1;
        if line.is_empty() {
            continue;
        }
        let Some(name) = line.strip_prefix("PLUGIN ") else {
            return Err("The plugin list could not be read.".to_owned());
        };
        if name.is_empty() || name.contains('/') {
            return Err("The plugin list could not be read.".to_owned());
        }
        if index > bytes.len() {
            return Err("The plugin list was cut off.".to_owned());
        }
        let rest = &stdout[index..];
        let Some(line_end) = rest.find('\n') else {
            return Err("The plugin list was cut off.".to_owned());
        };
        let line = &rest[..line_end];
        index += line_end + 1;
        if line == "NOSIDECAR" {
            plugins.push(Listed {
                file_name: name.to_owned(),
                sidecar: None,
            });
            continue;
        }
        let Some(size) = line.strip_prefix("SIDECAR ") else {
            return Err("The plugin list could not be read.".to_owned());
        };
        let size: usize = size
            .parse()
            .map_err(|_| "The plugin list could not be read.".to_owned())?;
        let end = index
            .checked_add(size)
            .ok_or_else(|| "The plugin list was cut off.".to_owned())?;
        if end > stdout.len() {
            return Err("The plugin list was cut off.".to_owned());
        }
        let sidecar = stdout[index..end].to_owned();
        index = end;
        plugins.push(Listed {
            file_name: name.to_owned(),
            sidecar: Some(sidecar),
        });
    }
    if plugins.is_empty() {
        if empty {
            return Ok(Catalog::Empty);
        }
        return Err("The plugin list could not be read.".to_owned());
    }
    Ok(Catalog::Plugins(plugins))
}

pub fn display_name(file_name: &str) -> String {
    let stem = file_name.strip_suffix(".wasm").unwrap_or(file_name);
    let rest = stem.strip_prefix("com.github.").unwrap_or(stem);
    match rest.split_once('.') {
        Some(("fulldecent", repo)) if !repo.is_empty() => repo.to_owned(),
        _ => rest.to_owned(),
    }
}

/// The named link wins. Otherwise the GitHub repository on the provenance
/// statement names the current release asset for this wasm.
pub fn latest_feed(
    signed_url: Option<&str>,
    repository: Option<&str>,
    file_name: &str,
) -> Option<String> {
    if let Some(url) = signed_url.and_then(https_url) {
        return Some(url.to_owned());
    }
    let repository = repository?;
    let (owner, repo) = github_repo(repository)?;
    if !file_name_ok(file_name) {
        return None;
    }
    Some(format!(
        "https://github.com/{owner}/{repo}/releases/latest/download/{file_name}.sigstore.jsonl"
    ))
}

fn github_repo(repository: &str) -> Option<(&str, &str)> {
    let rest = https_url(repository)?.strip_prefix("https://github.com/")?;
    if rest.contains('?') || rest.contains('#') {
        return None;
    }
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, repo) = rest.split_once('/')?;
    if repo.contains('/') || !github_segment(owner) || !github_segment(repo) {
        return None;
    }
    Some((owner, repo))
}

fn github_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 100
        && !segment.starts_with('.')
        && !segment.ends_with('.')
        && !segment.contains("..")
        && segment.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

/// The wasm is the manifest URL with `.sigstore.jsonl` removed.
///
/// The path must end in `/<file name>.sigstore.jsonl`. A link that names a
/// different file is not an update for this wasm.
pub fn wasm_url(manifest_url: &str, file_name: &str) -> Option<String> {
    if !file_name_ok(file_name) {
        return None;
    }
    let url = https_url(manifest_url)?;
    let suffix = format!("/{file_name}.sigstore.jsonl");
    let folder = url.strip_suffix(&suffix)?;
    if folder.ends_with('/') {
        return None;
    }
    Some(format!("{folder}/{file_name}"))
}

pub struct InstallRequest {
    pub wasm_url: String,
    pub sha256: String,
    pub file_name: String,
    pub sidecar_base64: String,
}

pub fn install_request(
    manifest_url: &str,
    file_name: &str,
    sha256: &str,
    sidecar: &str,
) -> Result<InstallRequest, &'static str> {
    if sidecar.is_empty() {
        return Err("Could not read the latest attestation.");
    }
    if sidecar.len() > 1024 * 1024 {
        return Err("The attestation is too large to install.");
    }
    let sha256 = sha256.trim().to_ascii_lowercase();
    if sha256.len() != 64
        || !sha256
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err("The latest attestation has no wasm digest.");
    }
    let Some(wasm_url) = wasm_url(manifest_url, file_name) else {
        return Err("The latest link does not name this wasm.");
    };
    Ok(InstallRequest {
        wasm_url,
        sha256,
        file_name: file_name.to_owned(),
        sidecar_base64: base64::engine::general_purpose::STANDARD.encode(sidecar.as_bytes()),
    })
}

fn file_name_ok(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".wasm") else {
        return false;
    };
    !stem.is_empty()
        && !stem.starts_with('.')
        && !name.contains("..")
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

fn https_url(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return None;
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(url)
}

/// Download one wasm and, when its sha256 matches, replace the installed pair.
///
/// `$1` is the wasm URL, `$2` the expected sha256, `$3` the file name, and `$4`
/// the base64 sidecar. The hash is checked before either file is replaced.
/// `--proto '=https'` keeps a redirect on https. The 20000000 byte cap is the
/// limit named in the README.
pub const INSTALL_PLUGIN: &str = r#"
set -eu
wasm_url=$1
expect=$2
name=$3
sidecar_b64=$4
case "$name" in
  ''|.*|*..*|*[!A-Za-z0-9._-]*)
    printf 'BADARGS\n'
    exit 0
    ;;
esac
case "$name" in
  *.wasm) ;;
  *)
    printf 'BADARGS\n'
    exit 0
    ;;
esac
case "$wasm_url" in
  https://*/"$name") ;;
  *)
    printf 'BADARGS\n'
    exit 0
    ;;
esac
case "$wasm_url" in
  *[[:space:]]*|*'@'*)
    printf 'BADARGS\n'
    exit 0
    ;;
esac
if ! printf '%s' "$expect" | grep -Eq '^[0-9a-f]{64}$'; then
  printf 'BADARGS\n'
  exit 0
fi
if [ -z "${HOME:-}" ] || [ ! -d "${HOME}/.config/zellij/plugins" ]; then
  printf 'NODIR\n'
  exit 0
fi
if ! command -v curl >/dev/null 2>&1; then
  printf 'NOCURL\n'
  exit 0
fi
if ! command -v openssl >/dev/null 2>&1; then
  printf 'NOOPENSSL\n'
  exit 0
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if ! curl --proto '=https' --tlsv1.2 -fsSL --max-time 60 --max-filesize 20000000 \
  -o "$tmp/wasm" "$wasm_url"; then
  printf 'DOWNLOAD\n'
  exit 0
fi
if command -v sha256sum >/dev/null 2>&1; then
  got=$(sha256sum "$tmp/wasm" | awk '{print tolower($1)}')
elif command -v shasum >/dev/null 2>&1; then
  got=$(shasum -a 256 "$tmp/wasm" | awk '{print tolower($1)}')
else
  printf 'NOHASH\n'
  exit 0
fi
if [ "$got" != "$expect" ]; then
  printf 'MISMATCH\n'
  exit 0
fi
if ! printf '%s' "$sidecar_b64" | openssl base64 -d -A > "$tmp/side"; then
  printf 'BADARGS\n'
  exit 0
fi
if [ ! -s "$tmp/side" ]; then
  printf 'BADARGS\n'
  exit 0
fi
dir="${HOME}/.config/zellij/plugins"
mv "$tmp/wasm" "$dir/$name"
mv "$tmp/side" "$dir/$name.sigstore.jsonl"
printf 'INSTALLED\n'
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_sidecar_that_contains_the_word_plugin() {
        let body = "PLUGIN inside the attestation\n";
        let stdout = format!("PLUGIN demo.wasm\nSIDECAR {}\n{body}", body.len());
        let catalog = parse_listing(&stdout).unwrap();
        match catalog {
            Catalog::Plugins(plugins) => {
                assert_eq!(plugins.len(), 1);
                assert_eq!(plugins[0].file_name, "demo.wasm");
                assert_eq!(plugins[0].sidecar.as_deref(), Some(body));
            }
            other => panic!("expected plugins, got {other:?}"),
        }
    }

    #[test]
    fn reads_folder_states_and_a_missing_sidecar() {
        assert_eq!(parse_listing("NODIR\n").unwrap(), Catalog::MissingFolder);
        assert_eq!(parse_listing("EMPTY\n").unwrap(), Catalog::Empty);
        let catalog = parse_listing("PLUGIN plain.wasm\nNOSIDECAR\n").unwrap();
        match catalog {
            Catalog::Plugins(plugins) => {
                assert_eq!(plugins[0].file_name, "plain.wasm");
                assert_eq!(plugins[0].sidecar, None);
            }
            other => panic!("expected plugins, got {other:?}"),
        }
    }

    #[test]
    fn names_and_latest_urls() {
        assert_eq!(
            display_name("com.github.fulldecent.zellij-about-ng.wasm"),
            "zellij-about-ng"
        );
        assert_eq!(display_name("com.github.other.custom.wasm"), "other.custom");
        assert_eq!(
            latest_feed(
                Some("https://example.test/latest.jsonl"),
                None,
                "plugin.wasm"
            )
            .as_deref(),
            Some("https://example.test/latest.jsonl")
        );
        assert_eq!(
            latest_feed(
                Some("http://example.test/latest.jsonl"),
                None,
                "plugin.wasm"
            ),
            None
        );
        assert_eq!(latest_feed(None, None, "plugin.wasm"), None);
        assert_eq!(
            latest_feed(
                None,
                Some("https://github.com/fulldecent/zellij-about-ng"),
                "com.github.fulldecent.zellij-about-ng.wasm"
            )
            .as_deref(),
            Some("https://github.com/fulldecent/zellij-about-ng/releases/latest/download/com.github.fulldecent.zellij-about-ng.wasm.sigstore.jsonl")
        );
        assert_eq!(
            latest_feed(
                Some("https://example.test/plugin.wasm.sigstore.jsonl"),
                Some("https://github.com/fulldecent/zellij-about-ng"),
                "plugin.wasm"
            )
            .as_deref(),
            Some("https://example.test/plugin.wasm.sigstore.jsonl")
        );
        assert_eq!(
            latest_feed(
                None,
                Some("https://github.com/fulldecent/zellij-about-ng/tree/main"),
                "plugin.wasm"
            ),
            None
        );
        let manifest = "https://github.com/fulldecent/zellij-about-ng/releases/latest/download/com.github.fulldecent.zellij-about-ng.wasm.sigstore.jsonl";
        assert_eq!(
            wasm_url(manifest, "com.github.fulldecent.zellij-about-ng.wasm").as_deref(),
            Some("https://github.com/fulldecent/zellij-about-ng/releases/latest/download/com.github.fulldecent.zellij-about-ng.wasm")
        );
        assert_eq!(
            wasm_url("https://example.test/latest.jsonl", "plugin.wasm"),
            None
        );
        assert_eq!(
            wasm_url(
                "https://example.test/other.wasm.sigstore.jsonl",
                "plugin.wasm"
            ),
            None
        );
        assert_eq!(
            wasm_url(
                "http://example.test/plugin.wasm.sigstore.jsonl",
                "plugin.wasm"
            ),
            None
        );
        assert_eq!(
            wasm_url(
                "https://user@example.test/plugin.wasm.sigstore.jsonl",
                "plugin.wasm"
            ),
            None
        );
    }

    #[test]
    fn install_script_writes_a_matching_download_and_keeps_a_mismatch() {
        let root = std::env::temp_dir().join(format!(
            "zellij-update-check-install-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("bin");
        let plugins = root.join(".config/zellij/plugins");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&plugins).unwrap();
        let curl = bin.join("curl");
        std::fs::write(
            &curl,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-o\" ]; then\n    printf 'wasm-bytes' > \"$2\"\n    exit 0\n  fi\n  shift\ndone\nexit 1\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let digest = sha256_hex(b"wasm-bytes");
        let path = std::env::var("PATH").unwrap_or_default();
        let path = format!("{}:{path}", bin.display());
        let file_name = "plugin.wasm";
        let manifest = format!("https://example.test/download/{file_name}.sigstore.jsonl");
        let request = install_request(&manifest, file_name, &digest, "sidecar-bytes\n").unwrap();
        let wrong = "a".repeat(64);
        let mismatch = run_install(&root, &path, &request, &wrong);
        assert_eq!(mismatch, "MISMATCH");
        assert!(!plugins.join(file_name).exists());
        let installed = run_install(&root, &path, &request, &request.sha256);
        assert_eq!(installed, "INSTALLED");
        assert_eq!(
            std::fs::read(plugins.join(file_name)).unwrap(),
            b"wasm-bytes"
        );
        assert_eq!(
            std::fs::read_to_string(plugins.join(format!("{file_name}.sigstore.jsonl"))).unwrap(),
            "sidecar-bytes\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn run_install(
        home: &std::path::Path,
        path: &str,
        request: &InstallRequest,
        sha256: &str,
    ) -> String {
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(INSTALL_PLUGIN)
            .arg("install")
            .arg(&request.wasm_url)
            .arg(sha256)
            .arg(&request.file_name)
            .arg(&request.sidecar_base64)
            .env("HOME", home)
            .env("PATH", path)
            .output()
            .expect("install script");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .next()
            .unwrap_or("")
            .to_owned()
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let output = std::process::Command::new("shasum")
            .args(["-a", "256"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child.stdin.as_mut().unwrap().write_all(bytes)?;
                child.wait_with_output()
            })
            .expect("shasum");
        String::from_utf8(output.stdout)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }
}
