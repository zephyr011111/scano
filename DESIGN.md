---
version: alpha
name: Miuix Light
description: "A clean desktop HyperOS-inspired design system modeled on compose-miuix-ui/miuix: cool light-grey canvas (#F7F7F7), borderless pure-white 16px rounded grouped cards (#FFFFFF), signature cool slate-blue SmallTitle group headings (#8C93B0), crisp HyperOS blue primary accent (#3482FF), frameless grey fill controls (#F0F0F0), capsule toggle switches, segmented controls, and flat integrated desktop toolbars with dark translucent floating overlays."
colors:
  primary: "#3482FF"
  primary-hover: "#2573F0"
  primary-pressed: "#1B63D8"
  disabled-primary: "#C2D9FF"
  tertiary-container: "#EAF2FF"
  on-tertiary-container: "#3482FF"
  error: "#E94634"
  error-container: "#FDF2F0"
  success: "#16A34A"
  success-container: "#EAF8EF"
  warn: "#D97706"
  warn-container: "#FEF4E6"
  light:
    surface: "#F7F7F7"
    surface-container: "#FFFFFF"
    secondary-container: "#F0F0F0"
    surface-container-highest: "#E6E6E6"
    control-pressed: "#DCDCDC"
    switch-track-off: "#DCDFE6"
    divider-line: "#EFEFEF"
    outline: "#E0E0E0"
    on-surface: "#141414"
    translation-body: "#1F1F1F"
    on-surface-summary: "#666666"
    on-surface-variant: "#8F8F8F"
    on-background-variant: "#8C93B0"
    disabled-on-surface: "#B2B2B2"
    glyph: "#595959"
  dark:
    surface: "#000000"
    surface-container: "#242424"
    secondary-container: "#434343"
    divider-line: "#393939"
    outline: "#404040"
    on-surface: "#F2F2F2"
    on-surface-summary: "rgba(255,255,255,0.50)"
    on-background-variant: "#787E96"
    primary: "#277AF7"
    tertiary-container: "#2B3B54"
  float-overlay:
    background: "rgba(36,36,36,0.94)"
    border: "rgba(255,255,255,0.12)"
    text: "#F2F2F2"
    active-background: "#3482FF"
    active-text: "#FFFFFF"
typography:
  page-title: { fontFamily: system-ui, fontSize: 22px, fontWeight: 600, lineHeight: 1.25 }
  brand-large: { fontFamily: system-ui, fontSize: 22px, fontWeight: 600, lineHeight: 1.2 }
  brand-compact: { fontFamily: system-ui, fontSize: 15.5px, fontWeight: 600, lineHeight: 1.2 }
  history-item: { fontFamily: system-ui, fontSize: 14.5px, fontWeight: 400, lineHeight: 1.35 }
  row-title: { fontFamily: system-ui, fontSize: 14px, fontWeight: 400, lineHeight: 1.3 }
  small-title: { fontFamily: system-ui, fontSize: 13px, fontWeight: 600, lineHeight: 1.3 }
  body-control: { fontFamily: system-ui, fontSize: 12.5px, fontWeight: 400, lineHeight: 1.25 }
  meta: { fontFamily: system-ui, fontSize: 12px, fontWeight: 400, lineHeight: 1.3 }
  badge: { fontFamily: system-ui, fontSize: 12px, fontWeight: 400, lineHeight: 1.2 }
rounded:
  badge: 6px
  segment-item: 8px
  icon-btn: 8px
  control: 10px
  menu: 12px
  window-custom: 14px
  card: 16px
  capsule: 9999px
  circle: 9999px
spacing:
  grid: 4px
  row-gap: 8px
  card-gap: 18px
  card-pad-x: 16px
  card-pad-y: 4px
  row-pad-y: 11px
  outer-gutter: 12px
  sidebar-width: 184px
  titlebar-height: 42px
---

# Design System: Miuix Light (Desktop)

Desktop design system modeled directly on `compose-miuix-ui/miuix` (`Colors.kt`, `TextStyles.kt`, `Card.kt`, `Button.kt`, `Switch.kt`, `TextField.kt`, and `miuix-window`), adapted for **Scano** — a cross-platform screenshot translation, text translation, and pin tool built in Rust + `iced`.

## 1. Visual Theme & Atmosphere

Miuix Light replaces flat-paper hairlines with clear, effortless **surface hierarchy**: a quiet cool-grey canvas (`#F7F7F7`) supporting crisp, borderless pure-white rounded cards (`#FFFFFF`, `16px` radius). Separation comes from contrast between canvas and card—not stacked box outlines or outer section dividers.

Inside each card, preferences sit in uniform horizontal rows separated only by delicate `#EFEFEF` hairlines. Interactive controls default to soft borderless grey fills (`#F0F0F0`) and reserve saturated **HyperOS Blue** (`#3482FF`) strictly for primary actions, active switches, active navigation items, focus rings, and selected overlay toggles.

For desktop productivity, mobile-style floating action spheres are replaced by compact, integrated titlebar triggers and symmetrical workspace footers so body content is never occluded.

**Key Characteristics:**
- Cool light-grey canvas (`#F7F7F7`) + borderless white `16px` rounded cards (`#FFFFFF`)
- Signature cool slate-blue `SmallTitle` group headings (`#8C93B0`) positioned outside above each card
- Single vibrant accent: HyperOS Blue (`#3482FF`) with soft blue tint (`#EAF2FF`) for active nav and soft actions
- Borderless solid controls (`#F0F0F0`) instead of wireframe outlines; inputs reveal a `#3482FF` border only on focus
- Capsule toggle switches (`44×24px`) and inset segmented controls replace raw checkboxes and loose pills
- Dark translucent floating toolbars (`rgba(36,36,36,0.94)`) for screenshot overlays and pinned windows, with `#3482FF` active state

## 2. Color Palette & Roles

### Primary & Semantic
- **Primary (`#3482FF`)**: primary buttons, active switches, focus rings, active nav/pin tint, active overlay toolbar chips.
- **Primary Hover (`#2573F0`) / Pressed (`#1B63D8`)**: pointer feedback for primary controls.
- **Disabled Primary (`#C2D9FF`)**: muted blue for disabled primary buttons.
- **Tertiary Container / Soft Accent (`#EAF2FF`)**: active sidebar nav, active dropdown row, soft primary buttons (`btn_primary_soft`), info badges, status banner.
- **Error (`#E94634`) / Container (`#FDF2F0`)**: destructive buttons (disable/delete/clear) and inline translation errors.
- **Success (`#16A34A`) / Container (`#EAF8EF`)**: ready/enabled/GPU-accelerated badges.
- **Warn (`#D97706`) / Container (`#FEF4E6`)**: pending download, update available, CPU fallback, or failure status badges.

### Canvas & Surfaces (Light)
- **Surface (`#F7F7F7`)**: window background, settings sidebar background, integrated titlebar.
- **Surface Container (`#FFFFFF`)**: grouped settings cards, dual-pane translator workspace card, OCR editor card, history list card, dropdown menus.
- **Secondary Container (`#F0F0F0`)**: secondary buttons, unfocused text inputs, pick lists, segmented control wells, neutral badges.
- **Surface Container Highest (`#E6E6E6`)**: hovered secondary controls; **Pressed (`#DCDCDC`)**.
- **Switch Track Off (`#DCDFE6`)**: unchecked capsule switch track.
- **Divider Line (`#EFEFEF`)**: `1px` inner row divider inside white cards only.
- **Outline (`#E0E0E0`)**: dropdown menu subtle border / non-card separation.

### Text Hierarchy
- **Ink / Primary (`#141414`)**: headings, row titles, source editor text.
- **Translation Body (`#1F1F1F`)**: high-legibility right-pane translation text.
- **Summary / Secondary (`#666666`)**: row summaries, ghost buttons, subtitles.
- **Group Title (`#8C93B0`)**: `SmallTitle` outside above each grouped card.
- **Muted (`#8F8F8F`)**: metadata, counts, subtle tags.
- **Disabled / Placeholder (`#B2B2B2`)**: placeholders, loading captions.
- **Glyph (`#595959`)**: titlebar & inline vector icons.

### Dark Floating Chrome (Overlay & Pin)
- **Float BG (`rgba(36,36,36,0.94)`)**, **Float Border (`rgba(255,255,255,0.12)`)**, **Float Text (`#F2F2F2`)**, **Float Hover (`rgba(255,255,255,0.10)`)**, **Active (`#3482FF` fill + `#FFFFFF` text)**.

## 3. Typography Rules

### Font Family
- Unified **system default sans-serif** across all windows (`fc-match sans-serif:lang=zh-cn` on Linux, `Microsoft YaHei UI` on Windows). Never bundle custom serif fonts.
- On Windows, `Microsoft YaHei UI` lacks a dedicated Semibold face; avoid `ui_semibold()` on small (`<= 13px`) CJK labels where Regular weight renders cleaner.

### Hierarchy (4 tight tiers + Brand)
| Role | Size | Weight | Color | Usage |
|---|---|---|---|---|
| Page Title / Brand Large | `22px` | Semibold | `#141414` | Settings page title, sidebar brand, About title |
| Brand Compact | `15.5px` | Semibold | `#141414` | Popup / OCR integrated titlebar brand |
| Row Title / History Item | `14–14.5px` | Regular | `#141414` | Preference row label, history primary line |
| SmallTitle / Group Heading | `13px` | Semibold | `#8C93B0` | Outside above grouped white cards |
| Control / Secondary Body | `12.5–13px` | Regular | `#262626` / `#666666` | Buttons, row summaries, metadata |
| Badge / Micro Caption | `12px` | Regular | Semantic | Status pills, tags, char counts |

*(Translator & OCR reading pane font size stays user-configurable via `general.font_size`.)*

## 4. Component Stylings

- **Grouped Card (`group_card`)**: `#FFFFFF`, `16px` radius, `0px` border, `0` shadow, `padding: 4px 16px`. Groups are separated by `18px` vertical whitespace—never horizontal dividers between cards.
- **Preference Row (`pref_row`)**: left column (title + optional summary, `spacing: 3px`) fills available width; right trailing control vertically centered; `padding: 11px 0`. Inner rows separated by `1px` `#EFEFEF` `card_divider()` (never trailing after the last row).
- **Capsule Switch (`miuix_switch`)**: `44×24px`, `9999px` radius, `3px` inset, `18×18px` pure-white circular thumb with soft micro-shadow; checked track `#3482FF`, unchecked `#DCDFE6`.
- **Segmented Control (`segmented_control`)**: `#F0F0F0` well, `10px` radius, `3px` padding; active segment `#FFFFFF` fill + `#141414` text + micro-shadow (`8px` radius); inactive transparent + `#666666`.
- **Buttons**: `10px` radius, borderless. Primary `#3482FF` white text; Soft Primary `#EAF2FF` blue text; Secondary `#F0F0F0` dark text; Danger `#FDF2F0` `#E94634` text; Ghost transparent (`8px` radius).
- **Inputs & Pick Lists**: fixed `1.5px` border width (preventing text jump). Unfocused border matches `#F0F0F0` background (visually frameless); focused switches to `#FFFFFF` fill + `#3482FF` `1.5px` stroke. Settings inputs submit on `Enter` and reveal an `应用` soft-primary button only when dirty.
- **Dropdown Menu**: `#FFFFFF`, `12px` radius, `1px` `#E5E7EB` stroke, `SHADOW_POPUP`, selected row `#EAF2FF` / `#3482FF`.
- **Badges**: `6px` radius, borderless soft fill matching semantic role.

## 5. Layout Principles

- **Strict 4px grid**: `4 / 8 / 12 / 16 / 20 / 24px`.
- **Settings Window**: `184px` sidebar (`#F7F7F7`, no vertical divider) + main pane (`#F7F7F7`) containing `SmallTitle` + white `16px` cards. Inline status pill appears beside the page title only when non-empty.
- **Main Translator Window**: `42px` flat integrated titlebar (`Scano` + soft-blue `截图翻译` + `识字` on left; history, pin, settings, window controls on right) above one unified `#FFFFFF` `16px` rounded dual-pane card inset `12px` inside the `#F7F7F7` frame. Both panes share symmetrical `38px` footer toolbars (left: speak/clear/count; right: live status + speak/copy).
- **OCR Window**: `40px` flat titlebar above one `#FFFFFF` `16px` card containing the scrollable editor, a `1px` `#EFEFEF` divider, and a `44px` action bar (char count left; `双栏翻译` secondary + `复制文本` primary right).

## 6. Depth & Elevation

| Level | Treatment | Use |
|---|---|---|
| 0 | `#F7F7F7` Canvas | Window root, sidebar, integrated titlebars |
| 1 | `#FFFFFF` Flat Card (`0` border, `0` shadow) | Settings group cards, dual-pane workspace, OCR & history cards |
| 2 | `SHADOW_CIRCLE` (`0 1px 3px rgba(0,0,0,0.08)`) | Switch thumb, active segment pill |
| 3 | `SHADOW_POPUP` (`0 8px 24px rgba(15,23,42,0.12)`) | Dropdown menus |
| Frame | `rgba(15,23,42,0.18)` `blur 12px y 3px` + `1px rgba(0,0,0,0.09)` | Custom Wayland / Win10 frameless window chrome |

## 7. Do's and Don'ts

### Do
- Use `#F7F7F7` vs `#FFFFFF` surface contrast to group settings and workspaces
- Place `SmallTitle` (`#8C93B0`) outside above each grouped card
- Use `miuix_switch` for booleans and `segmented_control` for 2–4 exclusive options
- Show `应用` buttons next to settings text inputs only when the value is dirty
- Keep `#3482FF` focused on primary actions, active states, and focus rings

### Don't
- Don't draw horizontal dividers between separate white cards
- Don't nest bordered muted cards inside white group cards for list items
- Don't leave disabled "当前默认" buttons crowding provider rows—show only actionable defaults
- Don't use floating mobile spheres over desktop translation/OCR text
- Don't add wireframe `1px` borders to secondary buttons, badges, or unfocused inputs

## 8. Responsive Behavior

- Window minimum sizes stay preserved (`Popup 620×420`, `Settings 680×460`, `OCR 380×260`).
- Dual-pane translator split adjusts proportionally via drag handle (clamped `25%–75%`, double-click resets `50/50`).
- Custom frameless chrome (`uses_custom_window_chrome()`) preserves the `16px` transparent outer shadow gutter on Linux Wayland and Windows 10 while staying flush on Windows 11 DWM.

## 9. Agent Prompt Guide

### Quick Color Reference
- Canvas `#F7F7F7` · Card `#FFFFFF` · Control `#F0F0F0` · Hover `#E6E6E6` · Divider `#EFEFEF`
- Primary `#3482FF` · Soft `#EAF2FF` · Group Title `#8C93B0`
- Ink `#141414` · Body `#1F1F1F` · Secondary `#666666` · Muted `#8F8F8F` · Disabled `#B2B2B2`
- Error `#E94634`/`#FDF2F0` · Success `#16A34A`/`#EAF8EF` · Warn `#D97706`/`#FEF4E6`

### Example Component Prompts
- "Settings group on `#F7F7F7`: `SmallTitle` '基础设置' in `13px` `#8C93B0` padded `12px` left, followed by a borderless `#FFFFFF` `16px` card containing `pref_row` items separated by `1px` `#EFEFEF` hairlines — capsule `#3482FF` switch, `#F0F0F0` segmented control with white active pill, and frameless `#F0F0F0` input showing soft-blue '应用' only when dirty."
- "Desktop translator window: `42px` `#F7F7F7` titlebar with `Scano`, soft-blue `截图翻译` pill, ghost `识字` pill, right-aligned history/pin/settings icons and window controls; below it a single inset `#FFFFFF` `16px` rounded dual-pane card with language selectors at top, draggable `1px` split divider, and symmetrical `38px` footers."
