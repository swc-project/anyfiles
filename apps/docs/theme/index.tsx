import './index.css'
import { useEffect } from 'react'
import { useLocation } from '@rspress/core/runtime'
import {
  Layout as OriginalLayout,
  type RootProps,
} from '@rspress/core/theme-original'
import { FilteredSidebar } from './FilteredSidebar'
import { HomePreview } from './HomePreview'
import { LanguageProvider, SidebarLangSwitcher } from './LanguageSwitcher'
import { movedApiSections } from './moved-api-sections'

export * from '@rspress/core/theme-original'

export function Root({ children }: RootProps) {
  const { pathname, search, hash } = useLocation()

  useEffect(() => {
    const familyPath = pathname.replace(/\/+$/, '').replace(/\.html$/, '')
    const sections = movedApiSections[familyPath]
    const fragment = hash.slice(1)
    if (sections && Object.hasOwn(sections, fragment)) {
      const [topic, anchor] = sections[fragment].split('#')
      window.location.replace(`${familyPath}/${topic}${search}#${anchor}`)
    }
  }, [pathname, search, hash])

  return <LanguageProvider>{children}</LanguageProvider>
}

export { FilteredSidebar as Sidebar }

export function Layout() {
  return (
    <OriginalLayout
      beforeSidebar={<SidebarLangSwitcher />}
      afterHero={<HomePreview />}
    />
  )
}
