import { useEffect, useRef, useState } from 'react'
import { Columns2, FolderGit2, FolderPlus, LayoutGrid, Plus, RotateCcw, X } from 'lucide-react'
import { GIT_OVERVIEW_TAB_ID, normalizeGitDirKey, useGitStore } from '../../stores/useGitStore'
import { useSettingsStore } from '../../stores/useSettingsStore'

function folderName(dir: string): string {
  const parts = dir.replace(/[\\/]+$/, '').split(/[\\/]/)
  return parts[parts.length - 1] || dir
}

export function GitRepoTabBar(): React.JSX.Element {
  const workspaces = useSettingsStore((s) => s.workspaces)
  const addWorkspace = useSettingsStore((s) => s.addWorkspace)

  const openRepoDirs = useGitStore((s) => s.openRepoDirs)
  const activeRepoDir = useGitStore((s) => s.activeRepoDir)
  const splitRepoDir = useGitStore((s) => s.splitRepoDir)
  const reposByDir = useGitStore((s) => s.reposByDir)

  const openRepoTab = useGitStore((s) => s.openRepoTab)
  const closeRepoTab = useGitStore((s) => s.closeRepoTab)
  const setActiveRepoDir = useGitStore((s) => s.setActiveRepoDir)
  const setSplitRepoDir = useGitStore((s) => s.setSplitRepoDir)
  const resetLayout = useGitStore((s) => s.resetLayout)

  const [addOpen, setAddOpen] = useState(false)
  const [addPos, setAddPos] = useState<{ top: number; left: number } | null>(null)
  const addBtnRef = useRef<HTMLButtonElement | null>(null)
  const addMenuRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    if (!addOpen) return
    const rect = addBtnRef.current?.getBoundingClientRect()
    if (rect) {
      setAddPos({
        top: Math.round(rect.bottom + 4),
        left: Math.max(8, Math.min(window.innerWidth - 296, Math.round(rect.left)))
      })
    }
    const onDown = (e: MouseEvent): void => {
      const target = e.target as Node
      if (addBtnRef.current?.contains(target) || addMenuRef.current?.contains(target)) return
      setAddOpen(false)
    }
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') setAddOpen(false)
    }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [addOpen])

  const openKeys = new Set(openRepoDirs.map((d) => normalizeGitDirKey(d)))
  const availableWorkspaces = workspaces.filter((w) => !openKeys.has(normalizeGitDirKey(w.path)))
  const totalKnownRepos = Array.from(
    new Set([...openRepoDirs, ...workspaces.map((w) => w.path)].map((d) => normalizeGitDirKey(d)))
  ).length

  const toggleSplit = (): void => {
    if (splitRepoDir) {
      setSplitRepoDir(null)
      return
    }
    const activeKey = normalizeGitDirKey(activeRepoDir)
    const candidate =
      openRepoDirs.find((d) => normalizeGitDirKey(d) !== activeKey) ??
      workspaces.find((w) => normalizeGitDirKey(w.path) !== activeKey)?.path ??
      (activeRepoDir !== GIT_OVERVIEW_TAB_ID ? activeRepoDir : openRepoDirs[0] || workspaces[0]?.path)
    if (candidate) {
      if (activeRepoDir === GIT_OVERVIEW_TAB_ID && openRepoDirs[0]) {
        setActiveRepoDir(openRepoDirs[0])
      }
      openRepoTab(candidate, false)
      setSplitRepoDir(candidate)
    }
  }

  return (
    <div
      className="h-9 shrink-0 border-b px-2 flex items-center justify-between gap-2 text-xs select-none"
      style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
    >
      {/* Left: Overview tab + Open Repository Tabs */}
      <div className="flex items-center gap-1 flex-1 min-w-0 overflow-x-auto no-scrollbar py-1">
        <button
          type="button"
          data-git-overview-tab="true"
          onClick={() => setActiveRepoDir(GIT_OVERVIEW_TAB_ID)}
          className="flex items-center gap-1.5 px-2.5 py-1 rounded-md border shrink-0 cursor-pointer transition-colors"
          style={{
            backgroundColor: activeRepoDir === GIT_OVERVIEW_TAB_ID ? 'var(--accent-soft)' : 'var(--surface)',
            borderColor: activeRepoDir === GIT_OVERVIEW_TAB_ID ? 'var(--accent)' : 'var(--border)',
            color: activeRepoDir === GIT_OVERVIEW_TAB_ID ? 'var(--accent)' : 'var(--text)'
          }}
          title="Xem bảng tổng quan tất cả Git repository"
        >
          <LayoutGrid className="w-3.5 h-3.5" />
          <span className="font-medium">Tổng quan ({totalKnownRepos})</span>
        </button>

        {openRepoDirs.map((dir) => {
          const key = normalizeGitDirKey(dir)
          const repo = reposByDir[key]
          const summary = repo?.summary
          const conflicts = repo?.opState?.conflictCount ?? 0
          const isActive = activeRepoDir !== GIT_OVERVIEW_TAB_ID && normalizeGitDirKey(activeRepoDir) === key
          const isSplit = Boolean(splitRepoDir && normalizeGitDirKey(splitRepoDir) === key)

          return (
            <div
              key={key}
              data-git-repo-tab={dir}
              onClick={() => setActiveRepoDir(dir)}
              className="group flex items-center gap-1.5 pl-2.5 pr-1.5 py-1 rounded-md border shrink-0 cursor-pointer transition-colors max-w-[240px]"
              style={{
                backgroundColor: isActive ? 'var(--sel)' : isSplit ? 'var(--surface-elevated)' : 'var(--surface)',
                borderColor: isActive ? 'var(--accent)' : isSplit ? 'var(--info)' : 'var(--border)',
                color: isActive ? 'var(--text)' : 'var(--muted)'
              }}
              title={`${dir}${summary?.branch ? ` (${summary.branch})` : ''}`}
            >
              <FolderGit2
                className="w-3.5 h-3.5 shrink-0"
                style={{ color: conflicts > 0 ? 'var(--err)' : isActive ? 'var(--accent)' : 'var(--muted)' }}
              />
              <span className={`truncate font-medium ${isActive ? '' : 'opacity-90'}`}>{folderName(dir)}</span>

              {summary?.isRepo && (
                <span
                  className="px-1 py-0.2 rounded text-[10px] font-mono shrink-0"
                  style={{ backgroundColor: 'var(--bg)', color: 'var(--muted)' }}
                >
                  {summary.branch}
                </span>
              )}

              {conflicts > 0 ? (
                <span
                  className="px-1.5 py-0.2 rounded-full text-[10px] font-mono font-bold text-white shrink-0"
                  style={{ backgroundColor: 'var(--err)' }}
                  title={`${conflicts} file xung đột`}
                >
                  !{conflicts}
                </span>
              ) : (
                (summary?.dirtyCount ?? 0) > 0 && (
                  <span
                    className="px-1.5 py-0.2 rounded-full text-[10px] font-mono font-semibold shrink-0"
                    style={{ backgroundColor: 'rgba(245,158,11,0.16)', color: 'var(--warn)' }}
                    title={`${summary?.dirtyCount} thay đổi chưa commit`}
                  >
                    {summary?.dirtyCount}
                  </span>
                )
              )}

              {((summary?.ahead ?? 0) > 0 || (summary?.behind ?? 0) > 0) && (
                <span className="text-[10px] font-mono shrink-0" style={{ color: 'var(--info)' }}>
                  {summary?.ahead ? `↑${summary.ahead}` : ''}
                  {summary?.behind ? `↓${summary.behind}` : ''}
                </span>
              )}

              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation()
                  closeRepoTab(dir)
                }}
                className="p-0.5 rounded opacity-60 hover:opacity-100 hover:bg-red-500/20 hover:text-red-400 cursor-pointer shrink-0"
                title="Đóng tab repository này"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
          )
        })}

        {/* + Mở Repo dropdown */}
        <div className="relative shrink-0">
          <button
            ref={addBtnRef}
            type="button"
            data-git-add-repo-btn="true"
            onClick={() => setAddOpen((o) => !o)}
            className="flex items-center gap-1 px-2 py-1 rounded-md border btn-ghost cursor-pointer"
            style={{ borderColor: 'var(--border)', color: 'var(--muted)', backgroundColor: 'var(--surface)' }}
            title="Mở thêm Git repository vào tab"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>Mở Repo</span>
          </button>

          {addOpen && addPos && (
            <div
              ref={addMenuRef}
              className="fixed w-72 rounded-xl border shadow-2xl p-1.5 z-[120] space-y-1 text-xs"
              style={{
                top: `${addPos.top}px`,
                left: `${addPos.left}px`,
                backgroundColor: 'var(--surface-elevated)',
                borderColor: 'var(--border)',
                color: 'var(--text)'
              }}
            >
              <button
                type="button"
                onClick={() => {
                  setAddOpen(false)
                  void addWorkspace().then((ws) => {
                    if (ws) openRepoTab(ws.path, true)
                  })
                }}
                className="w-full flex items-center gap-2 px-2.5 py-2 rounded-lg text-left font-medium btn-ghost cursor-pointer"
                style={{ color: 'var(--accent)' }}
              >
                <FolderPlus className="w-3.5 h-3.5 shrink-0" />
                <span>Chọn thư mục Git mới…</span>
              </button>

              {availableWorkspaces.length > 0 && (
                <>
                  <div
                    className="px-2.5 pt-1.5 pb-0.5 text-[10px] font-semibold uppercase tracking-wide border-t"
                    style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                  >
                    Workspace đã lưu
                  </div>
                  <div className="max-h-56 overflow-y-auto space-y-0.5">
                    {availableWorkspaces.map((w) => (
                      <button
                        key={w.id}
                        type="button"
                        onClick={() => {
                          setAddOpen(false)
                          openRepoTab(w.path, true)
                        }}
                        className="w-full px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                      >
                        <div className="font-medium truncate">{w.name}</div>
                        <div className="text-[10.5px] font-mono truncate" style={{ color: 'var(--muted)' }}>
                          {w.path}
                        </div>
                      </button>
                    ))}
                  </div>
                </>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Right: Split Dual-Repo + Reset Layout */}
      <div className="flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          data-git-split-btn="true"
          disabled={openRepoDirs.length === 0 && workspaces.length === 0}
          onClick={toggleSplit}
          className="flex items-center gap-1 px-2.5 py-1 rounded-md border btn-ghost cursor-pointer disabled:opacity-45"
          style={{
            backgroundColor: splitRepoDir ? 'var(--accent-soft)' : 'var(--surface)',
            borderColor: splitRepoDir ? 'var(--accent)' : 'var(--border)',
            color: splitRepoDir ? 'var(--accent)' : 'var(--text)'
          }}
          title="Bật / Tắt chế độ làm việc song song 2 Git repository cùng lúc"
        >
          <Columns2 className="w-3.5 h-3.5" />
          <span>{splitRepoDir ? 'Đang chia đôi' : 'Chia đôi'}</span>
        </button>

        <button
          type="button"
          onClick={() => resetLayout()}
          className="p-1 rounded-md border btn-ghost cursor-pointer"
          style={{ borderColor: 'var(--border)', color: 'var(--muted)', backgroundColor: 'var(--surface)' }}
          title="Đặt lại kích thước mặc định cho tất cả thẻ/panel Git"
        >
          <RotateCcw className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  )
}
