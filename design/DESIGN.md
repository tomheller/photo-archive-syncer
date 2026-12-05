# Photo Archive Syncer — design notes

Hi-fi design for the Tauri desktop app described in `BRIEF.md`. Implementation target: Svelte 5 components + plain CSS custom properties.

Canvas (live, editable): https://claude.ai/artifact/DDmBtKFfbRxJSvXjnJXtif
Source snapshot of every artboard: `canvas-source/` (also zipped in `canvas-source.zip`).

## What is on the canvas

| Group | Artboards |
|---|---|
| Timeline | Year, Month (home), Day with selection toolbar, narrow window (1100×700, sidebar collapsed), Month in light |
| Viewer | Full-screen viewer with info panel (always dark) |
| Trips | Overview with review banner and year dividers, Trip detail with route strip and inferred-item markers, Trips in light |
| Chats | Overview with the Unsorted card, Chat detail |
| Duplicates | Overview with confidence filter and "Merge all 12 exact matches", side-by-side review, review in light |
| Devices | Ready, syncing two phones, done, syncing in light; Google Photos card on the same page |
| Setup | Phone wizard step 3 (1Password key) and Google Photos wizard step 2 (rclone), first-run onboarding (3 panels) |
| Other | Settings, Trash with permanent-delete confirm |
| Systems | Tokens sheet (dark and light side by side), Components A (tile states, headers, controls, filter popover, scrubber, selection toolbar), Components B (cards, device card states, job tray, toasts, dialogs, empty/error/skeleton) |

Every screen has a `theme` tweak (dark/light). The Devices screens also have a `mode` tweak (idle / syncing / done).

## Decisions and rationale

**Type.** Inter for UI at 13 px with tabular numerals; Newsreader (serif) for page titles, date headings and trip names. The contrast is the editorial touch from the brief: dates read like captions on a print, controls stay out of the way. Both are on Google Fonts; swap to Geist/Source Serif by changing `--ui` and `--serif`.

**Accent.** One warm amber. It is the only saturated UI colour apart from the heart, so the photos stay the colour. Amber also reads as "lamp in a darkroom", which fits the archive mood.

**WhatsApp badge.** A chat-bubble glyph with a small `#25D366` dot on a dark scrim, bottom-left, plus a 1 px inner outline on the tile. Stacking order from the bottom-left corner: chat badge, then favorite heart. Duration stays bottom-right. The chat name shows in a tooltip on hover.

**Duplicate review.** Two panes with synced zoom, a "Recommended" chip with a one-line reason, a radio per copy, and a permanent reassurance line about what is preserved.

**Placeholders.** Photos are generated CSS fills so the UI can be judged without real media. They use gradients; the UI itself has none.

## Deviations from the proposed tokens (all for WCAG AA)

| Token | Brief | Used | Why |
|---|---|---|---|
| `--text-dim` dark | `#9B9A96` | `#A3A29E` | clears 4.5:1 on `surface-2`/`surface-3` |
| `--text-faint` dark | `#6A6965` | `#8B8A86` | original was about 3.5:1; this is text, not only disabled hints |
| `--text-dim` light | `#6B6962` | `#5A5850` | 4.5:1 on `surface-3` |
| `--text-faint` light | `#9C998F` | `#6F6C63` | original was about 2.6:1 |
| `--accent` light | `#B7791F` | `#9A6212` | white text on the old amber was about 3.6:1 |
| `--accent-text` | — | new | accent used as text colour (light uses `#8A5710`) |
| `--success` light | `#2F8F57` | `#267A47` | text contrast |
| `--warning` light | `#C26A10` | `#A85A0A` | text contrast |
| `--danger` light | `#C0392B` | `#B3321F` | text contrast |
| `*-soft`, `--danger-contrast`, `--shadow` | — | new | tinted fills for banners/chips, text on solid danger buttons, the single shadow level |

`--warning` dark uses `#F0A04B` as the brief suggested.

## Handoff notes for Svelte 5

- `tokens.css` is the whole theme. Put `data-theme` on the app root; default it from `prefers-color-scheme`.
- Class names in the canvas stylesheet (`pas.css`) map one-to-one to components: `.tile`, `.sec`, `.seg`, `.chip`, `.btn`, `.tcard`, `.ccard`, `.dcard`, `.dstrip`, `.tray`, `.toast`, `.dlg`, `.pop`, `.scrub`.
- Tiles: square by default; `.land` (4:3) is a stand-in for justified rows. The grid is `repeat(var(--cols), 1fr)` with a 2 px gap. Real grid needs virtualisation.
- Device card states are data-driven: `ready | syncing | done | error | detected`. The pre-sync strip shows key status and backup freshness.
- Copy rules from the brief are applied: no jargon, always say what is preserved, counts with separators.
- Icons are 24-px-viewBox 1.5 px stroke paths inline; replace with your icon set of choice, keeping the stroke weight.

## Not covered / open

- Favorites reuses the Timeline layout; there is no separate artboard.
- Hover and focus are shown through forced classes (`.hov`, `.focus`) in Components A; real `:hover`/`:focus-visible` rules exist in the stylesheet.
- The viewer's video controls and justified-rows grid are described in the brief but not drawn.
- The command palette (`Ctrl+K`) is not designed.
- Map snippets and the route strip are placeholders; no real map tiles.
- Sample content (extra trips such as Lake Garda and Amsterdam, extra chats such as Hiking Tirol and Papa) was added to fill grids; replace freely.
