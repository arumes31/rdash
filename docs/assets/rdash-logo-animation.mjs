// Render recipe for the rdash logo GIF; implements docs/assets/rdash-logo-motion.md.
// Used by the animated-readme-logo exporter (static PNG + animated GIF). Pure: every frame
// depends only on frameIndex.

const TILES = [0, 1, 2].map((i) => ({ i, x: 24, y: 36 + i * 64, h: 56 }));
const SWEEP_START = [0.0, 0.15, 0.3]; // s, one per tile
const SWEEP_LEN = 0.9; // s
const SWEEP_DX = 300; // user units, starts left of the tile, ends past its right edge
const STAT_FULL = 56;
const STAT_DIP = 34;

const easeOut = (p) => 1 - (1 - p) ** 3;
const easeInOut = (p) => (p < 0.5 ? 4 * p ** 3 : 1 - (-2 * p + 2) ** 3 / 2);
const clamp01 = (p) => Math.min(1, Math.max(0, p));

function sheenOffset(t, start) {
  const p = clamp01((t - start) / SWEEP_LEN);
  // Before and after the sweep the band sits outside the tile (offset 0 or SWEEP_DX): invisible.
  return easeOut(p) * SWEEP_DX;
}

function statWidth(t) {
  // 2.4-2.9 s: dip to STAT_DIP, 2.9-3.4 s: back to full (a live value refreshing).
  if (t < 2.4 || t >= 3.4) return STAT_FULL;
  const p = t < 2.9 ? easeInOut((t - 2.4) / 0.5) : 1 - easeInOut((t - 2.9) / 0.5);
  return STAT_FULL - (STAT_FULL - STAT_DIP) * p;
}

export default {
  schemaVersion: 1,
  source: "docs/assets/rdash-logo.svg",
  staticOutput: "docs/assets/rdash-logo-static.png",
  animatedOutput: "docs/assets/rdash-logo-animated.gif",
  width: 256,
  height: 256,
  fps: 10, // 10 cs per frame: GIF delays are whole centiseconds
  frameCount: 60, // 6 s loop; frame 0 equals the static master
  maxFileBytes: 1024 * 1024,
  gifMaxColors: 128,
  preserveTransparency: true,
  renderFrame({ sourceSvg, timeSeconds }) {
    const t = timeSeconds;
    const w = statWidth(t).toFixed(2);
    let svg = sourceSvg.replace(/(<rect id="rdl-stat"[^>]*?width=")[^"]+(")/, `$1${w}$2`);
    const sheens = TILES.map(({ i, x, y, h }) => {
      const dx = sheenOffset(t, SWEEP_START[i]).toFixed(2);
      const x0 = (x - h * 1.2).toFixed(1);
      // The clip sits on a wrapper so it stays put while the band moves.
      return `<g clip-path="url(#rdl-clip-${i})"><path transform="translate(${dx} 0)" d="M${x0} ${y + h}l${h * 0.5} ${-h}h${h * 0.35}l${-h * 0.5} ${h}z" fill="#fff" fill-opacity="0.22"/></g>`;
    }).join("");
    svg = svg.replace("</svg>", `${sheens}</svg>`);
    return svg;
  },
};
