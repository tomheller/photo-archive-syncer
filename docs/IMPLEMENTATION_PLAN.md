# Photo Archive Syncer — Implementation Plan

Status: draft v0.4 · 2026-12-05

> **v0.2 changes:** decisions locked — Android only, WhatsApp E2E-encrypted backup with the key fetched from 1Password CLI, app copies files into its own library, manual sync only. Which folders sync is chosen per phone.

A local-first photo and video gallery (Tauri 2 + Svelte 5) that imports from folders and from plugged-in phones, groups media by time, place and WhatsApp chat, and finds duplicates across all of them.

---

## 1. Goals and non-goals

### Goals
1. Browse everything on a timeline grouped by **year / month / day** (switchable).
2. **Favorite** items; favorites view.
3. **De-duplication**: exact and near-duplicate detection with a review UI.
4. **Geo grouping**: automatic "trips" from GPS data, with manual edit.
5. **Phone sync**: when a phone is plugged in and sync is triggered, import its WhatsApp media.
   - Grouped by **chat name**.
   - Also appears in the normal year/month/day timeline.
   - De-duplicated against everything else in the library.
   - **Multiple phones** supported.

### Non-goals (v1)
- Cloud sync, accounts, sharing, or any network service (reverse geocoding is offline too).
- Editing photos (crop, filters).
- Face recognition / AI search (possible later).
- iPhone support (see §4.1 — WhatsApp media on iOS is not reachable over USB).

### Principles
- **Local-first, files are the source of truth.** The SQLite DB is a rebuildable index.
- **Never delete or modify originals automatically.** Dedupe proposes; the user decides. "Delete" means move to an in-app trash.
- **Dedupe must not lose context.** A WhatsApp copy of a photo you already own still records "was in chat X".
- **Fast on 100k+ items.** Virtualized grid, pre-generated thumbnails, all heavy work in Rust on background workers.

---

## 2. Decisions and assumptions

**Confirmed (2026-12-05):**
- Android only.
- **Phones that keep their photos locally:** import camera photos/videos from internal storage **and the SD card**, plus WhatsApp media.
- **Phones whose camera photos live in Google Photos:** import **WhatsApp media only** from the phone. The camera photos come in through a **scheduled Google Takeout** (§6.7), not from the device.
- **Samsung SD card:** import `DCIM` and `Pictures` only.
- **Chats:** one merged chat list across phones, deduped.
- **1Password secret reference is configurable per phone.**
- WhatsApp backups are **end-to-end encrypted**; the app reads the 64-digit key from a **1Password CLI secret** (`op`).
- The app **copies** everything into a dedicated library folder.
- Sync is **manual** (button). Plugging a phone in only shows its status.

**Assumptions:**


| # | Assumption | Why it matters |
|---|------------|----------------|
| A1 ✅ | Phones are **Android**. | WhatsApp media is in shared storage on Android; on iOS it lives in the app sandbox. |
| A2 ✅ | Desktop OS is **Linux only**. | Phone access layer (MTP/ADB) differs per OS. |
| A3 ✅ | The app owns a **library folder** and *copies* imported files into it. | Simplest model for dedupe and trash; phones don't need to stay connected. |
| A4 | Library size is in the range of 10k–200k items. | Drives the indexing and thumbnail design. |
| A5 | WhatsApp is the only messaging source for v1 (but design for more). | Source model is generic: `source → collection`. |

---

## 3. Architecture

```
┌────────────────────────── Tauri 2 app ──────────────────────────┐
│  Svelte 5 UI (SvelteKit, static adapter, TypeScript)            │
│   - virtual grid, viewer, dedupe review, trips, devices         │
│        │ invoke() commands / events          ▲ thumb:// protocol│
│  ──────▼─────────────────────────────────────┴──────────────────│
│  Rust core                                                      │
│   ├─ db         SQLite (rusqlite + refinery migrations, WAL)    │
│   ├─ ingest     scan → hash → metadata → copy → index           │
│   ├─ thumbs     image/video thumbnails (WebP), disk cache       │
│   ├─ dedupe     BLAKE3 exact + perceptual hash + clustering     │
│   ├─ geo        GPS parse, trip clustering, offline geocoder    │
│   ├─ devices    hotplug watcher + ADB/MTP connectors            │
│   ├─ whatsapp   media path map, chat-name resolver              │
│   └─ jobs       queue, progress events, cancel/resume           │
└─────────────────────────────────────────────────────────────────┘
        sidecar: ffmpeg/ffprobe (video metadata + poster frames), adb
```

### Tech choices

| Concern | Choice | Notes |
|---|---|---|
| Shell | Tauri 2 | Rust backend, system webview. |
| UI | Svelte 5 (runes) + SvelteKit static adapter + TS | Plain Vite+Svelte is fine too; SvelteKit gives routing for free. |
| DB | SQLite via `rusqlite` (WAL mode) | Queries for grouping are simple SQL; avoid ORM overhead. |
| Image decode | `image` crate + `libheif-rs` (HEIC) | HEIC is optional per-platform; behind a cargo feature. |
| EXIF | `nom-exif` or `kamadak-exif` | Date, GPS, orientation, camera. |
| Video | `ffprobe`/`ffmpeg` sidecar | Duration, creation time, GPS (QuickTime tags), poster frame. |
| Exact hash | BLAKE3 | Fast, streaming. |
| Perceptual hash | `image_hasher` (dHash/pHash) + video frame hashes | See §6. |
| Reverse geocode | `reverse_geocoder` crate with GeoNames `cities1000` | Fully offline, ~city-level. |
| Phone access | `adb` sidecar first, MTP (`libmtp` / `nusb`) second | See §7. |
| Thumbnails to UI | custom `thumb://` URI scheme served from Rust | Avoids base64 over IPC; supports caching headers. |
| Originals to UI | Tauri asset protocol scoped to library dir | Viewer only. |

### Frontend structure
- `routes/` — `timeline`, `favorites`, `trips`, `trips/[id]`, `chats`, `chats/[id]`, `duplicates`, `devices`, `settings`.
- `lib/stores/` — runes-based state: selection, zoom level, filters, job progress.
- `lib/components/` — `VirtualGrid`, `SectionHeader`, `Thumb`, `Viewer`, `DupCompare`, `TripCard`, `DeviceCard`, `JobTray`.
- Grid must be **virtualized by section**: the backend returns `[{key, label, count, offsetIndex}]` section summaries, and the UI fetches item pages by range as the user scrolls.

---

## 4. Hard problems and decisions

### 4.1 Getting WhatsApp media off a phone
- **Android:** media is in `Android/media/com.whatsapp/WhatsApp/Media/` (Android 11+) or `/sdcard/WhatsApp/Media/` (older/migrated). Subfolders: `WhatsApp Images`, `WhatsApp Video`, plus `Sent/` and `Private/` subfolders. Android 11+ blocks `Android/data` but **`Android/media` is readable over ADB and generally over MTP**.
- **iOS:** out of scope (decided).
- **Pixel 8:** sync WhatsApp media only. Camera roll is skipped (Google Photos is its home; with "free up space" the originals may not even be on the phone).
- **Samsung Galaxy:** three sync roots, each independently toggleable per device: **WhatsApp** (`Android/media/com.whatsapp/...`), **Camera/internal** (`DCIM/`, optionally `Pictures/Screenshots`), **SD card** (`DCIM/` and `Pictures/` only; the `/storage/XXXX-XXXX/` card ID is discovered at runtime). Over ADB, the SD card appears under `/storage/<card-id>/`; over MTP it is a separate storage. Samsung "Secure Folder" content is inaccessible by design.
- Filenames look like `IMG-20240131-WA0007.jpg` — the date is the **received date**, not the capture date; there is no EXIF (WhatsApp strips it) and images are recompressed (~1600 px max).

### 4.2 Resolving chat names (the riskiest feature)
Media files do **not** contain the chat name. The mapping lives in WhatsApp's `msgstore.db`, which is not directly accessible. Options:

| Option | How | Pros | Cons |
|---|---|---|---|
| **A. Backup DB decrypt** (recommended to spike) | WhatsApp local backup `Android/media/com.whatsapp/WhatsApp/Databases/msgstore.db.crypt15`. User enables *End-to-end encrypted backup → use 64-digit key*, saves the key into the app. App decrypts and joins `message_media.file_path → message → chat`. | Fully automatic, correct mapping, incl. groups. | Needs user setup; crypt format can change; individual contacts appear as phone numbers (names are in `wa.db`/contacts, not the backup) → needs contact-name fallback. |
| B. Per-chat export | User uses WhatsApp "Export chat → include media" per chat; app imports the zip, chat name comes from filename. | No crypto, officially supported. | Manual per chat; no incremental sync. |
| C. Manual labelling | Unassigned WhatsApp items land in an "Unsorted" bucket; user bulk-assigns a chat name; app remembers rules. | Always works. | Tedious. |

**Decision (updated):** option **A is the primary path**: backups are E2E-encrypted and the key comes from 1Password. Option **C** (manual "Unsorted" assignment) stays as the fallback for anything the DB can't map. **B** is dropped unless A fails the spike.

#### 4.2.1 Backup-key handling (1Password)
- Per-device config stores only an **`op://` secret reference**, **editable per phone in Settings** (free text; no hard-coded vault/item names), never the key. Example: `op://Private/WhatsApp Pixel/backup-key`. Each WhatsApp account has its own key, so Pixel and Galaxy each get a reference.
- At sync time the Rust core runs `op read <ref>` (the user approves via 1Password's own prompt / biometric), keeps the key in a zeroizing buffer, decrypts, and drops it. Nothing is written to disk, the DB, logs or the webview; the UI only ever shows "key OK / key not available".
- **Linux setup:** the `op` CLI is a separate package from the 1Password desktop app (install `1password-cli`). In the desktop app enable *Settings → Developer → Integrate with 1Password CLI* so `op read` unlocks through the app (system auth/biometric prompt) with no token to manage. The app only shells out to `op`. A service-account token is a fallback for headless use.
- Settings has a **Test** button per phone (runs `op read`, checks it's 64 hex chars, tries to decrypt the latest backup header).
- If `op` is missing/locked, sync still runs; WhatsApp files import as **Unsorted** and the app offers "Re-resolve chats" once 1Password is unlocked, so nothing is blocked.

#### 4.2.2 Decrypt and map
1. Pull `msgstore.db.crypt15` (from `Android/media/com.whatsapp/WhatsApp/Databases/`, or `Backups/` on newer builds) to staging.
2. Decrypt + decompress to a temp SQLite file in a private temp dir (deleted after the job). Implementation choice for the spike: native Rust vs. shelling out to the open-source `wa-crypt-tools`; prefer native for packaging, keep the other as fallback.
3. Join `message_media` → `message` → `chat` (group `subject` for groups) and match to pulled files by `file_path` relative to `Media/`, falling back to filename + size.
4. **Individual chat names:** the backup carries phone numbers (JIDs), not contact names. Resolve via the phone's contacts over ADB (read-only contacts content-provider query) with number normalisation; otherwise show the number and let the user set an alias.
5. **Backup freshness:** the backup only knows messages up to its last run. Show "WhatsApp backup is N days old" before sync and offer a hint to run *Back up now* in WhatsApp; files newer than the backup land in Unsorted and get auto-resolved on the next sync after a fresh backup.
6. **One merged chat list across phones (confirmed).** Groups merge by group JID; individual chats merge by normalised phone number, so "Maya" on both phones is one chat. Media is deduped across phones; `occurrences` records which phone(s) each item was seen on (shown in the viewer's info panel). Chats can be manually merged/split if names collide.

### 4.3 Dates
Every asset gets `taken_at` (UTC) + `utc_offset` + `taken_at_source` ∈ {`exif`, `video_meta`, `filename`, `mtime`, `manual`}. Precedence: EXIF → video metadata → filename pattern (`IMG-YYYYMMDD-WA`, `PXL_…`, `IMG_YYYYMMDD_…`) → file mtime. WhatsApp items normally resolve to `filename`. Day grouping uses the **local** time (UTC + offset) so a night photo doesn't slip into the next day.

### 4.4 Library layout
Imported files go to `<library>/originals/YYYY/MM/<name>` (collision-safe: append short hash). **Folder layout carries no grouping meaning** — chats, trips, and favorites live only in the DB. This means regrouping never moves files. A sidecar `library.json` + a rescan command can rebuild the DB from files (chat/trip/favorite data are also exported to `sidecar/*.jsonl` periodically so a DB loss isn't a total loss).

### 4.5 Dedupe semantic: "duplicate" ≠ "delete one"
- **Asset** = a unique piece of content in the library.
- **Occurrence** = a place it was seen (source phone, chat, import folder).
- When an incoming file matches an existing one, we **don't store a second file**; we add an occurrence (e.g. "also in chat *Family*"), and keep the better file as the canonical one.
- Near-duplicates (resized WhatsApp copy vs original) are *proposed* as a group; confirming merges them into one asset, keeping the highest-quality file as primary and moving the others to trash (restorable) — while preserving all occurrences/chat tags.

---

## 5. Data model (SQLite)

```sql
-- sources: a folder, or a phone
sources(id, kind /*folder|phone|takeout*/, name, device_serial, device_model,
        last_sync_at, config_json)

-- every unique piece of content
assets(id, kind /*photo|video*/, path, size_bytes,
       content_hash BLOB,          -- BLAKE3
       phash BLOB, phash_kind,     -- perceptual (photos); video: frame-hash set in asset_frames
       width, height, duration_ms, orientation,
       taken_at_utc, utc_offset_min, taken_at_source,
       lat, lon, geo_source,       -- exif|inferred|manual
       place_id,                   -- -> places
       camera_make, camera_model,
       is_favorite INTEGER DEFAULT 0, favorited_at,
       trashed_at, imported_at,
       quality_score)

-- where each asset was seen
occurrences(id, asset_id, source_id, source_path, source_size, source_mtime,
            chat_id NULL, seen_at)
  UNIQUE(source_id, source_path, source_size, source_mtime)  -- incremental sync skip

chats(id, source_id, jid NULL, display_name, alias NULL, is_group)
asset_frames(asset_id, idx, phash)             -- videos
dup_groups(id, kind /*exact|near*/, status /*open|merged|dismissed*/, created_at)
dup_members(group_id, asset_id, is_primary, similarity)
trips(id, name, start_utc, end_utc, center_lat, center_lon, auto INTEGER, locked INTEGER)
trip_assets(trip_id, asset_id)
places(id, name, admin1, country, lat, lon)
jobs(id, kind, state, progress, payload_json, error)
```

Indexes: `assets(taken_at_utc)`, `assets(is_favorite, taken_at_utc)`, `occurrences(chat_id)`, `trip_assets(trip_id)`, `assets(content_hash)`, `assets(trashed_at)`.

Grouping is a query, not stored: section key = `strftime('%Y' | '%Y-%m' | '%Y-%m-%d', taken_at_utc + utc_offset_min*60, 'unixepoch')`.

---

## 6. Feature designs

### 6.1 Timeline (year / month / day)
- Segmented control **Year · Month · Day**. Changes only the section header granularity and the thumbnail density (Year = small tiles, Day = large).
- Backend commands: `get_sections(granularity, filter)` → summaries; `get_items(range, filter)` → page of items.
- Filters (combinable): kind (photo/video), favorites, source/phone, chat, trip, has-location.
- Scrubber on the right edge with year/month ticks.

### 6.2 Favorites
- Heart toggle in grid hover, viewer, and multi-select. Keyboard `F`.
- `is_favorite` on the asset (so merged duplicates keep favorite if *any* member was favorite).
- Favorites view = timeline with `is_favorite=1` filter.

### 6.3 Dedupe
Pipeline, run as a background job after ingest and on demand:
1. **Exact**: group by `content_hash`. Auto-handled at ingest (add occurrence, skip copy).
2. **Near, photos**: 64-bit dHash + pHash. Candidate search by Hamming distance ≤ 8–10 using a BK-tree (or 4×16-bit band bucketing) in memory; confirm with aspect-ratio check (±2%) and a secondary check (downscaled-pixel MSE) to cut false positives. Threshold is user-tunable ("strict / normal / loose").
3. **Near, videos — DEFERRED (post-v1).** v1 only does exact-hash matching for videos. Design when built: duration within ±1 s, then compare hashes of N=5 evenly spaced frames; require ≥4/5 within threshold.
4. **Primary selection**: highest pixel count → has EXIF/GPS → larger file → earliest import. Display reasoning ("Original, 4032×3024, has location").
5. **Review UI**: group list, side-by-side compare with zoom-sync, per-group actions *Merge (keep primary)*, *Keep all*, *Pick different primary*. Bulk "Merge all exact-safe groups" only for high-confidence groups.
6. **On merge**: metadata union — favorite = OR, GPS/date from the best source, all occurrences/chat tags retained. Non-primary files → trash.

### 6.4 Geo grouping / trips
1. Collect assets with GPS (EXIF; videos via ffprobe `location`).
2. **Home detection**: the densest cluster of geotagged assets (grid-cell histogram, preferring night-time and the most distinct days). User can confirm/override in Settings; multiple "home" zones allowed.
3. **Trip segmentation**: walk assets chronologically; an item is "away" if > 50 km from every home zone. Consecutive away-items with gaps < 36 h form one trip; min 2 items or 1 day. Thresholds in Settings.
4. **Inference for un-geotagged** media (including WhatsApp): if an asset's time falls within a trip window and it has no GPS, attach it to the trip as `inferred` (shown with a subtle marker, can be excluded).
5. **Naming**: offline reverse-geocode trip centroid and most-frequent places → "Lisbon, Portugal · Mar 2024"; multi-country trips → "Portugal & Spain".
6. **Editing**: rename, merge, split at a date, remove items, lock (locked trips are never regenerated).
7. Views: Trips grid (cover photo, dates, place, count) → trip detail (map strip + timeline of days). Map: start with a static list/mini-map using bundled tiles-free rendering (SVG dot map); consider MapLibre with offline tiles later.

### 6.5 Phone sync & WhatsApp
**Device layer** (`devices` module, trait `DeviceConnector`):
```rust
trait DeviceConnector {
    fn list_devices() -> Vec<DeviceInfo>;                       // serial, model, name
    fn list_files(dev, root) -> impl Iterator<FileEntry>;       // path,size,mtime
    fn pull(dev, path, dest) -> Result<()>;
}
```
- Implementations: **AdbConnector** (v1; needs USB debugging; robust and fast) and **MtpConnector** (v1.1; zero phone setup).
- **Hotplug**: `nusb::watch_devices` (Linux/Win/mac) emits connect/disconnect → UI shows a device card ("Pixel 8 — connected, not synced yet"). Sync is **manual only** (confirmed) — plugging in just updates the device card's status dot; no copy starts and no pop-up asks.
- **Identity**: key phones by hardware serial; first connection asks for a nickname ("Alex's Pixel"). Multiple connected phones show as separate cards and can sync concurrently (separate jobs, shared dedupe lock).

**Sync flow** (per phone):
1. Enumerate WhatsApp media roots (both modern and legacy paths) → `FileEntry` list.
2. **Incremental skip**: drop entries already in `occurrences` with the same `(source, path, size, mtime)`.
3. Pull new files to a staging dir (`<library>/.staging/<job>`), verify size.
4. Resolve **chat** for each WhatsApp file (§4.2: `op read` key → decrypt backup → map; else "Unsorted"). Camera/SD files skip this step.
5. Run the standard ingest (hash → exact dedupe → metadata → thumbnail → copy to library → occurrence row); queue near-dup check.
6. Report summary: *N new, M already in library (linked to chat), K possible near-duplicates to review*.
- Resumable: staging + per-file commit means a yanked cable resumes cleanly.
- **Per-device profiles** (stored in `sources.config_json`): a list of *roots* with a label, path pattern, and enabled flag.
  - Pixel 8: `[WhatsApp]`.
  - Galaxy: `[WhatsApp, Camera (internal DCIM), SD card (`DCIM` + `Pictures` only)]`. The SD card is identified by its volume ID, so it keeps working if the card is later read by a USB reader (same `source` with a different path prefix).
  - Camera roots set no chat; assets land in the timeline and are eligible for trips/GPS. The SD card and the internal storage share the same dedupe, so a photo moved between them isn't imported twice.

**Chat views**: `Chats` page lists chats with cover/count/latest date. Chat detail is the same timeline component filtered by `chat_id`, with the year/month/day switch. Since WhatsApp assets are normal assets, they also appear in the main timeline (visually distinguished by a persistent chat badge, with an optional "hide WhatsApp" filter).

### 6.6 Ingest pipeline (shared by everything)
`discover → stat-skip → hash(BLAKE3) → exact-dup? → metadata (EXIF/ffprobe) → date resolve → thumbnails (256 & 1024 WebP, video poster) → copy to library → DB insert (batched txn) → enqueue phash`.
Parallelism: rayon pool for CPU work (hash, decode, thumbs), single DB writer thread, progress events throttled to ~10 Hz. Jobs are persisted so they resume after a crash.

### 6.7 Google Photos via scheduled Takeout (Pixel camera photos)

**Can it be automatic and monthly?** Mostly automatic, but not monthly:
- Google Takeout's built-in schedule is **every 2 months for 1 year** (6 exports), only when Google Photos is the *only* product selected, and it must be **renewed by hand each year**. It is not available with Advanced Protection. Monthly is not offered. ([Google Photos help](https://support.google.com/photos/answer/3024190), [9to5Google](https://9to5google.com/2026/06/01/google-photos-schedule-export/))
- Google recently added **incremental** Photos exports (later runs contain only new/changed items) — reported June 2026, so it may not be on your account yet. Without it every run is a full copy (huge downloads; dedupe still protects the library). ([ghacks](https://www.ghacks.net/2026/06/02/google-photos-adds-incremental-exports-to-takeout-to-avoid-re-downloading-entire-libraries/))
- There is **no API to trigger Takeout**. The Data Portability API allows 24-hourly recurring exports, but it is Beta, restricted to org-controlled accounts, and I could not confirm it covers Photos — so **not used**. Scripting the Google login is fragile and against the terms, so **not used**. ([Data Portability docs](https://developers.google.com/data-portability/user-guide/time-based))
- If you want monthly, set a calendar reminder and click *Export once* by hand; the importer handles any cadence.

**Recommended hands-off setup**
1. In Takeout choose **Google Photos only → Export every 2 months for 1 year**, destination **Add to Drive** (zips ≤ 50 GB), and incremental if offered.
2. On the Linux box, an **`rclone`** systemd user timer (e.g. weekly) copies the Takeout Drive folder to `~/…/takeout-inbox/`. (One-time `rclone config` Google Drive auth. Optional: `move` so Drive quota isn't held by old zips.)
3. The app **watches the inbox**. When new zips appear it shows "New Google Photos export ready — Import". Manual click by default; a setting enables auto-import.
4. The app only ever reads the local inbox, so it works equally with a manual download.

**Importer (`takeout` source kind)**
- Reads zips directly (streaming) or an extracted folder; skips `Trash`/`Archive`-style junk folders.
- **Sidecar JSON is the truth**: `photoTakenTime` (date), `geoData` (GPS), `favorited` (**imports your Google favorites as favorites**), description. Sidecar names are truncated/variable (`*.supplemental-metadata.json`, `(1)` suffixes) so matching is by a tolerant stem algorithm with a unit-test corpus.
- `-edited` copies are treated as near-duplicates of the original (original stays primary; edited kept as alternate).
- Pixel motion photos (`.MP`/`.MP4` pairs) import as one photo with a motion-video attachment.
- Google album folders are kept as optional tags (not v1 UI).
- Everything runs through the normal ingest, so it dedupes against WhatsApp copies and phone imports; where the Takeout file has the original and WhatsApp has a recompressed copy, the Takeout file wins as primary and the chat tag is kept.

---

## 7. Milestones

| M | Name | Scope | Exit criteria |
|---|------|-------|---------------|
| **0** | **Spikes** (2–4 days) | (a) ADB can list/pull `Android/media/com.whatsapp` on the Pixel 8 and the Galaxy, and `DCIM` on the Galaxy's internal storage **and SD card** (paths, permissions, throughput). (b) `op read` the key, decrypt `msgstore.db.crypt15` (native Rust vs `wa-crypt-tools`), map media files → chats, and resolve individual contact names via ADB contacts. (c) HEIC decode + ffmpeg sidecar bundling on Linux. (d) 50k-tile virtual grid scroll benchmark. | Written findings; go/no-go on §4.2 option A. |
| 1 | Skeleton + ingest | Tauri/Svelte scaffold, migrations, job system, folder import with EXIF, hashing, thumbnails, `thumb://`. | Import a 10k-photo folder; thumbnails cached; rescans skip unchanged files. |
| 2 | Timeline | Virtual grid, Y/M/D grouping, scrubber, viewer (photo + video playback), keyboard nav. | 60 fps scroll on 50k items; grouping toggle < 100 ms. |
| 3 | Favorites & filters | Favorite everywhere, filter bar, multi-select, trash. | Favorites view; trash restore works. |
| 4 | Dedupe | Exact at ingest; near-dup job; review UI; merge semantics. | Test corpus with known dupes ≥ 95% recall, ≤ 2% false-positive groups; merge is lossless for tags. |
| 5 | Geo & trips | GPS extraction, home detection, trip clustering, offline naming, trip edit UI. | Trips on the user's real library look right with < 5 manual fixes per 20 trips. |
| 6 | Device sync (ADB) | Per-device profiles (Pixel: WhatsApp; Galaxy: WhatsApp + camera + SD card), hotplug, device registry, WhatsApp media sync, incremental, resumable, multi-phone, "Unsorted" chat. | Two phones sync concurrently; second sync takes seconds; cross-phone dupes merge. |
| 6b | Google Takeout import | Inbox watcher, zip streaming, sidecar matching, favorites import, `-edited` handling, rclone setup guide. | Real Takeout from the Pixel imports with correct dates/GPS/favorites; second export adds only new items. |
| 7 | WhatsApp chats | Chat-name resolution via the 1Password-held key (`op` CLI), contact-name lookup, backup-freshness warning, alias editing, rules for Unsorted, Chats views. | ≥ 95% of synced media attributed to a chat on a test phone. |
| 8 | Polish (+ optional MTP) | MTP connector (optional now that ADB is fine), settings, onboarding, packaging (AppImage/deb), crash-safe backups. | Fresh-machine install works end-to-end. |

M3 and M4 can be built in parallel after M2; M5 is independent of M6/M7.

---

## 8. Testing strategy
- **Rust unit tests**: date resolution precedence, filename parsers, Hamming/BK-tree, trip segmentation (table-driven with synthetic GPS tracks), merge semantics.
- **Fixture corpus** (`tests/fixtures/`): small set with EXIF/no-EXIF, HEIC, rotated, WhatsApp-recompressed copies, resized copies, burst shots (must *not* be merged), screenshots, short videos.
- **Mock `DeviceConnector`** backed by a folder, so the sync flow is testable in CI without a phone.
- **Property tests**: ingest is idempotent (running twice changes nothing); sync interrupted at any point and resumed gives the same result.
- **Perf benchmarks** (criterion + a scripted UI scroll test with synthetic 100k-row DB).
- **E2E**: Playwright against the Tauri webview (`tauri-driver`) for timeline, favorite, dedupe flow.

## 9. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| Chat-name resolution unavailable/unstable (crypt format changes, E2E key hassle) | Core feature degraded | Spike first; ship manual labelling + export import fallbacks; keep resolver pluggable. |
| MTP on Linux is flaky (gvfs grabs the device) | Phone sync unreliable | ADB first; detect/unmount gvfs; document. |
| Perceptual-hash false positives (burst shots, screenshots of the same page) | Wrong merges | Never auto-merge near-dups; conservative default; always show compare view; reversible via trash. |
| HEIC/HEVC codec licensing and build complexity | Packaging pain | Cargo feature flags; use system libheif/ffmpeg; clearly document. |
| Large libraries make the grid slow | Poor UX | Section summaries + range paging, thumbnails pre-generated, benchmark in M0. |
| User data loss | Severe | No auto-delete, trash with retention, DB sidecar exports, atomic copies (write temp → fsync → rename). |
| Timezones wrong for travel photos | Photos on wrong day | Store offset when known (EXIF `OffsetTime`), else infer from GPS timezone, else system tz. |

## 10. Open questions

*Items 1, 3, 4, 6, 9–12 are resolved or decided (v0.3). All resolved (v0.4).*
1. ✅ Android only.
2. ✅ Collections span many years and GB. Fits the 10k–200k design target; first import is a long background job (resumable, thumbnails generated progressively so browsing works while it runs).
3. ✅ Copy into a dedicated library folder.
4. ✅ E2E backup, key via 1Password CLI.
5. ✅ WhatsApp media **shows in the main timeline, visually distinguished** (persistent chat badge + subtle tile treatment, see design brief). An optional "hide WhatsApp" filter stays available.
6. ✅ Folders to sync are chosen per phone.
7. ✅ Linux only. (Keeps phone access to ADB, no Windows/macOS packaging work.)
8. ✅ Video de-duplication is a **later feature**. v1 dedupes photos only; videos get exact-hash dedupe only (free at ingest).
9. ✅ Camera photos that live in Google Photos come via scheduled Google Takeout → Drive → rclone → inbox (§6.7).
10. ✅ Secret reference configurable per phone; uses `op` CLI with desktop-app integration (§4.2.1).
11. ✅ SD card: `DCIM` and `Pictures` only.
12. ✅ One merged, deduped chat list across phones.
13. ✅ Takeout every 2 months → Drive → rclone → inbox. Drive space for the zips is the only thing to keep an eye on.

## 11. Repo layout
```
photo-archive-syncer/
├─ docs/                    IMPLEMENTATION_PLAN.md, DESIGN_BRIEF.md
├─ src/                     Svelte app (routes, lib/components, lib/stores)
├─ src-tauri/
│  ├─ src/{main.rs, commands/, db/, ingest/, thumbs/, dedupe/, geo/, devices/, whatsapp/, jobs/}
│  ├─ migrations/
│  ├─ resources/geonames/   cities1000 dataset
│  └─ binaries/             ffmpeg, ffprobe, adb sidecars
├─ tests/fixtures/
└─ package.json, Cargo.toml
```
