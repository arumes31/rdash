# rdash logo and README hero

The logo is a steel-grey stag with orange antlers in a Rust-orange gear, holding a plate that
reads `rdash`. The name is part of the mark: do not set a second `rdash` next to it.

## Assets

| File | Role |
|---|---|
| `rdash-logo.svg` | Master, transparent, text outlined (no font needed) |
| `rdash-icon.svg` | Stag head only, for sizes where the name is unreadable (76 px and below) |
| `rdash-logo-static.png` | 256 × 256 render of the logo |
| `rdash-hero-dark.svg`, `rdash-hero-light.svg` | README hero, with a copy of the logo inside |
| `rdash-hero-dark.png` | README fallback for clients without SVG |

The app icons in `assets/public` (`favicon*`, `android-icon-*`, `apple-icon*`, `ms-icon-*`) are
rendered from the two masters. The Apple icons get the page colour `#0b1020` as background,
because iOS paints transparency black.

## Hero motion (CSS in the SVG)

The hero SVGs animate with CSS only and are complete without it.

- Tile sheen: 7 s loop, 0.15 s stagger over the six tiles, sweep in the first 22 %.
- Live stats: opacity 1 → 0.3 → 1 over 2.4 s.
- `@media (prefers-reduced-motion: reduce)` turns all of it off.

## Regenerating

After editing a master, run `scripts/render-icons.sh` (needs Docker) for the app icons and
`rdash-logo-static.png`, and copy the changed logo into both hero SVGs.

The hero PNG is a 2x headless-Chrome render of the static hero SVG: `chrome --headless=new
--force-prefers-reduced-motion --force-device-scale-factor=2 --window-size=1200,380
--default-background-color=00000000 --screenshot=rdash-hero-dark.png rdash-hero-dark.svg`.

After editing a hero SVG, bump the `?v=` query on its README links so GitHub's image cache
fetches the new file.
