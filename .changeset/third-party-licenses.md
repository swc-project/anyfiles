---
anyfiles: patch
archive: patch
audio: patch
font: patch
image: patch
office: patch
pdf: patch
video: patch
---

Ship `THIRD_PARTY_LICENSES.md` in each npm platform package (including the `wasm32-wasi` package) and in each Python wheel and sdist. The file lists the Rust crates that are compiled into the native module, with their licenses and copyright notices, for example the MIT license of mimalloc, the IJG license of jpeg-encoder, and the BSD-3-Clause license of brotli.
