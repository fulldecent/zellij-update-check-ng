# Zellij Update Check

[![Lint](https://github.com/fulldecent/zellij-update-check-ng/actions/workflows/lint.yml/badge.svg)](https://github.com/fulldecent/zellij-update-check-ng/actions/workflows/lint.yml) [![Build and test](https://github.com/fulldecent/zellij-update-check-ng/actions/workflows/build-test.yml/badge.svg)](https://github.com/fulldecent/zellij-update-check-ng/actions/workflows/build-test.yml)

A window for the plugin wasm files in `~/.config/zellij/plugins`. Each row shows the installed version, the latest version, and whether that plugin is current.

![Plugin version list](screenshot.svg)

This is a [Zellij](https://zellij.dev/) plugin and supports Zellij 0.46 or newer.

## Try it out

1. Select the latest wasm release and install to your plugins folder:

   ```sh
   name="com.github.fulldecent.zellij-update-check-ng.wasm"
   base="https://github.com/fulldecent/zellij-update-check-ng/releases/latest/download"
   mkdir -p ~/.config/zellij/plugins
   curl -fL -o ~/.config/zellij/plugins/"$name" "$base/$name"
   curl -fL -o ~/.config/zellij/plugins/"${name}.sigstore.jsonl" "$base/${name}.sigstore.jsonl"
   ```

   If you have the `gh` command, verify the file build attestation:

   ```sh
   gh attestation verify ~/.config/zellij/plugins/"$name" \
     -R fulldecent/zellij-update-check-ng \
     --bundle ~/.config/zellij/plugins/"${name}.sigstore.jsonl"
   ```

2. Start a new session (or tab if already in Zellij):

   ```sh
   zellij --layout-string 'layout {
       pane size=1 borderless=true {
           plugin location="tab-bar"
       }
       pane
       pane size=1 borderless=true {
           plugin location="status-bar"
       }
       floating_panes {
           pane name="Plugin versions" focus=true x="10%" y="8%" width="80%" height="75%" {
               plugin location="file:~/.config/zellij/plugins/com.github.fulldecent.zellij-update-check-ng.wasm"
           }
       }
   }'
   ```

   Grant `Run commands` and `Make web requests` when Zellij asks. Click that pane and press `y`.

## Usage

The floating pane border is the breadcrumb. The same words are not drawn again inside the window. The bar is a row of keys. A key and its label are one control. Key names are `SPACE`, `ESC`, and the capital letters on that bar.

The window lists every wasm file in `~/.config/zellij/plugins`. The current version is the `urn:version` predicate in `<file>.wasm.sigstore.jsonl`, the file beside the wasm. The latest version is the same predicate in a fetched attestation. The comparison uses the version and the sha256 on the subject named `<file>`.

The fetch URL is the https `downloadLocation` of the reference named `latest-attestation-manifest` (`https://in-toto.io/attestation/reference/v0.1`) when the local sidecar has one. Otherwise the sidecar's SLSA provenance statement supplies it. That statement has to be about this wasm, with build type `https://actions.github.io/buildtypes/workflow/v1`, and `externalParameters.workflow.repository` set to `https://github.com/<owner>/<repo>`. The checker then loads `https://github.com/<owner>/<repo>/releases/latest/download/<file>.sigstore.jsonl`. The file name is the subject name.

| Current | Latest | Wasm digest | What it says |
| ------- | ------ | ----------- | ------------ |
| same | same | same | up to date |
| same | same | one side has no digest | up to date |
| same | same | different | version mismatch |
| lower | higher | any | update available |
| higher | lower | any | local is newer |

A sidecar with neither of those is shown as no latest link. A file named `com.github.fulldecent.<repo>.wasm` is shown as `<repo>`.

| Key | Action |
| --- | --- |
| ↑ ↓ | Move the selection |
| SPACE | Mark or unmark the selected row |
| A | Mark every row that has an update, or clear that selection |
| U | Install the marked rows |
| R | Check again |
| ESC | Close the window |

The pane downloads each wasm from that plugin's latest link with `.sigstore.jsonl` removed, checks the sha256 against the fetched attestation, and replaces the wasm and the sidecar in `~/.config/zellij/plugins`. The download must be at most 20 MB. Start a new session to load the new file.

This window reads the version statement and checks that sha256 before it replaces a file. It does not verify the Sigstore signature.

## What a plugin must publish

[zellij-plugin-template](https://github.com/fulldecent/zellij-plugin-template) already publishes what this checker needs for a GitHub release: one wasm whose file name does not change between versions, a sidecar that includes SLSA provenance for a GitHub Actions workflow, and both files on the release. The provenance's `workflow.repository` is the latest link. The reference below is how a publisher names a different URL, including a release that is not on GitHub. When that reference is present, it wins.

Publish two files, and keep the wasm file name stable across versions:

- `~/.config/zellij/plugins/<file>.wasm`
- `~/.config/zellij/plugins/<file>.wasm.sigstore.jsonl`

`<file>.wasm` is a single path segment. Use letters, digits, `-`, `_`, and `.`. Do not start with `.` and do not use `..`. The template uses a reverse-DNS name, `com.github.<owner>.<repo>.wasm`, so an upgrade overwrites the same path.

The sidecar is one JSON object on each line. Each line is one Sigstore bundle. The in-toto statement is the base64 payload inside the bundle. Publish these two statements for that wasm. A provenance statement may be another line. This checker ignores lines it does not use.

The version statement binds the file name, the sha256, and three numeric parts such as `1.2.3`, with no leading `v`:

```json
{
  "_type": "https://in-toto.io/Statement/v1",
  "subject": [{
    "name": "com.github.example.my-plugin.wasm",
    "digest": { "sha256": "<lowercase sha256 of that wasm>" }
  }],
  "predicateType": "urn:version",
  "predicate": { "version": "1.2.3" }
}
```

The subject `name` is the wasm file name, not a versioned name. The checker orders only three numeric parts. `1.0.0-rc.1`, a leading `v`, and a four-part version stay uncompared unless both strings are identical.

The reference statement points at the current sidecar. Predicate type `https://in-toto.io/attestation/reference/v0.1` requires `attester.id` and, on each reference, `downloadLocation` and `mediaType`. This checker reads `name` and `downloadLocation`. It does not read `attester` or `mediaType`.

```json
{
  "_type": "https://in-toto.io/Statement/v1",
  "subject": [{
    "name": "com.github.example.my-plugin.wasm",
    "digest": { "sha256": "<the same sha256>" }
  }],
  "predicateType": "https://in-toto.io/attestation/reference/v0.1",
  "predicate": {
    "attester": {
      "id": "https://github.com/example/my-plugin/.github/workflows/release.yml@refs/heads/main"
    },
    "references": [{
      "name": "latest-attestation-manifest",
      "downloadLocation": "https://github.com/example/my-plugin/releases/latest/download/com.github.example.my-plugin.wasm.sigstore.jsonl",
      "mediaType": "application/jsonl"
    }]
  }
}
```

`downloadLocation` is https, with no user name in the URL and no query or fragment. Its path ends in `/<file>.wasm.sigstore.jsonl`. The wasm download is that same URL with the suffix `.sigstore.jsonl` removed. Write a floating latest URL, not a URL that contains `v1.2.3`.

## Development

Thank you for taking an interest in improving Zellij Update Check.

You will need Git, your platform's native build tools and the Rust tooling described in [rust-toolchain.toml](rust-toolchain.toml). We recommend rustup to manage your rust tooling, but install it using your system package manager rather than the dangerous methods on the rustup website ([ref](#references)).

### Linux

On Ubuntu 22.04+ or Debian 12+:

```sh
sudo apt update
sudo apt install git build-essential rustup
```

On Fedora:

```sh
sudo dnf install git gcc rustup
```

If your distribution has no `rustup` package, follow [other rustup installation methods](https://rust-lang.github.io/rustup/installation/other.html).

### macOS

```sh
xcode-select --install
brew install git rustup
```

Homebrew's `rust` formula is a standalone compiler. It does not honor `rust-toolchain.toml`. Use `rustup` instead.

### Windows

```powershell
winget install --exact --id Git.Git
winget install --exact --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --exact --id Rustlang.Rustup
```

Clone the project and build. On Linux and macOS:

> [!NOTE]
> If you do not require cross compilation, remove the `DYLD_LIBRARY_PATH="..."` part of all commands in this README.

```sh
git clone https://github.com/fulldecent/zellij-update-check-ng.git
cd zellij-update-check-ng
rustup show
cargo_bin=$(rustup which cargo)
export PATH="$(dirname "$cargo_bin"):$PATH"
export DYLD_LIBRARY_PATH="$(cd "$(dirname "$cargo_bin")/../lib" && pwd)" # macOS only; omit on Linux
cargo check --locked
cargo build --locked
```

In PowerShell:

```powershell
git clone https://github.com/fulldecent/zellij-update-check-ng.git
Set-Location zellij-update-check-ng
rustup show
$cargo = rustup which cargo
if (-not $cargo) { exit 1 }
$bin = Split-Path $cargo
$env:PATH = "$bin;$env:PATH"
cargo check --locked
cargo build --locked
```

Run this directly with:

```sh
zellij --layout layout/dev.kdl
```

[layout/dev.kdl](layout/dev.kdl) opens a focused floating pane named Plugin versions. The plugin path is relative to the directory where you start Zellij.

### Testing

```sh
rustup show
cargo_bin=$(rustup which cargo)
export PATH="$(dirname "$cargo_bin"):$PATH"
export DYLD_LIBRARY_PATH="$(cd "$(dirname "$cargo_bin")/../lib" && pwd)" # macOS only; omit on Linux
cargo test --locked --target "$(rustc -vV | sed -n 's/^host: //p')"
cargo fmt --all -- --check
cargo clippy --all-targets --locked --target "$(rustc -vV | sed -n 's/^host: //p')" -- -D warnings
cargo clippy --locked --target wasm32-wasip1 -- -D warnings
cargo build --release --locked
```

`cargo test` runs the Rust tests in `src/` and [tests/plugins_folder.rs](tests/plugins_folder.rs). The folder test reads `~/.config/zellij/plugins` when that folder has wasm files. [tests/snapshot.sh](tests/snapshot.sh) builds the release wasm, runs every script in [shots/](shots/), and exits non-zero unless those bytes match the committed `shots/*.ansi.txt` files. SVG is traced. `diff` does not compare it. The picture is committed as [screenshot.svg](screenshot.svg) at the repository root.

```sh
rustup show
cargo_bin=$(rustup which cargo)
export PATH="$(dirname "$cargo_bin"):$PATH"
export DYLD_LIBRARY_PATH="$(cd "$(dirname "$cargo_bin")/../lib" && pwd)" # macOS only; omit on Linux
cargo install zellij-plugin-snapshot --version 0.2.2 --locked
sh tests/snapshot.sh
```

The host is [Zellij Plugin Snapshot](https://github.com/fulldecent/zellij-plugin-snapshot) 0.2.2. Install that published crate once. `cargo install` compiles it and puts `zellij-plugin-snapshot` on `PATH`. `[dependencies]` would compile it into the plugin wasm. This host is a command, so that field leaves it uninstalled.

`tests/snapshot.sh` passes `--target wasm32-wasip1`. [.cargo/config.toml](.cargo/config.toml) selects that target for a plain `cargo build`. The flag keeps the snapshot build on the plugin wasm if that default is removed.

```sh
npx prettier@latest --check . --write
npx markdownlint-cli@latest "**/*.md" --fix
```

### Releases

Use `fix:`, `feat:` or `BREAKING CHANGE:` in your commit messages. When you push commits to `main`, the release workflow will create a pull request which bumps the version and kicks off a release when you merge.

The [release workflow](.github/workflows/release.yml) uses Release Please's `rust` release type. That pull request bumps the version in [Cargo.toml](Cargo.toml) and [Cargo.lock](Cargo.lock). The package name is `plugin`. `include-component-in-tag: false` keeps the tag `vMAJOR.MINOR.PATCH`. A tag shaped `plugin-v1.2.3` does not pass the publish step.

The first release is 1.0.0. Put `Release-As: 1.0.0` in the footer of the feature commit. Release Please uses the newest footer of that form and does not bump past it for older commits in the same release. With no prior release, the rust strategy would otherwise open 0.1.0.

The released binary is named `com.github.fulldecent.zellij-update-check-ng.wasm`. [Build and test](.github/workflows/build-test.yml) builds and tests that wasm, then attests and uploads it. The release also includes `com.github.fulldecent.zellij-update-check-ng.wasm.sigstore.jsonl`. The sidecar records the release version. The wasm file name is stable across versions.

In GitHub repository settings, under Actions, General, Workflow permissions, select read and write permissions and check "Allow GitHub Actions to create and approve pull requests". Under General, Releases, enable release immutability. Attestations are available for public repositories. Private repositories require GitHub Enterprise Cloud.

Publishing requires a merge commit of an `autorelease: pending` pull request, not a squash. Merge that pull request only after the feature it releases is on `main`.

Set the starting tag on the commit that should stay out of the next release. `v0.0.0` is the version Release Please counts forward from. A tag on the only feature commit makes Release Please see zero commits and skip the pull request. Run these commands from a clone of this repository. `gh` fills in `{owner}/{repo}` from that clone.

```sh
gh api --method POST repos/{owner}/{repo}/git/refs \
  -f ref="refs/tags/v0.0.0" \
  -f sha="$(gh api repos/{owner}/{repo}/commits/main --jq .sha)"
```

That example tags current `main`. Tag the template commit instead when `main` already contains the feature.

### Maintenance

The project administrator completes these maintenance tasks each month.

1. Identify external Actions in [.github/workflows](./.github/workflows) and update them when it is safe.
1. Review the Rust toolchain in `rust-toolchain.toml`.
1. Review [zellij-plugin-snapshot](https://github.com/fulldecent/zellij-plugin-snapshot) releases. Update every `cargo install zellij-plugin-snapshot --version` line. Regenerate each `shots/*.ansi.txt` and its SVG when the host output changes. Commit [screenshot.svg](screenshot.svg) at the repository root. Commit the other SVG files beside their YAML scripts.

## Project scope

This window is for people who install Zellij plugins as wasm files and want to see which of those files are behind the latest release.

In scope:

- List wasm files in `~/.config/zellij/plugins`
- Compare the local attestation with the latest attestation
- Install a newer wasm and sidecar after the sha256 matches

Out of scope:

- Checking on every session start
- Verifying the Sigstore signature
- Replacing a stock Zellij alias

## References

1. A popup plugin puts its breadcrumb in the window title. Key names are `SPACE` and `ESC`. Button labels are title case. These rules are in [Zellij Style Guide Next Generation](https://fulldecent.github.io/zellij-ng/style-guide).
1. This project is built based on [best practices documented in zellij-plugin-template](https://github.com/fulldecent/zellij-plugin-template), commit [6a1d5df](https://github.com/fulldecent/zellij-plugin-template/commit/6a1d5df22e60ee122dcb98982b791361e12a5164), which is past release 0.5.0.
1. The sidecar shape follows the published Zellij NG plugin releases: SLSA provenance, `urn:version`, and `latest-attestation-manifest`.
1. We use a workaround so that rustup works without replacing your system Rust programs ([issue](https://github.com/rust-lang/rustup/issues/5025#issuecomment-6869331794)).
1. Render snapshots follow [Zellij Plugin Snapshot](https://github.com/fulldecent/zellij-plugin-snapshot) 0.2.2.
1. This project is released under the [MIT license](./LICENSE.md).
