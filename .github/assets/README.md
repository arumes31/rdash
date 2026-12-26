# README visuals

| File | What | Animation |
|---|---|---|
| `banner-dark.svg`, `banner-light.svg` | Hero: logo, pitch and a grid of apps | Sheen over the tiles (7 s), pulse on two status dots (4.8 s) |
| `banner-dark.png` | Still of the dark banner for clients without SVG | None |
| `features-dark.svg`, `features-light.svg` | Six feature cards | One small icon per card (5 to 12 s) |
| `how-it-works-dark.svg`, `how-it-works-light.svg` | Three steps | Dotted connectors (4 s), status dots (6 s) |

The screenshots are in [`docs/assets/screenshots`](../../docs/assets/screenshots), the logo is in
[`docs/assets`](../../docs/assets/rdash-logo-motion.md).

## Rules

- GitHub shows these files through `<img>`: no scripts, no external fonts, images or styles.
- Animate only `opacity`, `transform` and `stroke-dashoffset`, in loops of 4 to 12 seconds.
- `@media (prefers-reduced-motion: reduce)` turns all animation off. The file must be complete
  without it.
- Every SVG has a `<title>` and a `<desc>`. Keep the `alt` text in the README in step with them.
- Text must be readable on a phone, where 1200 units are about 330 pixels: 36 units or more in
  the features and how-it-works files.
- The logo contains the name. Do not set a second "rdash" next to it.
- Keep every file under 1 MB.

## Changing a visual

- **Features and how it works:** edit the SVG by hand. The dark and the light file differ only in
  the line below the `theme` comment, so make the change in one file, copy it over the other and
  put that line back.
- **Banner:** edit both SVGs. The logo in them is a copy of `docs/assets/rdash-logo.svg`, in the
  nested `<svg x="44" y="54">`. Then render the PNG again:

  ```sh
  cd .github/assets
  chrome --headless=new --force-prefers-reduced-motion --force-device-scale-factor=2 \
    --window-size=1200,380 --default-background-color=00000000 \
    --screenshot=banner-dark.png banner-dark.svg
  ```

- **svgo** removes `role`, and it can remove IDs and styles. If you use it, turn off `cleanupIds`,
  `inlineStyles` and `minifyStyles`, and set `keepRoleAttr` for `removeUnknownsAndDefaults`.

Open the result in a browser in light and dark, at 1000 and at 360 pixels, and with reduced motion
turned on (Chrome DevTools, *Rendering*).

## Screenshots

They show synthetic data only: `example.com` hosts, a mocked ruptime and icons from Heimdall's app
list. Never use a real dashboard.

1. Start rdash on an empty directory:
   `docker run --rm -p 8080:80 -e RDASH_ADMIN_PASSWORD=demo-password ghcr.io/arumes31/rdash:latest`
2. Log in and add demo apps with `example.com` URLs and tags. For the status dots, point
   `RDASH_RUPTIME_URL` at a local server that answers `GET /api/uptime` with made-up monitors.
   `src/uptime.rs` has the format.
3. Capture the page and save it as WebP under the existing file name: `launcher.webp`
   (1600 × 1000), `dashboard.webp` (1440 × 900, with `RDASH_LAYOUT=tiles`),
   `item-form-enhanced.webp` and `settings.webp` (1048 wide, cropped to the form).
