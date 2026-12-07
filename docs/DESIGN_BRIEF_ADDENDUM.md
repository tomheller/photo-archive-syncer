# Design Brief Addendum — screens built without a design

*Hand this to Claude Design together with `docs/DESIGN_BRIEF.md` (the original brief, still valid) and `design/DESIGN.md` + `design/tokens.css`. This document is self-contained about what is new.*

---

## 0. Why this exists
Since the original design handoff, several screens and components were added by engineering only. They work and use the existing tokens, but nobody has designed them: layouts are first drafts, empty/loading/error states are thin, and a few interactions are improvised. Please design them properly, in the same visual language ("gallery wall in a dim room": quiet, warm-neutral, one amber accent, the photos are the colour; dark default, full light theme).

You can see every screen live: `npm install && npm run dev`, open http://localhost:1420. In a plain browser the app runs on **mock data** (no backend needed), so all screens below are reachable and clickable. Source for each screen is named under it. Please keep to the existing token set (`src/lib/tokens.css`) and component classes (`src/lib/pas.css`: `.btn`, `.chip`, `.card`, `.tile`, `.seg`, `.dlg`, `.pop`, `.banner`, `.tray`…), and extend them only where needed.

Constraints that apply to everything: desktop app (window 1100×700 up to 4K), Svelte 5 + plain CSS, no new UI libraries, keyboard reachable, `prefers-reduced-motion` respected, light and dark both designed. Everything runs locally; nothing is uploaded, and the copy should make that feel natural, not defensive.

## 1. People (local face recognition) — the biggest gap
**What it is.** The app finds faces in the user's photos on their own machine, groups them into "people", and the user names, merges and corrects the groups. Then they can browse "all photos of Nora", filter the Library by a person, and see who is in a photo. Think of it as a quiet, archival feature, not social tagging. Faces are biometric data: the tone should be careful and in the user's control (a clear "this stays on your computer", a way to hide a person, later a way to delete all face data).

**Important behaviour to design around**
- Groups are automatic and imperfect. Adults group very well; small children and babies often get mixed (siblings, ages). Correcting mistakes is a core flow, not an edge case.
- Most libraries will have hundreds of groups: a handful of real, large ones (family) and a long tail of one- or two-photo strangers. The list hides "seen once" groups behind a toggle.
- A person has no real photo, only face crops. A "cover" is a face crop (circle or rounded square) chosen automatically (clearest face) or by the user.
- Scanning ~17k photos takes ~10 minutes and runs as a background job (progress + Stop); the list fills in while it runs.

### 1.1 People list — `src/routes/people/+page.svelte`
Grid of person cards: face crop, name (or "Unnamed"), photo count. Header: count, "Show N seen only once" toggle, "Scan for faces · N" button that becomes live progress + Stop. A short explanatory paragraph on top. Please design:
- the card (cover crop shape, name/unnamed treatment, hover, count, a hint that unnamed groups want a name — without nagging);
- the order and grouping on the page (named people first, then unnamed; should unnamed ones be a separate "To name" section or a suggestion strip?);
- the **first-run / empty state** (before any scan) and the **scanning state** (list growing while the job runs), and "no faces found";
- a fast way to name someone directly from the grid (today you must open the person first);
- how many-hundred cards stay scannable (sizes, density, optional search).

### 1.2 Person page, photos — `src/routes/people/[id]/+page.svelte` (reuses the Library grid in `TimelineView.svelte`, mode `person`)
The normal photo grid filtered to one person, with a header: back, "People / Name", item count, **Name… / Rename** (inline), **Review faces**. Please design a proper person header (perhaps like the Trip page's hero: cover crop, name, counts, date span "2019–2026", a few actions) and the unnamed variant.

### 1.3 Review faces — `src/routes/people/[id]/faces/+page.svelte`
A grid of face crops for one person, clearest first. The user clicks crops to select them, then: **Not this person** (moves them to a new person), **Use as cover** (when exactly one is selected), and the header has **Photos**, **Same person as…** (merge dialog), **Hide**. Please design:
- the selection model and its feedback (checked badge, dimming, a selection bar), keyboard (arrows, space, shift-range select);
- how a crop is shown (square crop with margin today; maybe show the bigger photo on hover/peek so the user can judge a face before moving it);
- explaining "clearest faces first, mistakes collect at the end" visually rather than in a paragraph;
- "Show more faces" for big groups (240 at a time today);
- undo for "Not this person" (currently a toast with "Open").

### 1.4 "Same person as…" dialog (merge)
Searchable list of other people (crop, name, count); picking one merges immediately. Please add a confirmation/undo pattern that fits "never scary", and suggestions at the top (the most similar groups) if you think that helps. Currently an improvised variant of the Trip picker (`TripPicker.svelte`).

### 1.5 Person filter in the Library
In the Filter popover (`FilterPopover.svelte`), a "Person" row of chips with a tiny face and the name, for named people only. Scales badly beyond ~10 people. Please design a better control (searchable, recent, avatars) and what the active-filter state looks like on the toolbar and in the empty state ("Nothing matches these filters").

### 1.6 People in the photo viewer — `Viewer.svelte`, "People" section of the Details panel
Today: pill chips with a 24 px face and a name, linking to that person. Please design this section (and consider showing face boxes over the photo on hover/toggle, and naming an unnamed face right there).

### 1.7 Sidebar & job tray
Sidebar has a new **People** item (icon is a placeholder head-and-shoulders; please design a proper one in the existing 1.5 px stroke style). The job tray (`JobTray.svelte`) shows "Looking for faces N of M", Stop, and a finished state with "N faces found in M items · See people". Please design these copy/states consistently with the duplicate-scan states.

## 2. Review dates — `src/routes/dates/+page.svelte`
**What it is.** Some photos have no capture time in the file, so the app guessed a date (from the file's save time, its file name, or a video tag). This page lists them so the user can check each one: fix the date, or confirm "Looks right"; either way the item leaves the list and is never guessed again. Items come from Google Takeout, WhatsApp, old exports. A real library has ~250 of these, mostly WhatsApp images dated from their file name.

Today: rows with a checkbox, thumbnail, file name, "Now 26 Dec 2020, 12:00", the folder it came from ("Photos from 2020"), a "Guessed from file time" chip, a native `datetime-local` input, **Set date** and **Looks right**. Filter chips by guess type (File time / File name / Video tag) with counts; select-all and a bulk bar in the header (date picker + Set date + Looks right).

Please design: a proper row (the thumbnail is small; people need to see the photo to judge its date — maybe click to enlarge, or a larger two-column review layout); a calmer way to **edit a date** than a raw native input (a date popover, quick adjustments like ±1 day, "same day as the previous photo"); how the **reason for the guess** and its reliability are communicated (File time is least reliable, File name is only exact to the day); the bulk flow; and a good **"all done"** state. Also a sidebar badge (count) which exists already — check it against the design.

## 3. Duplicate group review with many copies — `src/routes/duplicates/[id]/+page.svelte`
The side-by-side compare view assumed 2–4 copies. Real libraries have groups with 50+ copies (burst shots, repeated exports): one equal-width column per copy turned into 54 unusable slivers. As a stopgap each copy now has a minimum width (~340 px) and the row scrolls sideways. Please design the proper many-copy layout: e.g. a filmstrip of all copies plus one or two large compare panes, quick "keep this / drop this" per copy, sort by recommendation/size/resolution, and a summary ("Keep 1, move 53 to Trash · 101 MB"). The 2-copy case should stay the current excellent side-by-side.

## 4. Smaller things
- **Error page** — `src/routes/+error.svelte`: shows the error title, message and a collapsible stack (selectable) with "Back to the library". Please give it a real design, keeping the technical detail one click away.
- **Library refresh behaviour** (no visual change, FYI): when an import or edit finishes, old tiles now stay until fresh data arrives instead of flashing to skeleton placeholders. Placeholder tiles are a flat tone with no shimmer. If you want a skeleton treatment, keep it very quiet; large grids flickering was a real complaint.
- **App icon** — `src-tauri/icons/`: an iris/aperture mark, first draft, generated by a script. Feel free to replace it (needs 32, 128, 256/512 px PNG + .ico).
- **Settings** — the page was only touched for a scrollbar fix, but check it against the new features: where do "Face recognition" options belong (pause scanning, delete all face data, "scan automatically after import")?

## 5. Deliverables
1. Annotated screens (dark + light) for sections 1–3, including empty, loading/scanning, error and "very large" (hundreds of people / 50+ copies / 250 dates) states.
2. Any new tokens/components, named so they can be added to `tokens.css` / `pas.css` (e.g. avatar/face-crop, selection bar, person chip).
3. Short interaction notes for selection, merge/undo and date editing.
4. Updated copy for anything user-facing; keep the existing voice (plain, calm, specific about what is preserved).

## 6. Open questions for design
- Should people live as a sidebar item (today) or as a facet inside Library/Search?
- Is "Review dates" a permanent destination or a transient inbox that disappears when empty?
- How prominent should face-scan consent/explanation be on first use?
