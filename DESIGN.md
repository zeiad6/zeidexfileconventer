---
version: alpha
name: Zeidex Workbench
description: A warm, exact desktop workbench in paper-light neutrals and espresso ink, with one ember orange reserved for action and bilingual IBM Plex typography for Arabic and Latin.
colors:
  canvas: "#F6F3EE"
  surface: "#FFFDF9"
  surface-soft: "#EBE6DE"
  ink: "#1E1A16"
  ink-muted: "#675F55"
  hairline: "#D9D1C5"
  primary: "#D9640C"
  on-primary: "#241306"
  error: "#B42318"
  canvas-dark: "#171310"
  card-dark: "#211D19"
  on-dark: "#F5F0E8"
  muted-foreground-dark: "#B8AEA1"
  hairline-dark: "#3B342C"
  primary-dark: "#FF9A52"
  on-primary-dark: "#2B1304"
  error-dark: "#FF8B7E"
typography:
  display-lg:
    fontFamily: IBM Plex Sans Arabic
    fontSize: 26px
    fontWeight: 700
    lineHeight: 1.2
    letterSpacing: -0.01em
  title-md:
    fontFamily: IBM Plex Sans Arabic
    fontSize: 18px
    fontWeight: 600
    lineHeight: 1.25
  body-md:
    fontFamily: IBM Plex Sans Arabic
    fontSize: 14px
    fontWeight: 400
    lineHeight: 1.45
  label-sm:
    fontFamily: IBM Plex Sans Arabic
    fontSize: 12px
    fontWeight: 600
    lineHeight: 1.3
  code:
    fontFamily: IBM Plex Mono
    fontSize: 12px
    fontWeight: 400
    lineHeight: 1.4
rounded:
  sm: 6px
  md: 8px
  lg: 12px
spacing:
  sm: 8px
  md: 16px
  lg: 24px
motion:
  fast:
    duration: 120ms
    timingFunction: ease-out
  base:
    duration: 200ms
    timingFunction: cubic-bezier(0.2, 0.8, 0.2, 1)
  slow:
    duration: 320ms
    timingFunction: cubic-bezier(0.2, 0.8, 0.2, 1)
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    rounded: "{rounded.md}"
    height: 36px
    padding: 0 14px
    shadow: none
  input:
    height: 36px
    padding: 0 10px
    rounded: "{rounded.md}"
    borderWidth: 1px
    borderColor: "{colors.hairline}"
  card:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.lg}"
    padding: 16px
    shadow: 0 1px 2px rgba(30, 26, 22, 0.05)
    borderWidth: 1px
    borderColor: "{colors.hairline}"
  badge:
    rounded: 999px
    padding: 2px 8px
    height: 20px
---

## Overview

A desktop workbench, not a landing page: calm, dense and exact. Warm paper surfaces and
espresso ink carry the interface; one ember orange marks the thing you press, the active target
and the current step, and nothing else. The radial conversion wheel is the signature; on the
studio screen its concentric geometry returns quietly behind the drop target.

## Colors

Light mode is warm paper (`canvas #F6F3EE`, `surface #FFFDF9`, `surface-soft #EBE6DE`) with
espresso ink (`#1E1A16`), muted ink (`#675F55`), and a hairline (`#D9D1C5`). Ember orange
(`primary #D9640C`) is always paired with dark espresso text (`on-primary #241306`) at 4.9:1,
so filled controls stay readable without white-on-orange glare. Error red (`#B42318`) is reserved
for failures; success green lives in the app as a derived state token, never as a decorative fill.

Dark mode follows the OS: warm near-black paper (`#171310`), raised card (`#211D19`), warm off-white
ink (`#F5F0E8`), muted ink (`#B8AEA1`), a lighter ember (`#FF9A52`) with dark text (`#2B1304`),
and error (`#FF8B7E`).

## Typography

IBM Plex Sans Arabic carries both scripts: Arabic UI strings and Latin labels share one voice with
matching x-height and stroke logic, and it stays legible at 11-14 px in dense controls. Titles use
600/700; labels use 600; body uses 400. IBM Plex Mono is reserved for data: hashes, paths, engine
versions, file formats and timing readouts. Everything is self-hosted through Fontsource; no
remote font request leaves the machine.

## Layout

Undecorated desktop window: a 220 px rail on the left (logical start), a compact title bar, and a
single scrollable content stage. Cards sit on hairline borders with modest 8-12 px radii. Controls
are 32-36 px high and information-dense; Arabic flips the whole shell with logical properties.

## Elevation & Depth

Low and physical: hairline borders define surfaces; only modals, the floating wheel and the orb use
a deeper shadow. The window sheet stays slightly translucent for Mica/Acrylic, while cards remain
opaque so small text never fights the desktop behind it.

## Shapes

8 px controls, 10 px inner tiles, 12 px cards, 14 px dialogs. The wheel disc, the orb and the drop
target are the only round shapes; they are the product's instrument vocabulary, not decoration.

## Motion

Quiet and mechanical: 120 ms for hover and press feedback, 200 ms for panels and progress, 320 ms
for modal/dialog entry. No looping decorative motion; values settle with a short ease-out and never
bounce. Every animation respects `prefers-reduced-motion`; the wheel and drop target remain fully
usable with motion disabled.

## Components

Primary buttons are solid ember with espresso text; secondary buttons are surface fills with a
hairline and an ember hover edge. Inputs and selects are 36 px, hairline-bordered, and share the
8 px radius. Cards use a 1 px hairline, 16 px padding and a faint 1 px lift. Badges are compact
pill labels in a light ember wash with dark ember text.

## Do's and Don'ts

- Do reserve ember for pressed, selected, focused or current states; do not paint whole panels orange.
- Do keep Arabic and Latin at the same rhythm; never set a font that lacks Arabic glyphs for UI text.
- Do keep table numerals and paths tabular/mono where they are compared or copied.
- Do not add decorative gradients, neon glows, emoji icons or generic card grids.
- Do not replace the product's concentric dial motif with unrelated illustration.
