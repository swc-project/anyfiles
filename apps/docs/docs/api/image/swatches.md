# Image swatches

Generate and select named color swatches from an image or palette.

## `extractSwatches`

Builds a palette and selects the swatches: `extractPalette` and then
`selectSwatchesSync`. With the defaults, it gives the same swatches as
node-vibrant 4 `Vibrant.from(png).getPalette()`.

### Node.js

```ts
function extractSwatches(
  images: ImageInput | readonly ImageInput[],
  options?: SwatchOptions | null,
): Promise<Swatches>
function extractSwatchesSync(
  images: ImageInput | readonly ImageInput[],
  options?: SwatchOptions | null,
): Swatches

interface SwatchOptions extends PaletteOptions {
  /** Default: 'node-vibrant'. */
  generator?: 'node-vibrant' | 'colorthief3' | null
  /** Only with 'node-vibrant'. */
  targets?: SwatchTargets | null
}

type SwatchRole = 'Vibrant' | 'DarkVibrant' | 'LightVibrant' | 'Muted' | 'DarkMuted' | 'LightMuted'
type Swatches = { [R in SwatchRole]: Swatch | null }
```

```js
import { readFile } from 'node:fs/promises'
import { extractSwatches } from '@swc/anyfiles-image'

const swatches = await extractSwatches(await readFile('photo.png'))
if (swatches.Vibrant) console.log(swatches.Vibrant.hex, swatches.Vibrant.titleTextColor)
```

### Python

```python
def extract_swatches(
    images: RawImage | Buffer | Sequence[RawImage | Buffer],
    *,
    generator: Literal["node-vibrant", "colorthief3"] | None = None,
    targets: SwatchTargets | None = None,
    # ...every keyword argument of extract_palette.
) -> Swatches
```

```python
swatches = ai.extract_swatches(Path("photo.png").read_bytes())
if swatches.vibrant is not None:
    print(swatches["Vibrant"].hex, swatches.vibrant.title_text_color)
```

The [palette options](/api/image/palettes#palette-options) default to the preset of the
generator: `'node-vibrant'`, or `'colorthief3'` with 16 colors.

### Swatches

The result has one key for each role, in the order of `swatchRoles`
(Python: `SWATCH_ROLES`): `Vibrant`, `DarkVibrant`, `LightVibrant`, `Muted`,
`DarkMuted`, `LightMuted`. This is the order of node-vibrant 3.2 and 4. A
role is `null` (Python: `None`) when no color fits it and none can be
derived. In Python, `Swatches` is a `Mapping` from the role names, and it
also has the properties `vibrant`, `dark_vibrant`, `light_vibrant`, `muted`,
`dark_muted`, and `light_muted`.

The role names are the keys of node-vibrant and colorthief, so they are not
camelCase. node-vibrant 3.1 iterates in the selection order:
`['Vibrant', 'LightVibrant', 'DarkVibrant', 'Muted', 'LightMuted', 'DarkMuted']`.
colorthief adds the keys in descending score order. Iterate over a list of
roles for another order.

A `Swatch` is a [`PaletteColor`](/api/image/palettes#palettecolor) with these properties:

| Node.js          | Python             | Type      | Description                                                                                                                                                     |
| ---------------- | ------------------ | --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `titleTextColor` | `title_text_color` | `string`  | The color for title text on this color. `'node-vibrant'`: `'#fff'` or `'#000'`. `'colorthief3'`: `'#ffffff'` or `'#000000'`.                                    |
| `bodyTextColor`  | `body_text_color`  | `string`  | The color for body text on this color, in the same form.                                                                                                        |
| `derived`        | `derived`          | `boolean` | True when the generator `'node-vibrant'` derived the swatch from another role because no palette color fit. A derived swatch has population 0 and proportion 0. |
| `proportion`     | `proportion`       | `number`  | `population` divided by the sum of the populations of the palette that the roles were selected from.                                                            |

In Python, a `Swatch` can be pickled and copied, and it keeps the text
colors and `derived`.

### Swatch generators

The generator `'node-vibrant'` follows node-vibrant 4.0.4:

- It uses the targets and the weights of `targets`. `weightedMean` skips a
  term whose value or weight is 0 or NaN, for example
  `population / maxPopulation` when every population is 0. The first
  eligible color in palette order is chosen, and a later color replaces it
  only when its score is strictly greater. So a NaN score never replaces a
  color, and a NaN first color stays. node-vibrant 3.1 and 3.2 do not skip
  terms. They differ only for palette colors with population 0 or targets
  that make a term 0.
- It selects the roles in the order Vibrant, LightVibrant, DarkVibrant,
  Muted, LightMuted, DarkMuted, which is not the key order. A palette color
  can fill one role. "Already selected" is by palette index, so two equal
  colors can fill two roles.
- It derives the empty roles as `_generateEmptySwatches` of node-vibrant.
  Each derivation uses the unrounded channels and HSL of its source swatch,
  so a chain (for example Vibrant from a derived DarkVibrant) is the same as
  in node-vibrant. The returned channels are `trunc(r)`, `trunc(g)`, and
  `trunc(2^24 + b) − 2^24`, as `rgbToHex` of node-vibrant treats them, so
  `hex` is the `hex` of node-vibrant. The fractional `rgb` of node-vibrant
  rounded with `Math.round` can be 1 more. `hsl` and the text colors use the
  unrounded values.
- The quirks of node-vibrant stay. When Vibrant, DarkVibrant, and
  LightVibrant are all empty, a LightMuted source makes DarkVibrant with
  `targetDarkLuma`, and replaces the DarkVibrant that was derived from
  DarkMuted. Derived Muted, DarkMuted, and LightMuted get the lightness
  `targetMutesSaturation`, so they are the same color when they come from
  one hue.
- The text colors use YIQ `(299r + 587g + 114b) / 1000`: the title color is
  `'#fff'` below 200, the body color is `'#fff'` below 150, and otherwise
  they are `'#000'`.

node-vibrant 3.1 also applied every filter, custom filters too, to the
palette colors with alpha 255 before the selection. For its result, filter
the result of `extractPalette(png, { preset: 'node-vibrant' })` in the same
way and call `selectSwatchesSync`.

The generator `'colorthief3'` is `classifySwatches` of colorthief 3.5 on a
16-color OKLCH palette. The weights are L 6, C 3, and population 1. Each
palette entry is used once, by position. Ties follow the role order of
colorthief (Vibrant, Muted, DarkVibrant, DarkMuted, LightVibrant,
LightMuted) and then a stable sort by score. The text colors are
`'#ffffff'` when the WCAG relative luminance (0.2126, 0.7152, and 0.0722 on
linear sRGB) is 0.179 or less, otherwise `'#000000'`, for title and body.

### Targets

`targets` sets the targets and the weights of the generator
`'node-vibrant'`. In Python, it is a `SwatchTargets` with snake_case
keyword arguments, for example `SwatchTargets(target_dark_luma=0.2)`. The
defaults are those of node-vibrant 4. `targetMutesSaturation` is also the
lightness of derived muted swatches, as in node-vibrant.

| Node.js                   | Python                      | Default |
| ------------------------- | --------------------------- | ------- |
| `targetDarkLuma`          | `target_dark_luma`          | `0.26`  |
| `maxDarkLuma`             | `max_dark_luma`             | `0.45`  |
| `minLightLuma`            | `min_light_luma`            | `0.55`  |
| `targetLightLuma`         | `target_light_luma`         | `0.74`  |
| `minNormalLuma`           | `min_normal_luma`           | `0.3`   |
| `targetNormalLuma`        | `target_normal_luma`        | `0.5`   |
| `maxNormalLuma`           | `max_normal_luma`           | `0.7`   |
| `targetMutesSaturation`   | `target_mutes_saturation`   | `0.3`   |
| `maxMutesSaturation`      | `max_mutes_saturation`      | `0.4`   |
| `targetVibrantSaturation` | `target_vibrant_saturation` | `1.0`   |
| `minVibrantSaturation`    | `min_vibrant_saturation`    | `0.35`  |
| `weightSaturation`        | `weight_saturation`         | `3`     |
| `weightLuma`              | `weight_luma`               | `6.5`   |
| `weightPopulation`        | `weight_population`         | `0.5`   |

### Custom pixel filters

Custom callbacks are out of scope. For the result of node-vibrant with a
custom pixel filter, resize as node-vibrant does, make the pixels that the
filter rejects transparent, and extract the swatches without another
resize:

```js
import { decode, extractSwatches, resize } from '@swc/anyfiles-image'

const img = await decode(png, { orientation: 'ignore' })
const quality = 5, maxDimension = 0 // The options of node-vibrant.
const long = Math.max(img.width, img.height)
const ratio = maxDimension > 0 ? (long > maxDimension ? maxDimension / long : 1) : 1 / quality
const small = ratio < 1 // node-vibrant resizes only when ratio < 1.
  ? await resize(img, { width: Math.round(img.width * ratio) || 1, height: Math.round(img.height * ratio) || 1, filter: 'jimp' })
  : img
for (let i = 0; i < small.data.length; i += 4) if (!keep(small.data, i)) small.data[i + 3] = 0
const swatches = await extractSwatches(small, { downscale: 1 })
```

## `selectSwatchesSync`

Selects the swatches from a palette that you have, with the rules of
[Swatch generators](#swatch-generators). In Python, the function is
`select_swatches`.

```ts
function selectSwatchesSync(
  palette: readonly SwatchSource[],
  options?: { generator?: 'node-vibrant' | 'colorthief3' | null; targets?: SwatchTargets | null } | null,
): Swatches

interface SwatchSource {
  r: number
  g: number
  b: number
  population: number
}
```

```python
def select_swatches(
    palette: Sequence[PaletteColor],
    *,
    generator: Literal["node-vibrant", "colorthief3"] | None = None,
    targets: SwatchTargets | None = None,
) -> Swatches
```

- A `PaletteColor` is a valid source. The channels of a source are finite
  numbers from 0 to 255 and can have fractions, as the colors of a custom
  node-vibrant quantizer. A selected source with fractional channels gives
  the channels of the `hex` of node-vibrant, and `hsl` and the text colors
  from the source values.
- `population` is any finite number of 0 or more, and the result returns it
  as given.
- An empty palette gives `null` (Python: `None`) for every role, as in
  node-vibrant.

```js
const colors = await extractPalette(png, { preset: 'node-vibrant' })
const darker = selectSwatchesSync(colors, { targets: { targetDarkLuma: 0.2 } })
```
