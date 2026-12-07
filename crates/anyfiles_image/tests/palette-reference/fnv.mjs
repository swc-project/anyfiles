// The 32-bit FNV-1a hash of a sequence of bytes, as `fnv1a` of the Rust
// tests.

export function fnv1a(data) {
  let h = 0x811c9dc5
  for (let i = 0; i < data.length; i++) {
    h ^= data[i] & 255
    h = Math.imul(h, 0x01000193) >>> 0
  }
  return h >>> 0
}
