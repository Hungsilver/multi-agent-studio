import { useCallback, useEffect, useMemo, useState } from 'react'
import {
  AlertTriangle,
  ArrowDownToLine,
  ArrowUpFromLine,
  Code2,
  Download,
  FolderGit2,
  FolderPlus,
  GitBranch,
  GitCommit,
  RefreshCw,
  Search,
  Sparkles
} from 'lucide-react'
import { openInVsCodeWithToast } from '../../lib/os-actions'
import type { RepoOperationState, RepoSummary } from '@shared/types/git'
import { normalizeGitDirKey, useGitStore } from '../../stores/useGitStore'
import { useSettingsStore } from '../../stores/useSettingsStore'

type OverviewFilter = 'all' | 'dirty' | 'sync' | 'conflict'

function folderName(dir: string): string {
  const parts = dir.replace(/[\\/]+$/, '').split(/[\\/]/)
  return parts[parts.length - 1] || dir
}

interface RepoStatus {
  summary?: RepoSummary
  opState?: RepoOperationState
}

interface GitMultiRepoOverviewProps {
  /** Mở repo trong một tab Git (và rời màn tổng quan). */
  onOpenRepo: (dir: string) => void
}

export function GitMultiRepoOverview({ onOpenRepo }: GitMultiRepoOverviewProps): React.JSX.Element {
  const workspaces = useSettingsStore((s) => s.workspaces)
  const addWorkspace = useSettingsStore((s) => s.addWorkspace)
  const showToast = useSettingsStore((s) => s.showToast)

  const gitTabs = useGitStore((s) => s.gitTabs)
  const gitAiConfig = useGitStore((s) => s.gitAiConfig)
  const [reposByDir, setReposByDir] = useState<Record<string, RepoStatus>>({})

  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState<OverviewFilter>('all')
  const [busyAll, setBusyAll] = useState(false)
  const [busyByDir, setBusyByDir] = useState<Record<string, string>>({})

  const openRepoDirs = useMemo(() => gitTabs.map((t) => t.repoDir), [gitTabs])
  const allDirs = useMemo(() => {
    const map = new Map<string, string>()
    for (const d of openRepoDirs) map.set(normalizeGitDirKey(d), d)
    for (const w of workspaces) {
      const k = normalizeGitDirKey(w.path)
      if (!map.has(k)) map.set(k, w.path)
    }
    return Array.from(map.values())
  }, [openRepoDirs, workspaces])

  const refreshRepo = useCallback(async (dir: string): Promise<void> => {
    const api = window.workspaceApi
    const summary = await api.getRepoSummary(dir, true).catch(() => undefined)
    const opState = summary?.isRepo ? await api.getRepoOperationState(dir).catch(() => undefined) : undefined
    setReposByDir((prev) => ({ ...prev, [normalizeGitDirKey(dir)]: { summary, opState } }))
  }, [])

  const refreshAllRepoSummaries = useCallback(
    async (dirs: string[]): Promise<void> => {
      await Promise.all(dirs.map((d) => refreshRepo(d)))
    },
    [refreshRepo]
  )

  useEffect(() => {
    if (allDirs.length > 0) {
      void refreshAllRepoSummaries(allDirs)
    }
  }, [allDirs, refreshAllRepoSummaries])

  const filteredDirs = useMemo(() => {
    const q = query.trim().toLowerCase()
    return allDirs.filter((dir) => {
      const k = normalizeGitDirKey(dir)
      const repo = reposByDir[k]
      const s = repo?.summary
      const conflicts = repo?.opState?.conflictCount ?? 0
      if (q) {
        const hay = `${folderName(dir)} ${dir} ${s?.branch ?? ''}`.toLowerCase()
        if (!hay.includes(q)) return false
      }
      if (filter === 'dirty') return (s?.dirtyCount ?? 0) > 0
      if (filter === 'sync') return (s?.ahead ?? 0) > 0 || (s?.behind ?? 0) > 0
      if (filter === 'conflict') return conflicts > 0
      return true
    })
  }, [allDirs, reposByDir, query, filter])

  const setDirBusy = (dir: string, label: string | null): void => {
    const k = normalizeGitDirKey(dir)
    setBusyByDir((prev) => {
      const next = { ...prev }
      if (label) next[k] = label
      else delete next[k]
      return next
    })
  }

  const handleFetchAllRepos = async (): Promise<void> => {
    setBusyAll(true)
    let ok = 0
    let fail = 0
    for (const dir of allDirs) {
      try {
        await window.workspaceApi.fetchAllRemotes(dir, true)
        ok++
      } catch {
        fail++
      }
    }
    await refreshAllRepoSummaries(allDirs)
    setBusyAll(false)
    showToast(`Đã fetch ${ok}/${allDirs.length} repository${fail > 0 ? ` (${fail} lỗi)` : ''}.`, fail > 0 ? 'info' : 'ok')
  }

  const handleAutoCommitRepo = async (dir: string): Promise<void> => {
    setDirBusy(dir, 'commit')
    try {
      const changes = await window.workspaceApi.getWorkingChanges(dir)
      if (changes.length === 0) {
        showToast(`${folderName(dir)}: Working tree sạch!`, 'info')
        return
      }
      if (!changes.some((c) => c.staged)) {
        await window.workspaceApi.stageFiles(dir, [], true, true)
      }
      const gen = await window.workspaceApi.aiGenerateCommitMessage(dir, {
        provider: gitAiConfig.provider === 'auto' ? undefined : gitAiConfig.provider,
        model: gitAiConfig.model || undefined,
        style: gitAiConfig.commitStyle,
        language: gitAiConfig.commitLanguage,
        fallbackToWorking: true
      })
      await window.workspaceApi.commitChanges(dir, gen.fullMessage)
      await refreshRepo(dir)
      showToast(`${folderName(dir)} · Đã Auto Commit: ${gen.subject}`, 'ok')
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Auto Commit thất bại', 'err')
    } finally {
      setDirBusy(dir, null)
    }
  }

  const handleQuickOp = async (dir: string, op: 'fetch' | 'pull' | 'push'): Promise<void> => {
    setDirBusy(dir, op)
    try {
      if (op === 'fetch') {
        const msg = await window.workspaceApi.fetchAllRemotes(dir, true)
        showToast(`${folderName(dir)}: ${msg}`, 'ok')
      } else if (op === 'pull') {
        const res = await window.workspaceApi.pullCurrentBranch(dir, { rebase: false })
        showToast(`${folderName(dir)}: ${res.message}`, res.ok ? 'ok' : 'err')
        if (!res.ok) onOpenRepo(dir)
      } else {
        const msg = await window.workspaceApi.pushCurrentBranch(dir, {})
        showToast(`${folderName(dir)}: ${msg}`, 'ok')
      }
      await refreshRepo(dir)
    } catch (err) {
      showToast(`${folderName(dir)}: ${err instanceof Error ? err.message : 'Thao tác thất bại'}`, 'err')
    } finally {
      setDirBusy(dir, null)
    }
  }

  return (
    <div data-git-overview="true" className="flex-1 flex flex-col min-h-0 overflow-hidden" style={{ backgroundColor: 'var(--bg)' }}>
      {/* Header Toolbar */}
      <div
        className="px-4 py-3 border-b flex flex-wrap items-center justify-between gap-3 shrink-0"
        style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
      >
        <div className="flex items-center gap-2.5">
          <FolderGit2 className="glass-icon w-4 h-4" style={{ color: 'var(--accent)' }} />
          <div>
            <div className="text-sm font-semibold">Quản lý nhiều Git Repository ({allDirs.length})</div>
            <div className="text-[11px]" style={{ color: 'var(--muted)' }}>
              Theo dõi nhánh, thay đổi chưa commit và đồng bộ remote của mọi repo cùng lúc
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2 text-xs">
          <button
            type="button"
            onClick={() =>
              void addWorkspace().then((ws) => {
                if (ws) onOpenRepo(ws.path)
              })
            }
            className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border btn-ghost cursor-pointer"
            style={{ borderColor: 'var(--border)' }}
          >
            <FolderPlus className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
            <span>Thêm Repo</span>
          </button>

          <button
            type="button"
            disabled={busyAll || allDirs.length === 0}
            onClick={() => void handleFetchAllRepos()}
            className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
            style={{ borderColor: 'var(--border)' }}
          >
            <Download className="w-3.5 h-3.5" />
            <span>{busyAll ? 'Đang Fetch…' : 'Fetch tất cả (--prune)'}</span>
          </button>

          <button
            type="button"
            disabled={busyAll || allDirs.length === 0}
            onClick={() => {
              setBusyAll(true)
              void refreshAllRepoSummaries(allDirs).finally(() => setBusyAll(false))
            }}
            className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
            style={{ borderColor: 'var(--border)' }}
          >
            <RefreshCw className={`w-3.5 h-3.5 ${busyAll ? 'animate-spin' : ''}`} />
            <span>Làm mới tất cả</span>
          </button>
        </div>
      </div>

      {/* Filter Bar */}
      <div
        className="px-4 py-2 border-b flex flex-wrap items-center justify-between gap-2 text-xs shrink-0"
        style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)' }}
      >
        <div
          className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg border w-72"
          style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
        >
          <Search className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--muted)' }} />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Tìm theo tên repo, đường dẫn, nhánh..."
            className="w-full bg-transparent outline-none text-xs"
            style={{ color: 'var(--text)' }}
          />
        </div>

        <div className="flex items-center gap-1">
          {(
            [
              ['all', 'Tất cả'],
              ['dirty', 'Có thay đổi'],
              ['sync', 'Chưa Push / Pull'],
              ['conflict', 'Đang xung đột']
            ] as Array<[OverviewFilter, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => setFilter(id)}
              className="px-2.5 py-1 rounded-lg font-medium cursor-pointer transition-colors"
              style={{
                backgroundColor: filter === id ? 'var(--accent-soft)' : 'transparent',
                color: filter === id ? 'var(--accent)' : 'var(--muted)'
              }}
            >
              {label}
            </button>
          ))}
        </div>
      </div>

      {/* Repository Cards Grid */}
      <div className="flex-1 overflow-y-auto p-4">
        {filteredDirs.length === 0 ? (
          <div className="h-48 flex flex-col items-center justify-center text-xs gap-2" style={{ color: 'var(--muted)' }}>
            <FolderGit2 className="w-8 h-8 opacity-40" />
            <span>Không có repository nào khớp bộ lọc hiện tại.</span>
          </div>
        ) : (
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-3 max-w-6xl mx-auto">
            {filteredDirs.map((dir) => {
              const k = normalizeGitDirKey(dir)
              const repo = reposByDir[k]
              const summary = repo?.summary
              const conflicts = repo?.opState?.conflictCount ?? 0
              const op = busyByDir[k]

              return (
                <div
                  key={k}
                  data-git-overview-card={folderName(dir)}
                  className="p-3.5 rounded-xl border glass-card flex flex-col gap-2.5 text-xs transition-colors"
                  style={{
                    backgroundColor: 'var(--glass)',
                    borderColor: conflicts > 0 ? 'var(--err)' : 'var(--border)'
                  }}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <FolderGit2 className="w-4 h-4 shrink-0" style={{ color: 'var(--accent)' }} />
                        <span className="font-semibold text-sm truncate">{folderName(dir)}</span>
                        {summary?.isRepo && (
                          <span
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border font-mono text-[11px]"
                            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
                          >
                            <GitBranch className="w-3 h-3" style={{ color: 'var(--accent)' }} />
                            {summary.branch}
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] font-mono truncate mt-0.5" style={{ color: 'var(--muted)' }} title={dir}>
                        {dir}
                      </div>
                    </div>

                    <div className="flex items-center gap-1 shrink-0">
                      {conflicts > 0 && (
                        <span
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10.5px] font-semibold text-white"
                          style={{ backgroundColor: 'var(--err-fill)' }}
                        >
                          <AlertTriangle className="w-3 h-3" />
                          {conflicts} conflict
                        </span>
                      )}
                      {summary && summary.dirtyCount > 0 && (
                        <span
                          className="px-2 py-0.5 rounded-full text-[10.5px] font-mono font-semibold"
                          style={{ backgroundColor: 'rgba(245,158,11,0.16)', color: 'var(--warn)' }}
                        >
                          {summary.dirtyCount} thay đổi
                        </span>
                      )}
                      {summary && (summary.ahead > 0 || summary.behind > 0) && (
                        <span
                          className="px-2 py-0.5 rounded-full text-[10.5px] font-mono"
                          style={{ backgroundColor: 'var(--accent-soft)', color: 'var(--accent)' }}
                        >
                          {summary.ahead > 0 ? `↑${summary.ahead} ` : ''}
                          {summary.behind > 0 ? `↓${summary.behind}` : ''}
                        </span>
                      )}
                      {summary?.isRepo && summary.dirtyCount === 0 && conflicts === 0 && (
                        <span
                          className="px-2 py-0.5 rounded-full text-[10.5px]"
                          style={{ backgroundColor: 'rgba(16,163,127,0.14)', color: 'var(--ok)' }}
                        >
                          Sạch
                        </span>
                      )}
                    </div>
                  </div>

                  {summary?.headCommit ? (
                    <div
                      className="px-2.5 py-1.5 rounded-lg border flex items-center justify-between gap-2 text-[11px]"
                      style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--muted)' }}
                    >
                      <span className="flex items-center gap-1.5 min-w-0 truncate">
                        <GitCommit className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--accent)' }} />
                        <span className="font-mono shrink-0">{summary.headCommit.shortHash}</span>
                        <span className="truncate" style={{ color: 'var(--text)' }}>
                          {summary.headCommit.subject}
                        </span>
                      </span>
                      <span className="shrink-0 text-[10.5px]">{summary.headCommit.author}</span>
                    </div>
                  ) : (
                    <div className="text-[11px]" style={{ color: 'var(--muted)' }}>
                      {summary && !summary.isRepo ? 'Thư mục này chưa khởi tạo Git.' : 'Đang tải thông tin repository…'}
                    </div>
                  )}

                  {/* Quick Repo Actions */}
                  <div className="flex flex-wrap items-center justify-between gap-1.5 pt-1 border-t" style={{ borderColor: 'var(--border)' }}>
                    <div className="flex flex-wrap items-center gap-1">
                      <button
                        type="button"
                        onClick={() => onOpenRepo(dir)}
                        className="px-2.5 py-1 rounded-lg font-semibold text-white glass-primary cursor-pointer"
                        style={{ backgroundColor: 'var(--accent-fill)' }}
                      >
                        Mở Tab
                      </button>
                    </div>

                    <div className="flex flex-wrap items-center gap-1">
                      <button
                        type="button"
                        disabled={Boolean(op)}
                        onClick={() => void handleQuickOp(dir, 'fetch')}
                        className="p-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-45"
                        style={{ borderColor: 'var(--border)' }}
                        title="Fetch remote (--prune)"
                      >
                        <Download className="w-3.5 h-3.5" />
                      </button>
                      <button
                        type="button"
                        disabled={Boolean(op)}
                        onClick={() => void handleQuickOp(dir, 'pull')}
                        className="p-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-45"
                        style={{ borderColor: 'var(--border)' }}
                        title="Pull nhánh hiện tại"
                      >
                        <ArrowDownToLine className="w-3.5 h-3.5" />
                      </button>
                      <button
                        type="button"
                        disabled={Boolean(op)}
                        onClick={() => void handleQuickOp(dir, 'push')}
                        className="p-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-45"
                        style={{ borderColor: 'var(--border)' }}
                        title="Push nhánh hiện tại"
                      >
                        <ArrowUpFromLine className="w-3.5 h-3.5" />
                      </button>
                      {(summary?.dirtyCount ?? 0) > 0 && conflicts === 0 && (
                        <button
                          type="button"
                          disabled={Boolean(op)}
                          onClick={() => void handleAutoCommitRepo(dir)}
                          className="flex items-center gap-1 px-2 py-1 rounded-lg border btn-ghost cursor-pointer disabled:opacity-45"
                          style={{ borderColor: 'var(--ok)', color: 'var(--ok)' }}
                          title="Tự động Stage, sinh commit message & Commit nhanh"
                        >
                          <Sparkles className="w-3 h-3" />
                          <span>{op === 'commit' ? 'Đang commit…' : 'Auto Commit'}</span>
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => void openInVsCodeWithToast(dir)}
                        className="p-1.5 rounded-lg border btn-ghost cursor-pointer"
                        style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                        title="Mở bằng VS Code"
                      >
                        <Code2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                </div>
              )
            })}
          </div>
        )}
      </div>
    </div>
  )
}
