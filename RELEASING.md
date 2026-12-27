# Make a release

This page shows maintainers how to release Takewhale.
A tag starts the release. GitHub Actions then builds, packages and publishes everything.

There are two kinds of release:

- **Programs** (`takewhale` and `takewhale-server`): tags like `v0.9.0-rc.1`. Workflow: `.github/workflows/release.yml`.
- **Desktop app**: tags like `desktop-v0.9.0-rc.1`. Workflow: `.github/workflows/desktop-release.yml`.

## The release flow

This picture shows the steps from a version bump to published files.

```mermaid
flowchart LR
    A["Bump version"] --> B["Update changelog"]
    B --> C["Test"]
    C --> D["Commit and tag"]
    D --> E["Push tag"]
    E --> F["CI builds"]
    F --> G["GitHub release"]
    F --> H["Docker image"]
    G --> I["Homebrew tap"]
```

## What you need

- Write access to the repository.
- The `GITHUB_TOKEN` secret. GitHub Actions gives it for you.
- The `HOMEBREW_TAP_TOKEN` secret, if you want the Homebrew tap updated. It needs write access to `winnyboy5/homebrew-tap` only. Without it, the release still succeeds and the tap is skipped.

## Release the programs

### 1. Bump the version

```bash
./scripts/bump-version.sh 0.9.0-rc.1
```

The script changes:

- the workspace version in `Cargo.toml`. Every crate inherits it.
- version pins between crates in `crates/*/Cargo.toml`.
- the old version string in every `.md` file except `CHANGELOG.md`.
- example configs under `crates/*/examples/`.
- the `[Unreleased]` compare link in `CHANGELOG.md`.

It does not change `ui/package.json`. Set its `"version"` by hand.

> **Warning:** The script replaces every copy of the old version in the docs. Check `git diff` and put back any history notes, like "since 0.8.0-rc.1".

### 2. Update the changelog

In `CHANGELOG.md`, rename `[Unreleased]` to the new version and add today's date.

### 3. Test

```bash
cargo fmt --all -- --check
cargo clippy --workspace --exclude takewhale-desktop --all-targets --all-features -- -D warnings
cargo test --workspace --exclude takewhale-desktop --all-features
```

### 4. Commit and tag

The Git hooks need a Conventional Commits message. The pre-push hook runs `cargo test --workspace`.

```bash
git add -A
git commit -m "chore: prepare release 0.9.0-rc.1"
git push origin main
git tag -a v0.9.0-rc.1 -m "Release 0.9.0-rc.1"
git push origin v0.9.0-rc.1
```

### 5. Watch the workflow

Open [GitHub Actions](https://github.com/winnyboy5/takewhale-core/actions) and follow the **Release** workflow.

| Job | What it does |
|-----|--------------|
| `plan` | Reads the version from the tag. Marks `alpha`, `beta` and `rc` tags as pre-releases. |
| `build` | Builds both programs for 5 targets and writes a `.sha256` for each archive |
| `installers` | Makes `install.sh` and `install.ps1` for this exact version |
| `release` | Creates the GitHub release with the archives, checksums and install scripts |
| `homebrew` | Updates the Homebrew tap |
| `docker` | Builds the image for `linux/amd64` and `linux/arm64` and pushes it to `ghcr.io` |

The 5 targets:

| System | Archive |
|--------|---------|
| Linux x86_64 | `takewhale-<version>-x86_64-linux.tar.gz` |
| Linux ARM64 | `takewhale-<version>-aarch64-linux.tar.gz` |
| macOS Intel | `takewhale-<version>-x86_64-macos.tar.gz` |
| macOS Apple Silicon | `takewhale-<version>-aarch64-macos.tar.gz` |
| Windows x86_64 | `takewhale-<version>-x86_64-windows.zip` |

The Docker image gets the version as its tag, for example `ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1`.
A final release also gets `major.minor`, `major` and `latest` tags.

> **Note:** The release notes text lists Windows ARM64, but no Windows ARM64 archive is built. Edit the notes on the release page.

> **Tip:** Run the workflow by hand (`workflow_dispatch`) for a dry run. It builds everything but publishes nothing.

### 6. Check the release

- [ ] The release page has all 5 archives and their `.sha256` files.
- [ ] A checksum matches its archive.
- [ ] The install scripts work:

  ```bash
  curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | sh
  ```

  ```powershell
  iwr -UseBasicParsing https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.ps1 | iex
  ```

- [ ] The Docker image runs:

  ```bash
  docker run --rm ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1 --version
  ```

- [ ] The tap works: `brew install winnyboy5/tap/takewhale && takewhale --version`.

## Release the desktop app

Push a `desktop-v*` tag:

```bash
git tag -a desktop-v0.9.0-rc.1 -m "Takewhale Desktop 0.9.0-rc.1"
git push origin desktop-v0.9.0-rc.1
```

The app's version comes from the workspace version in `Cargo.toml`, so bump that first.

The workflow:

1. Builds `takewhale` and `takewhale-server` and puts them inside the app.
2. Builds the window from `ui/`.
3. Builds the bundles for each system.
4. Creates a GitHub release with them. Tags with `alpha`, `beta` or `rc` become pre-releases.

| System | Bundles |
|--------|---------|
| Linux | `.deb` and AppImage |
| macOS | `.dmg` |
| Windows | NSIS `.exe` and `.msi` |

Run it by hand (`workflow_dispatch`) to build the bundles without a release.

> **Warning:** The bundles are not code-signed yet. Say so in the release notes. Windows SmartScreen and macOS Gatekeeper warn on first run. The Linux AppImage must be made executable first.

### MSI version numbers

The MSI format only takes numbers, like `0.9.0.1`. The workflow maps the version like this:

| Cargo version | MSI version |
|---------------|-------------|
| `0.9.0-rc.1` | `0.9.0.1` |
| `0.9.0-beta.2` | `0.9.0.2` |
| `0.9.0` | `0.9.0.1000` |

So an MSI for an `rc` upgrades cleanly to the final release.
Only `-alpha.N`, `-beta.N` and `-rc.N` forms work. Any other form fails the Windows build.

## Version numbers

Takewhale follows [Semantic Versioning](https://semver.org/).

- Pre-releases use `-alpha.N`, `-beta.N` or `-rc.N`, for example `0.9.0-rc.1`.
- Before 1.0, a minor version may still break things.

## Fix a release

### A hotfix

1. Make a branch from the release tag:

   ```bash
   git checkout -b hotfix/0.9.0 v0.9.0-rc.1
   ```

2. Fix and commit.
3. Bump to the next version: `./scripts/bump-version.sh 0.9.0-rc.2`.
4. Tag and push as above.
5. Bring the fix back to `main`.

### The workflow failed

1. Read the failed job's log in GitHub Actions.
2. Fix the cause on `main`.
3. Release again with a new version. Do not reuse a tag.

If you must redo the same tag, delete the GitHub release, then delete the tag:

```bash
git tag -d v0.9.0-rc.1
git push origin :refs/tags/v0.9.0-rc.1
```

## Things the release does not do

- **crates.io.** Publishing to crates.io is turned off. The `publish-crates` job in `release.yml` is commented out.
- **Signing.** Docker images have no signatures or attestations yet. Desktop bundles are not code-signed.
- **cargo-dist.** `Cargo.toml` still holds a `[workspace.metadata.dist]` section, but `release.yml` does not use cargo-dist.

## Homebrew tap

Homebrew core takes only OSI-licensed software. Takewhale is BUSL-1.1, so it ships through its own tap, `winnyboy5/homebrew-tap`.

`packaging/homebrew/takewhale.rb` is a template.
On each `v*` tag, the `homebrew` job fills in the version and the four macOS and Linux checksums.
It then pushes `Formula/takewhale.rb` to the tap.

## Questions

- Open an issue: https://github.com/winnyboy5/takewhale-core/issues
- Email: hello@takewhale.com
