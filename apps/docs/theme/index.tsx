import './index.css'
import {
  Layout as OriginalLayout,
  type RootProps,
} from '@rspress/core/theme-original'
import { FilteredSidebar } from './FilteredSidebar'
import { HomePreview } from './HomePreview'
import { LanguageProvider, SidebarLangSwitcher } from './LanguageSwitcher'

export * from '@rspress/core/theme-original'

export function Root({ children }: RootProps) {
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
