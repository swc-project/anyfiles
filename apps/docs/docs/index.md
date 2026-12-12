---
pageType: home

hero:
  name: anyfiles
  text: The file formats of the web, in Rust
  tagline: High-performance format processing for Node.js and Python
  image:
    src: /logo.svg
    alt: anyfiles logo
  actions:
    - theme: brand
      text: Node.js
      link: /guide/node/getting-started
    - theme: brand
      text: Python
      link: /guide/python/getting-started
    - theme: alt
      text: API reference
      link: /api/
    - theme: alt
      text: GitHub
      link: https://github.com/swc-project/anyfiles

features:
  - title: Image
    details: Reads PNG, JPEG, GIF, WebP, and QOI metadata. Decodes, encodes, compares, resizes, and crops PNG and JPEG images. Computes hashes and extracts palettes.
    link: /api/image
  - title: Audio
    details: Reads audio properties without decoding samples. Reads tags and loads individual pictures. Supports ADTS AAC, AMR, and MIDI timing.
    link: /api/audio
  - title: Video
    details: Identifies nine video formats. Reads movie duration, codecs, and track dimensions from MP4, MOV, and 3GP headers without decoding frames.
    link: /api/video
  - title: Font
    details: Checks Unicode coverage, finds missing characters, and extracts collection faces. Builds SFNT, WOFF, and WOFF2 subsets.
    link: /api/font
  - title: Archive
    details: Looks up members, reads byte ranges, and creates ZIP, tar, and tar.gz archives. Reports which entries extraction wrote or skipped.
    link: /api/archive
  - title: PDF
    details: Reads document properties and page geometry. Merges, splits, rotates, and selects pages by index or by page range text.
    link: /api/pdf
  - title: Office
    details: Identifies eight document formats. Inspects, edits, and writes XLSX workbooks. Scans worksheet rows and records in batches.
    link: /api/office
---
