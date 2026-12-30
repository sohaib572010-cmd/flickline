# ADR-0022: Updates

Status: accepted (2026-12-31)

## Context
Versions 0.1.4 to 1.0.0 updated through `tauri-plugin-updater`. For an `.rpm` it runs `pkexec rpm -U`.
RPM 6 (Fedora 45) refuses packages without an OpenPGP signature (`_pkgverify_level all`), and ours only
have a minisign one. The plugin took that for a refused password and tried `zenity` with `sudo`, then
`sudo`: three password prompts, and the same error at the end.

## Decision
* Our own updater: `src-tauri/src/update.rs`, and `crates/cl-update` for what it shares with the helper.
* **One trust anchor.** `latest.json` is not signed and only says where to look. The minisign signature of
  the package decides; it covers the version, so an old release cannot be passed off as a new one.
* **No password for `.rpm` and `.deb`.** The packages bring `/usr/libexec/flickline-update-helper` and the
  polkit action `org.flickline.update`, which allows the person in the active local session to run it
  (others need an administrator). The helper therefore trusts nobody: it reads the package from stdin,
  checks the signature itself, accepts only a version newer than its own, keeps the file where only root
  can write, and starts the package manager with a clean environment. It passes
  `_pkgverify_level digest` to `rpm`, as the signature was checked already.
* **AppImage:** the download is stored beside the old file and renamed over it.
* **Windows:** the NSIS installer runs with `/P /UPDATE /R` after the app has closed. A hook waits for
  `ffmpeg.exe` to close and removes the old FFmpeg folder.
* The app keeps running until the new version is in place. Then it saves the project, stops all work and
  starts the new version as its last action. Updates wait for exports.
* Archives, Flatpak and image-based systems (Silverblue) are updated by hand.
* The release workflow updates the previous release to the new one on Fedora, Debian, Ubuntu and Windows,
  and publishes only if that works.

## Consequences
* Whoever has the signing key can install software as root on these systems, like the key of a package
  repository. It exists only as a secret of the release workflow.
* Losing the key means that installed copies cannot update by themselves any more.
* Copies up to 1.0.0 on RPM 6 systems need one last installation by hand.
* `latest.json` keeps the fields that the old updater reads.
