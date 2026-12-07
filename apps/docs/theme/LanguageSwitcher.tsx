import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
  type SVGProps,
} from 'react'
import { useLocation, useNavigate, useSidebar } from '@rspress/core/runtime'

export type RuntimeLang = 'node' | 'python'

const STORAGE_KEY = 'anyfiles-runtime-lang'

export function NodeIcon(props: SVGProps<SVGSVGElement>) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 24 24"
      width="16"
      height="16"
      fill="none"
      aria-hidden="true"
      {...props}
    >
      <path
        d="M11.35 1.88a1.3 1.3 0 0 1 1.3 0l8.05 4.65c.4.23.65.66.65 1.12v9.3c0 .46-.25.89-.65 1.12l-8.05 4.65a1.3 1.3 0 0 1-1.3 0l-8.05-4.65a1.3 1.3 0 0 1-.65-1.12v-9.3c0-.46.25-.89.65-1.12l8.05-4.65Z"
        fill="currentColor"
        fillOpacity="0.14"
        stroke="currentColor"
        strokeWidth="1.75"
        strokeLinejoin="round"
      />
      <path
        d="M9 15.2V8.8l6 6.4V8.8"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

export function PythonIcon(props: SVGProps<SVGSVGElement>) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 24 24"
      width="16"
      height="16"
      fill="none"
      aria-hidden="true"
      {...props}
    >
      <path
        d="M11.9 2.5c-3.8 0-3.55 1.65-3.55 1.65v1.72h3.62v.52H6.9c-.01 0-2.42-.27-2.42 3.55 0 3.81 2.11 3.68 2.11 3.68h1.26v-1.77s-.07-2.11 2.08-2.11h3.58s2.01.03 2.01-1.95V4.52S15.83 2.5 11.9 2.5Zm-1.99 1.16a.65.65 0 1 1 0 1.3.65.65 0 0 1 0-1.3Z"
        fill="currentColor"
      />
      <path
        d="M12.1 21.5c3.8 0 3.55-1.65 3.55-1.65v-1.72h-3.62v-.52h5.07s2.42.27 2.42-3.55c0-3.81-2.11-3.68-2.11-3.68h-1.26v1.77s.07 2.11-2.08 2.11H10.5s-2.01-.03-2.01 1.95v3.27S8.17 21.5 12.1 21.5Zm1.99-1.16a.65.65 0 1 1 0-1.3.65.65 0 0 1 0 1.3Z"
        fill="currentColor"
        fillOpacity="0.65"
      />
    </svg>
  )
}

function normalizePath(pathname: string): string {
  const clean = pathname.replace(/\.html$/, '').replace(/\/+$/, '')
  return clean || '/'
}

function langFromPath(pathname: string): RuntimeLang | null {
  const normalized = normalizePath(pathname)
  if (normalized === '/guide/node' || normalized.startsWith('/guide/node/')) {
    return 'node'
  }
  if (
    normalized === '/guide/python' ||
    normalized.startsWith('/guide/python/')
  ) {
    return 'python'
  }
  return null
}

function readStoredLang(): RuntimeLang | null {
  if (typeof window === 'undefined') return null
  try {
    const value = window.localStorage.getItem(STORAGE_KEY)
    if (value === 'node' || value === 'python') return value
  } catch {
    // Ignore storage access errors in restricted browsing modes.
  }
  return null
}

function writeStoredLang(lang: RuntimeLang): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.setItem(STORAGE_KEY, lang)
  } catch {
    // Ignore storage access errors.
  }
}

interface LanguageContextValue {
  lang: RuntimeLang
  setLang: (next: RuntimeLang, options?: { navigate?: boolean }) => void
}

const LanguageContext = createContext<LanguageContextValue>({
  lang: 'node',
  setLang: () => {},
})

export function LanguageProvider({ children }: { children: ReactNode }) {
  const location = useLocation()
  const navigate = useNavigate()

  // Deterministic initial state for SSR/hydration; localStorage syncs on mount.
  const [lang, setLangState] = useState<RuntimeLang>(
    () => langFromPath(location.pathname) ?? 'node',
  )

  useEffect(() => {
    const fromRoute = langFromPath(location.pathname)
    if (fromRoute) {
      setLangState(fromRoute)
      writeStoredLang(fromRoute)
      return
    }
    const stored = readStoredLang()
    if (stored) {
      setLangState(stored)
    }
  }, [location.pathname])

  const setLang = useCallback(
    (next: RuntimeLang, options?: { navigate?: boolean }) => {
      setLangState(next)
      writeStoredLang(next)

      if (options?.navigate === false) return

      const normalized = normalizePath(location.pathname)
      if (next === 'python' && normalized.startsWith('/guide/node/')) {
        navigate('/guide/python/getting-started')
      } else if (next === 'node' && normalized.startsWith('/guide/python/')) {
        navigate('/guide/node/getting-started')
      }
    },
    [location.pathname, navigate],
  )

  const value = useMemo(() => ({ lang, setLang }), [lang, setLang])

  return (
    <LanguageContext.Provider value={value}>
      {children}
    </LanguageContext.Provider>
  )
}

export function useLanguage(): LanguageContextValue {
  return useContext(LanguageContext)
}

const OPTIONS: readonly {
  id: RuntimeLang
  label: string
  Icon: typeof NodeIcon
}[] = [
  { id: 'node', label: 'Node.js', Icon: NodeIcon },
  { id: 'python', label: 'Python', Icon: PythonIcon },
]

export function SidebarLangSwitcher() {
  const sidebar = useSidebar()
  const { lang, setLang } = useLanguage()

  const hasLangGroups = sidebar.some(
    (item) =>
      'items' in item && (item.text === 'Node.js' || item.text === 'Python'),
  )
  if (!hasLangGroups) return null

  return (
    <div className="af-lang-switcher">
      <div
        className="af-lang-switcher__track"
        role="group"
        aria-label="Language"
      >
        {OPTIONS.map(({ id, label, Icon }) => {
          const active = lang === id
          return (
            <button
              key={id}
              type="button"
              aria-pressed={active}
              data-lang={id}
              className={`af-lang-switcher__btn${active ? ' af-lang-switcher__btn--active' : ''}`}
              onClick={() => setLang(id)}
            >
              <Icon className="af-lang-switcher__icon" />
              <span>{label}</span>
            </button>
          )
        })}
      </div>
    </div>
  )
}
