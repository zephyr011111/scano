---
version: alpha
name: Ivory Tide
description: "A voice-first iOS style: warm ivory paper, left-aligned transitional-serif sentences as the only content, and a soft vertical 'tide' of colour rising from the bottom edge that tells you the conversation state — powder blue while listening, terracotta blush while speaking, sand at rest. One floating white three-button capsule sits on the tide with a single solid ink circle in the middle. No cards, no icons in content, no colour anywhere but the tide."
colors:
  primary: "#1F1E1B"
  tide-listening: "#BFD3EA"
  tide-listening-deep: "#9DB9DC"
  tide-speaking: "#E9A48E"
  tide-speaking-deep: "#DE8C73"
  tide-idle: "#E6D7B8"
  tide-idle-deep: "#D9C59C"
  light:
    paper: "#FAF8F3"
    capsule-shell: "rgba(255,255,255,0.42)"
    capsule-button: "#FFFFFF"
    hairline: "#E9E5DC"
    ink: "#1F1E1B"
    reply: "#6B675F"
    secondary: "#8A867E"
    tertiary: "#B3AEA5"
    glyph: "#76726A"
  dark:
    paper: "#17161A"
    capsule-shell: "rgba(255,255,255,0.08)"
    capsule-button: "#2A2928"
    hairline: "#2C2A27"
    ink: "#F2EEE6"
    reply: "#B4AEA3"
    secondary: "#8F8A81"
    tertiary: "#5F5B55"
    glyph: "#A29D94"
typography:
  prompt: { fontFamily: New York, fontSize: 25px, fontWeight: 600, lineHeight: 1.2, letterSpacing: -0.3px }
  page-title: { fontFamily: New York, fontSize: 32px, fontWeight: 600, lineHeight: 1.12, letterSpacing: -0.5px }
  summary-sentence: { fontFamily: New York, fontSize: 27px, fontWeight: 600, lineHeight: 1.3, letterSpacing: -0.3px }
  transcript-you: { fontFamily: New York, fontSize: 23px, fontWeight: 600, lineHeight: 1.35, letterSpacing: -0.2px }
  transcript-reply: { fontFamily: New York, fontSize: 22px, fontWeight: 400, lineHeight: 1.38, letterSpacing: -0.2px }
  thread-title: { fontFamily: New York, fontSize: 20px, fontWeight: 500, lineHeight: 1.25 }
  list-line: { fontFamily: New York, fontSize: 19px, fontWeight: 500, lineHeight: 1.3 }
  aside: { fontFamily: New York, fontSize: 17px, fontWeight: 400, lineHeight: 1.35 }
  label: { fontFamily: SF Pro, fontSize: 15.5px, fontWeight: 400, lineHeight: 1.2 }
  status-caption: { fontFamily: SF Pro, fontSize: 15px, fontWeight: 400, lineHeight: 1.2 }
  meta: { fontFamily: SF Pro, fontSize: 13.5px, fontWeight: 400, lineHeight: 1.3 }
  chart-label: { fontFamily: SF Pro, fontSize: 12.5px, fontWeight: 400, lineHeight: 1.2 }
rounded:
  none: 0px
  sliver: 9999px
  bar: 10px
  capsule: 9999px
  circle: 9999px
spacing:
  page-margin: 26px
  prompt-gap: 22px
  row-pad: 18px
  caption-to-capsule: 18px
  capsule-bottom: 18px
  capsule-button: 66px
  capsule-gap: 22px
  capsule-inset: 5px
---

# Design System: Ivory Tide (iOS)

All dimensions are iOS points (the front matter writes them as `px`; 1px = 1pt). The reference device is a 402pt-wide iPhone 17 Pro. The example product is **Murmur**, a voice-first thinking companion; the style transfers to any product whose core act is a conversation.

## 1. Visual Theme & Atmosphere

Ivory Tide is a sheet of warm ivory paper (`#FAF8F3`) with sentences on it. The sentences are set in a transitional serif (New York, semibold), left-aligned on a single 26pt margin, large enough (22–27pt) to be read from arm's length while walking. There are no cards, no panels, no icons inside the content, no avatars. The top of every screen is nothing but paper and type.

The bottom third is where the colour lives: the **tide**. A soft vertical gradient rises from the bottom edge — transparent at its crest, fully saturated at the home indicator — with a blurred, deeper elliptical swell sitting under it so the colour feels like light rather than a fill. The tide is not decoration; it is state. **Powder blue** (`#BFD3EA`) means the app is listening, **terracotta blush** (`#E9A48E`) means it is speaking, **sand** (`#E6D7B8`) means at rest / browsing. The tide's height also carries weight: ~45% of the screen on the conversation surfaces, 12–20% on the browsing surfaces, where it is only a warm horizon.

Floating on the tide is the **capsule**: a translucent white shell holding three 66pt circles — two white side buttons with hairline-thin glyphs (plus, close) and one solid ink circle in the middle carrying the single primary action (send arrow, stop square, waveform). One tiny grey grotesk caption sits 18pt above it and narrates the state in plain words: "Ready and listening", "Tap anywhere to interrupt".

The mood is unhurried and intimate: a notebook you speak into at dawn. Every screen breathes; the empty ivory between the last sentence and the crest of the tide is part of the design.

**Key Characteristics:**
- One flat ivory paper (`#FAF8F3`) edge to edge; nothing sits in a container except the capsule
- Content is serif sentences only — semibold for what *you* say, regular and lighter (`#6B675F`) for what the app says
- SF Pro appears only in small UI: captions, meta, filters, chart labels — never larger than 16pt
- The tide is the only colour, and its hue is the conversation state (blue / blush / sand)
- Exactly one solid ink (`#1F1E1B`) circle per screen — the primary action
- Bare line glyphs in a top bar, 19pt, warm grey, no backgrounds
- Hairlines (`#E9E5DC`) close list rows; a 3pt tide-coloured sliver marks each row's outcome
- 26pt page margin everywhere, no exceptions

## 2. Color Palette & Roles

### Primary
- **Ink** (`#1F1E1B`): the record/send/stop circle, the "you" voice in transcripts, titles. It is a warm near-black — never `#000000`.

### Tide (state colour — never used for anything but the tide and its data echoes)

| State | Crest → base | Deep swell | Where |
|-------|--------------|------------|-------|
| Listening | `#BFD3EA` | `#9DB9DC` | Voice home, live conversation awaiting you |
| Speaking | `#E9A48E` | `#DE8C73` | Live conversation while the app talks |
| Idle / sand | `#E6D7B8` | `#D9C59C` | Lists, summaries, settings |

Tide echoes: the 3pt sliver on a list row, a chart bar, a 7pt thread dot. Each echo uses the same crest→deep pairing as a top-to-bottom gradient. Outcome mapping in lists: **plan = blue, draft = blush, reminder = sand.**

### Canvas & Surfaces (Light)
- **Ivory Paper** (`#FAF8F3`): the only background.
- **Capsule Shell** (white @ 42% + 1pt white @ 70% stroke): the floating control bed; reads pale grey-blue over a blue tide, pale peach over blush.
- **Capsule Button** (`#FFFFFF`): side circles and the compact "New conversation" pill.
- **Hairline** (`#E9E5DC`): 1pt row separators and the chart baseline.

### Canvas & Surfaces (Dark)
- **Night Paper** (`#17161A`): soft ink-black with no blue cast.
- **Capsule Shell** (white @ 8%), **Capsule Button** (`#2A2928`), **Hairline** (`#2C2A27`).
- Tide hues stay the same but render at 70% opacity so they glow rather than flood. The primary circle inverts to Ivory `#F2EEE6` with an ink glyph.

### Text
- **Ink** (`#1F1E1B` / dark `#F2EEE6`): titles, prompts, your words, values, the active filter.
- **Reply** (`#6B675F` / dark `#B4AEA3`): the app's own words in transcripts and summary sentences — one quiet step below ink.
- **Secondary** (`#8A867E` / dark `#8F8A81`): status caption, meta lines, inactive filters, asides.
- **Tertiary** (`#B3AEA5` / dark `#5F5B55`): counts, chart labels, unpicked prompts.
- **Glyph** (`#76726A` / dark `#A29D94`): top-bar line icons.

### Semantic
- **Error**: a plain serif sentence in Ink, the tide falls to sand. No red.
- **Success**: the outcome sliver appears on the row. No green, no checkmarks.

## 3. Typography Rules

### Font Family
- **Voice (content)**: `New York` — `Font.system(size:weight:design: .serif)`. Semibold for your words and prompts, Medium for list lines, Regular for the app's replies and asides.
- **UI (chrome)**: `SF Pro` — captions, meta, filters, chart labels only.
- **Numbers**: SF Pro with `.monospacedDigit()` in meta, timers and chart labels. Numbers inside a serif sentence stay serif.

### Hierarchy

| Role | Font | Size | Weight | Colour | Line Height | Tracking |
|------|------|------|--------|--------|-------------|----------|
| Page Title | New York | 32pt | 600 | Ink | 1.12 | −0.5pt |
| Summary Sentence | New York | 27pt | 600 | Reply, key phrases Ink | 1.3 | −0.3pt |
| Prompt | New York | 25pt | 600 | Ink | 1.2 | −0.3pt |
| Transcript — you | New York | 23pt | 600 | Ink | 1.35 | −0.2pt |
| Transcript — app | New York | 22pt | 400 | Reply | 1.38 | −0.2pt |
| Thread Title | New York | 20pt | 500 | Ink | 1.25 | 0 |
| List Line | New York | 19pt | 500 | Ink | 1.3 | 0 |
| Aside | New York | 17pt | 400 | Secondary | 1.35 | 0 |
| Filter / Label | SF Pro | 15.5pt | 400 / 600 active | Secondary / Ink | 1.2 | 0 |
| Status Caption | SF Pro | 15pt | 400 | Secondary | 1.2 | 0 |
| Bar Title | SF Pro | 15pt | 600 + 12.5pt timer | Ink / Secondary | 1.2 | 0 |
| Meta | SF Pro | 13.5pt | 400 | Secondary / Tertiary | 1.3 | 0 |
| Chart Label | SF Pro | 12.5pt | 400 (current 600 Ink) | Tertiary | 1.2 | 0 |

### Principles
- **The serif is the voice, the grotesk is the stagehand.** Anything a human or the app *says* is serif; anything that labels the interface is small SF Pro.
- **Weight separates speakers.** You are semibold ink; the app is regular reply-grey. No bubbles, no names.
- **Emphasis by ink, not by colour.** In a summary sentence, the facts step up from Reply to Ink; nothing is ever coloured text.
- **Sentence case, always.** No caps eyebrows, no letter-spaced labels.
- **Left-aligned, always** — except the status caption and the capsule, which are centred on the tide.

## 4. Component Stylings

### The Capsule (primary control)
- Shell: capsule, 5pt inset, white @ 42% fill, 1pt white @ 70% stroke, shadow `#3A4250` @ 10%, radius 18, y 8
- Three 66pt circles, 22pt apart
- Side circles: `#FFFFFF`, glyph 21pt **light** weight in Ink (`plus`, `xmark`), micro-shadow black @ 5% radius 3
- Centre circle: solid Ink, glyph 16–18pt medium in white — `arrow.up` (send), `stop.fill` (interrupt), `waveform` (start)
- Sits 18pt above the home-indicator safe area, horizontally centred
- Only one capsule per screen; the centre circle is the only ink-filled shape on the screen

### Compact Pill (browsing screens)
- White capsule, 5pt inset, 44pt ink circle with a `waveform` glyph + 16pt medium label "New conversation"
- Same soft shadow (`#3A3020` @ 10%); floats on a low sand tide

### Status Caption
- SF Pro 15pt regular, Secondary, centred, 18pt above the capsule. Plain present-tense words; no ellipsis animations, no emoji.

### Top Bar
- 48pt tall, no background, two 19pt regular line glyphs in 44pt hit areas, outer edge at the page margin
- Optional centre: a 15pt semibold title with a 12.5pt monospaced timer under it, or a 15pt medium date range in Secondary
- Home uses `clock.arrow.circlepath` (history) and `slider.horizontal.3` (settings); pushed screens `chevron.left`; the live conversation `chevron.down`

### Prompt Stack
- 2–4 serif prompts, 25pt semibold, 22pt apart, starting 34pt below the top bar
- Tapping one dims the others to Tertiary and opens the conversation
- An optional one-line aside in 17pt regular Secondary 30pt below the stack

### Conversation Row
- 3pt full-round sliver on the left, tide crest→deep gradient for the outcome, 14pt gap
- Serif list line 19pt medium Ink, up to 2 lines
- Meta 13.5pt Secondary: `Today · 6 min · Plan`, monospaced digits
- 18pt vertical padding, 1pt hairline at the bottom, full-width tap target, no chevron

### Filter Row
- Plain words 22pt apart, 15.5pt; active = semibold Ink with a 1.5pt ink underline; inactive = regular Secondary. No pills, no segmented control.

### Data
- **Sentence first.** A summary screen opens with one 27pt serif sentence that states the result in words, key numbers stepping up to Ink.
- **Tide bars.** Seven rounded (10pt continuous) bars, 12pt gaps, filled with a vertical tide gradient (crest @ 25% → deep @ 90%). The current day uses the blush tide; every other day the listening blue. Value above in 12pt monospaced Tertiary, day letter below; current day both semibold Ink.
- **Threads.** Ranked serif rows (20pt medium) with a 7pt tide-coloured dot leading and a `7×` count trailing in Tertiary.

### Transcript
- Turns stacked 22pt apart on the page margin; your turns 23pt semibold Ink, replies 22pt regular Reply, +5pt line spacing
- The scroll view is masked so text fades out between 62% and 82% of the height — sentences sink into the tide instead of hitting a hard edge
- Tapping anywhere toggles speaking ↔ listening; the tide cross-fades hue over 0.6s

## 5. Layout Principles

### Spacing System
- Page margin 26pt; prompt gap 22pt; row padding 18pt; section gap 26–38pt; caption→capsule 18pt; capsule bottom 18pt.

### Screen Archetypes
- **Voice surface** (home, live conversation): top bar → serif content → open ivory → tide (44–46%) → caption → capsule.
- **Browsing surface** (history, summaries): top bar → serif page title → SF meta line → filter row → hairline rows → low sand tide (12–20%) with compact pill or nothing.

### Whitespace Philosophy
The empty paper between the content and the crest is intentional. Never fill it with suggestions, chips, banners or illustrations. If the screen feels empty, make the type bigger, not the content denser.

### Border Radius Scale
- 0 for everything on paper (there are no boxes); 3pt round slivers; 10pt continuous on chart bars; full capsules and circles for controls.

## 6. Depth & Elevation

| Level | Treatment | Use |
|-------|-----------|-----|
| 0 | Flat paper | All content |
| Tide | Gradient + blurred 20pt elliptical swell | State light behind controls |
| 1 | Shadow @ 5%, radius 3, y 1 | Side circles inside the capsule |
| 2 | Shadow @ 10%, radius 16–18, y 6–8 | The capsule and compact pill |

### Motion
- Screen changes: 0.35s ease-in-out cross-fade.
- Tide hue: 0.6s ease-in-out, never a hard cut. While listening the deep swell may breathe ±4% in height on a 4s loop.
- Buttons: 0.6 opacity on press, no scale bounce.

## 7. Do's and Don'ts

### Do
- Let serif sentences be the whole interface
- Use tide hue to mean state, and keep the mapping identical everywhere
- Keep exactly one ink circle per screen
- Fade content into the tide with a mask
- Write captions as short human sentences

### Don't
- Don't put content in cards, bubbles or grouped lists
- Don't colour text, glyphs or buttons with tide hues
- Don't use purple, neon, or saturated gradients — the tide is pastel and soft
- Don't add avatars, emoji or illustrations
- Don't use SF Pro above 16pt or the serif below 17pt
- Don't let the tide climb past half the screen

## 8. Responsive Behavior

### Device Sizes
- 375–440pt wide: margin stays 26pt; prompt size scales 23–26pt; tide height is a proportion of the screen, so it keeps its feel on every phone.

### Dynamic Type
- Serif roles scale with `.title`/`.title2`; above AX2, prompts wrap freely and the tide drops to 30% to keep content above the capsule.

### Touch Targets
- Capsule circles 66pt; glyphs 44pt hit areas; list rows full width.

### Safe Area Handling
- Paper and tide extend under the status bar and home indicator; the capsule respects the bottom safe area plus 18pt.

## 9. Agent Prompt Guide

### Quick Color Reference
- Paper `#FAF8F3` · Ink `#1F1E1B` · Reply `#6B675F` · Secondary `#8A867E` · Tertiary `#B3AEA5` · Hairline `#E9E5DC`
- Tide listening `#BFD3EA`/`#9DB9DC` · speaking `#E9A48E`/`#DE8C73` · idle `#E6D7B8`/`#D9C59C`

### Example Component Prompts
- "Voice home on ivory `#FAF8F3`: three left-aligned New York semibold 25pt prompts 22pt apart at a 26pt margin; a powder-blue tide filling the bottom 46%; 'Ready and listening' in 15pt grey SF Pro above a translucent white capsule of three 66pt circles — white plus, solid ink send, white close."
- "History list: 32pt serif title, 15pt grey meta, a plain-word filter row with an ink underline, rows with a 3pt tide-coloured sliver, 19pt serif line, 13.5pt meta and a hairline below."
- "Live transcript: your turns 23pt semibold ink, replies 22pt regular `#6B675F`, fading into a terracotta tide; caption 'Tap anywhere to interrupt' above the capsule with a stop square."

### Iteration Guide
1. If it looks like a chat app, remove the bubbles and names — weight alone separates speakers.
2. If it looks loud, lower the tide and desaturate it toward the crest.
3. If it looks empty, enlarge the serif; never add a card.
4. If two things are ink-filled, demote one to a white circle.
