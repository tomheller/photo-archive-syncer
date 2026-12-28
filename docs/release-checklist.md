# Release checklist

## How a release works

1. Work is merged to `main`, and CI (`scripts/gate.sh`) passes.
2. Write a `## vX.Y.Z (date)` section in `CHANGELOG.md` and commit it, or let the script build one from the commit subjects.
3. `scripts/release.sh X.Y.Z --dry-run` shows the section. Without `--dry-run` it sets the version, commits, tags and pushes.
4. The Release workflow runs the gate, then builds Linux and macOS installers into a **draft** release.
5. Read the draft, try the files, publish it. Installed apps find a published version that is not a pre-release.

**The repository must be public for in-app updates.** The app fetches `latest.json` without signing in,
and GitHub refuses that for a private repository. The app then says that it could not reach the release page.

## The signing key

Updates are signed. The private key and its password are in `~/.tauri/photo-archive-syncer.key` and
`.key.password` on the maintainer's machine, and in the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. The public key is in `tauri.conf.json`. **Keep a backup of the key:**
without it, installed apps will refuse every later update. Never commit it.

## 1. Test the updater against a local server

Run this before the first public release and after any change to the updater, the signing or the migrations.

```sh
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/photo-archive-syncer.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$(cat ~/.tauri/photo-archive-syncer.key.password)"
CFG='{"plugins":{"updater":{"endpoints":["http://localhost:8765/latest.json"],"dangerousInsecureTransportProtocol":true}}}'

# The version people have. Install it.
node scripts/set-version.mjs 0.2.0 && npx tauri build --config "$CFG"
# The update. Keep its bundle and .sig; do not install it.
node scripts/set-version.mjs 0.2.1 && npx tauri build --config "$CFG"

mkdir -p /tmp/feed && cp <the 0.2.1 bundle> <the 0.2.1 bundle>.sig /tmp/feed/
node scripts/make-update-feed.mjs --version 0.2.1 --platform linux-x86_64 \
  --bundle /tmp/feed/<bundle file> --base http://localhost:8765 > /tmp/feed/latest.json
(cd /tmp/feed && python3 -m http.server 8765)
```

Platforms: `linux-x86_64`, `darwin-aarch64`, `darwin-x86_64`. The bundle is the AppImage on Linux and the
`.app.tar.gz` on macOS. Afterwards run `git checkout package.json package-lock.json src-tauri`.

In the installed 0.2.0:

- [ ] Settings > Updates > **Check for updates** names 0.2.1, and the banner appears at the top.
- [ ] **What changed** shows the notes.
- [ ] **Install** downloads, then the banner offers **Restart now**, which opens 0.2.1 with the library intact.
- [ ] During an import, the automatic check waits, and Restart asks you to wait for the job.
- [ ] Server stopped: "Could not reach the release page", no banner.
- [ ] One character of the signature in `latest.json` changed: "could not be verified", still 0.2.0.
- [ ] **Check automatically** off, app restarted: no check happens.

## 2. Database safety

- [ ] After an update that changes the database, `library-before-upgrade-N.db` is in the data folder.
- [ ] An older build started on a newer database shows a message, changes nothing and exits.

## 3. The pipeline (on a beta tag first)

- [ ] `scripts/release.sh X.Y.Z-beta.1` pushes the tag and the gate passes.
- [ ] The three build jobs finish; the draft holds installers, `.sig` files and `latest.json`.
- [ ] Each file installs and starts on a clean machine and shows the right version.
- [ ] A published beta is not offered to a stable install.

## 4. Per platform

- [ ] macOS: the first start warns; *Open Anyway* works. Phones, the keychain and videos work.
- [ ] Linux AppImage: updates in place without a password.
- [ ] Linux `.deb`: the update asks for administrator rights and installs.

## Last run (2026-12-28, Linux, release binary without packaging)

Passed, with a throwaway profile and a local feed: the automatic check after 30 seconds, installing a signed update,
restarting into it, refusing an update with a changed signature, and the message for a database from a newer version.
The AppImage step (`linuxdeploy`) fails on the development machine; CI has to build it.

Not checked yet: the pipeline on GitHub, AppImage and `.deb` updates, the Settings buttons, and everything on macOS.
