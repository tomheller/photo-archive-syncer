# Design addendum: People, Review dates, many-copy duplicates

Canvas: https://claude.ai/artifact/DDmBtKFfbRxJSvXjnJXtif (rows "Addendum: …", below the original section).
Brief: `docs/DESIGN_BRIEF_ADDENDUM.md`. New CSS: `pas-additions.css` (link after `pas.css`). Nothing was rendered or checked in a browser, so look at the layouts before implementing.

## Answers to the open questions
1. **People: sidebar item or facet?** Both, with one source of truth. People stays a sidebar item (a browsable place with its own pages). The same people appear as a **person filter** on the Library toolbar (`People-Filter`), so "Nora + 2024" works anywhere.
2. **Review dates: permanent or inbox?** A transient inbox. The sidebar item shows its count and disappears at zero (`Sidebar dates="0"`). The "all done" page (`Dates-Done`) is reached right after the last item; there's no empty destination to visit later. It comes back by itself when new undated photos arrive.
3. **Consent on first use?** Prominent once, calm afterwards. `People-States` panel 1 is a full card explaining that faces are matched on this computer only, nothing leaves it, photos are never changed, and face data can be deleted in Settings. Scanning starts only after the person presses the button. After that, scanning is just a job in the tray.

## Screens (artboard → purpose)
| Artboard | Notes |
|---|---|
| People-List | Named people grid, "To name" strip with inline naming, search, "Show N seen only once" switch (hides the long tail), "Scan for faces · 37 new". |
| People-States | First-use consent, scanning (progress, Stop, list grows, dashed placeholders), no faces found. |
| Person / Person-Unnamed | Hero with face ring, rename or "Who is this?", counts and span, Review faces (14 to check), Same person as…, Hide, per-year sparkline, month grid. |
| ReviewFaces | Quality rail: clearest → least sure, because mistakes collect at the unsure end. Face-crop grid, peek preview, floating selection bar ("Not this person", "Use as cover"), "Show 240 more faces" (grid is windowed, not paged). |
| People-Merge | Dialog "Same person as…". Suggestions (most similar) first, then everyone. Says what moves, that nothing is deleted, and that undo lasts 30 days. |
| Viewer-People | Viewer `faces` prop: boxes on the photo, "People" section with chips, inline name field. Naming here applies to the whole person. |
| People-Filter | Popover with search, Recent, Everyone; active-filter chip on toolbar; "Nothing matches" empty state. |
| Dates / Dates-Done | Two-column review: row list (filters File time / File name / Video tag with counts), large preview, reason + reliability meter, suggested date, date popover (calendar, ±1 day, "same day as previous photo"), bulk bar. "Looks right" removes an item without changing it. |
| DupMany | 54 copies: filmstrip with keep/drop marks, two large compare panes, sort (Best first / Size / Date added), per-copy Keep / Move to Trash, summary button "Keep 1, move 53 to Trash · 101 MB". The 2-copy `DupReview` is unchanged. |
| ErrorPage | Calm: your photos are safe, "Back to the library", collapsible technical details, Copy details. |
| Settings | New "Face recognition" section: scan automatically after import, pause scanning, delete all face data (danger button, confirm dialog). |
| Components-C | Face crop states, person chip, reliability meter, face-scan tray states, undo toasts, selection bar, filmstrip marks. |
| *-Light | Light twins of People-List, ReviewFaces, Dates, DupMany, ErrorPage. |

## Interaction notes
- **Selection (faces):** click selects, Shift-click ranges, drag-select on empty space. The bar floats at the bottom and does not shift the grid. "Use as cover" is enabled only when exactly one face is selected.
- **Not this person:** moves selected faces to a new unnamed group, no confirmation. Toast: "Moved N faces to a new person · Undo".
- **Merge:** one confirmation that states the count. Result toast: "Merged N photos into Nora · Undo". Undo is also kept for 30 days from the person's page menu.
- **Date editing:** popover opens on "Edit date…" with the suggested date preselected. Enter sets it, Esc cancels. ±1 day buttons for off-by-one timezone slips. Items leave the list on set or "Looks right"; the next row is selected automatically.
- **Many-copy review:** arrow keys move the comparison along the strip, K keeps, D drops. Best copy is preselected; dropped copies go to Trash, not deleted.

## Copy
- Face scan tray: "Looking for faces 1,204 of 3,480" · Stop · done: "2,314 faces found in 3,480 items · See people".
- Dates reasons: "Date comes from the file's modified time. No date was stored inside the photo." Reliability labels: Taken from the photo / From the file name / File time only.
- Voice stays plain and says what is preserved: "Your photos are safe. Nothing was changed or deleted."

## New tokens/components (in `pas-additions.css`)
`.face` (+ `.sq .r6 .none .ring`, vars `--bgc --sk --hr --bd --fs`), `.pcard`, `.pchip`, `.selbar`, `.fcell`, `.peek`, `.qrail`, `.rel`, `.drow`, `.cal`, `.fm`/`.fi`, `.errp`, `.stack`. Face crops in the mockups are CSS stand-ins, replace with real thumbnails.
No new colour tokens. Reliability uses `--accent` (high) and `--warning` (low), always with a text label.

## Sidebar
New items: People (face-frame icon) and Review dates (calendar-check icon, count badge, hidden at 0). Both icons are 1.5 px stroke.

## App icon
`icon/`: `icon.svg` (aperture on dark rounded square, amber), PNG 32/128/256/512 and `icon.ico`. Drop-in for `src-tauri/icons/`.

## Not covered
Hundreds-of-people state is represented by the "seen only once" switch and windowed grids, not a separate artboard. Light twins exist only for the five screens listed.
