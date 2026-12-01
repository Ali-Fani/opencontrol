---
name: release-opencontrol
description: >-
  Publish a new OpenControl release: bump version numbers across Rust, Flutter, and Inno Setup,
  update CHANGELOG.md, run verification checks, commit, create an annotated vX.Y.Z tag, push to
  origin, and verify the Release GitHub Actions workflow triggered. Use when the user asks to
  release, publish, bump the version, or tag a new version of OpenControl.
---

# Release OpenControl

Automate a clean, verified release of OpenControl and confirm the GitHub Actions Release pipeline starts.

## Steps

### 1. Inspect Repository State & Recent Changes
1. Check current branch, working tree, latest tags, and commits since the last tag:
   ```powershell
   git branch --show-current
   git status --short
   git tag --sort=-v:refname | Select-Object -First 5
   ```
2. Run `git log <last-tag>..HEAD --oneline` to summarize all changes going into this release.
3. If there are uncommitted feature/fix changes in the working tree, commit them cleanly **before** creating the release commit (or confirm with the user if unclear).
4. Ensure you are on `main` (unless the user explicitly requested a release from another branch).

### 2. Determine Target Version
1. Read the current version from `Cargo.toml` and `ui/pubspec.yaml` (`X.Y.Z+N`).
2. Pick the next `X.Y.Z` based on the user's request (defaulting to a patch bump if unspecified) and increment the Flutter build number `+N` to `+(N + 1)`.

### 3. Bump Version Files & Update `CHANGELOG.md`
Update all five files so every component stays in sync:
1. **`Cargo.toml`**: `[workspace.package]` → `version = "X.Y.Z"`
2. **`installer/opencontrol.iss`**: `#define AppVersion "X.Y.Z"`
3. **`ui/lib/services/update_service.dart`**: `const String kAppVersion = 'X.Y.Z';`
4. **`ui/pubspec.yaml`**: `version: X.Y.Z+<N+1>`
5. **`CHANGELOG.md`**: Add a new `## [X.Y.Z] - YYYY-MM-DD` section at the top (under the header) in Keep a Changelog format (`Added`, `Changed`, `Fixed`) summarizing commits since `<last-tag>`.

### 4. Run Verification Checklist
Run all three checks required by `AGENTS.md` and confirm 0 failures:
1. `cargo test --workspace`
2. `cd ui; flutter analyze --no-fatal-infos`
3. `cd ui; flutter test`

Do **not** tag or push if any check fails.

### 5. Commit, Tag, and Push
1. Check `git status --short` and stage the release files (`Cargo.toml`, `Cargo.lock` if modified, `installer/opencontrol.iss`, `ui/lib/services/update_service.dart`, `ui/pubspec.yaml`, `CHANGELOG.md`).
2. Commit and create an annotated tag:
   ```powershell
   git commit -m "chore(release): bump version to vX.Y.Z"
   git tag -a vX.Y.Z -m "Release vX.Y.Z"
   ```
3. Push both the branch and the tag:
   ```powershell
   git push origin main
   git push origin vX.Y.Z
   ```

### 6. Verify GitHub Actions `Release` Workflow Triggered
1. Confirm the `release.yml` workflow triggered for `vX.Y.Z` (not just `ci.yml` on `main`):
   ```powershell
   gh run list --workflow=release.yml --limit 5 --json databaseId,headBranch,event,status,conclusion,url,displayTitle
   ```
2. If no `vX.Y.Z` run appears immediately, wait ~5 seconds and re-run the `gh run list` command once.
3. Verify the matching run has `headBranch == "vX.Y.Z"` (and `event == "push"`). Report the release tag, commit SHA, and GitHub Actions run URL/status to the user.
