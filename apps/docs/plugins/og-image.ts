// Generates an Open Graph image for each page at build time.
//
// The image shows the title and the description of the page. Rspress takes
// the description from the `description` field of the frontmatter, or from
// the text between the first heading and the first `##` heading.
//
// The images are build output. They are written to `<outDir>/og` and are not
// committed to the repository.

import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { createRequire } from 'node:module'
import path from 'node:path'
import { Resvg } from '@resvg/resvg-js'
import type { RspressPlugin } from '@rspress/core'
import satori from 'satori'

const require = createRequire(import.meta.url)

export const OG_IMAGE_WIDTH = 1200
export const OG_IMAGE_HEIGHT = 630

const MAX_DESCRIPTION_LENGTH = 160
const PADDING_X = 80
const PADDING_Y = 64

/** Returns the path of the image of a route, relative to the site root. */
export function ogImagePath(routePath: string): string {
  let pagePath = routePath.replace(/^\//, '').replace(/\.html$/, '')
  if (pagePath === '' || pagePath.endsWith('/')) {
    pagePath += 'index'
  }
  return `og/${pagePath}.png`
}

interface Page {
  title: string
  description: string
}

interface Options {
  /** The absolute path of the build output directory. */
  outDir: string
  /** The absolute path of the SVG logo to show on each image. */
  logo: string
  /** The title of the site. */
  siteTitle: string
  /** The host name of the site, shown at the bottom of each image. */
  siteHost: string
  /** The description for pages that have no description. */
  siteDescription: string
}

export function pluginOgImage(options: Options): RspressPlugin {
  const pages = new Map<string, Page>()

  return {
    name: 'anyfiles-og-image',

    extendPageData(pageData, isProd) {
      if (!isProd) {
        return
      }
      pages.set(pageData.routePath, {
        title: pageData.title || options.siteTitle,
        description: shorten(
          pageData.description || options.siteDescription,
          MAX_DESCRIPTION_LENGTH,
        ),
      })
    },

    async afterBuild(_config, isProd) {
      if (!isProd) {
        return
      }

      const fonts = await loadFonts()
      const logo = `data:image/svg+xml;base64,${(await readFile(options.logo)).toString('base64')}`

      for (const [routePath, page] of pages) {
        const svg = await satori(card(page, logo, options), {
          width: OG_IMAGE_WIDTH,
          height: OG_IMAGE_HEIGHT,
          fonts,
        })
        const png = new Resvg(svg, {
          fitTo: { mode: 'width', value: OG_IMAGE_WIDTH },
        })
          .render()
          .asPng()

        const file = path.join(options.outDir, ogImagePath(routePath))
        await mkdir(path.dirname(file), { recursive: true })
        await writeFile(file, png)
      }
    },
  }
}

async function loadFonts() {
  const file = (weight: 400 | 700) =>
    require.resolve(`@fontsource/inter/files/inter-latin-${weight}-normal.woff`)
  return [
    {
      name: 'Inter',
      data: await readFile(file(400)),
      weight: 400 as const,
      style: 'normal' as const,
    },
    {
      name: 'Inter',
      data: await readFile(file(700)),
      weight: 700 as const,
      style: 'normal' as const,
    },
  ]
}

/**
 * Shortens text to at most `max` characters. Keeps whole sentences when the
 * first sentence fits. Otherwise cuts at a word boundary and adds an ellipsis.
 */
function shorten(text: string, max: number): string {
  const normalized = text.replace(/\s+/g, ' ').trim()
  if (normalized.length <= max) {
    return normalized
  }
  const sentences = normalized.match(/.+?[.!?](?=\s|$)/g) ?? []
  let result = ''
  for (const sentence of sentences) {
    const next = `${result}${sentence}`.trim()
    if (next.length > max) {
      break
    }
    result = `${next} `
  }
  if (result) {
    return result.trim()
  }
  const cut = normalized.slice(0, max - 1)
  const end = cut.lastIndexOf(' ')
  return `${(end > 0 ? cut.slice(0, end) : cut).replace(/[\s,.;:]+$/, '')}…`
}

// satori takes React-like element objects. Plain objects keep this file free
// of JSX.
function h(
  type: string,
  props: Record<string, unknown>,
  ...children: unknown[]
): Parameters<typeof satori>[0] {
  return {
    type,
    key: null,
    props: {
      ...props,
      children: children.length === 1 ? children[0] : children,
    },
  } as Parameters<typeof satori>[0]
}

function card(page: Page, logo: string, options: Options) {
  return h(
    'div',
    {
      style: {
        // satori adds the padding to the width and the height.
        width: OG_IMAGE_WIDTH - 2 * PADDING_X,
        height: OG_IMAGE_HEIGHT - 2 * PADDING_Y,
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'space-between',
        paddingTop: PADDING_Y,
        paddingBottom: PADDING_Y,
        paddingLeft: PADDING_X,
        paddingRight: PADDING_X,
        backgroundColor: '#0c0a09',
        backgroundImage:
          'radial-gradient(circle at 100% 0%, rgba(249, 115, 22, 0.28), rgba(12, 10, 9, 0) 55%)',
        color: '#fafaf9',
        fontFamily: 'Inter',
      },
    },
    h(
      'div',
      { style: { display: 'flex', alignItems: 'center' } },
      h('img', { src: logo, width: 64, height: 64 }),
      h(
        'div',
        {
          style: {
            marginLeft: 20,
            fontSize: 36,
            fontWeight: 700,
            letterSpacing: '-0.02em',
          },
        },
        options.siteTitle,
      ),
    ),
    h(
      'div',
      {
        style: {
          display: 'flex',
          flexDirection: 'column',
          width: '100%',
        },
      },
      h(
        'div',
        {
          style: {
            fontSize: page.title.length > 32 ? 60 : 72,
            fontWeight: 700,
            lineHeight: 1.1,
            letterSpacing: '-0.03em',
          },
        },
        page.title,
      ),
      h(
        'div',
        {
          style: {
            marginTop: 28,
            fontSize: 30,
            lineHeight: 1.4,
            color: '#a8a29e',
          },
        },
        page.description,
      ),
    ),
    h(
      'div',
      {
        style: {
          display: 'flex',
          alignItems: 'center',
          fontSize: 26,
          color: '#fb923c',
        },
      },
      options.siteHost,
    ),
  )
}
