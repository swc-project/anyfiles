import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig } from '@rspress/core'
import {
  OG_IMAGE_HEIGHT,
  OG_IMAGE_WIDTH,
  ogImagePath,
  pluginOgImage,
} from './plugins/og-image'

const repository = 'https://github.com/swc-project/anyfiles'
const siteOrigin = 'https://anyfiles.swc.rs'
const ogImageOrigin =
  process.env.CF_PAGES_BRANCH !== 'main' && process.env.CF_PAGES_URL
    ? new URL(process.env.CF_PAGES_URL).origin
    : siteOrigin
const title = 'anyfiles'
const description =
  'High-performance processing for the file formats of the web, written in Rust and published for Node.js and Python.'
const docsDir = path.dirname(fileURLToPath(import.meta.url))

export default defineConfig({
  root: 'docs',
  outDir: 'dist',
  siteOrigin,
  title,
  description,
  icon: '/logo.svg',
  logo: '/logo.svg',
  logoText: 'anyfiles',
  head: [
    (route) => [
      'meta',
      {
        property: 'og:image',
        content: `${ogImageOrigin}/${ogImagePath(route.routePath)}`,
      },
    ],
    ['meta', { property: 'og:image:width', content: String(OG_IMAGE_WIDTH) }],
    [
      'meta',
      { property: 'og:image:height', content: String(OG_IMAGE_HEIGHT) },
    ],
    ['meta', { name: 'twitter:card', content: 'summary_large_image' }],
  ],
  plugins: [
    pluginOgImage({
      outDir: path.join(docsDir, 'dist'),
      logo: path.join(docsDir, 'docs/public/logo.svg'),
      siteTitle: title,
      siteHost: new URL(siteOrigin).host,
      siteDescription: description,
    }),
  ],
  themeConfig: {
    nav: [
      { text: 'Guide', link: '/guide/introduction', activeMatch: '^/guide/' },
      { text: 'API', link: '/api/', activeMatch: '^/api/' },
    ],
    sidebar: {
      '/guide/': [
        {
          text: 'Guide',
          items: [{ text: 'Introduction', link: '/guide/introduction' }],
        },
        {
          text: 'Node.js',
          items: [
            { text: 'Getting started', link: '/guide/node/getting-started' },
            { text: 'WebAssembly build', link: '/guide/node/webassembly' },
            {
              text: 'Migrate from pngjs and pixelmatch',
              link: '/guide/node/migrate-from-pngjs-and-pixelmatch',
            },
            {
              text: 'Migrate from jpeg-js',
              link: '/guide/node/migrate-from-jpeg-js',
            },
            {
              text: 'Migrate from ssim.js',
              link: '/guide/node/migrate-from-ssim-js',
            },
            {
              text: 'Migrate from image-q',
              link: '/guide/node/migrate-from-image-q',
            },
            {
              text: 'Migrate from colorthief',
              link: '/guide/node/migrate-from-colorthief',
            },
            {
              text: 'Migrate from node-vibrant',
              link: '/guide/node/migrate-from-node-vibrant',
            },
            {
              text: 'Migrate from gifenc',
              link: '/guide/node/migrate-from-gifenc',
            },
            {
              text: 'Migrate from music-metadata',
              link: '/guide/node/migrate-from-music-metadata',
            },
            {
              text: 'Migrate from fluent-ffmpeg',
              link: '/guide/node/migrate-from-fluent-ffmpeg',
            },
            {
              text: 'Migrate from @remotion/media-parser',
              link: '/guide/node/migrate-from-remotion-media-parser',
            },
            {
              text: 'Migrate from mp4box',
              link: '/guide/node/migrate-from-mp4box',
            },
            {
              text: 'Migrate from mediainfo.js',
              link: '/guide/node/migrate-from-mediainfo-js',
            },
            {
              text: 'Migrate from pdf-lib',
              link: '/guide/node/migrate-from-pdf-lib',
            },
            {
              text: 'Migrate from pdf-merger-js',
              link: '/guide/node/migrate-from-pdf-merger-js',
            },
            {
              text: 'Migrate from subset-font',
              link: '/guide/node/migrate-from-subset-font',
            },
            {
              text: 'Migrate from adm-zip',
              link: '/guide/node/migrate-from-adm-zip',
            },
            {
              text: 'Migrate from archiver',
              link: '/guide/node/migrate-from-archiver',
            },
            {
              text: 'Migrate from node-tar',
              link: '/guide/node/migrate-from-tar',
            },
          ],
        },
        {
          text: 'Python',
          items: [
            { text: 'Getting started', link: '/guide/python/getting-started' },
            {
              text: 'Migrate from pixelmatch-py',
              link: '/guide/python/migrate-from-pixelmatch-py',
            },
            {
              text: 'Migrate SSIM from scikit-image',
              link: '/guide/python/migrate-from-scikit-image',
            },
            {
              text: 'Migrate from imagehash',
              link: '/guide/python/migrate-from-imagehash',
            },
            {
              text: 'Migrate from Pillow quantize',
              link: '/guide/python/migrate-from-pillow-quantize',
            },
            {
              text: 'Migrate from colorthief',
              link: '/guide/python/migrate-from-colorthief',
            },
            {
              text: 'Migrate from colorgram.py and extcolors',
              link: '/guide/python/migrate-from-colorgram-and-extcolors',
            },
            {
              text: 'Migrate from imagequant',
              link: '/guide/python/migrate-from-imagequant',
            },
            {
              text: 'Migrate from tinytag',
              link: '/guide/python/migrate-from-tinytag',
            },
            {
              text: 'Migrate from mutagen',
              link: '/guide/python/migrate-from-mutagen',
            },
            {
              text: 'Migrate from ffmpeg-python',
              link: '/guide/python/migrate-from-ffmpeg-python',
            },
            {
              text: 'Migrate from PyAV',
              link: '/guide/python/migrate-from-pyav',
            },
            {
              text: 'Migrate from pymediainfo',
              link: '/guide/python/migrate-from-pymediainfo',
            },
            {
              text: 'Migrate from pypdf',
              link: '/guide/python/migrate-from-pypdf',
            },
            {
              text: 'Migrate from PyMuPDF',
              link: '/guide/python/migrate-from-pymupdf',
            },
            {
              text: 'Migrate from fontTools',
              link: '/guide/python/migrate-from-fonttools',
            },
            {
              text: 'Migrate from zipfile and tarfile',
              link: '/guide/python/migrate-from-zipfile-and-tarfile',
            },
          ],
        },
        {
          text: 'Contributing',
          items: [{ text: 'Development', link: '/guide/development' }],
        },
      ],
      '/api/': [
        { text: 'Overview', link: '/api/' },
        { text: 'Any format', link: '/api/anyfiles' },
        {
          text: 'Image',
          collapsed: true,
          items: [
            { text: 'Overview and detection', link: '/api/image' },
            { text: 'Raw images and NumPy arrays', link: '/api/image/pixels' },
            { text: 'Metadata and codecs', link: '/api/image/codecs' },
            { text: 'Comparison', link: '/api/image/comparison' },
            { text: 'Transforms', link: '/api/image/transforms' },
            { text: 'Hashing', link: '/api/image/hashing' },
            { text: 'Palettes', link: '/api/image/palettes' },
            { text: 'Swatches', link: '/api/image/swatches' },
            { text: 'Quantization', link: '/api/image/quantization' },
          ],
        },
        {
          text: 'Audio',
          collapsed: true,
          items: [
            { text: 'Overview and detection', link: '/api/audio' },
            { text: 'Metadata', link: '/api/audio/metadata' },
          ],
        },
        {
          text: 'Video',
          collapsed: true,
          items: [
            { text: 'Overview and detection', link: '/api/video' },
            { text: 'Read metadata', link: '/api/video/reading' },
            { text: 'Metadata and streams', link: '/api/video/metadata' },
            { text: 'Reader behavior', link: '/api/video/behavior' },
          ],
        },
        {
          text: 'Font',
          collapsed: true,
          items: [
            { text: 'Overview and detection', link: '/api/font' },
            { text: 'Inspection and conversion', link: '/api/font/processing' },
          ],
        },
        {
          text: 'Archive',
          collapsed: true,
          items: [
            { text: 'Overview and detection', link: '/api/archive' },
            { text: 'Read and extract', link: '/api/archive/reading' },
            { text: 'Create archives', link: '/api/archive/writing' },
          ],
        },
        {
          text: 'PDF',
          collapsed: true,
          items: [
            { text: 'Overview and detection', link: '/api/pdf' },
            { text: 'Metadata', link: '/api/pdf/metadata' },
            { text: 'Page operations', link: '/api/pdf/page-operations' },
            { text: 'Output, encryption, and errors', link: '/api/pdf/file-handling' },
          ],
        },
        { text: 'Office', link: '/api/office' },
      ],
    },
    socialLinks: [{ icon: 'github', mode: 'link', content: repository }],
    footer: {
      message: 'Released under the Apache-2.0 License.',
    },
    editLink: {
      docRepoBaseUrl: `${repository}/tree/main/apps/docs/docs`,
    },
  },
})
