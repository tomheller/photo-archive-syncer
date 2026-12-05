# Design Brief — "Photo Archive Syncer"

*Hand this document to Claude Design. It is self-contained.*

---

## 1. What we're designing
A **desktop app** (Tauri; window sizes 1100×700 up to 4K; Linux first, Windows/macOS later) that is a personal, local photo and video gallery. One user, one library, no accounts, no cloud. It imports from folders and from Android phones (WhatsApp media), and organises everything by **time** (year / month / day), **place** (auto-detected trips) and **WhatsApp chat**. It finds **duplicates** and lets the user **favorite** things.

It should feel like a calm, well-made archive — a darkroom/lightbox — not a social app and not a cloud-storage dashboard.

## 2. Design principles
1. **The photos are the colour.** The UI is quiet, neutral, and recedes. All saturated colour on screen should come from the user's media; the UI has one restrained accent.
2. **Density with air.** Huge libraries (100k+ items), so the grid is dense and fast, but section headers and spacing give it rhythm.
3. **Never scary.** Nothing is deleted without being recoverable. Destructive actions say "Move to trash", and success states say what was preserved ("Kept in 2 chats").
4. **Progress is visible but not nagging.** Background work (importing, thumbnailing, duplicate scan) lives in a small, unobtrusive tray — never a blocking modal.
5. **Keyboard-first, mouse-friendly.** Arrow keys, space, `F` to favorite, `Esc` to close, `⌘/Ctrl+K` command palette (nice-to-have).

## 3. Visual direction
- **Mood:** quiet, archival, warm-neutral; "gallery wall in a dim room". Slightly editorial typography to contrast with the neutral UI.
- **Default theme: dark**, with a fully designed **light** theme. Follows system setting, user-overridable.
- **Surfaces:** flat with subtle 1 px borders; at most one soft shadow level (for menus, viewer toolbars). No gradients, no glass blur except behind the viewer's top bar.
- **Media tiles:** square-cropped by default, with an option for **justified rows** preserving aspect ratio. 2 px gaps. Tiles have no border or rounding in the dense grid (radius 2 px at most); cards for trips/chats use 8–10 px radius.

### Colour tokens (starting proposal — Claude Design may refine)
| Token | Dark | Light | Use |
|---|---|---|---|
| `--bg` | `#0F0F10` | `#F7F6F3` | App background |
| `--surface-1` | `#161617` | `#FFFFFF` | Sidebar, panels |
| `--surface-2` | `#1E1E20` | `#EFEDE8` | Cards, inputs, hover |
| `--surface-3` | `#2A2A2D` | `#E3E0D9` | Selected rows, pressed |
| `--border` | `#2C2C2F` | `#DDD9D0` | Hairlines |
| `--text` | `#ECEBE8` | `#1B1A18` | Primary text |
| `--text-dim` | `#9B9A96` | `#6B6962` | Secondary text, metadata |
| `--text-faint` | `#6A6965` | `#9C998F` | Hints, disabled |
| `--accent` | `#E8B66B` (warm amber) | `#B7791F` | Primary action, focus, selection ring, scrubber |
| `--accent-contrast` | `#1A1204` | `#FFFFFF` | Text on accent |
| `--favorite` | `#FF6B81` | `#D63D57` | Heart (the only "hot" colour) |
| `--success` | `#6CC38A` | `#2F8F57` | Sync complete |
| `--warning` | `#E8B66B` → use `#F0A04B` | `#C26A10` | Possible duplicates |
| `--danger` | `#E5604F` | `#C0392B` | Trash/permanent delete |
| `--whatsapp` | `#25D366` at 100% only for the small chat-source badge | same | Source badge dot; never as a UI accent |

Selection = 2 px `--accent` ring + check badge top-left, media dimmed slightly (overlay `rgba(0,0,0,.25)`).

### Typography
- **UI:** a clean humanist/grotesque sans (e.g. *Inter*, *Geist*, or *IBM Plex Sans*) — 13 px base for UI text on desktop, tabular numbers for counts and dates.
- **Section headers & page titles:** a refined serif or display face (e.g. *Fraunces*, *Newsreader*, *Source Serif*) for the date headings ("March 2024", "Sat 14 Sep") — this is the editorial touch.
- Scale: 11 (meta) · 13 (body) · 15 (emphasis) · 20 (section title) · 32 (page/trip title).
- Dates are always formatted human-first: "Saturday, 14 September 2024" in day view, "September 2024" in month view, "2024" in year view.

### Spacing, radius, motion
- 4 px base grid. Spacing steps: 4 · 8 · 12 · 16 · 24 · 32 · 48.
- Radius: 2 (tiles) · 6 (controls) · 10 (cards, dialogs) · 999 (pills, badges).
- Motion: 120 ms ease-out for hover/press; 200 ms for panels; 240 ms for viewer open (shared-element zoom from the tile). Honour `prefers-reduced-motion` (swap zooms for fades).

### Iconography
Thin-stroke (1.5 px) outline icons, 16/20 px. Heart (filled when active), trash, map-pin, copy/duplicate (two overlapped squares), phone, chat bubble, play, info, check, close, chevrons, sync arrows, funnel/filter.

## 4. Layout shell
```
┌───────────┬────────────────────────────────────────────────────┐
│  Sidebar  │  Top bar:  [title/breadcrumb]  [Y|M|D] [filter] [⋯]│
│  (220 px, ├────────────────────────────────────────────────┬───┤
│ collaps-  │                                                │ S │
│ ible to   │             Content (virtual grid)             │ c │
│ 56 px)    │                                                │ r │
│           │                                                │ u │
│           │                                                │ b │
├───────────┴────────────────────────────────────────────────┴───┤
│  Job tray (collapsed pill, bottom-left over sidebar/content)   │
└────────────────────────────────────────────────────────────────┘
```
**Sidebar items:** Library (Timeline) · Favorites · Trips · Chats · Duplicates (with count badge) · — · Devices (each connected phone listed with status dot) · — · Trash · Settings. Bottom: library size + "last synced".

## 5. Screens and what each must show

### 5.1 Timeline (home)
- Top bar: **segmented control Year | Month | Day** (primary control on this screen), filter button, density slider (tile size), select-mode toggle.
- Content: sticky section headers with the date label (serif) on the left and a count ("142 photos · 6 videos") on the right in dim text. Grid below.
- Right-edge **scrubber**: a thin vertical rail with year/month ticks; hover shows a floating label ("Aug 2023"); drag scrolls.
- Tile details: video tiles show duration badge bottom-right and a play glyph; favorite tiles show a small heart bottom-left (always visible); **WhatsApp-sourced tiles are always visually distinguished** (they appear in the main timeline): a persistent small chat-bubble badge on a dark scrim (bottom-left; the favorite heart sits to its right when both apply, so define the badge stacking order) (green `--whatsapp` dot inside), plus a very subtle 1 px inner outline; chat name shows on hover. Design a restrained treatment that is clear at a glance in a dense grid without shouting; include a filter toggle "Show / hide WhatsApp". Hover reveals a heart button top-right and a select checkbox top-left.
- Variants to design: **Year view** (small tiles, many per row, big year headers, maybe a cover collage per month), **Month view**, **Day view** (larger tiles, headers per day).
- States: loading (skeleton tiles with subtle shimmer), empty library (onboarding), filtered-to-nothing.

### 5.2 Viewer (full-screen overlay)
- Dark canvas always (even in light theme). Photo/video centred; left/right arrows; filmstrip optional along the bottom.
- Top bar (fades after 2 s idle): back, date + place title, favorite heart, info toggle, trash, "more" (reveal in folder, copy path).
- **Info panel** (slides from right, 320 px): date/time (with source "from EXIF" / "from filename"), place + small map snippet, camera, dimensions, file size, **Seen in:** list of occurrences (Phone "Alex's Pixel" · WhatsApp · *Family chat*), duplicates linked to it, trip membership.
- Video: custom minimal controls (scrubber, play, volume, speed, fullscreen).

### 5.3 Favorites
Same as Timeline with a header "Favorites" and a heart glyph; Y/M/D switch retained.

### 5.4 Trips
- **Trips overview:** grid of **trip cards** (3–4 across): cover photo (large), trip name (serif, e.g. "Lisbon, Portugal"), date range, "212 items · 5 days", small place chips. Sorted newest first; year dividers. Trips flagged `auto` have a faint "Auto" tag until the user edits them.
- **Trip detail:** hero cover with title, dates, counts; a **route/places strip** (simple dot-map or list of places by day — no need for a full interactive map in v1); below, the standard grid grouped by **day** with "Day 1 · Mon 4 Mar · Lisbon" headers.
- **Edit affordances:** rename inline, change cover, merge with another trip, split at a day, remove items, lock. Inferred (no-GPS) items get a subtle dashed corner marker + a filter "Hide inferred".
- **Review banner** at top of overview when new auto-trips were found: "3 new trips detected — Review".

### 5.5 Chats (WhatsApp)
- **Chats overview:** list or grid of chat cards: 2×2 mini-collage cover, chat name, "1,204 items", date span, source phone chip(s). Group vs individual shown with a small icon. Search box at top.
- **Chat detail:** header (name, count, edit alias, source phones), the Y/M/D segmented control, then the standard grid.
- **Unsorted** chat pinned at top when non-empty: warning-tinted card "184 items need a chat" → opens an assignment flow (select items → "Assign to chat…" picker with search + "Create new chat").
- Individual contacts without names appear as phone numbers with an "Add name" affordance.

### 5.6 Duplicates
- **Overview:** summary row ("37 groups · 2.1 GB reclaimable"), a confidence filter (Exact · Very similar · Similar), sort by size/date. Groups are listed as horizontal strips of 2–5 thumbnails.
- **Review screen** (the key screen): two or more candidates **side by side**, with synchronised zoom/pan. Under each: resolution, file size, date, "has location" badge, source ("Camera import" / "WhatsApp — Family"), and a **"Keep"** radio. The recommended primary is pre-selected with a one-line reason ("Higher resolution, original EXIF").
- Actions: **Merge & keep selected** (primary), **Keep all (not duplicates)**, **Skip**. Below, a reassurance line: "Chat tags, favorites and locations from all copies are kept. Others go to Trash for 30 days."
- Batch bar: "Merge all 12 exact matches" (only for the Exact tier).
- Empty state: "No duplicates found" with last-scan time and a "Scan again" button.

### 5.7 Devices & Sync
- **Devices page:** a card per phone (connected or known): phone illustration/icon, nickname, model, connection status dot (connected / not connected / needs permission), last sync, totals imported.
- States for a card: *Detected, not set up* (CTA "Set up this phone") · *Ready* (CTA **Sync WhatsApp media**) · *Syncing* (progress bar, current step "Copying 214 / 1,030", throughput, Cancel) · *Done* (summary: "186 new · 842 already in library · 12 possible duplicates → Review") · *Error* (human message + "Try again", e.g. "USB debugging is off").
- **Setup wizard** (3 short steps, illustrated): ① Enable USB debugging on the phone, ② Authorise this computer on the phone prompt, ③ (optional) **Connect your WhatsApp backup key from 1Password** so chats get real names: a field for the 1Password reference (e.g. `op://Private/WhatsApp Pixel/backup-key`), a **Test** button with success/failure state, and a line explaining the key is never stored in the app. Clear "Skip for now".
- **Per-phone source checklist** on each card (toggle chips with counts): the Pixel shows only *WhatsApp* and a quiet note "Camera photos are in Google Photos"; the Galaxy shows *WhatsApp*, *Phone camera* and *SD card* (with card name/size, and a "card not inserted" state).
- **Pre-sync check strip** on the card: key status ("1Password key ready" / "1Password locked — chats will be Unsorted until unlocked") and backup freshness ("WhatsApp backup is 3 days old — back up in WhatsApp for the newest chats").
- Support **two or more phones simultaneously** — cards stack, each with independent progress.
- Sync is **manual only**: plugging in a phone just turns its status dot green and enables the Sync button. **No toast or pop-up** offering to sync.

### 5.7b Google Photos (Takeout) source
Lives on the Devices page as a card beside the phones, with a cloud/photo icon, named "Google Photos (Pixel)".
- States: *Not set up* (CTA "Set up import") · *Waiting for export* ("Next Google export expected ~Feb 2027") · *New export ready* (CTA **Import**, shows file count and size) · *Importing* (progress; "Reading 4,120 / 18,300") · *Done* ("2,310 new · 15,990 already in library · 214 favorites imported") · *Error*.
- Shows inbox folder path, last import date, and a gentle **renewal reminder** when the 1-year Takeout schedule is about to lapse.
- **Setup wizard (3 steps, illustrated):** ① In Google Takeout pick Google Photos only → every 2 months, deliver to Drive. ② Set up the folder sync (copyable `rclone` command / systemd timer snippet). ③ Pick the inbox folder in this app. Each step has a copy button and a "Done" check.

### 5.8 Trash
Simple grid with "Restore" and "Delete permanently" (permanent delete requires an explicit confirm dialog with item count and size; danger-coloured). Note on retention: "Items are removed after 30 days."

### 5.9 Settings
Sections: **Library** (location, size, rebuild index) · **Appearance** (theme, tile size, grid style square/justified) · **Duplicates** (sensitivity slider Strict ↔ Loose, with live explanation) · **Trips** (home locations list with map pin picker, min distance from home, gap tolerance) · **WhatsApp** (editable 1Password secret reference per phone with Test button and the one-line hint "Needs the 1Password CLI with desktop-app integration enabled"; chat aliases/rules) · **Google Photos** (inbox folder, auto-import toggle) · **Storage & trash** · **About**.

### 5.10 First-run onboarding
1. Welcome → choose library folder. 2. Import existing photos from a folder (optional; progress). 3. Connect a phone (optional). Friendly, 3 steps, skippable.

## 6. Key components to specify (with all states)
- **Tile** (default, hover, selected, favorite, video, loading, failed-to-decode, WhatsApp-source badge)
- **Section header** (sticky, with counts; three granularities)
- **Segmented control** (Year/Month/Day) and **filter popover** (kind, favorites only, source/phone, chat, trip, has location, hide WhatsApp)
- **Scrubber**
- **Selection toolbar** (appears when ≥1 selected: count, Favorite, Add to trip, Assign chat, Trash, Clear)
- **Trip card**, **Chat card**, **Device card**, **Duplicate group strip**, **Compare pane**
- **Job tray** (collapsed pill with spinner + "Importing 3,204 / 10,000" → expands to list of jobs with pause/cancel)
- **Toasts** (with Undo — e.g. after Trash or Merge)
- **Dialogs** (confirm destructive; picker with search for chats/trips)
- **Empty / error / skeleton** variants for every list screen
- **Tooltips and keyboard hint chips**

## 7. Content & tone
- Plain, calm, specific. "Copying 214 of 1,030" not "Syncing…". Don't be cute. Avoid jargon (never "hash", "pHash", "MTP" in UI copy; say "exact copy", "very similar").
- Always say what is preserved when something is merged or removed.
- Numbers use thousands separators; sizes as "2.1 GB"; dates localised.

## 8. Accessibility & platform
- WCAG AA contrast for all text, including dim text on surfaces; focus ring 2 px accent with 2 px offset on every interactive element.
- Full keyboard operation of grid (arrow keys move focus, Space selects, Enter opens, `F` favorites).
- Don't rely on colour alone (favorite = heart shape, warning = icon + text).
- Respect reduced-motion and OS text scaling up to 125%.
- Window controls: use native title bar on Linux for v1 (custom title bar is a later option).

## 9. Deliverables requested from Claude Design
1. **Design tokens** (colour, type, spacing, radius, shadow, motion) as CSS custom properties for dark and light.
2. **Hi-fi mockups, dark + light**, at 1440×900: Timeline (Year, Month, Day), Viewer with info panel, Trips overview, Trip detail, Chats overview, Chat detail with Unsorted card, Duplicates overview, Duplicate review, Devices (idle, syncing two phones, done), Setup wizard, Settings, Trash, Onboarding.
3. A **component sheet** with every state listed in §6.
4. A narrow-window variant (~1100 px) showing sidebar collapsed to icons.
5. Short **rationale** on type pairing and accent choice, plus any deviations from the token proposal above.

Implementation target for handoff: **Svelte 5 components + plain CSS custom properties** (no heavy UI framework), so keep patterns simple enough to build by hand.

## 10. Sample content to use in mockups
- Trips: "Lisbon, Portugal · 4–9 Mar 2024", "Scottish Highlands · 12–19 Aug 2023", "Weekend in Berlin · 2–4 Nov 2023".
- Chats: "Family 🏡" (group), "Climbing crew" (group), "Maya" (individual), "+44 7700 900123" (unnamed number).
- Sources: "Google Photos (Pixel)" with 18,300 items waiting.
- Phones: "Alex's Pixel 8", "Alex's Galaxy" (with a 256 GB SD card).
- Library stats: 48,213 items, 212 GB, 37 duplicate groups.
