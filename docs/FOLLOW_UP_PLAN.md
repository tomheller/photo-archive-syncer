# Follow-up plan

Everything deliberately left out of M0–M7, with why and what "done" looks like. Items are grouped by area and ordered roughly by how much they block real use. The milestone plan is in `IMPLEMENTATION_PLAN.md`.

**Verification status in one line:** M5 (trips), M6 (ADB sync), M6b (Takeout) and M7 (chats) are tested with Rust unit tests, synthetic fixtures and the browser mock layer. None has run against a real phone, a real Takeout export, a real WhatsApp database or a real library inside the desktop app. Treat the first real run as part of each item below.

## 1. WhatsApp chats (M7 leftovers)

The resolver (`whatsapp.rs`) reads a decrypted `msgstore.db`. Decrypting (1.1) and the 1Password key (1.2) now exist; fetching the backup from a phone automatically (1.3 onwards) does not.

| # | Item | Why it was left out | Done when |
|---|---|---|---|
| 1.1 | ~~Native crypt15 decryption~~ **Done.** `crypt15.rs`; format confirmed against a real backup (output byte-identical to the user's own decrypted copy). | | Remaining: streaming for backups over 3 GB (the file is read into memory today). |
| 1.2 | ~~Key handling via 1Password~~ **Done.** `secrets.rs` runs `op read` (or `op item get` for a bare item id) with a 60 s timeout, the key lives only in memory, only the reference is saved (per phone, in `settings`). Test button in the dialog. | | Remaining: verify against the real item once 1Password approves the CLI again (it timed out mid-session); Settings page entry for the reference. |
| 1.3 | Auto-pull `msgstore.db.crypt15` over ADB at sync time | Depends on 1.1/1.2 and on real-device paths (`/sdcard/Android/media/com.whatsapp/WhatsApp/Databases/`). | Sync pulls the newest backup, resolves, reports "N items matched". |
| 1.4 | Pre-sync strip on device cards: key available? backup age? | Depends on 1.2/1.3. | Card shows both facts before sync starts and warns when the backup is older than the newest media. |
| 1.5 | "Re-resolve chats" job after sync, or once 1Password unlocks | Single job runner; resolve is currently a manual dialog. | Runs automatically, never blocks sync, safe to repeat. |
| 1.6 | Contact-name lookup on a real device | `Adb::contacts()` parses `content query` output from memory of the format; unverified. | Checked on two phones; format drift covered by a fixture. |
| 1.7 | Schema coverage: WhatsApp Business, older `msgstore` layouts | The resolver assumes modern `message_media` → `message` → `chat` → `jid`. | Resolver detects the layout and fails with a clear message, or handles Business (`com.whatsapp.w4b`) and the pre-2022 schema. |
| 1.8 | Attribution accuracy on a real backup | First run on a real backup: about 90 %; after the fix, all of them. The misses were all files forwarded to several chats (same name and size), which the name fallback skipped; they now go to the earliest message's chat. Re-measure (expect ~100 % on this data). Still to do: a larger or messier real library, and a way to show a forwarded file in every chat it was sent to (one chat per file today). | Number re-recorded here; multi-chat display decided. |
| 1.9 | Chat rules for Unsorted (e.g. "everything from folder X goes to chat Y") | Nice-to-have; manual "Move to chat" and merge exist. | Rules UI plus a re-run that never overrides manual choices. |
| 1.10 | Sidebar badge for Unsorted count | Cosmetic. | Badge on Chats when Unsorted > 0. |
| 1.11 | Chat avatars / member lists | Not in the data we read. | Only if a use appears. |
| 1.12 | Sent/received: group chats show who sent a received file | Direction (sent by me / received) is stored and filterable; the sender inside a group is not. | Optional: `message.sender_jid_row_id` → "received from Maya" in the viewer. |
| 1.14 | Owner for folder/Takeout sources | Phones get an owner from their name ("Alex's Pixel" → Alex) and it is editable on the Devices page. Folder imports (like the hand-copied WhatsApp folders) have no owner, so they read "Sent by me" / "Received". The backend can set one (`source_set_owner`); there is no UI for non-phone sources yet. | A small "Who is this from?" field when importing a folder. |
| 1.13 | Direction for items the backup does not know | Falls back to the folder (`Sent/` = sent). Unknown only for non-WhatsApp items. | Nothing needed unless WhatsApp changes its folders. |

**Not yet run in the desktop window.** The attribution numbers above come from an automated test that imports the real folders into a temporary library and runs the same resolver code the app calls. Nobody has yet clicked through "Match from backup…" in the real app (native file pickers, 1Password prompt). Note the 1Password desktop approval for `op` lapses after a short while; the app reports that as "1Password did not answer in time".

## 2. Phone sync and devices (M6)

- Concurrent syncs of two phones. The runner does one job at a time, so the second phone waits.
- Real-device ADB checks: authorization prompts, USB drop mid-copy, resuming a partial pull, very large videos.
- MTP fallback for phones without USB debugging (plan M8).
- ~~Permanently deleted files re-importing on the next sync.~~ Done: `removed_assets` / `removed_files` (migration 0020) remember them; Settings → Library → "Allow again" lifts it. Items deleted before that migration are not remembered.

## 3. Google Takeout (M6b)

- **Found on real data:** Google's 2025+ sidecars are named `photo.jpg.supplemental-metadata.json` (cut short on long names). The matcher only knew the older `photo.jpg.json`, so most photos in the first test had no sidecar. Fixed and covered by a test; re-measure the sidecar rate on the full export.
- Verification against a real export: sidecar JSON naming variants, edited (`-edited`) files, albums, locale-specific file names.
- Takeout schedule renewal date: the schedule expires and needs a reminder.
- Explicit edited ↔ original linking (today it relies on dedupe).
- Motion-photo attachment: pair the embedded video with its still.
- Archive-folder decision: whether the Takeout "Archive" folder should land in the library.

## 4. Library, media, dedupe

- HEIC thumbnails (the `image` crate cannot decode them; needs libheif or a system decoder).
- ffmpeg bundling for video thumbnails and probing; currently expected on PATH.
- Thumbnails are JPEG, not WebP as the plan specifies. Switch if size matters.
- Video dedupe (perceptual, by sampled frames). Today only exact matches are detected.
- Duplicates overview needs virtualisation for very large counts.
- Dedupe accuracy corpus: labelled pairs to tune thresholds.
- Justified-rows grid (design shows it; the app uses a fixed-column grid).

## 5. Trips (M5)

- Map pin picker for the home location (today: numeric entry).
- Trip search and a manual "New trip" button.
- Real-library check of the 50 km / 36 h defaults.

## 6. App shell and release (M8)

**Done:** Settings page (library location, backups, tool status, shortcuts, theme); first-run "three ways in" cards on an empty library; daily database snapshots (last 7, `<library>/backups/`) plus a plain-text export of favorites, trips, chats and phone owners (`<library>/sidecar/*.jsonl`); a `.deb` builds (8 MB, depends on webkit2gtk and gtk, recommends ffmpeg and adb).

**Left out:**
- ~~Restoring.~~ Done (`restore.rs`): Settings → Backups → "Restore…" swaps a snapshot in (the current state is backed up first) and adds photos imported since; "Rebuild from files" re-reads `originals/` and re-applies `sidecar/` when there is no usable snapshot. A damaged database is put aside at startup instead of keeping the app from opening. Still open:
  - Not carried by a rebuild: dismissed duplicate pairs, reviewed faces (names return after a face scan), phone "deleted before" paths (recognised by content instead).
  - Restoring from a file outside the library's `backups/` folder; not yet tried on the real library.
- Fresh-machine install test of the `.deb` (not installed anywhere yet), AppImage, signing and auto-update.
- Bundling ffmpeg and adb inside the package (today they must be installed; the package only recommends them, and Settings shows what's missing).
- Moving an existing library to a new folder from inside the app. Today: move the folder by hand, then choose it in Settings (a folder without the originals is refused, since every path is relative to it).
- A guided first-run wizard (today: three cards, no step-by-step).
- MTP fallback for phones without USB debugging.
- Command palette; showing the Settings tool-status hints inside the places that need them (for example the Match-from-backup dialog when `op` is missing).

## 6b. Shutdown and cancel (found by a cancelled `tauri dev` import)

Cancel used to be noticed only between batches of 64 files (about 30 s in a debug build), and closing the window mid-import left the job marked "running" and files in `.staging`. Now cancel is checked per file, closing the window waits up to 20 s for the job to stop cleanly, and startup clears `.staging`. **Not verified in the real window:** the close-while-importing path needs a GUI session. Killing the process outright (Ctrl-C on `tauri dev`, `kill -9`) still can't be caught; it is recovered on the next launch (the job shows as interrupted, imported files stay, the next import resumes). A SIGINT/SIGTERM handler could close that gap too.

## 7. Testing

- Playwright end-to-end tests for the core flows (import, favorite, trash, trip, chat assign).
- Performance benchmarks on a 50k-item library: scroll, filter, scan time. Targets are in plan section 8.
- Run the desktop app (`npm run tauri dev`) against a real folder; all UI verification so far was in the browser with mock data.

## 7. Incremental phone sync and WhatsApp database pull (done)

- Phone sync only looks at files newer than a cutoff: the later of the user's "only files newer than" date (per phone, `Profile.since`) and the last finished sync minus a 3-day margin. "Sync everything" ignores both (files already in the library are still stat-skipped). The summary reports `skippedOlder` and `cutoff`.
- The device card suggests the newest WhatsApp item already in the library as the date (useful when old media came from Takeout or a hand-copied folder).
- At the end of a sync that includes a WhatsApp folder, the newest `msgstore*.crypt12/14/15` from `Android/media/com.whatsapp/WhatsApp/Databases` (or the legacy `/sdcard/WhatsApp/Databases`) is pulled to `<library>/whatsapp/<source_id>/` (skipped when name, size and mtime are unchanged). Failure here never fails the sync.
- "Match chats from a WhatsApp backup" pre-fills that copy for the chosen phone (`wa_backup_path`).
- Left out: resolving chats automatically after a sync (it would need the key; `op` must never be called unprompted). Only possible when the key is stored/cached; not wired.

## 8. MTP fallback, sticker packs, grid polish (done)

- A phone without USB debugging is found through GVfs (`gio mount -li`), mounted on demand and read as a folder (`MtpPhone`). Same `DeviceConnector` trait, same `/sdcard/...` paths, so adb and MTP syncs stat-skip each other's files. adb wins when both work. Unverified against a real phone (it was unplugged when this was written): check mount, listing speed and the WhatsApp database pull. Limits: SD cards not reachable, no live `since` speed-up (listing is a directory walk), phone must stay unlocked. No contacts (.vcf) over MTP.
- WhatsApp's `WhatsApp Backup Excluded Stickers` folder holds zip files named `.webp`; it is no longer synced.
- Viewer image no longer overflows its stage, scrubber no longer selects text while dragging, tiles have a hover ring, sidebar footer shows the real item count and last sync.

## 9. Chats are matched automatically after a phone sync (done)

After a sync that pulled (or already has) the phone's WhatsApp database and there are unsorted WhatsApp items (or the database is new), the app decrypts it into a temp folder using the phone's key (memory → stored → 1Password `op`, waits up to 90 s), matches chats, and deletes the decrypted copy. Contacts come from adb when available. Failures (no key set, 1Password locked, wrong key) are reported on the card and never fail the sync. The sync therefore may ask for 1Password approval unless the key is remembered.
