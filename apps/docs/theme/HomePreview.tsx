import { useState, type ReactNode } from 'react'
import {
  NodeIcon,
  PythonIcon,
  useLanguage,
  type RuntimeLang,
} from './LanguageSwitcher'

interface Snippet {
  label: string
  install: string
  raw: string
  render: () => ReactNode
}

const SNIPPETS: Record<RuntimeLang, Snippet> = {
  node: {
    label: 'Node.js',
    install: 'npm i @swc/anyfiles @swc/anyfiles-image',
    raw: `import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles'
import { compareImages } from '@swc/anyfiles-image'

// Magic-byte detection across image, audio, video, font, archive, PDF, and office.
await detect(await readFile('upload.bin'))
// => { family: 'video', format: 'mp4', mimeType: 'video/mp4', extensions: ['mp4', 'm4v'] }

// Decode, pixelmatch, and encode diff off the main thread.
const diff = await compareImages(expectedPng, actualPng, { threshold: 0.1 })`,
    render: () => (
      <>
        <span className="af-tok-kw">import</span> {'{ readFile }'}{' '}
        <span className="af-tok-kw">from</span>{' '}
        <span className="af-tok-str">&apos;node:fs/promises&apos;</span>
        {'\n'}
        <span className="af-tok-kw">import</span> {'{ detect }'}{' '}
        <span className="af-tok-kw">from</span>{' '}
        <span className="af-tok-str">&apos;@swc/anyfiles&apos;</span>
        {'\n'}
        <span className="af-tok-kw">import</span> {'{ compareImages }'}{' '}
        <span className="af-tok-kw">from</span>{' '}
        <span className="af-tok-str">&apos;@swc/anyfiles-image&apos;</span>
        {'\n\n'}
        <span className="af-tok-cm">
          // Magic-byte detection across image, audio, video, font, archive,
          PDF, and office.
        </span>
        {'\n'}
        <span className="af-tok-kw">await</span>{' '}
        <span className="af-tok-fn">detect</span>(
        <span className="af-tok-kw">await</span>{' '}
        <span className="af-tok-fn">readFile</span>(
        <span className="af-tok-str">&apos;upload.bin&apos;</span>))
        {'\n'}
        <span className="af-tok-cm">
          {
            "// => { family: 'video', format: 'mp4', mimeType: 'video/mp4', extensions: ['mp4', 'm4v'] }"
          }
        </span>
        {'\n\n'}
        <span className="af-tok-cm">
          // Decode, pixelmatch, and encode diff off the main thread.
        </span>
        {'\n'}
        <span className="af-tok-kw">const</span> diff ={' '}
        <span className="af-tok-kw">await</span>{' '}
        <span className="af-tok-fn">compareImages</span>(expectedPng, actualPng,{' '}
        {'{ threshold: '}
        <span className="af-tok-num">0.1</span>
        {' })'}
      </>
    ),
  },
  python: {
    label: 'Python',
    install: 'pip install anyfiles anyfiles-image',
    raw: `from pathlib import Path
import anyfiles
import anyfiles_image

# Magic-byte detection across image, audio, video, font, archive, PDF, and office.
anyfiles.detect(Path("upload.bin").read_bytes())
# => DetectedFile(family='video', format='mp4', mime_type='video/mp4', extensions=('mp4', 'm4v'))

# Decode, pixelmatch, and encode diff in Rust with the GIL released.
diff = anyfiles_image.compare_images(expected_png, actual_png, threshold=0.1)`,
    render: () => (
      <>
        <span className="af-tok-kw">from</span> pathlib{' '}
        <span className="af-tok-kw">import</span> Path
        {'\n'}
        <span className="af-tok-kw">import</span> anyfiles
        {'\n'}
        <span className="af-tok-kw">import</span> anyfiles_image
        {'\n\n'}
        <span className="af-tok-cm">
          # Magic-byte detection across image, audio, video, font, archive,
          PDF, and office.
        </span>
        {'\n'}
        anyfiles.<span className="af-tok-fn">detect</span>(
        <span className="af-tok-fn">Path</span>(
        <span className="af-tok-str">&quot;upload.bin&quot;</span>).
        <span className="af-tok-fn">read_bytes</span>())
        {'\n'}
        <span className="af-tok-cm">
          {
            "# => DetectedFile(family='video', format='mp4', mime_type='video/mp4', extensions=('mp4', 'm4v'))"
          }
        </span>
        {'\n\n'}
        <span className="af-tok-cm">
          # Decode, pixelmatch, and encode diff in Rust with the GIL released.
        </span>
        {'\n'}
        diff = anyfiles_image.<span className="af-tok-fn">compare_images</span>
        (expected_png, actual_png, threshold=
        <span className="af-tok-num">0.1</span>)
      </>
    ),
  },
}

export function HomePreview() {
  const { lang, setLang } = useLanguage()
  const [copied, setCopied] = useState(false)
  const current = SNIPPETS[lang]

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(current.raw)
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1600)
    } catch {
      // Ignore clipboard errors in non-secure contexts.
    }
  }

  return (
    <section className="af-preview" aria-label="Quick example">
      <div className="af-preview__card">
        <div className="af-preview__bar">
          <div className="af-preview__tabs" role="tablist" aria-label="Language">
            {(['node', 'python'] as const).map((key) => {
              const Icon = key === 'node' ? NodeIcon : PythonIcon
              const active = lang === key
              return (
                <button
                  key={key}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  data-lang={key}
                  className={`af-preview__tab${active ? ' af-preview__tab--active' : ''}`}
                  onClick={() => {
                    setLang(key, { navigate: false })
                    setCopied(false)
                  }}
                >
                  <Icon className="af-preview__tab-icon" />
                  <span>{SNIPPETS[key].label}</span>
                </button>
              )
            })}
          </div>

          <div className="af-preview__meta">
            <span className="af-preview__pill">{current.install}</span>
            <button
              type="button"
              className="af-preview__copy"
              onClick={handleCopy}
            >
              {copied ? 'Copied' : 'Copy'}
            </button>
          </div>
        </div>

        <pre className="af-preview__pre">
          <code>{current.render()}</code>
        </pre>
      </div>
    </section>
  )
}
