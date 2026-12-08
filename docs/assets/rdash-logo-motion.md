# rdash logo motion

The mark is three stacked Heimdall application tiles (rounded tile, white left-to-right
gloss, half circle with the link arrow on the right edge). The bottom tile is Rust orange and
carries a live-stats bar, the way an enhanced app's tile shows numbers.

## Assets

| File | Role |
|---|---|
| `rdash-logo.svg` | Canonical master, static first frame, transparent, no CSS |
| `rdash-logo-animation.mjs` | Render recipe: builds each GIF frame from the master |
| `rdash-logo-static.png` | 256 × 256 static fallback (also the reduced-motion image) |
| `rdash-logo-animated.gif` | 256 × 256, 10 fps, 60 frames, infinite loop |
| `rdash-hero-dark.svg`, `rdash-hero-light.svg` | README hero; the same motion language in CSS |

## Layers

- `rdl-tile-0`, `rdl-tile-1`, `rdl-tile-2`: tiles at y = 36, 100, 164 (196 × 56).
- `rdl-clip-0..2`: tile clip paths; the recipe clips each sheen band to its tile.
- `rdl-stat`: the live-stats bar on the orange tile (width 56 at rest).

## Timeline (6 s loop)

| Time | Layer | Property | Values | Easing |
|---|---|---|---|---|
| 0.00–0.90 s | sheen on tile 0 | translateX | 0 → 300 | cubic ease-out |
| 0.15–1.05 s | sheen on tile 1 | translateX | 0 → 300 | cubic ease-out |
| 0.30–1.20 s | sheen on tile 2 | translateX | 0 → 300 | cubic ease-out |
| 2.40–2.90 s | `rdl-stat` | width | 56 → 34 | cubic ease-in-out |
| 2.90–3.40 s | `rdl-stat` | width | 34 → 56 | cubic ease-in-out |
| 3.40–6.00 s | all | hold | still | — |

The sheen is a white parallelogram (opacity 0.22) that starts left of its tile and ends
right of it, so it is invisible at both ends. Frame 0 and the loop point equal the static
master.

## Hero (CSS in the SVG)

The hero SVGs animate with CSS only and are complete without it: every tile, label and stat
is visible at rest, the sheen bands rest outside their tiles and the mark highlight rests at
opacity 0.

- Tile sheen: 7 s loop, 0.15 s stagger over the six tiles, sweep in the first 22 %.
- Mark glint: each of the three mark tiles brightens to 0.28 opacity and back, 2.2 s,
  2.45 s, 2.7 s into the loop.
- Live stats (Speedtest Tracker and rdash tiles): opacity 1 → 0.3 → 1 over 2.4 s.
- `@media (prefers-reduced-motion: reduce)` turns all of it off.

GitHub's documentation says animated SVG is not supported in README images; browsers do
play CSS animation inside an SVG loaded through `<img>`. Either way the image reads the same,
since nothing depends on the motion.

## Regenerating

The PNG and GIF come from the exporter of the `animated-readme-logo` skill (Apache-2.0,
<https://github.com/stark-ai-de/agent-skills>, directory
`plugins/stark-ai-developer/skills/animated-readme-logo`; this asset was built with its
v0.5.4). It needs only Node 22, `rsvg-convert` and FFmpeg, which the container below installs,
so nothing is installed on the host. Get the skill first:

```sh
git clone --depth 1 https://github.com/stark-ai-de/agent-skills /tmp/agent-skills
# <skill> below = /tmp/agent-skills/plugins/stark-ai-developer/skills
```

The hero PNG fallback (`rdash-hero-dark.png`) is a 2x headless-Chrome render of the static
(reduced-motion) hero SVG: `chrome --headless=new --force-prefers-reduced-motion
--force-device-scale-factor=2 --window-size=1200,380 --screenshot=rdash-hero-dark.png rdash-hero-dark.svg`.

Then:

```sh
docker run --rm -v "$PWD:/src:ro" -v "<skill>/animated-readme-logo:/skill:ro" -v "$PWD/out:/out" \
  node:22-bookworm-slim sh -c '
    apt-get update -qq && apt-get install -y -qq --no-install-recommends librsvg2-bin ffmpeg &&
    mkdir -p /work/docs/assets && cp /src/docs/assets/rdash-logo.svg /src/docs/assets/rdash-logo-animation.mjs /work/docs/assets/ &&
    cd /skill && node scripts/export-readme-logo-animation.mjs --root /work --recipe docs/assets/rdash-logo-animation.mjs &&
    cp /work/docs/assets/rdash-logo-static.png /work/docs/assets/rdash-logo-animated.gif /out/'
```

After editing a hero SVG, bump the `?v=` query on its README links so GitHub's image cache
fetches the new file.
