import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  AlertTriangle,
  Code2,
  CopyPlus,
  DownloadCloud,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  GitBranch,
  LayoutGrid,
  Pin,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  TerminalSquare,
  X
} from 'lucide-react'
import type { WorktreeInfo } from '@shared/types/git'
import type { GitTabDescriptor, GitTabState } from '../../stores/useGitStore'
import { useAppsStore } from '../../stores/useAppsStore'
import { useSettingsStore } from '../../stores/useSettingsStore'

interface GitTabBarProps {
  tabs: GitTabDescriptor[]
  activeTabId: string | null
  closedTabsCount: number
  tabStates: Record<string, GitTabState>
  activeWorktrees: WorktreeInfo[]
  onSelectTab: (tabId: string) => void
  onCloseTab: (tabId: string) => void
  onReopenClosedTab: () => void
  onOpenRepo: (repoDir: string, allowDuplicate?: boolean) => void
  onDuplicateTab: (tabId: string) => void
  onTogglePinTab: (tabId: string) => void
  onCloseOtherTabs: (tabId: string) => void
  onCloseTabsToRight: (tabId: string) => void
  onReorderTabs: (fromIndex: number, toIndex: number) => void
  onOpenCloneModal: () => void
  onOpenInTerminal: (dir: string) => void
  onOpenInVsCode: (dir: string) => void
  onOpenInExplorer: (dir: string) => void
  overviewActive: boolean
  onToggleOverview: () => void
}

export function GitTabBar({
  tabs,
  activeTabId,
  closedTabsCount,
  tabStates,
  activeWorktrees,
  onSelectTab,
  onCloseTab,
  onReopenClosedTab,
  onOpenRepo,
  onDuplicateTab,
  onTogglePinTab,
  onCloseOtherTabs,
  onCloseTabsToRight,
  onReorderTabs,
  onOpenCloneModal,
  onOpenInTerminal,
  onOpenInVsCode,
  onOpenInExplorer,
  overviewActive,
  onToggleOverview
}: GitTabBarProps): React.JSX.Element {
  const workspaces = useSettingsStore((s) => s.workspaces)
  const addWorkspace = useSettingsStore((s) => s.addWorkspace)
  const apps = useAppsStore((s) => s.apps)

  const [pickerOpen, setPickerOpen] = useState(false)
  const [pickerQuery, setPickerQuery] = useState('')
  const [dragIdx, setDragIdx] = useState<number | null>(null)
  const [contextMenu, setContextMenu] = useState<{ x: number; y: number; tab: GitTabDescriptor } | null>(null)

  const pickerRef = useRef<HTMLDivElement | null>(null)
  const stripRef = useRef<HTMLDivElement | null>(null)
  const menuRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    const activeEl = stripRef.current?.querySelector('[data-active-git-tab="true"]') as HTMLElement | null
    activeEl?.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'nearest' })
  }, [activeTabId, tabs.length])

  useEffect(() => {
    const onDown = (e: MouseEvent): void => {
      if (pickerRef.current && !pickerRef.current.contains(e.target as Node)) {
        setPickerOpen(false)
      }
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setContextMenu(null)
      }
    }
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') {
        setPickerOpen(false)
        setContextMenu(null)
      }
    }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [])

  const appRepoDirs = Array.from(
    new Map(
      apps
        .filter((a) => a.dir)
        .map((a) => [a.dir.replace(/[\\/]+$/, '').toLowerCase(), { name: a.name, path: a.dir }])
    ).values()
  )

  const q = pickerQuery.trim().toLowerCase()
  const filteredWorkspaces = workspaces.filter(
    (w) => !q || w.name.toLowerCase().includes(q) || w.path.toLowerCase().includes(q)
  )
  const wsPathSet = new Set(workspaces.map((w) => w.path.replace(/[\\/]+$/, '').toLowerCase()))
  const filteredApps = appRepoDirs.filter(
    (a) =>
      !wsPathSet.has(a.path.replace(/[\\/]+$/, '').toLowerCase()) &&
      (!q || a.name.toLowerCase().includes(q) || a.path.toLowerCase().includes(q))
  )
  const filteredWorktrees = activeWorktrees.filter(
    (w) => !w.isMain && (!q || w.branch.toLowerCase().includes(q) || w.path.toLowerCase().includes(q))
  )

  return (
    <div
      data-git-tabbar="true"
      className="h-9 shrink-0 px-2 border-b flex items-center gap-1.5 select-none"
      style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
    >
      <button
        type="button"
        data-git-overview-toggle="true"
        onClick={onToggleOverview}
        className="shrink-0 flex items-center gap-1 px-2 h-7 rounded-lg text-xs font-medium cursor-pointer transition-colors"
        style={{
          backgroundColor: overviewActive ? 'var(--accent-soft)' : 'transparent',
          color: overviewActive ? 'var(--accent)' : 'var(--muted)'
        }}
        title="Tổng quan mọi repository"
        aria-pressed={overviewActive}
      >
        <LayoutGrid className="w-3.5 h-3.5" />
        <span>Tổng quan</span>
      </button>

      {/* Tabs Strip */}
      <div
        ref={stripRef}
        onWheel={(e) => {
          if (e.deltaY !== 0 && stripRef.current) {
            stripRef.current.scrollLeft += e.deltaY
          }
        }}
        className="flex-1 flex items-center gap-1 overflow-x-auto no-scrollbar min-w-0"
      >
        {tabs.map((tab, idx) => {
          const active = tab.id === activeTabId
          const st = tabStates[tab.id]
          const summary = st?.summary
          const dirty = summary?.dirtyCount ?? st?.changes.length ?? 0
          const ahead = summary?.ahead ?? 0
          const behind = summary?.behind ?? 0
          const conflicts = st?.opState?.conflictCount ?? st?.changes.filter((c) => c.code === 'U').length ?? 0
          const busy = Boolean(st?.loading || st?.fetching || st?.activeAiJobId)

          return (
            <div
              key={tab.id}
              data-git-tab-id={tab.id}
              data-active-git-tab={active ? 'true' : undefined}
              draggable
              onDragStart={() => setDragIdx(idx)}
              onDragOver={(e) => e.preventDefault()}
              onDrop={() => {
                if (dragIdx !== null && dragIdx !== idx) {
                  onReorderTabs(dragIdx, idx)
                }
                setDragIdx(null)
              }}
              onClick={() => onSelectTab(tab.id)}
              onAuxClick={(e) => {
                if (e.button === 1 && !tab.pinned) {
                  e.preventDefault()
                  onCloseTab(tab.id)
                }
              }}
              onContextMenu={(e) => {
                e.preventDefault()
                setContextMenu({ x: e.clientX, y: e.clientY, tab })
              }}
              className="group flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-xs cursor-pointer shrink-0 max-w-[260px] transition-colors"
              style={{
                backgroundColor: active ? 'var(--header)' : 'var(--surface)',
                borderColor: active ? 'var(--accent)' : 'var(--border)',
                color: active ? 'var(--text)' : 'var(--muted)'
              }}
              title={`${tab.title} — ${tab.repoDir}`}
            >
              {busy ? (
                <RefreshCw className="w-3 h-3 shrink-0 animate-spin" style={{ color: 'var(--accent)' }} />
              ) : conflicts > 0 ? (
                <AlertTriangle className="w-3 h-3 shrink-0" style={{ color: 'var(--err)' }} />
              ) : (
                <GitBranch
                  className="w-3 h-3 shrink-0"
                  style={{ color: active ? 'var(--accent)' : 'var(--muted)' }}
                />
              )}

              <span className={`truncate ${active ? 'font-semibold' : 'font-medium'}`}>{tab.title}</span>

              {summary?.isRepo && summary.branch && (
                <span
                  className="px-1.5 py-0.2 rounded text-[10px] font-mono truncate max-w-[88px] border"
                  style={{
                    backgroundColor: 'var(--bg)',
                    borderColor: 'var(--border)',
                    color: active ? 'var(--text)' : 'var(--muted)'
                  }}
                >
                  {summary.branch}
                </span>
              )}

              {conflicts > 0 ? (
                <span
                  className="px-1 rounded text-[9.5px] font-mono font-bold text-white shrink-0"
                  style={{ backgroundColor: 'var(--err)' }}
                  title={`${conflicts} file xung đột`}
                >
                  !{conflicts}
                </span>
              ) : (
                dirty > 0 && (
                  <span
                    className="text-[10px] font-mono font-semibold shrink-0"
                    style={{ color: 'var(--warn)' }}
                    title={`${dirty} thay đổi chưa commit`}
                  >
                    •{dirty}
                  </span>
                )
              )}

              {(ahead > 0 || behind > 0) && (
                <span className="text-[9.5px] font-mono shrink-0 opacity-80">
                  {ahead > 0 ? `↑${ahead}` : ''}
                  {behind > 0 ? `↓${behind}` : ''}
                </span>
              )}

              {tab.pinned ? (
                <Pin className="w-2.5 h-2.5 shrink-0 opacity-75" style={{ color: 'var(--accent)' }} />
              ) : (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation()
                    onCloseTab(tab.id)
                  }}
                  className={`p-0.5 rounded hover:bg-red-500/20 hover:text-red-400 cursor-pointer shrink-0 transition-opacity ${
                    active ? 'opacity-70 hover:opacity-100' : 'opacity-0 group-hover:opacity-100'
                  }`}
                  title="Đóng tab Git (Ctrl+W)"
                >
                  <X className="w-3 h-3" />
                </button>
              )}
            </div>
          )
        })}
      </div>

      {/* Reopen + New Tab Picker */}
      <div ref={pickerRef} className="relative flex items-center gap-1 shrink-0">
        {closedTabsCount > 0 && (
          <button
            type="button"
            onClick={onReopenClosedTab}
            className="p-1.5 rounded-lg border btn-ghost cursor-pointer"
            style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
            title="Mở lại tab Git vừa đóng (Ctrl+Shift+T)"
          >
            <RotateCcw className="w-3.5 h-3.5" />
          </button>
        )}

        <button
          type="button"
          data-git-new-tab-btn="true"
          onClick={() => setPickerOpen((o) => !o)}
          className="flex items-center gap-1 px-2 py-1 rounded-lg border text-xs font-medium btn-ghost cursor-pointer"
          style={{ borderColor: 'var(--border)', color: 'var(--accent)' }}
          title="Mở thêm Repository / Worktree ở tab Git mới (Ctrl+T)"
        >
          <Plus className="w-3.5 h-3.5" />
          <span className="hidden md:inline">Mở Tab Repo</span>
        </button>

        {pickerOpen && (
          <div
            className="absolute right-0 top-full mt-1.5 w-80 rounded-xl border shadow-2xl p-2 z-[120] text-xs space-y-2"
            style={{ backgroundColor: 'var(--surface-elevated)', borderColor: 'var(--border)' }}
          >
            <div
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border"
              style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
            >
              <Search className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--muted)' }} />
              <input
                autoFocus
                value={pickerQuery}
                onChange={(e) => setPickerQuery(e.target.value)}
                placeholder="Tìm repository, app hoặc worktree..."
                className="w-full bg-transparent outline-none text-xs"
                style={{ color: 'var(--text)' }}
              />
            </div>

            <div className="max-h-64 overflow-y-auto space-y-2">
              {filteredWorkspaces.length > 0 && (
                <div className="space-y-0.5">
                  <div className="px-1.5 text-[10px] font-semibold uppercase" style={{ color: 'var(--muted)' }}>
                    Workspaces
                  </div>
                  {filteredWorkspaces.map((w) => (
                    <button
                      key={w.id}
                      type="button"
                      onClick={() => {
                        setPickerOpen(false)
                        setPickerQuery('')
                        onOpenRepo(w.path, false)
                      }}
                      className="w-full flex flex-col px-2 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    >
                      <span className="font-medium truncate">{w.name}</span>
                      <span className="text-[10px] truncate font-mono" style={{ color: 'var(--muted)' }}>
                        {w.path}
                      </span>
                    </button>
                  ))}
                </div>
              )}

              {filteredApps.length > 0 && (
                <div className="space-y-0.5">
                  <div className="px-1.5 text-[10px] font-semibold uppercase" style={{ color: 'var(--muted)' }}>
                    Dev Apps
                  </div>
                  {filteredApps.map((a) => (
                    <button
                      key={a.path}
                      type="button"
                      onClick={() => {
                        setPickerOpen(false)
                        setPickerQuery('')
                        onOpenRepo(a.path, false)
                      }}
                      className="w-full flex flex-col px-2 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    >
                      <span className="font-medium truncate">{a.name}</span>
                      <span className="text-[10px] truncate font-mono" style={{ color: 'var(--muted)' }}>
                        {a.path}
                      </span>
                    </button>
                  ))}
                </div>
              )}

              {filteredWorktrees.length > 0 && (
                <div className="space-y-0.5">
                  <div className="px-1.5 text-[10px] font-semibold uppercase" style={{ color: 'var(--muted)' }}>
                    Worktrees đang mở
                  </div>
                  {filteredWorktrees.map((w) => (
                    <button
                      key={w.path}
                      type="button"
                      onClick={() => {
                        setPickerOpen(false)
                        setPickerQuery('')
                        onOpenRepo(w.path, false)
                      }}
                      className="w-full flex items-center gap-2 px-2 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    >
                      <FolderGit2 className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--accent)' }} />
                      <div className="min-w-0 flex-1">
                        <div className="font-medium truncate">{w.branch}</div>
                        <div className="text-[10px] truncate font-mono" style={{ color: 'var(--muted)' }}>
                          {w.path}
                        </div>
                      </div>
                    </button>
                  ))}
                </div>
              )}
            </div>

            <div className="border-t pt-1.5 space-y-0.5" style={{ borderColor: 'var(--border)' }}>
              <button
                type="button"
                onClick={() => {
                  setPickerOpen(false)
                  void addWorkspace().then((ws) => {
                    if (ws) onOpenRepo(ws.path, false)
                  })
                }}
                className="w-full flex items-center gap-2 px-2 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
              >
                <FolderPlus className="w-3.5 h-3.5" style={{ color: 'var(--ok)' }} />
                <span>Chọn thư mục Git từ máy…</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setPickerOpen(false)
                  onOpenCloneModal()
                }}
                className="w-full flex items-center gap-2 px-2 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
              >
                <DownloadCloud className="w-3.5 h-3.5" style={{ color: 'var(--info)' }} />
                <span>Clone Repository từ URL…</span>
              </button>
            </div>
          </div>
        )}
      </div>

      {/* Tab Right-click Context Menu */}
      {contextMenu &&
        typeof document !== 'undefined' &&
        createPortal(
          <div
            ref={menuRef}
            className="fixed z-[140] w-56 rounded-xl border shadow-2xl p-1.5 space-y-0.5 text-xs"
            style={{
              left: `${Math.max(8, Math.min(window.innerWidth - 232, contextMenu.x))}px`,
              top: `${Math.max(8, Math.min(window.innerHeight - 280, contextMenu.y))}px`,
              backgroundColor: 'var(--surface-elevated)',
              borderColor: 'var(--border)',
              color: 'var(--text)'
            }}
          >
            <button
              type="button"
              onClick={() => {
                onTogglePinTab(contextMenu.tab.id)
                setContextMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <Pin className="w-3.5 h-3.5" />
              <span>{contextMenu.tab.pinned ? 'Bỏ ghim tab' : 'Ghim tab lên đầu'}</span>
            </button>
            <button
              type="button"
              onClick={() => {
                onDuplicateTab(contextMenu.tab.id)
                setContextMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <CopyPlus className="w-3.5 h-3.5" />
              <span>Nhân đôi tab (xem song song)</span>
            </button>
            <div className="border-t my-1" style={{ borderColor: 'var(--border)' }} />
            <button
              type="button"
              onClick={() => {
                onOpenInTerminal(contextMenu.tab.repoDir)
                setContextMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <TerminalSquare className="w-3.5 h-3.5" />
              <span>Mở Terminal tại repo</span>
            </button>
            <button
              type="button"
              onClick={() => {
                onOpenInVsCode(contextMenu.tab.repoDir)
                setContextMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <Code2 className="w-3.5 h-3.5" />
              <span>Mở trong VS Code</span>
            </button>
            <button
              type="button"
              onClick={() => {
                onOpenInExplorer(contextMenu.tab.repoDir)
                setContextMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              <span>Mở thư mục (Explorer)</span>
            </button>
            <div className="border-t my-1" style={{ borderColor: 'var(--border)' }} />
            {!contextMenu.tab.pinned && (
              <button
                type="button"
                onClick={() => {
                  onCloseTab(contextMenu.tab.id)
                  setContextMenu(null)
                }}
                className="w-full text-left px-2.5 py-1.5 rounded-lg btn-ghost cursor-pointer"
              >
                Đóng tab
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                onCloseOtherTabs(contextMenu.tab.id)
                setContextMenu(null)
              }}
              className="w-full text-left px-2.5 py-1.5 rounded-lg btn-ghost cursor-pointer"
            >
              Đóng các tab khác
            </button>
            <button
              type="button"
              onClick={() => {
                onCloseTabsToRight(contextMenu.tab.id)
                setContextMenu(null)
              }}
              className="w-full text-left px-2.5 py-1.5 rounded-lg btn-ghost cursor-pointer"
            >
              Đóng các tab bên phải
            </button>
          </div>,
          document.body
        )}
    </div>
  )
}
