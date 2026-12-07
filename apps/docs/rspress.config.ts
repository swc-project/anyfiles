import { defineConfig } from '@rspress/core'

const repository = 'https://github.com/swc-project/anyformat'

const families = ['image', 'audio', 'video', 'font', 'pdf', 'office']

export default defineConfig({
  root: 'docs',
  outDir: 'dist',
  siteOrigin: 'https://anyformat.swc.rs',
  title: 'anyfiles',
  description:
    'High-performance processing for the file formats of the web, written in Rust and published for Node.js and Python.',
  icon: '/logo.svg',
  logo: '/logo.svg',
  logoText: 'anyfiles',
  themeConfig: {
    nav: [
      { text: 'Guide', link: '/guide/introduction' },
      { text: 'API', link: '/api/' },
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
              text: 'Migrate from music-metadata',
              link: '/guide/node/migrate-from-music-metadata',
            },
            {
              text: 'Migrate from pdf-lib',
              link: '/guide/node/migrate-from-pdf-lib',
            },
            {
              text: 'Migrate from pdf-merger-js',
              link: '/guide/node/migrate-from-pdf-merger-js',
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
              text: 'Migrate from tinytag',
              link: '/guide/python/migrate-from-tinytag',
            },
            {
              text: 'Migrate from mutagen',
              link: '/guide/python/migrate-from-mutagen',
            },
            {
              text: 'Migrate from pypdf',
              link: '/guide/python/migrate-from-pypdf',
            },
            {
              text: 'Migrate from PyMuPDF',
              link: '/guide/python/migrate-from-pymupdf',
            },
          ],
        },
        {
          text: 'Contributing',
          items: [{ text: 'Development', link: '/guide/development' }],
        },
      ],
      '/api/': [
        {
          text: 'API',
          items: [
            { text: 'Overview', link: '/api/' },
            { text: 'Any format', link: '/api/anyfiles' },
            ...families.map((family) => ({
              text:
                family === 'pdf'
                  ? 'PDF'
                  : family[0].toUpperCase() + family.slice(1),
              link: `/api/${family}`,
            })),
          ],
        },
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
