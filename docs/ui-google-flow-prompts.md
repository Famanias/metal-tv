# Metal TV — Google Flow UI Image Prompts (Nano Banana 3)

> **Usage:** Copy and paste each prompt block directly into **Google Flow (Nano Banana 3)** using the listed aspect ratio with transparent background output enabled. Every prompt is self-contained and shares one locked native Rust (`egui`/`eframe`) Windows 11 visual language on a **fully transparent background** so all 6 renders look like clean, isolated UI assets from the exact same shipping desktop app.

---

## Visual Direction Summary (Shared Cohesion Tokens)

- **Background / Framing:** **True transparent background (alpha transparency)** on every render — the isolated desktop window (Prompts 1–4, 6) or standalone floating toast widget (Prompt 5) sits cleanly with empty transparent margin around it, sharp `1px` hairline outer border, crisp rounded corners, and **no backdrop, no desktop wallpaper, no game scene, no checkerboard grid, no outer drop-shadow halo, and no outer glow**.
- **Aesthetic:** Precision local-first Windows native utility (`egui` / `eframe` feel) — machined dark studio hardware, ultra-fast, flat matte surfaces with crisp `1px` hairline borders, zero web-app bloat, zero social feed, zero cloud/login chrome.
- **Palette:**
  - App Canvas: `#0E0F12` (deep matte carbon)
  - Elevated Panel / Card Surface: `#16181D` (gunmetal slate)
  - Recessed Control / Input / Track Well: `#1E2128` (forged iron)
  - Hairline Structural Borders: `#262A33` (default), `#343A46` (active/hover)
  - Text: `#F1F3F5` (primary), `#939BA8` (secondary), `#5E6673` (muted)
  - Primary Accent: `#F59E0B` (molten amber — primary CTAs, active tabs, trim handles, focus rings)
  - Live Replay Status: `#22C55E` (phosphor emerald dot)
  - Recording / Error Only: `#EF4444` (reserved strictly for active recording tally dot or error states)
- **Typography:** Clean geometric sans-serif (`Inter` / `Segoe UI Variable`) for labels + crisp tabular monospace (`JetBrains Mono`) for durations, file sizes, FPS, paths (`Videos\MetalTV`), and keycaps (`F8`).
- **Geometry:** Tight native radii — `8px` window & modals, `6px` cards/panels/toast, `4px` buttons/inputs/pills/keycaps; `1.5px` stroke minimalist monochrome icons.

---

## 1. Main Clip Library (Home View)

- **Google Flow Aspect Ratio:** `16:9` (Widescreen)

```text
Ultra-crisp UI design asset of a native Windows 11 desktop application window called "Metal TV" (an open-source, local-first Rust egui game clipping app), isolated cleanly on a fully transparent background (true alpha transparency with nothing behind the window). Landscape 16:9 composition with the centered desktop window framed by clean outer 8px rounded corners, a crisp 1px #262A33 hairline outer border, and clean empty transparent space outside the window edges (no outer drop shadow, no outer glow). Razor-sharp UI typography, flat dark-mode native desktop aesthetic with 1px hairline borders (#262A33) and zero web-app clutter.

TOP BAR (36px compact native Windows titlebar, #121419 background, 1px bottom border):
- Left: minimal monochrome geometric metal-aperture icon + crisp uppercase title "METAL TV" (#F1F3F5).
- Center-left: a compact live capture daemon status pill (#1E2128 fill, 1px #262A33 border, 4px radius) with a small crisp emerald dot (#22C55E) and monospace text "Replay Active • Vanguard Zero (2m RAM)" next to a subtle compact dropdown button "Auto-Detect ▾" allowing manual Game/Window/Display selection.
- Right: monochrome settings gear icon button and standard subtle Windows minimize, maximize, and close window controls.

SUB-HEADER TOOLBAR (clean single row, #0E0F12 background):
- Left: recessed dark search bar (#1E2128, 4px radius) with magnifying glass icon and placeholder "Search clips or games...", beside segmented filter pills ("All" active in #F59E0B amber outline/tint, "Clips", "Sessions") and a compact "All Games ▾" dropdown.
- Right: subtle Grid / List view toggle icons (Grid active) and a compact local storage indicator showing a folder icon, monospace path "Videos\MetalTV", a tiny sleek progress bar (#F59E0B fill on #1E2128 track), and text "14.6 GB".

MAIN CONTENT AREA (#0E0F12 canvas, generous clean padding):
- A tidy 3-column by 2-row grid of 6 local gaming clip cards (#16181D surface, 6px radius, 1px #262A33 border, 16px gaps).
- One card (top-left) is subtly hovered/selected with a crisp 1px molten amber border (#F59E0B).
- Each card features a crisp 16:9 stylized fictional game screenshot thumbnail (no copyrighted logos: tactical sci-fi FPS interior, rain-slicked night street racer, isometric fantasy arena spell clash, dusk medieval fortress siege, zero-g orbital hangar, misty bamboo sword duel), a tiny dark pill badge in the bottom-right corner of the thumbnail showing tabular monospace duration ("02:00", "01:18", "00:45", "42:18", "01:54", "00:32"), and a small top-left badge "CLIP" or "SESSION" on the 42:18 full-session card.
- Below each thumbnail: compact 2-line footer with crisp game title in #F1F3F5 ("Vanguard Zero", "Apex Drift 99", "Aegis Protocol", "Ironclad Siege", "Starfall Ops", "Kuroblade") and muted monospace metadata in #939BA8 ("54.1 MB • Today 21:14", "31.8 MB • Today 20:42", "1.84 GB • Yesterday").

STYLE & CONSTRAINTS:
Isolated UI window on a 100% transparent alpha background. Native Rust egui desktop tool precision (similar in restraint to DaVinci Resolve or Linear), crisp geometric sans-serif labels paired with tabular monospace numbers, 1.5px stroke monochrome icons, matte dark graphite surfaces with #F59E0B molten amber used sparingly only for active focus. Strictly NO solid background, NO dark studio backdrop, NO gradient backdrop, NO fake desktop wallpaper, NO checkerboard transparency pattern, NO outer drop-shadow halo or glowing outer border, NO social feed, NO friends sidebar, NO user profile avatars, NO ads, NO "Upgrade to Pro" badges, NO cloud upload icons, NO purple or cyan neon glows, NO blurry glassmorphism, NO third-party branding, NO watermarks, NO illegible gibberish text.
```

---

## 2. Clip Viewer + Quick Trim + Compressor

- **Google Flow Aspect Ratio:** `16:9` (Widescreen)

```text
Ultra-crisp UI design asset of a native Windows 11 desktop application window called "Metal TV" showing the Clip Viewer, Quick Trim timeline, dual audio track controls, and target-size compressor screen, isolated cleanly on a fully transparent background (true alpha transparency with nothing behind the window). Landscape 16:9 composition with the centered desktop window framed by clean outer 8px rounded corners, a crisp 1px #262A33 hairline outer border, and clean empty transparent space outside the window edges (no outer drop shadow, no outer glow). Flat dark-mode native Rust egui aesthetic (#0E0F12 base, #16181D panels, #1E2128 control wells, crisp 1px #262A33 hairline borders).

TOP BAR (compact native titlebar):
- Left: subtle back button "← Library" next to crisp clip title "Vanguard Zero" and monospace metadata "1080p60 • 54.1 MB • 02:00".
- Right: subtle delete trash icon button, settings gear icon, and native Windows window controls.

MAIN VIDEO PREVIEW VIEWPORT (upper 58% of window, centered inside a crisp #090A0C frame with 1px #262A33 border):
- Displays a crisp 16:9 stylized tactical sci-fi FPS gameplay freeze-frame (fictional game "Vanguard Zero", futuristic concrete-and-steel corridor with warm amber overhead lighting, clean crosshair).
- Directly beneath the video frame: a slim playback transport bar (#16181D) with crisp monochrome controls — Play/Pause button, frame-step back/forward icons, loop toggle, and tabular monospace timecode "00:24.4 / 01:18.2 (53.8s trimmed)".

QUICK TRIM TIMELINE PANEL (#16181D surface, 6px radius, 1px #262A33 border):
- Full-width horizontal video scrubber track (#1E2128) containing a subtle muted slate waveform and faint thumbnail strip.
- Dual-handle trim selection: two crisp vertical molten amber handles (#F59E0B, 4px rounded grips with subtle grip lines) marking the start (00:18) and end (01:12) of the kept segment, connected by a 2px #F59E0B top/bottom highlight border, while the excluded areas outside the handles are dimmed dark overlay.
- A crisp 1.5px white vertical playhead needle (#F1F3F5) positioned inside the active trim range.

LOWER UTILITY DOCK (clean two-column split below the timeline, #16181D panels with 1px #262A33 borders):
- Left Panel — "AUDIO TRACKS" (tiny uppercase muted label #939BA8):
  - Row 1: monochrome speaker icon (active), label "Game Audio", crisp horizontal slider with amber fill (#F59E0B) set to "100%", and a thin segmented green-to-amber live dB level meter bar.
  - Row 2: monochrome microphone icon (active), label "Microphone", crisp horizontal slider set to "85%", and a separate thin live dB level meter bar.
- Right Panel — "COMPRESS & EXPORT" (tiny uppercase muted label #939BA8):
  - Row of 4 crisp target-size preset pills in tabular monospace: "10 MB", "25 MB" (selected with solid #F59E0B amber border and warm amber-tinted dark fill), "50 MB", "100 MB".
  - Compact monospace readout beside/below presets: "Est. 23.8 MB • NVENC H.264 • 1080p60".
  - Action buttons on the far right: secondary dark outline button "Save Trim" (#1E2128 fill, 1px #343A46 border) and primary molten amber button "Prep & Share" (#F59E0B fill, dark carbon #0E0F12 bold text, 4px radius).

STYLE & CONSTRAINTS:
Isolated UI window on a 100% transparent alpha background. Native Rust egui desktop software look, sharp pixel-aligned borders, crisp geometric sans-serif + tabular monospace text, 1.5px stroke monochrome icons. Strictly NO solid background, NO dark studio backdrop, NO gradient backdrop, NO fake desktop wallpaper, NO checkerboard transparency pattern, NO outer drop-shadow halo or glowing outer border, NO multi-track NLE clutter, NO sticker/meme overlays, NO caption generators, NO social share counters, NO purple AI-slop gradients, NO third-party logos, NO watermarks, NO illegible gibberish text.
```

---

## 3. Prep & Share Sheet / Panel

- **Google Flow Aspect Ratio:** `16:9` (Widescreen)

```text
Ultra-crisp UI design asset of a native Windows 11 desktop application window called "Metal TV" showing the local-first, zero-backend "Prep & Share" modal dialog cleanly centered inside the subtly dimmed Clip Viewer window, with the entire desktop window isolated cleanly on a fully transparent background (true alpha transparency with nothing behind the window). Landscape 16:9 composition with crisp outer 8px rounded window corners, a clean 1px #262A33 hairline outer window border, and empty transparent space outside the window edges (no outer drop shadow, no outer glow). Flat dark-mode native Rust egui aesthetic (#0E0F12 window base, #16181D modal surface, #1E2128 wells, crisp 1px #343A46 modal border, 8px modal radius).

MODAL HEADER:
- Left: crisp title "Prep & Share" (#F1F3F5) with a small muted subtitle "Vanguard Zero • 0:53 trimmed • Local export only" (#939BA8).
- Right: minimal monochrome close "×" button.

SECTION 1 — PLATFORM PRESET SELECTOR ("TARGET PLATFORM" tiny uppercase muted header):
- A clean 5-column horizontal row of compact selectable platform tiles (#1E2128 fill, 6px radius, 1px #262A33 border), each with a crisp minimal monochrome platform glyph and clear label:
  1. "Discord" (ACTIVE/SELECTED: crisp 1.5px molten amber border #F59E0B, warm subtle amber tint fill, monospace sub-label "25 MB")
  2. "TikTok" (sub-label "1080p")
  3. "X" (sub-label "140s")
  4. "Facebook" (sub-label "1080p")
  5. "YouTube" (sub-label "Original")

SECTION 2 — OUTPUT SUMMARY CARD (#121419 recessed box, 6px radius, 1px #262A33 border, clean key-value grid):
- Row 1: "Target Limit" on left → segmented mini-pills "10 MB" / "25 MB" (active amber) / "50 MB" / "100 MB" on right.
- Row 2: "Estimated Output" on left → crisp tabular monospace "23.4 MB • 1080p60 H.264 (NVENC)" on right.
- Row 3: "Local File" on left → muted monospace path "Videos\MetalTV\exports\vanguard_clip.mp4" on right.

SECTION 3 — ONE-CLICK LOCAL ACTIONS (clean stacked/grouped button footer, 1px top divider #262A33):
- Primary full-width molten amber CTA button (#F59E0B fill, crisp #0E0F12 bold text, 4px radius, clipboard-copy icon): "Compress & Copy Video" with tiny clean sub-caption beneath or right-aligned "Copies encoded MP4 directly to Windows clipboard".
- Below it, a crisp 2-column row of equal-width secondary dark buttons (#1E2128 fill, 1px #343A46 border, #F1F3F5 text, 4px radius):
  - Left button (folder icon): "Reveal in Explorer"
  - Right button (external-link arrow icon): "Open Web Uploader"

STYLE & CONSTRAINTS:
Isolated UI window on a 100% transparent alpha background. Ultra-clean local-first desktop tool UX — zero accounts, zero cloud upload progress bars, zero "Sign in to Discord/TikTok/YouTube" OAuth buttons, zero shareable web links, zero QR codes, zero Pro upsell locks. Strictly NO solid background, NO dark studio backdrop, NO gradient backdrop, NO fake desktop wallpaper, NO checkerboard transparency pattern, NO outer drop-shadow halo or glowing outer border, NO purple gradients or neon glows, NO third-party branding, NO watermarks, NO gibberish text. Every label must be sharp, legible English.
```

---

## 4. Capture Source & Settings View

- **Google Flow Aspect Ratio:** `16:9` (Widescreen)

```text
Ultra-crisp UI design asset of a native Windows 11 desktop application window called "Metal TV" showing its minimal, structured Capture Source & Settings screen, isolated cleanly on a fully transparent background (true alpha transparency with nothing behind the window). Landscape 16:9 composition with the centered desktop window framed by clean outer 8px rounded corners, a crisp 1px #262A33 hairline outer border, and clean empty transparent space outside the window edges (no outer drop shadow, no outer glow). Flat dark-mode native Rust egui aesthetic (#0E0F12 base, #16181D panels, #1E2128 control wells, 1px #262A33 hairline borders).

TOP BAR (compact native titlebar):
- Left: back button "← Library" next to crisp heading "Settings" (#F1F3F5).
- Right: live status pill with small emerald dot (#22C55E) reading "Daemon Idle • Ready" and standard Windows window controls.

TWO-COLUMN NATIVE LAYOUT:
- LEFT SIDEBAR (narrow 180px rail, #121419 background, 1px right border #262A33):
  - Clean vertical navigation list with 1.5px monochrome icons: "Capture & Video" (active: #1E2128 fill, crisp 2px left molten amber bar #F59E0B, #F1F3F5 text), "Audio Tracks", "Hotkeys", "Storage".
  - Bottom of sidebar: subtle muted monospace version string "Metal TV v0.1.0 • MIT".

- RIGHT SETTINGS CANVAS (#0E0F12 background, neatly grouped flat cards in #16181D with 6px radius and 1px #262A33 borders, generous breathing room):
  - Card 1 — "CAPTURE SOURCE":
    - Segmented mode control: "Auto-Detect Game" (selected, molten amber border/tint), "Window", "Display".
    - Manual target picker row: dropdown showing "Vanguard Zero (DX12 Window)" beside a subtle refresh icon button and "Pick Screen..." button.
  - Card 2 — "INSTANT REPLAY & VIDEO":
    - Row 1: "Instant Replay Buffer" label + sleek molten amber toggle switch in ON position.
    - Row 2: "Buffer Length" label + segmented pills ("30s", "1m", "2m" selected in #F59E0B, "5m") alongside a muted monospace badge "RAM-backed • ~420 MB".
    - Row 3: Two clean side-by-side dropdowns — "Resolution & FPS" set to "1080p60" and "Hardware Encoder" set to "Auto (NVENC)" (with subtle hint "NVENC / AMF / QSV / Software").
  - Card 3 — "AUDIO DEVICES (SEPARATE TRACKS)":
    - Row 1: "Game Audio" dropdown showing "System Default — Headphones" with a compact green horizontal level bar.
    - Row 2: "Microphone" dropdown showing "USB Condenser Mic (48 kHz)" with a compact green horizontal level bar.
  - Card 4 — "HOTKEYS & STORAGE":
    - Row 1: "Save Instant Replay" with tactile dark keycap badge "F8", and "Start / Stop Recording" with keycap badge "F9".
    - Row 2: "Save Folder" showing recessed monospace path field "C:\Users\Alex\Videos\MetalTV" beside a compact "Browse" button.

STYLE & CONSTRAINTS:
Isolated UI window on a 100% transparent alpha background. Precision native Rust egui settings screen — crisp grid alignment, clean readable labels, zero cluttered advanced codec tables, zero account/profile tab, zero cloud backup toggles, zero telemetry banners. Strictly NO solid background, NO dark studio backdrop, NO gradient backdrop, NO fake desktop wallpaper, NO checkerboard transparency pattern, NO outer drop-shadow halo or glowing outer border, NO purple/blue AI-slop glows, NO third-party branding, NO watermarks, NO illegible gibberish text.
```

---

## 5. Lightweight In-Game Corner Toast Overlay

- **Google Flow Aspect Ratio:** `16:9` (Widescreen)

```text
Ultra-crisp standalone UI component asset of a lightweight Windows in-game corner toast notification card from the "Metal TV" desktop app, isolated completely on a fully transparent background (true alpha transparency with nothing behind the toast — no game screenshot, no desktop wallpaper, no backdrop). Landscape 16:9 composition with the single compact horizontal toast card centered cleanly with generous empty transparent space around it so every pixel, border, and glyph renders razor-sharp.

FLOATING TOAST CARD (clean compact horizontal pill-card proportion, approx. 5.5:1 width-to-height ratio):
- Surface: solid matte deep carbon card (#0E0F12) with crisp 6px corner radius, a razor-sharp 1px #2E3440 hairline outer border, and a crisp 3px vertical molten amber accent bar (#F59E0B) flush along the left inner edge. Zero outer drop-shadow halo and zero outer glow bleeding into the transparent alpha area.
- Left icon: minimal 1.5px stroke monochrome clip/aperture icon inside a subtle #16181D rounded square with a crisp molten amber checkmark (#F59E0B).
- Center text stack (two crisp lines, sharp anti-aliased rendering):
  - Line 1 (clean bold geometric sans-serif #F1F3F5): "Clip Saved"
  - Line 2 (crisp tabular monospace #939BA8): "2:00 • Vanguard Zero"
- Far right: compact tactile dark keycap badge "F8" (#1E2128 fill, 1px #343A46 border, 4px radius, #939BA8 tabular monospace text).

COMPOSITION & CONSTRAINTS:
Isolated floating UI toast card ONLY on a 100% transparent alpha background. Strictly NO background gameplay screenshot, NO 3D environment, NO solid dark backdrop, NO gradient background, NO fake desktop wallpaper, NO checkerboard transparency grid, NO outer drop-shadow halo or glowing outer border, NO FPS counter overlays, NO Discord overlay bubbles, NO webcam frames, NO social notifications, NO purple neon borders, NO third-party logo, NO watermarks, NO gibberish text.
```

> **Optional variant swap ("Recording Started" state):** To render the active-recording toast variant on a transparent background, keep the exact prompt above and replace only the accent bar color + icon + two lines of toast text with: a crisp `3px` crimson accent bar (`#EF4444`), a small `6px` solid red recording tally dot (`#EF4444`), Line 1 `"Recording Started"`, Line 2 `"1080p60 • Vanguard Zero"`, and keycap `"F9"`.

---

## 6. Empty State (First Launch)

- **Google Flow Aspect Ratio:** `16:9` (Widescreen)

```text
Ultra-crisp UI design asset of a native Windows 11 desktop application window called "Metal TV" in its clean first-launch Empty State before any clips have been recorded, isolated cleanly on a fully transparent background (true alpha transparency with nothing behind the window). Landscape 16:9 composition with the centered desktop window framed by clean outer 8px rounded corners, a crisp 1px #262A33 hairline outer border, and clean empty transparent space outside the window edges (no outer drop shadow, no outer glow). Flat dark-mode native Rust egui aesthetic (#0E0F12 base, #16181D cards, #1E2128 control wells, 1px #262A33 hairline borders).

TOP BAR (36px compact native Windows titlebar, #121419 background, 1px bottom border):
- Left: minimal monochrome geometric metal-aperture icon + crisp uppercase title "METAL TV" (#F1F3F5).
- Center-left: compact status pill (#1E2128 fill, 1px #262A33 border, 4px radius) with a muted amber dot (#F59E0B) and monospace text "Waiting for game • Replay Ready (2m RAM)".
- Right: monochrome settings gear icon button and native Windows minimize, maximize, and close controls.

SUB-HEADER TOOLBAR (#0E0F12 background, visibly calm and muted):
- Left: subtle empty search input ("Search clips or games...") and disabled/quiet segmented tabs ("All", "Clips", "Sessions").
- Right: clean local folder status indicator reading "Videos\MetalTV • 0 B used" in muted tabular monospace (#5E6673).

CENTERED EMPTY STATE CANVAS (spacious #0E0F12 background with a refined centered utility block, max-width 440px, #16181D subtle surface card with 8px radius and 1px #262A33 hairline border, generous internal padding):
- Top center: minimalist 32px monochrome line-art camera-aperture/film-frame icon in #939BA8 inside a subtle 48px #1E2128 rounded square.
- Heading (crisp #F1F3F5 geometric sans-serif): "No clips yet"
- Concise 2-line muted body copy (#939BA8): "Launch any game to start the 2-minute replay buffer automatically, or pick a window or display manually."
- Tactile hotkey hint row (centered pill #121419 with 1px #262A33 border): text "Save last 2 minutes anytime with" beside a crisp physical-looking dark keycap badge "F8" (#1E2128 fill, 1px #343A46 border, #F59E0B amber monospace text).
- Two crisp action buttons side-by-side below:
  - Primary molten amber button (#F59E0B fill, #0E0F12 bold text, 4px radius): "Pick Window / Display"
  - Secondary dark outline button (#1E2128 fill, 1px #343A46 border, #F1F3F5 text, 4px radius): "Capture Settings"

STYLE & CONSTRAINTS:
Isolated UI window on a 100% transparent alpha background. Calm, fast, zero-friction native Rust desktop onboarding. Strictly NO solid background, NO dark studio backdrop, NO gradient backdrop, NO fake desktop wallpaper, NO checkerboard transparency pattern, NO outer drop-shadow halo or glowing outer border, NO sign-up or login prompts, NO onboarding wizard carousels, NO "Discover trending clips" feed, NO cloud sync promos, NO "Upgrade to Pro" badges, NO mascots or 3D cartoons, NO purple/pink AI-slop glows, NO third-party branding, NO watermarks, NO illegible gibberish text.
```
