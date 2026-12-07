import { useCallback, useMemo, type SetStateAction } from 'react'
import type { SidebarData } from '@rspress/core'
import { useSidebarDynamic } from '@rspress/core/runtime'
import { SidebarList } from '@rspress/core/theme-original'
import { useLanguage, type RuntimeLang } from './LanguageSwitcher'

function isHiddenGroup(
  item: SidebarData[number],
  lang: RuntimeLang,
): boolean {
  const hiddenGroup = lang === 'node' ? 'Python' : 'Node.js'
  return 'items' in item && item.text === hiddenGroup
}

function filterSidebarByLang(
  items: SidebarData,
  lang: RuntimeLang,
): SidebarData {
  return items.filter((item) => !isHiddenGroup(item, lang))
}

export function FilteredSidebar() {
  const [sidebarData, setSidebarData] = useSidebarDynamic()
  const { lang } = useLanguage()

  const filteredData = useMemo(
    () => filterSidebarByLang(sidebarData, lang),
    [sidebarData, lang],
  )

  // Rspress SidebarGroup toggles collapsed state by index in the array it receives.
  // Remap updates from filtered indices back onto the full sidebarData array.
  const handleSetSidebarData = useCallback(
    (action: SetStateAction<SidebarData>) => {
      setSidebarData((prev) => {
        const prevFiltered = filterSidebarByLang(prev, lang)
        const nextFiltered =
          typeof action === 'function' ? action(prevFiltered) : action
        let cursor = 0
        return prev.map((item) => {
          if (isHiddenGroup(item, lang)) return item
          const updated = nextFiltered[cursor]
          cursor += 1
          return updated ?? item
        })
      })
    },
    [lang, setSidebarData],
  )

  return (
    <SidebarList
      sidebarData={filteredData}
      setSidebarData={handleSetSidebarData}
    />
  )
}
