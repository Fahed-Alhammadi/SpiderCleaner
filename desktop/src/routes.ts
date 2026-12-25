import { ArchiveRestore, History, Package, ScanSearch, Settings, type LucideIcon } from 'lucide-react'
import { t } from './text'

export type RouteId = 'applications' | 'leftovers' | 'recovery' | 'history' | 'settings'

export interface Route {
  id: RouteId
  label: string
  icon: LucideIcon
  /** False for Settings: it works without an engine. */
  needsEngine: boolean
}

/** The screens in the sidebar, in order. About is not one of them: it opens from the last row of Settings. */
export const routes: readonly Route[] = [
  { id: 'applications', label: t.routes.applications, icon: Package, needsEngine: true },
  { id: 'leftovers', label: t.routes.leftovers, icon: ScanSearch, needsEngine: true },
  { id: 'recovery', label: t.routes.recovery, icon: ArchiveRestore, needsEngine: true },
  { id: 'history', label: t.routes.history, icon: History, needsEngine: true },
  { id: 'settings', label: t.routes.settings, icon: Settings, needsEngine: false },
]

export const defaultRoute: RouteId = 'applications'
