# Making a Release

This page is for maintainers. It explains how a new Takewhale version is published. Pushing a version tag starts an automatic GitHub Actions workflow that does most of the work.

The full checklist is in [RELEASING.md](https://github.com/winnyboy5/takewhale-core/blob/main/RELEASING.md) in the repository.

## Version numbers

Takewhale uses [Semantic Versioning](https://semver.org/): `MAJOR.MINOR.PATCH`, with an optional pre-release part.

- `0.9.0-rc.1` is a release candidate. So are `-alpha.N` and `-beta.N` versions.
- A version with `alpha`, `beta` or `rc` in it is marked as a pre-release on GitHub.
- The tag is the version with a `v` in front, for example `v0.9.0-rc.1`.

All crates share one version, set in the workspace `Cargo.toml`.

## Steps to release

1. Check that CI is green on `main`.
2. Bump the version everywhere with the script. It updates `Cargo.toml` and the version strings in the docs and example settings:

   ```bash
   ./scripts/bump-version.sh 0.9.0-rc.1
   ```

3. In `CHANGELOG.md`, rename the `[Unreleased]` section to the new version and date.
4. Run the tests:

   ```bash
   cargo test --workspace --exclude takewhale-desktop --all-features
   ```

5. Commit and push. The message must follow the [commit format](./README.md#commit-messages):

   ```bash
   git add -A
   git commit -m "chore: prepare release 0.9.0-rc.1"
   git push origin main
   ```

6. Create and push the tag:

   ```bash
   git tag -a v0.9.0-rc.1 -m "Release 0.9.0-rc.1"
   git push origin v0.9.0-rc.1
   ```

7. Watch the Release workflow under the repository's Actions tab.

## What the release workflow does

The tag starts `.github/workflows/release.yml`. This picture shows its jobs in order.

```mermaid
flowchart LR
    T["Push tag v*.*.*"] --> P["plan"]
    P --> B["build<br/>(5 systems)"]
    B --> I["installers"]
    I --> R["release"]
    R --> H["homebrew"]
    B --> D["docker"]
```

| Job | What it does |
|-----|--------------|
| plan | Reads the version from the tag and decides if it is a pre-release |
| build | Builds `takewhale` and `takewhale-server` for five systems, with a `.sha256` file for each archive |
| installers | Writes `install.sh` and `install.ps1` for this version |
| release | Creates the GitHub Release and attaches the archives, checksums and scripts |
| homebrew | Updates the `winnyboy5/homebrew-tap` formula. It skips with a notice when the `HOMEBREW_TAP_TOKEN` secret is missing |
| docker | Builds the Linux x64 and ARM64 image and pushes it to `ghcr.io/winnyboy5/takewhale-core` |

### The five builds

| System | Target | Archive |
|--------|--------|---------|
| Linux x64 | `x86_64-unknown-linux-gnu` | `takewhale-<version>-x86_64-linux.tar.gz` |
| Linux ARM64 | `aarch64-unknown-linux-gnu` (built with `cross`) | `takewhale-<version>-aarch64-linux.tar.gz` |
| macOS Intel | `x86_64-apple-darwin` | `takewhale-<version>-x86_64-macos.tar.gz` |
| macOS Apple Silicon | `aarch64-apple-darwin` | `takewhale-<version>-aarch64-macos.tar.gz` |
| Windows x64 | `x86_64-pc-windows-msvc` | `takewhale-<version>-x86_64-windows.zip` |

There is no Windows ARM64 build yet, because `cross` cannot build Windows targets.

### Docker image tags

| Release kind | Tags |
|--------------|------|
| Pre-release, like `0.9.0-rc.1` | Only the exact version, `0.9.0-rc.1` |
| Final release, like `0.9.0` | The full version, the shorter version tags (such as `0.9`) and `latest` |

### Not published

- **crates.io.** The `publish-crates` job is commented out. A tag publishes nothing to crates.io.
- **APT, Chocolatey and winget.** `packaging/apt` and `packaging/chocolatey` hold recipes, but no workflow publishes them.
- **Signed images.** Docker image signing and attestations are not set up yet.

## Desktop app releases

The desktop app has its own tags, which start with `desktop-v`. Pushing one runs `.github/workflows/desktop-release.yml`:

```bash
git tag -a desktop-v0.9.0-rc.1 -m "Takewhale Desktop 0.9.0-rc.1"
git push origin desktop-v0.9.0-rc.1
```

It builds the `takewhale` and `takewhale-server` programs and puts them inside the app. Then it makes:

| System | Files |
|--------|-------|
| Linux | `.deb` and AppImage |
| macOS | `.dmg` |
| Windows | NSIS `.exe` and MSI |

The bundles are not code-signed yet. Say so in the release notes, because every system warns on the first run.

The MSI only takes numeric versions. The workflow maps `-rc.N` to a fourth number N, and a final release to 1000. So `0.9.0-rc.1` becomes `0.9.0.1`, and `0.9.0` becomes `0.9.0.1000`. Other pre-release forms fail the Windows build.

## Test the workflow without publishing

1. Open the Actions tab, then the Release workflow.
2. Choose **Run workflow** and tick **Dry run**.

A dry run builds the archives and the install scripts as workflow artifacts. It creates no GitHub Release, updates no Homebrew tap and pushes no Docker image. Those jobs only run for a pushed tag.

The desktop workflow works the same way: a manual run builds the bundles as artifacts only.

## Secrets the workflows use

| Secret | Used for |
|--------|----------|
| `GITHUB_TOKEN` | Provided by GitHub. Creates the release and pushes the Docker image |
| `HOMEBREW_TAP_TOKEN` | Optional. Write access to `winnyboy5/homebrew-tap` |

## After the release

1. Check that the GitHub Release has all five archives, their `.sha256` files and both install scripts.
2. Test the install script:

   ```bash
   curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | VERSION=0.9.0-rc.1 sh
   takewhale --version
   ```

3. Test the Docker image:

   ```bash
   docker run --rm ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1 --version
   ```

4. If the `homebrew` job ran, test `brew install winnyboy5/tap/takewhale`.

## Fix a released version

1. Create a branch from the tag you are fixing. Name it after the version it will produce:

   ```bash
   git checkout -b hotfix/v0.9.0-rc.2 v0.9.0-rc.1
   ```

2. Make the fix, test it and commit it.
3. Bump the version with `./scripts/bump-version.sh 0.9.0-rc.2`, then commit.
4. Tag `v0.9.0-rc.2` and push the tag.
5. Bring the fix back into `main`.

> **Warning:** Do not reuse a tag that was already released. Make a new version instead.
