// Deterministic test images, the same as `src/palette/test_support.rs`.
// The scripts in this directory compute the expected values of the palette
// tests with the reference packages. Run them with Node.js 18 or later after
// `npm install --ignore-scripts <package>@<version>` in a temporary directory,
// with `NODE_PATH` set to its `node_modules`.

export function xorshift(seed) {
  let x = seed === 0 ? 0x9e3779b9 : seed >>> 0
  return () => {
    x ^= x << 13
    x >>>= 0
    x ^= x >>> 17
    x ^= x << 5
    x >>>= 0
    return x
  }
}

/** Returns `{ width, height, data }` with RGBA bytes. `kind` is 'photo', 'alpha', or 'few-colors'. */
export function testImage(seed, width, height, kind) {
  const next = xorshift(seed)
  const palette = []
  for (let i = 0; i < 12; i++) {
    const v = next()
    palette.push([v & 255, (v >>> 8) & 255, (v >>> 16) & 255])
  }
  const data = new Uint8Array(width * height * 4)
  let o = 0
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const noise = next()
      const block = (Math.floor(x / 8) + Math.floor(y / 8) * 7) % 12
      let rgb
      let a = 255
      if (kind === 'few-colors') {
        rgb = palette[block]
      } else {
        if ((Math.floor(x / 8) + Math.floor(y / 8)) % 5 === 0) {
          rgb = palette[block]
        } else {
          const gx = Math.floor((x * 255) / Math.max(width - 1, 1))
          const gy = Math.floor((y * 255) / Math.max(height - 1, 1))
          const n = (shift) => ((noise >>> shift) & 31) - 16
          const clamp = (v) => Math.min(255, Math.max(0, v))
          rgb = [clamp(gx + n(0)), clamp(gy + n(5)), clamp(Math.floor((gx + gy) / 2) + n(10))]
        }
        if (kind === 'alpha') {
          const band = [0, 64, 128, 200, 255][Math.floor((x * 5) / Math.max(width, 1)) % 5]
          a = ((noise >>> 20) & 7) === 0 ? 255 : band
        }
      }
      data[o++] = rgb[0]
      data[o++] = rgb[1]
      data[o++] = rgb[2]
      data[o++] = a
    }
  }
  return { width, height, data }
}

export function checksum(image) {
  let sum = 0
  for (let i = 0; i < image.data.length; i += 4) {
    sum += image.data[i] + 3 * image.data[i + 1] + 7 * image.data[i + 2] + 11 * image.data[i + 3]
  }
  return sum
}

if (import.meta.url === `file://${process.argv[1]}`) {
  console.log(checksum(testImage(1, 16, 16, 'alpha')))
}
