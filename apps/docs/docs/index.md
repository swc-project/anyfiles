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
    details: Decodes, encodes, and compares PNG and JPEG. Calculates SSIM. Resizes and crops images, and computes perceptual hashes. Extracts color palettes and reduces the colors of images.
    link: /api/image
  - title: Audio
    details: Reads the duration, sample rate, channels, bitrate, tags, and cover art of MP3, M4A, FLAC, WAV, AIFF, Ogg Vorbis, and Opus files without decoding the audio.
    link: /api/audio
  - title: Video
    details: Reads the duration, codecs, dimensions, rotation, frame rates, color and HDR metadata, audio channels, languages, tags, and chapters of MP4, MOV, WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS files without decoding the media data.
    link: /api/video
  - title: Font
    details: Inspect fonts, extract collection faces, and build WOFF and WOFF2 subsets.
    link: /api/font
  - title: Archive
    details: Lists, reads, creates, and extracts ZIP, tar, and tar.gz files.
    link: /api/archive
  - title: PDF
    details: Merges, splits, selects, removes, reorders, and rotates the pages of PDF files, and reads the page count, page boxes, and rotations. Keeps outlines, links, page labels, and form fields.
    link: /api/pdf
  - title: Office
    details: Coming soon.
    link: /api/office
---
