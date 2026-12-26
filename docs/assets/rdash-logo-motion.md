# rdash logo and README hero

[Back to the README](../../README.md)

The logo is a steel-grey stag with orange antlers in a Rust-orange gear, holding a plate that
reads `rdash`. The name is part of the mark: do not set a second `rdash` next to it.

## Assets

| File | Role |
|---|---|
| `rdash-logo.svg` | Master, transparent, text outlined (no font needed) |
| `rdash-icon.svg` | Stag head only, for sizes where the name is unreadable (76 px and below) |
| `rdash-logo-static.png` | 256 × 256 render of the logo |
| [`banner-dark.svg`, `banner-light.svg`](../../.github/assets/README.md) | README hero, with a copy of the logo inside |
| [`banner-dark.png`](../../.github/assets/README.md) | README fallback for clients without SVG |

The app icons in `assets/public` (`favicon*`, `android-icon-*`, `apple-icon*`, `ms-icon-*`) are
rendered from the two masters. The Apple icons get the page colour `#0b1020` as background,
because iOS paints transparency black.

## Hero motion (CSS in the SVG)

The hero SVGs animate with CSS only and are complete without it.

- Tile sheen: 7 s loop, 0.15 s stagger over the four rows, sweep in the first 22 %.
- Status dots (ruptime and the app that is down): opacity 1 → 0.35 → 1 over 4.8 s.
- `@media (prefers-reduced-motion: reduce)` turns all of it off.

## Regenerating

After editing a master, run `scripts/render-icons.sh` (needs Docker) for the app icons and
`rdash-logo-static.png`, and copy the changed logo into both hero SVGs. The
[README visuals](../../.github/assets/README.md) page says how to render the hero PNG.
