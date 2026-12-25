import { useEffect } from 'react'
import { BarChart3, BookOpen, Bot, Database, GitBranch, HeartPulse, Rocket, Scale, Settings } from 'lucide-react'
import { useAiStore } from '../../stores/useAiStore'
import { useAppsStore } from '../../stores/useAppsStore'
import { healthRows } from '@shared/utils/health'
import { useHealthStore } from '../../stores/useHealthStore'
import { useSettingsStore, type ActiveNavTab } from '../../stores/useSettingsStore'
import { useWorkspaceTabsStore } from '../../stores/useWorkspaceTabsStore'
import { CommandPalette } from './CommandPalette'
import { ShortcutHelp } from './ShortcutHelp'
import { TitleBar } from './TitleBar'

interface AppShellProps {
  children: React.ReactNode
}

const NAV_ITEMS: Array<{ id: ActiveNavTab; label: string; shortLabel: string; icon: React.ComponentType<{ className?: string }> }> = [
  { id: 'ai', label: 'AI Studio', shortLabel: 'AI Studio', icon: Bot },
  { id: 'compare', label: 'So sánh AI', shortLabel: 'So sánh', icon: Scale },
  { id: 'apps', label: 'Ứng dụng Dev & IIS', shortLabel: 'Ứng dụng', icon: Rocket },
  { id: 'git', label: 'Git', shortLabel: 'Git', icon: GitBranch },
  { id: 'database', label: 'Database', shortLabel: 'Database', icon: Database },
  { id: 'governance', label: 'Skills & Rules', shortLabel: 'Skills', icon: BookOpen },
  { id: 'usage', label: 'Thống kê', shortLabel: 'Thống kê', icon: BarChart3 },
  { id: 'health', label: 'Sức khỏe máy tính', shortLabel: 'Sức khỏe', icon: HeartPulse },
  { id: 'settings', label: 'Cài đặt', shortLabel: 'Cài đặt', icon: Settings }
]

export function AppShell({ children }: AppShellProps): React.JSX.Element {
  const activeTab = useSettingsStore((s) => s.activeTab)
  const setActiveTab = useSettingsStore((s) => s.setActiveTab)
  const toastMessage = useSettingsStore((s) => s.toastMessage)
  const navRailCollapsed = useWorkspaceTabsStore((s) => s.navRailCollapsed)
  const runningCount = useAiStore((s) => s.sessions.filter((x) => x.status === 'running').length)
  const runningAppsCount = useAppsStore((s) => s.apps.filter((x) => x.running).length)

  // Ổ đĩa đầy hay chống virus bị tắt vẫn báo khi đang ở màn khác
  const sampleHealth = useHealthStore((s) => s.sample)
  const loadHealthChecks = useHealthStore((s) => s.loadChecks)
  const healthProblems = useHealthStore((s) => healthRows(s.snapshot, s.checks, s.history.map((h) => h.cpu)).filter((r) => r.level !== 'ok').length)
  useEffect(() => {
    const check = (): void => {
      if (useSettingsStore.getState().activeTab !== 'health') void sampleHealth(false)
      void loadHealthChecks()
    }
    const first = setTimeout(check, 10_000)
    const every = setInterval(check, 5 * 60_000)
    return () => {
      clearTimeout(first)
      clearInterval(every)
    }
  }, [sampleHealth, loadHealthChecks])

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden app-backdrop" style={{ color: 'var(--text)' }}>
      <TitleBar />
      <div className="flex-1 flex min-h-0 gap-2 px-2 pb-2">
        {/* Left Navigation Rail */}
        {!navRailCollapsed && (
          <nav
            aria-label="Thanh điều hướng chính"
            className="w-[70px] shrink-0 rounded-2xl glass-bar flex flex-col items-center py-2 gap-1.5 select-none"
          >
            {NAV_ITEMS.map((item) => {
              const Icon = item.icon
              const active = activeTab === item.id
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setActiveTab(item.id)}
                  className={`relative w-14 py-2 rounded-xl flex flex-col items-center justify-center gap-1 transition-colors cursor-pointer btn-ghost ${active ? 'glass-active' : ''}`}
                  style={{
                    color: active ? 'var(--accent)' : 'var(--muted)'
                  }}
                  title={item.label}
                >
                  <Icon className="w-[18px] h-[18px]" />
                  <span className="text-[10px] font-medium leading-none whitespace-nowrap">{item.shortLabel}</span>
                  {item.id === 'ai' && runningCount > 0 && (
                    <span
                      className="absolute top-1.5 right-2 w-2 h-2 rounded-full animate-pulse"
                      style={{ backgroundColor: 'var(--ok)' }}
                      title={`${runningCount} phiên đang chạy`}
                    />
                  )}
                  {item.id === 'health' && healthProblems > 0 && (
                    <span className="absolute top-1.5 right-2 w-2 h-2 rounded-full" style={{ backgroundColor: 'var(--warn)' }} title={`${healthProblems} việc cần xem`} />
                  )}
                  {item.id === 'apps' && runningAppsCount > 0 && (
                    <span
                      className="absolute top-1 right-1.5 px-1 rounded-full text-[9px] font-mono font-semibold"
                      style={{ backgroundColor: 'var(--ok-fill)', color: '#fff' }}
                      title={`${runningAppsCount} ứng dụng đang chạy`}
                    >
                      {runningAppsCount}
                    </span>
                  )}
                </button>
              )
            })}
          </nav>
        )}

        {/* Main Workspace Surface */}
        <main className="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden rounded-2xl glass-content">{children}</main>
      </div>

      {toastMessage && (
        <div
          data-toast="true"
          className="fixed top-12 left-1/2 -translate-x-1/2 max-w-[80vw] z-[140] px-4 py-2 rounded-xl glass-panel text-xs font-medium pointer-events-none text-center"
          style={{
            borderColor:
              toastMessage.kind === 'err'
                ? 'var(--err)'
                : toastMessage.kind === 'ok'
                  ? 'var(--ok)'
                  : 'var(--border)',
            color:
              toastMessage.kind === 'err'
                ? 'var(--err)'
                : toastMessage.kind === 'ok'
                  ? 'var(--ok)'
                  : 'var(--text)'
          }}
        >
          {toastMessage.text}
        </div>
      )}

      <CommandPalette />
      <ShortcutHelp />
    </div>
  )
}
