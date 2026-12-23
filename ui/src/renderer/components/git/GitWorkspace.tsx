import { useCallback, useEffect, useRef, useState } from 'react'
import {
  Archive,
  ArrowDownToLine,
  ArrowUpFromLine,
  Code2,
  Download,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  GitBranch,
  GitMerge,
  Globe,
  RefreshCw,
  Send,
  Sparkles,
  Tag,
  TerminalSquare
} from 'lucide-react'
import { PROVIDERS } from '@shared/constants/providers'
import { THEMES } from '@shared/constants/themes'
import type {
  AiCommitPlanResult,
  AiGenerateCommitResult,
  CommitNode,
  FileChange,
  MergeWorktreeResult
} from '@shared/types/git'
import { openInExplorerWithToast, openInVsCodeWithToast } from '../../lib/os-actions'
import { removeWorktreeWithConfirm } from '../../lib/worktree-actions'
import { useAiStore } from '../../stores/useAiStore'
import {
  createEmptyGitTabState,
  useGitStore
} from '../../stores/useGitStore'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { useTerminalStore } from '../../stores/useTerminalStore'
import { useWorkspaceTabsStore } from '../../stores/useWorkspaceTabsStore'
import {
  AiCommitPreviewModal,
  AiSplitCommitModal,
  GitAiSettingsPopover
} from './AiCommitModals'
import {
  CloneRepoModal,
  ConfirmDialog,
  CreateBranchModal,
  CreateTagModal,
  MergeBranchModal,
  PullPushModal,
  RemotesModal,
  RenameBranchModal,
  ResetCommitModal,
  SaveStashModal
} from './GitDialogs'
import { GitHistoryView } from './GitHistoryView'
import { GitSidebar } from './GitSidebar'
import { GitTabBar } from './GitTabBar'
import { GitMultiRepoOverview } from './GitMultiRepoOverview'
import { ResizeHandle } from '../common/ResizeHandle'
import { DEFAULT_GIT_LAYOUT, useGitLayoutStore } from '../../stores/useGitLayoutStore'
import { GitWorkingCopyView } from './GitWorkingCopyView'
import { MergeConflictModal } from './MergeConflictModal'

interface ConfirmModalState {
  title: string
  message: string
  confirmLabel?: string
  danger?: boolean
  secondaryLabel?: string
  onSecondary?: () => void | Promise<void>
  onConfirm: () => void | Promise<void>
}

function samePath(a: string, b: string): boolean {
  const key = (p: string): string => p.replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase()
  return key(a) === key(b)
}

export function GitWorkspace({
  initialDir,
  visible = true
}: {
  initialDir?: string
  visible?: boolean
} = {}): React.JSX.Element {
  const workspaces = useSettingsStore((s) => s.workspaces)
  const addWorkspace = useSettingsStore((s) => s.addWorkspace)
  const cliStatuses = useSettingsStore((s) => s.cliStatuses)
  const themeName = useSettingsStore((s) => s.settings.theme)
  const showToast = useSettingsStore((s) => s.showToast)
  const setAppNavTab = useSettingsStore((s) => s.setActiveTab)

  const activeSession = useAiStore((s) => s.activeDetail?.session)
  const sendPrompt = useAiStore((s) => s.sendPrompt)
  const openShellTab = useTerminalStore((s) => s.openShellTab)
  const openToolTab = useWorkspaceTabsStore((s) => s.openToolTab)

  const gitTabs = useGitStore((s) => s.gitTabs)
  const activeGitTabId = useGitStore((s) => s.activeGitTabId)
  const closedGitTabs = useGitStore((s) => s.closedGitTabs)
  const tabStates = useGitStore((s) => s.tabStates)
  const gitAiConfig = useGitStore((s) => s.gitAiConfig)
  const recentCommitMessages = useGitStore((s) => s.recentCommitMessages)
  const aiProgressByJobId = useGitStore((s) => s.aiProgressByJobId)

  const openGitTab = useGitStore((s) => s.openGitTab)
  const closeGitTab = useGitStore((s) => s.closeGitTab)
  const reopenClosedGitTab = useGitStore((s) => s.reopenClosedGitTab)
  const closeOtherGitTabs = useGitStore((s) => s.closeOtherGitTabs)
  const closeGitTabsToRight = useGitStore((s) => s.closeGitTabsToRight)
  const togglePinGitTab = useGitStore((s) => s.togglePinGitTab)
  const reorderGitTabs = useGitStore((s) => s.reorderGitTabs)
  const duplicateGitTab = useGitStore((s) => s.duplicateGitTab)
  const setActiveGitTab = useGitStore((s) => s.setActiveGitTab)
  const setTabSubView = useGitStore((s) => s.setTabSubView)
  const patchTabState = useGitStore((s) => s.patchTabState)
  const refreshTabRepo = useGitStore((s) => s.refreshTabRepo)
  const refreshAllTabSummaries = useGitStore((s) => s.refreshAllTabSummaries)
  const setTabGraphQuery = useGitStore((s) => s.setTabGraphQuery)
  const selectTabCommit = useGitStore((s) => s.selectTabCommit)
  const compareTabCommit = useGitStore((s) => s.compareTabCommit)
  const clearTabCompare = useGitStore((s) => s.clearTabCompare)
  const openTabCommitFileDiff = useGitStore((s) => s.openTabCommitFileDiff)
  const openTabCommitRangeFileDiff = useGitStore((s) => s.openTabCommitRangeFileDiff)
  const openTabWorkingDiff = useGitStore((s) => s.openTabWorkingDiff)
  const openTabStashDiff = useGitStore((s) => s.openTabStashDiff)
  const clearTabStashDiff = useGitStore((s) => s.clearTabStashDiff)
  const loadTabReflog = useGitStore((s) => s.loadTabReflog)
  const pushRecentCommitMessage = useGitStore((s) => s.pushRecentCommitMessage)
  const updateGitAiConfig = useGitStore((s) => s.updateGitAiConfig)

  const [overviewOpen, setOverviewOpen] = useState(false)
  const sidebarWidth = useGitLayoutStore((s) => s.layout.sidebarWidth)
  const updateLayout = useGitLayoutStore((s) => s.updateLayout)
  const [aiSettingsOpen, setAiSettingsOpen] = useState(false)
  const aiSettingsRef = useRef<HTMLDivElement | null>(null)

  // Modal states
  const [createBranchTarget, setCreateBranchTarget] = useState<string | null>(null)
  const [renameBranchTarget, setRenameBranchTarget] = useState<string | null>(null)
  const [mergeModalOpen, setMergeModalOpen] = useState(false)
  const [stashModalOpen, setStashModalOpen] = useState(false)
  const [tagTarget, setTagTarget] = useState<string | null>(null)
  const [resetTarget, setResetTarget] = useState<CommitNode | null>(null)
  const [pullPushMode, setPullPushMode] = useState<'pull' | 'push' | null>(null)
  const [remotesModalOpen, setRemotesModalOpen] = useState(false)
  const [cloneModalOpen, setCloneModalOpen] = useState(false)
  const [confirmState, setConfirmState] = useState<ConfirmModalState | null>(null)
  const [conflictModal, setConflictModal] = useState<{
    result: MergeWorktreeResult
    autoRunAll: boolean
  } | null>(null)
  const [aiPreviewState, setAiPreviewState] = useState<{
    result: AiGenerateCommitResult
    files: FileChange[]
    needsStageAll: boolean
  } | null>(null)
  const [aiSplitPlan, setAiSplitPlan] = useState<AiCommitPlanResult | null>(null)

  const isDark = THEMES[themeName]?.isDark ?? true

  // Bootstrap initial tab if none open yet
  useEffect(() => {
    if (initialDir) {
      openGitTab(initialDir, { focus: true })
      return
    }
    if (gitTabs.length === 0) {
      const seedDir = activeSession?.worktreePath || activeSession?.workspacePath || workspaces[0]?.path
      if (seedDir) {
        openGitTab(seedDir, { focus: true })
      }
    }
  }, [initialDir, gitTabs.length, activeSession?.worktreePath, activeSession?.workspacePath, workspaces, openGitTab])

  const activeTab = gitTabs.find((t) => t.id === activeGitTabId) ?? gitTabs[0] ?? null
  const activeTabId = activeTab?.id ?? ''
  const repoDir = activeTab?.repoDir ?? ''
  const subView = activeTab?.activeSubView ?? 'status'
  const tabState = (activeTab ? tabStates[activeTab.id] : undefined) ?? createEmptyGitTabState()

  const {
    summary,
    changes,
    branches,
    remotes,
    worktrees,
    stashes,
    reflog,
    opState,
    commits,
    graphQuery,
    selectedCommit,
    compareCommit,
    commitDetail,
    commitRangeDiff,
    commitFileDiff,
    selectedStashDiff,
    activeDiff,
    selectedFile,
    selectedFilePaths,
    diffMode,
    fileTreeMode,
    commitDraft,
    amend,
    pushAfter,
    loading,
    fetching,
    activeAiJobId
  } = tabState

  const conflictCount = opState?.conflictCount ?? changes.filter((c) => c.code === 'U').length

  useEffect(() => {
    if (visible && activeTabId && repoDir) {
      void refreshTabRepo(activeTabId)
    }
  }, [visible, activeTabId, repoDir, refreshTabRepo])

  useEffect(() => {
    if (visible && activeTabId && subView === 'history' && commits.length > 0 && !selectedCommit && !selectedStashDiff) {
      void selectTabCommit(activeTabId, commits[0])
    }
  }, [visible, activeTabId, subView, commits, selectedCommit, selectedStashDiff, selectTabCommit])

  useEffect(() => {
    if (visible && activeTabId && subView === 'reflog' && repoDir) {
      void loadTabReflog(activeTabId)
    }
  }, [visible, activeTabId, subView, repoDir, loadTabReflog])

  // Refresh active tab + all tab summary badges on window focus
  useEffect(() => {
    if (!visible) return
    let timer: ReturnType<typeof setTimeout> | null = null
    const onFocus = (): void => {
      if (timer) clearTimeout(timer)
      timer = setTimeout(() => {
        if (activeTabId) void refreshTabRepo(activeTabId)
        void refreshAllTabSummaries()
      }, 300)
    }
    window.addEventListener('focus', onFocus)
    return () => {
      if (timer) clearTimeout(timer)
      window.removeEventListener('focus', onFocus)
    }
  }, [visible, activeTabId, refreshTabRepo, refreshAllTabSummaries])

  // Close AI settings popover on outside click
  useEffect(() => {
    if (!aiSettingsOpen) return
    const onDown = (e: MouseEvent): void => {
      if (aiSettingsRef.current && !aiSettingsRef.current.contains(e.target as Node)) {
        setAiSettingsOpen(false)
      }
    }
    document.addEventListener('mousedown', onDown)
    return () => document.removeEventListener('mousedown', onDown)
  }, [aiSettingsOpen])

  // Keyboard shortcuts when Git Studio is visible
  useEffect(() => {
    if (!visible) return
    const onKeyDown = (e: KeyboardEvent): void => {
      const target = e.target as HTMLElement | null
      const inEditable =
        target?.tagName === 'INPUT' || target?.tagName === 'TEXTAREA' || target?.isContentEditable

      if (e.key === 'F5' && activeTabId) {
        e.preventDefault()
        void refreshTabRepo(activeTabId)
        return
      }

      const mod = e.ctrlKey || e.metaKey
      if (!mod) return
      const key = e.key.toLowerCase()

      if (key === 't' && e.shiftKey) {
        e.preventDefault()
        const restored = reopenClosedGitTab()
        if (restored) void refreshTabRepo(restored.id)
        return
      }
      if (key === 't' && !e.shiftKey && !inEditable) {
        e.preventDefault()
        const btn = document.querySelector('[data-git-new-tab-btn="true"]') as HTMLButtonElement | null
        btn?.click()
        return
      }
      if (key === 'w' && !e.shiftKey && activeTab && !activeTab.pinned) {
        e.preventDefault()
        closeGitTab(activeTab.id)
        return
      }
      if (e.key === 'Tab' && gitTabs.length > 1) {
        e.preventDefault()
        const curIdx = gitTabs.findIndex((t) => t.id === activeTabId)
        const dir = e.shiftKey ? -1 : 1
        const next = gitTabs[(curIdx + dir + gitTabs.length) % gitTabs.length]
        if (next) setActiveGitTab(next.id)
        return
      }
      if (/^[1-9]$/.test(key) && !e.shiftKey && !e.altKey) {
        const idx = Number(key) - 1
        if (gitTabs[idx]) {
          e.preventDefault()
          setActiveGitTab(gitTabs[idx].id)
        }
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [
    visible,
    activeTabId,
    activeTab,
    gitTabs,
    refreshTabRepo,
    reopenClosedGitTab,
    closeGitTab,
    setActiveGitTab
  ])

  const openConflictModalForRepo = useCallback(
    async (sourceBranch: string, message: string, autoRunAll = false): Promise<void> => {
      if (!repoDir) return
      const st = await window.workspaceApi.getMergeConflictStatus(repoDir)
      setConflictModal({
        autoRunAll,
        result: {
          status: 'conflict',
          message,
          repoRoot: summary?.root || repoDir,
          sourceBranch,
          targetBranch: summary?.branch || 'HEAD',
          conflicts: st.conflicts
        }
      })
    },
    [repoDir, summary?.root, summary?.branch]
  )

  const runAction = async (fn: () => Promise<string | void>): Promise<void> => {
    if (!activeTabId) return
    try {
      const msg = await fn()
      await refreshTabRepo(activeTabId)
      if (msg) showToast(msg, 'ok')
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Thao tác Git thất bại', 'err')
    }
  }

  const handleSwitchBranch = async (name: string, isRemote: boolean): Promise<void> => {
    if (!repoDir || !activeTabId) return
    try {
      const msg = await window.workspaceApi.switchBranch(repoDir, name, isRemote, false)
      await refreshTabRepo(activeTabId)
      showToast(msg, 'ok')
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Đổi nhánh thất bại'
      if (/thay đổi chưa commit|chưa commit/i.test(msg)) {
        setConfirmState({
          title: `Chuyển sang nhánh "${name}"`,
          message:
            'Working copy hiện đang có thay đổi chưa commit. Bạn có muốn tự động Stash trước, chuyển nhánh rồi Pop lại không?',
          confirmLabel: 'Tự động Stash & Chuyển nhánh',
          onConfirm: async () => {
            setConfirmState(null)
            await runAction(() => window.workspaceApi.switchBranch(repoDir, name, isRemote, true))
          }
        })
      } else {
        showToast(msg, 'err')
      }
    }
  }

  const handleApplyStash = async (ref: string, pop: boolean): Promise<void> => {
    if (!repoDir || !activeTabId) return
    try {
      const res = await window.workspaceApi.applyOrPopGitStash(repoDir, ref, pop)
      clearTabStashDiff(activeTabId)
      await refreshTabRepo(activeTabId)
      if (!res.ok && res.conflicts?.length) {
        await openConflictModalForRepo(ref, res.message)
      } else {
        showToast(res.message, 'ok')
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Lỗi thao tác Stash', 'err')
    }
  }

  const executeCommit = async (
    message: string,
    opts: { amend: boolean; pushAfter: boolean; stageAll?: boolean }
  ): Promise<boolean> => {
    if (!repoDir || !activeTabId) return false
    let msg: string
    try {
      if (opts.stageAll) {
        await window.workspaceApi.stageFiles(repoDir, [], true, true)
      }
      msg = await window.workspaceApi.commitChanges(repoDir, message, { amend: opts.amend })
      pushRecentCommitMessage(message)
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Commit thất bại', 'err')
      return false
    }

    if (opts.pushAfter) {
      try {
        await window.workspaceApi.pushCurrentBranch(repoDir, { forceWithLease: opts.amend })
        await refreshTabRepo(activeTabId)
        showToast(`${msg} & đã Push!`, 'ok')
      } catch (err) {
        await refreshTabRepo(activeTabId)
        showToast(`${msg}, nhưng Push lỗi: ${err instanceof Error ? err.message : 'Không rõ lỗi'}`, 'err')
      }
      return true
    }
    await refreshTabRepo(activeTabId)
    showToast(msg, 'ok')
    return true
  }

  const buildAiCommitRequest = (jobId: string, fallbackToWorking: boolean) => ({
    provider: gitAiConfig.provider === 'auto' ? undefined : gitAiConfig.provider,
    model: gitAiConfig.model || undefined,
    style: gitAiConfig.commitStyle,
    language: gitAiConfig.commitLanguage,
    fallbackToWorking,
    jobId
  })

  const handleAiGenerateMessage = async (): Promise<void> => {
    if (!repoDir || !activeTabId) return
    const jobId = `git-msg-${Date.now()}`
    patchTabState(activeTabId, { activeAiJobId: jobId })
    try {
      const res = await window.workspaceApi.aiGenerateCommitMessage(repoDir, buildAiCommitRequest(jobId, true))
      patchTabState(activeTabId, { commitDraft: res.fullMessage })
      showToast(
        `AI (${res.provider.toUpperCase()}) đã viết xong commit message (${res.source === 'staged' ? 'từ Staged' : 'từ Working copy'}).`,
        'ok'
      )
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không tạo được commit message bằng AI', 'err')
    } finally {
      patchTabState(activeTabId, { activeAiJobId: null })
    }
  }

  const handleAiAutoCommit = async (): Promise<void> => {
    if (!repoDir || !activeTabId) return
    const stagedList = changes.filter((c) => c.staged)
    const needsStageAll = stagedList.length === 0
    const targetFiles = needsStageAll ? changes : stagedList
    if (targetFiles.length === 0) {
      showToast('Không có file thay đổi nào để Auto Commit.', 'info')
      return
    }

    const jobId = `git-autocommit-${Date.now()}`
    patchTabState(activeTabId, { activeAiJobId: jobId })
    try {
      const res = await window.workspaceApi.aiGenerateCommitMessage(repoDir, buildAiCommitRequest(jobId, true))
      if (gitAiConfig.previewBeforeAutoCommit) {
        setAiPreviewState({ result: res, files: targetFiles, needsStageAll })
      } else {
        await executeCommit(res.fullMessage, {
          amend: false,
          pushAfter,
          stageAll: needsStageAll
        })
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'AI Auto Commit thất bại', 'err')
    } finally {
      patchTabState(activeTabId, { activeAiJobId: null })
    }
  }

  const handleAiSplitCommit = async (): Promise<void> => {
    if (!repoDir || !activeTabId) return
    const jobId = `git-split-${Date.now()}`
    patchTabState(activeTabId, { activeAiJobId: jobId })
    try {
      const plan = await window.workspaceApi.aiPlanAtomicCommits(repoDir, buildAiCommitRequest(jobId, true))
      setAiSplitPlan(plan)
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'AI chia nhóm commit thất bại', 'err')
    } finally {
      patchTabState(activeTabId, { activeAiJobId: null })
    }
  }

  const handleOpenTerminalAt = async (dir: string): Promise<void> => {
    try {
      const info = await openShellTab(dir, `Git (${dir.split(/[\\/]/).filter(Boolean).pop() || 'Repo'})`)
      openToolTab({ kind: 'terminal', title: info.title, workspacePath: dir, ptyId: info.id })
      setAppNavTab('ai')
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không mở được Terminal', 'err')
    }
  }

  const resolvedProviderLabel = (() => {
    if (gitAiConfig.provider !== 'auto') return PROVIDERS[gitAiConfig.provider].shortName
    const installed = cliStatuses.find((s) => s.installed)
    return installed ? `Auto (${PROVIDERS[installed.provider].shortName})` : 'AI Auto'
  })()

  const activeJobProgress = activeAiJobId ? aiProgressByJobId[activeAiJobId] : undefined
  const aiBusyLabel = activeAiJobId
    ? activeJobProgress?.message || 'AI đang phân tích…'
    : null

  return (
    <div hidden={!visible} className={`flex-1 flex flex-col min-h-0 overflow-hidden ${visible ? '' : 'hidden'}`}>
      {/* Multi-Tab Repository Bar */}
      <GitTabBar
        tabs={gitTabs}
        activeTabId={overviewOpen ? null : activeTab?.id ?? null}
        overviewActive={overviewOpen}
        onToggleOverview={() => setOverviewOpen((v) => !v)}
        closedTabsCount={closedGitTabs.length}
        tabStates={tabStates}
        activeWorktrees={worktrees}
        onSelectTab={(id) => {
          setOverviewOpen(false)
          setActiveGitTab(id)
        }}
        onCloseTab={closeGitTab}
        onReopenClosedTab={() => {
          const restored = reopenClosedGitTab()
          if (restored) void refreshTabRepo(restored.id)
        }}
        onOpenRepo={(dir, allowDuplicate) => {
          setOverviewOpen(false)
          const tab = openGitTab(dir, { focus: true, allowDuplicate })
          void refreshTabRepo(tab.id)
        }}
        onDuplicateTab={(id) => {
          const dup = duplicateGitTab(id)
          if (dup) void refreshTabRepo(dup.id)
        }}
        onTogglePinTab={togglePinGitTab}
        onCloseOtherTabs={closeOtherGitTabs}
        onCloseTabsToRight={closeGitTabsToRight}
        onReorderTabs={reorderGitTabs}
        onOpenCloneModal={() => setCloneModalOpen(true)}
        onOpenInTerminal={(dir) => void handleOpenTerminalAt(dir)}
        onOpenInVsCode={(dir) => void openInVsCodeWithToast(dir)}
        onOpenInExplorer={(dir) => void openInExplorerWithToast(dir)}
      />

      {overviewOpen ? (
        <GitMultiRepoOverview
          onOpenRepo={(dir) => {
            setOverviewOpen(false)
            const tab = openGitTab(dir, { focus: true })
            void refreshTabRepo(tab.id)
          }}
        />
      ) : !activeTab ? (
        <div className="flex-1 flex flex-col items-center justify-center p-8 text-center gap-3 text-xs">
          <FolderGit2 className="w-10 h-10 opacity-40" style={{ color: 'var(--accent)' }} />
          <div className="text-sm font-semibold">Chưa có Tab Git nào đang mở</div>
          <p className="max-w-md" style={{ color: 'var(--muted)' }}>
            Mở một hoặc nhiều repository / worktree ở thanh tab phía trên để quản lý song song chuẩn SourceTree, hỗ trợ AI Auto Commit &amp; AI Auto sửa Conflict.
          </p>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() =>
                void addWorkspace().then((ws) => {
                  if (ws) openGitTab(ws.path, { focus: true })
                })
              }
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl text-white glass-primary font-semibold cursor-pointer"
              style={{ backgroundColor: 'var(--accent-fill)' }}
            >
              <FolderPlus className="w-3.5 h-3.5" />
              <span>Chọn thư mục Git</span>
            </button>
            <button
              type="button"
              onClick={() => setCloneModalOpen(true)}
              className="px-3.5 py-2 rounded-xl border btn-ghost cursor-pointer font-medium"
              style={{ borderColor: 'var(--border)' }}
            >
              Clone từ URL
            </button>
          </div>
        </div>
      ) : (
        <>
          {/* SourceTree Top Action Toolbar */}
          <div
            className="h-12 shrink-0 px-3 border-b flex items-center justify-between gap-2 overflow-x-auto"
            style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
          >
            <div className="flex items-center gap-2 shrink-0 min-w-0">
              <GitBranch className="glass-icon w-4 h-4 shrink-0" style={{ color: 'var(--accent)' }} />
              <span className="font-semibold text-xs truncate max-w-[180px]" title={repoDir}>
                {activeTab.title}
              </span>
              {summary?.isRepo && (
                <span
                  className="text-xs font-mono px-2 py-0.5 rounded-md border shrink-0"
                  style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
                >
                  {summary.branch}
                  {summary.upstream ? ` → ${summary.upstream}` : ''}
                </span>
              )}
              {summary && !summary.isRepo && (
                <span className="text-[11px] px-2 py-0.5 rounded border" style={{ borderColor: 'var(--warn)', color: 'var(--warn)' }}>
                  Không phải Git repo
                </span>
              )}
            </div>

            <div className="flex items-center gap-1 text-xs shrink-0">
              <button
                type="button"
                disabled={!repoDir || fetching}
                onClick={() => {
                  patchTabState(activeTab.id, { fetching: true })
                  void runAction(() => window.workspaceApi.fetchAllRemotes(repoDir, true)).finally(() =>
                    patchTabState(activeTab.id, { fetching: false })
                  )
                }}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Fetch toàn bộ remote & tags (--prune)"
              >
                <Download className="w-3.5 h-3.5" />
                <span className="hidden xl:inline">{fetching ? 'Fetching…' : 'Fetch'}</span>
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => setPullPushMode('pull')}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Pull cập nhật từ remote (Merge hoặc Rebase)"
              >
                <ArrowDownToLine className="w-3.5 h-3.5" />
                <span className="hidden lg:inline">Pull</span>
                {summary?.behind ? (
                  <span className="px-1 rounded text-[10px] font-mono text-white" style={{ backgroundColor: 'var(--info-fill)' }}>
                    {summary.behind}
                  </span>
                ) : null}
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => setPullPushMode('push')}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Push nhánh hiện tại / Tags / Force-with-lease"
              >
                <ArrowUpFromLine className="w-3.5 h-3.5" />
                <span className="hidden lg:inline">Push</span>
                {summary?.ahead ? (
                  <span className="px-1 rounded text-[10px] font-mono text-white" style={{ backgroundColor: 'var(--ok-fill)' }}>
                    {summary.ahead}
                  </span>
                ) : null}
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => setCreateBranchTarget('HEAD')}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Tạo nhánh mới hoặc nhánh Git-Flow"
              >
                <GitBranch className="w-3.5 h-3.5" />
                <span>Branch</span>
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => setMergeModalOpen(true)}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Merge nhánh khác vào nhánh hiện tại"
              >
                <GitMerge className="w-3.5 h-3.5" />
                <span className="hidden xl:inline">Merge</span>
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => setStashModalOpen(true)}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Lưu thay đổi vào Stash"
              >
                <Archive className="w-3.5 h-3.5" />
                <span className="hidden lg:inline">Stash</span>
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => setTagTarget('HEAD')}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Tạo Tag tại HEAD"
              >
                <Tag className="w-3.5 h-3.5" />
                <span className="hidden xl:inline">Tag</span>
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => setRemotesModalOpen(true)}
                className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer disabled:opacity-50"
                style={{ borderColor: 'var(--border)' }}
                title="Quản lý Remotes"
              >
                <Globe className="w-3.5 h-3.5" />
                <span className="hidden 2xl:inline">Remotes</span>
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() =>
                  void runAction(async () => {
                    const res = await window.workspaceApi.pushBranchForMr(repoDir)
                    if (res.mrUrl) void window.workspaceApi.openExternalUrl(res.mrUrl)
                    return res.message
                  })
                }
                className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-white glass-primary font-medium cursor-pointer disabled:opacity-50"
                style={{ backgroundColor: 'var(--accent-fill)' }}
                title="Push nhánh feature/fix & mở trang tạo Pull/Merge Request"
              >
                <Send className="w-3.5 h-3.5" />
                <span className="hidden md:inline">Push &amp; MR</span>
              </button>

              {/* AI Settings Pill */}
              <div ref={aiSettingsRef} className="relative">
                <button
                  type="button"
                  data-git-ai-settings-btn="true"
                  onClick={() => setAiSettingsOpen((o) => !o)}
                  className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer"
                  style={{
                    borderColor: aiSettingsOpen ? 'var(--accent)' : 'var(--border)',
                    color: 'var(--accent)'
                  }}
                  title="Cấu hình AI Provider / Model cho Auto Commit & Auto Conflict"
                >
                  <Sparkles className="w-3.5 h-3.5" />
                  <span className="hidden xl:inline">{resolvedProviderLabel}</span>
                </button>
                {aiSettingsOpen && (
                  <div className="absolute right-0 top-full mt-1.5 z-[120]">
                    <GitAiSettingsPopover
                      config={gitAiConfig}
                      onChange={updateGitAiConfig}
                      onClose={() => setAiSettingsOpen(false)}
                    />
                  </div>
                )}
              </div>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => void handleOpenTerminalAt(repoDir)}
                className="p-1.5 rounded-lg border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                title="Mở Terminal tại repo"
              >
                <TerminalSquare className="w-3.5 h-3.5" />
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => void openInVsCodeWithToast(repoDir)}
                className="p-1.5 rounded-lg border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                title="Mở trong VS Code"
              >
                <Code2 className="w-3.5 h-3.5" />
              </button>

              <button
                type="button"
                disabled={!repoDir}
                onClick={() => void openInExplorerWithToast(repoDir)}
                className="p-1.5 rounded-lg border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                title="Mở thư mục (Explorer)"
              >
                <FolderOpen className="w-3.5 h-3.5" />
              </button>

              <button
                type="button"
                disabled={!repoDir || loading}
                onClick={() => void refreshTabRepo(activeTab.id)}
                className="p-1.5 rounded-lg border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                title="Làm mới trạng thái Repository (F5)"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
              </button>
            </div>
          </div>

          {/* Main Split: Resizable SourceTree Sidebar + Active View */}
          <div className="flex-1 flex min-h-0 overflow-hidden">
            <div className="shrink-0 flex min-h-0" style={{ width: `${sidebarWidth}px` }}>
              <GitSidebar
                activeTab={subView}
                onChangeTab={(t) => {
                  setTabSubView(activeTab.id, t)
                  if (t === 'status') clearTabStashDiff(activeTab.id)
                }}
                changesCount={changes.length}
                conflictCount={conflictCount}
                branches={branches}
                remotes={remotes}
                stashes={stashes}
                worktrees={worktrees}
                selectedStashRef={selectedStashDiff?.ref ?? null}
                onCheckoutBranch={(name, isRemote) => void handleSwitchBranch(name, isRemote)}
                onCreateBranch={() => setCreateBranchTarget('HEAD')}
                onRenameBranch={(oldName) => setRenameBranchTarget(oldName)}
                onDeleteBranch={(name) => {
                  setConfirmState({
                    title: `Xóa nhánh "${name}"`,
                    message: `Bạn có chắc muốn xóa nhánh local "${name}" không?`,
                    confirmLabel: 'Xóa nhánh',
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      try {
                        const msg = await window.workspaceApi.deleteGitBranch(repoDir, name, false)
                        await refreshTabRepo(activeTab.id)
                        showToast(msg, 'ok')
                      } catch (err) {
                        const errMsg = err instanceof Error ? err.message : 'Xóa nhánh thất bại'
                        setConfirmState({
                          title: 'Nhánh chưa được merge hoàn toàn',
                          message: `${errMsg}\n\nBạn có muốn Force Delete (-D) nhánh "${name}" không?`,
                          confirmLabel: 'Force Delete (-D)',
                          danger: true,
                          onConfirm: async () => {
                            setConfirmState(null)
                            await runAction(() => window.workspaceApi.deleteGitBranch(repoDir, name, true))
                          }
                        })
                      }
                    }
                  })
                }}
                onDeleteRemoteBranch={(remote, branch) => {
                  setConfirmState({
                    title: `Xóa nhánh Remote ${remote}/${branch}`,
                    message: `Hành động này sẽ xóa nhánh "${branch}" trực tiếp trên remote "${remote}". Tiếp tục?`,
                    confirmLabel: 'Xóa trên Remote',
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      await runAction(() => window.workspaceApi.deleteRemoteBranch(repoDir, remote, branch))
                    }
                  })
                }}
                onMergeBranch={(sourceRef) => {
                  setConfirmState({
                    title: `Merge nhánh "${sourceRef}"`,
                    message: `Hợp nhất nhánh "${sourceRef}" vào nhánh hiện tại "${summary?.branch || 'HEAD'}"?`,
                    confirmLabel: 'Merge ngay',
                    onConfirm: async () => {
                      setConfirmState(null)
                      try {
                        const res = await window.workspaceApi.mergeGitBranch(repoDir, sourceRef)
                        await refreshTabRepo(activeTab.id)
                        if (res.status === 'conflict') {
                          await openConflictModalForRepo(sourceRef, res.message)
                        } else {
                          showToast(res.message, 'ok')
                        }
                      } catch (err) {
                        showToast(err instanceof Error ? err.message : 'Merge thất bại', 'err')
                      }
                    }
                  })
                }}
                onRebaseBranch={(targetRef) => {
                  setConfirmState({
                    title: `Rebase lên "${targetRef}"`,
                    message: `Rebase nhánh hiện tại "${summary?.branch || 'HEAD'}" lên "${targetRef}"?`,
                    confirmLabel: 'Rebase ngay',
                    onConfirm: async () => {
                      setConfirmState(null)
                      try {
                        const res = await window.workspaceApi.rebaseGitBranch(repoDir, targetRef)
                        await refreshTabRepo(activeTab.id)
                        if (!res.ok && res.conflicts?.length) {
                          await openConflictModalForRepo(targetRef, res.message)
                        } else {
                          showToast(res.message, 'ok')
                        }
                      } catch (err) {
                        showToast(err instanceof Error ? err.message : 'Rebase thất bại', 'err')
                      }
                    }
                  })
                }}
                onSelectStash={(ref) => {
                  setTabSubView(activeTab.id, 'history')
                  void openTabStashDiff(activeTab.id, ref)
                }}
                onApplyStash={(ref, pop) => void handleApplyStash(ref, pop)}
                onDropStash={(ref) => {
                  setConfirmState({
                    title: `Xóa ${ref}`,
                    message: `Xóa vĩnh viễn ${ref}? Hành động này không thể hoàn tác.`,
                    confirmLabel: 'Xóa Stash',
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      await runAction(async () => {
                        const msg = await window.workspaceApi.dropGitStash(repoDir, ref)
                        clearTabStashDiff(activeTab.id)
                        return msg
                      })
                    }
                  })
                }}
                onCreateTag={() => setTagTarget('HEAD')}
                onPushTag={(tagName) => void runAction(() => window.workspaceApi.pushGitTag(repoDir, tagName, 'origin'))}
                onDeleteTag={(name) => {
                  setConfirmState({
                    title: `Xóa Tag "${name}"`,
                    message: `Xóa tag local "${name}"?`,
                    confirmLabel: 'Xóa Tag',
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      await runAction(() => window.workspaceApi.deleteGitTag(repoDir, name))
                    }
                  })
                }}
                onDeleteRemoteTag={(tagName) => {
                  setConfirmState({
                    title: `Xóa Tag "${tagName}" trên origin`,
                    message: `Xóa tag "${tagName}" trực tiếp trên remote origin?`,
                    confirmLabel: 'Xóa trên Remote',
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      await runAction(() => window.workspaceApi.deleteRemoteGitTag(repoDir, tagName, 'origin'))
                    }
                  })
                }}
                onOpenRemotesModal={() => setRemotesModalOpen(true)}
                onOpenWorktreeInTab={(wtPath) => {
                  const tab = openGitTab(wtPath, { focus: true })
                  void refreshTabRepo(tab.id)
                }}
                onRemoveWorktree={(wtPath) =>
                  void removeWorktreeWithConfirm(repoDir, wtPath, false).then(() => refreshTabRepo(activeTab.id))
                }
              />
            </div>

            <ResizeHandle
              direction="horizontal"
              dataResizeHandle="git-sidebar"
              onDragDelta={(dx) => updateLayout({ sidebarWidth: useGitLayoutStore.getState().layout.sidebarWidth + dx })}
              onReset={() => updateLayout({ sidebarWidth: DEFAULT_GIT_LAYOUT.sidebarWidth })}
              title="Kéo để chỉnh chiều rộng Sidebar (Double-click đặt lại)"
            />

            {subView === 'status' ? (
              <GitWorkingCopyView
                repoDir={repoDir}
                changes={changes}
                selectedFile={selectedFile}
                selectedFilePaths={selectedFilePaths}
                activeDiff={activeDiff}
                opState={opState}
                isDark={isDark}
                diffMode={diffMode}
                fileTreeMode={fileTreeMode}
                commitDraft={commitDraft}
                amend={amend}
                pushAfter={pushAfter}
                recentCommitMessages={recentCommitMessages}
                aiBusyLabel={aiBusyLabel}
                onChangeDiffMode={(m) => patchTabState(activeTab.id, { diffMode: m })}
                onChangeFileTreeMode={(tree) => patchTabState(activeTab.id, { fileTreeMode: tree })}
                onChangeSelectedFilePaths={(keys) => patchTabState(activeTab.id, { selectedFilePaths: keys })}
                onChangeCommitDraft={(msg) => patchTabState(activeTab.id, { commitDraft: msg })}
                onToggleAmend={(checked) => {
                  patchTabState(activeTab.id, { amend: checked })
                  if (checked && !commitDraft.trim() && repoDir) {
                    void window.workspaceApi.getLastCommitMessage(repoDir).then((lastMsg) => {
                      if (lastMsg) patchTabState(activeTab.id, { commitDraft: lastMsg })
                    })
                  }
                }}
                onChangePushAfter={(checked) => patchTabState(activeTab.id, { pushAfter: checked })}
                onSelectFile={(c) => void openTabWorkingDiff(activeTab.id, c)}
                onStageFiles={async (paths, stage, all) => {
                  try {
                    await window.workspaceApi.stageFiles(repoDir, paths, stage, Boolean(all))
                    await refreshTabRepo(activeTab.id)
                  } catch (err) {
                    showToast(err instanceof Error ? err.message : 'Lỗi Stage/Unstage file', 'err')
                  }
                }}
                onDiscardFile={async (c) => {
                  setConfirmState({
                    title: `Hoàn tác "${c.path}"`,
                    message: `Hoàn tác (Discard) mọi thay đổi chưa stage trong "${c.path}"? Hành động này không thể khôi phục.`,
                    confirmLabel: 'Discard file',
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      try {
                        await window.workspaceApi.revertWorkingFile(repoDir, c)
                        await refreshTabRepo(activeTab.id)
                        showToast(`Đã hoàn tác ${c.path}`, 'ok')
                      } catch (err) {
                        showToast(err instanceof Error ? err.message : 'Lỗi Discard file', 'err')
                      }
                    }
                  })
                }}
                onDiscardFilesBatch={async (items) => {
                  if (items.length === 0) return
                  setConfirmState({
                    title: `Hoàn tác ${items.length} file`,
                    message: `Hoàn tác toàn bộ thay đổi chưa stage trong ${items.length} file đã chọn?`,
                    confirmLabel: `Discard ${items.length} file`,
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      try {
                        for (const c of items) {
                          await window.workspaceApi.revertWorkingFile(repoDir, c)
                        }
                        await refreshTabRepo(activeTab.id)
                        showToast(`Đã hoàn tác ${items.length} file`, 'ok')
                      } catch (err) {
                        showToast(err instanceof Error ? err.message : 'Lỗi Discard hàng loạt', 'err')
                      }
                    }
                  })
                }}
                onApplyHunk={async (filePath, staged, action, hunkIndex, expectedHunk) => {
                  const execHunk = async (): Promise<void> => {
                    try {
                      await window.workspaceApi.applyHunkPatch(repoDir, filePath, staged, action, hunkIndex, expectedHunk)
                      await refreshTabRepo(activeTab.id)
                    } catch (err) {
                      showToast(err instanceof Error ? err.message : 'Lỗi xử lý Hunk', 'err')
                    }
                  }
                  if (action === 'discard') {
                    setConfirmState({
                      title: 'Hoàn tác Hunk',
                      message: `Hoàn tác (Discard) Hunk #${hunkIndex + 1} trong "${filePath}"?`,
                      confirmLabel: 'Discard Hunk',
                      danger: true,
                      onConfirm: async () => {
                        setConfirmState(null)
                        await execHunk()
                      }
                    })
                    return
                  }
                  await execHunk()
                }}
                onApplyLines={async (filePath, staged, action, hunkIndex, selectedLineIndices, expectedHunk) => {
                  const execLines = async (): Promise<void> => {
                    try {
                      await window.workspaceApi.applyLinesPatch(
                        repoDir,
                        filePath,
                        staged,
                        action,
                        hunkIndex,
                        selectedLineIndices,
                        expectedHunk
                      )
                      await refreshTabRepo(activeTab.id)
                    } catch (err) {
                      showToast(err instanceof Error ? err.message : 'Lỗi xử lý các dòng đã chọn', 'err')
                    }
                  }
                  if (action === 'discard') {
                    setConfirmState({
                      title: 'Hoàn tác các dòng đã chọn',
                      message: `Hoàn tác ${selectedLineIndices.length} dòng đã chọn trong "${filePath}"?`,
                      confirmLabel: 'Discard dòng',
                      danger: true,
                      onConfirm: async () => {
                        setConfirmState(null)
                        await execLines()
                      }
                    })
                    return
                  }
                  await execLines()
                }}
                onCommit={(message, opts) => executeCommit(message, opts)}
                onResolveConflicts={() => void openConflictModalForRepo(opState?.incomingRef ?? 'Theirs', 'Đang xử lý xung đột Git', false)}
                onAiAutoResolveAllConflicts={() => void openConflictModalForRepo(opState?.incomingRef ?? 'Theirs', 'AI đang tự sửa xung đột Git', true)}
                onOpAction={async (op, action) => {
                  try {
                    const res = await window.workspaceApi.continueOrAbortGitOp(repoDir, op, action)
                    await refreshTabRepo(activeTab.id)
                    if (!res.ok && res.conflicts?.length) {
                      await openConflictModalForRepo(op, res.message)
                    } else {
                      showToast(res.message, 'ok')
                    }
                  } catch (err) {
                    showToast(err instanceof Error ? err.message : 'Thao tác thất bại', 'err')
                  }
                }}
                onAiGenerateMessage={handleAiGenerateMessage}
                onAiAutoCommit={handleAiAutoCommit}
                onAiSplitCommit={handleAiSplitCommit}
                onCancelAi={() => {
                  if (activeAiJobId) {
                    void window.workspaceApi.aiCancelGitJob(activeAiJobId)
                    patchTabState(activeTab.id, { activeAiJobId: null })
                  }
                }}
                onViewFileHistory={(filePath) => {
                  setTabSubView(activeTab.id, 'history')
                  void setTabGraphQuery(activeTab.id, { filePath })
                }}
                onAddToGitignore={(pattern) => runAction(() => window.workspaceApi.addPathToGitignore(repoDir, pattern))}
              />
            ) : (
              <GitHistoryView
                mode={subView === 'reflog' ? 'reflog' : 'history'}
                dirtyCount={changes.length}
                commits={commits}
                branches={branches}
                reflog={reflog}
                query={graphQuery}
                selectedCommit={selectedCommit}
                compareCommit={compareCommit}
                commitDetail={commitDetail}
                commitRangeDiff={commitRangeDiff}
                commitFileDiff={commitFileDiff}
                selectedStashDiff={selectedStashDiff}
                isDark={isDark}
                onJumpToWorkingCopy={() => setTabSubView(activeTab.id, 'status')}
                onChangeQuery={(patch) => void setTabGraphQuery(activeTab.id, patch)}
                onSelectCommit={(c) => void selectTabCommit(activeTab.id, c)}
                onCompareWithSelected={(c) => {
                  if (selectedCommit) void compareTabCommit(activeTab.id, selectedCommit, c)
                }}
                onClearCompare={() => clearTabCompare(activeTab.id)}
                onSelectCommitFile={(hash, filePath) => void openTabCommitFileDiff(activeTab.id, hash, filePath)}
                onSelectCompareFile={(fromHash, toHash, filePath) =>
                  void openTabCommitRangeFileDiff(activeTab.id, fromHash, toHash, filePath)
                }
                onCloseStashDiff={() => clearTabStashDiff(activeTab.id)}
                onApplyStash={(ref, pop) => void handleApplyStash(ref, pop)}
                onDropStash={(ref) => {
                  setConfirmState({
                    title: `Xóa ${ref}`,
                    message: `Xóa vĩnh viễn ${ref}?`,
                    confirmLabel: 'Xóa Stash',
                    danger: true,
                    onConfirm: async () => {
                      setConfirmState(null)
                      await runAction(async () => {
                        const msg = await window.workspaceApi.dropGitStash(repoDir, ref)
                        clearTabStashDiff(activeTab.id)
                        return msg
                      })
                    }
                  })
                }}
                onCreateBranchAt={(hash) => setCreateBranchTarget(hash)}
                onCreateTagAt={(hash) => setTagTarget(hash)}
                onCherryPick={(hash) =>
                  void (async () => {
                    try {
                      const res = await window.workspaceApi.cherryPickGitCommit(repoDir, hash)
                      await refreshTabRepo(activeTab.id)
                      if (!res.ok && res.conflicts?.length) {
                        await openConflictModalForRepo(hash.slice(0, 7), res.message)
                      } else {
                        showToast(res.message, 'ok')
                      }
                    } catch (err) {
                      showToast(err instanceof Error ? err.message : 'Cherry-pick thất bại', 'err')
                    }
                  })()
                }
                onRevertCommit={(hash) =>
                  void (async () => {
                    try {
                      const res = await window.workspaceApi.revertGitCommit(repoDir, hash)
                      await refreshTabRepo(activeTab.id)
                      if (!res.ok && res.conflicts?.length) {
                        await openConflictModalForRepo(hash.slice(0, 7), res.message)
                      } else {
                        showToast(res.message, 'ok')
                      }
                    } catch (err) {
                      showToast(err instanceof Error ? err.message : 'Revert thất bại', 'err')
                    }
                  })()
                }
                onCheckoutCommit={(hash) => {
                  setConfirmState({
                    title: 'Checkout Detached HEAD',
                    message: `Checkout tạm thời tại commit ${hash.slice(0, 7)} (Detached HEAD)?`,
                    confirmLabel: 'Checkout',
                    onConfirm: async () => {
                      setConfirmState(null)
                      await runAction(() => window.workspaceApi.checkoutGitCommit(repoDir, hash))
                    }
                  })
                }}
                onResetCommit={(commit) => setResetTarget(commit)}
                onCopySha={(hash) => {
                  void navigator.clipboard.writeText(hash)
                  showToast(`Đã sao chép SHA ${hash.slice(0, 10)}`, 'ok')
                }}
                onCopyPatch={(hash) =>
                  void window.workspaceApi
                    .getCommitPatch(repoDir, hash)
                    .then((patch) => navigator.clipboard.writeText(patch))
                    .then(() => showToast(`Đã sao chép patch của ${hash.slice(0, 7)}`, 'ok'))
                    .catch((err) => showToast(err instanceof Error ? err.message : 'Lỗi lấy patch', 'err'))
                }
                onViewFileHistory={(filePath) => {
                  setTabSubView(activeTab.id, 'history')
                  void setTabGraphQuery(activeTab.id, { filePath })
                }}
                onRefreshReflog={() => void loadTabReflog(activeTab.id)}
              />
            )}
          </div>
        </>
      )}

      {/* Dialogs */}
      {createBranchTarget !== null && repoDir && (
        <CreateBranchModal
          defaultStartPoint={createBranchTarget}
          branches={branches}
          onClose={() => setCreateBranchTarget(null)}
          onCreateStandard={async (name, startPoint, checkout) => {
            await runAction(() => window.workspaceApi.createGitBranch(repoDir, name, { startPoint, checkout }))
            setCreateBranchTarget(null)
          }}
          onCreateFlow={async (type, name, carry) => {
            await runAction(() => window.workspaceApi.createFlowBranch(repoDir, type, name, carry))
            setCreateBranchTarget(null)
          }}
        />
      )}

      {renameBranchTarget !== null && repoDir && (
        <RenameBranchModal
          oldName={renameBranchTarget}
          onClose={() => setRenameBranchTarget(null)}
          onSubmit={async (newName) => {
            await runAction(() => window.workspaceApi.renameGitBranch(repoDir, renameBranchTarget, newName))
            setRenameBranchTarget(null)
          }}
        />
      )}

      {mergeModalOpen && repoDir && activeTab && (
        <MergeBranchModal
          currentBranch={summary?.branch || 'HEAD'}
          branches={branches}
          onClose={() => setMergeModalOpen(false)}
          onMerge={async (sourceRef, noFastForward) => {
            try {
              const res = await window.workspaceApi.mergeGitBranch(repoDir, sourceRef, { noFastForward })
              setMergeModalOpen(false)
              await refreshTabRepo(activeTab.id)
              if (res.status === 'conflict') {
                await openConflictModalForRepo(sourceRef, res.message)
              } else {
                showToast(res.message, 'ok')
              }
            } catch (err) {
              showToast(err instanceof Error ? err.message : 'Merge thất bại', 'err')
            }
          }}
        />
      )}

      {stashModalOpen && repoDir && (
        <SaveStashModal
          onClose={() => setStashModalOpen(false)}
          onSubmit={async (message, includeUntracked) => {
            await runAction(() => window.workspaceApi.saveGitStash(repoDir, message, includeUntracked))
            setStashModalOpen(false)
          }}
        />
      )}

      {tagTarget !== null && repoDir && (
        <CreateTagModal
          defaultTarget={tagTarget}
          onClose={() => setTagTarget(null)}
          onSubmit={async (name, target, message) => {
            await runAction(() => window.workspaceApi.createGitTag(repoDir, name, target, message))
            setTagTarget(null)
          }}
        />
      )}

      {resetTarget !== null && repoDir && activeTab && (
        <ResetCommitModal
          commitHash={resetTarget.hash}
          commitSubject={resetTarget.subject}
          onClose={() => setResetTarget(null)}
          onSubmit={async (mode) => {
            await runAction(() => window.workspaceApi.resetGitToCommit(repoDir, resetTarget.hash, mode))
            if (subView === 'reflog') void loadTabReflog(activeTab.id)
            setResetTarget(null)
          }}
        />
      )}

      {pullPushMode !== null && repoDir && activeTab && (
        <PullPushModal
          mode={pullPushMode}
          branch={summary?.branch || 'HEAD'}
          onClose={() => setPullPushMode(null)}
          onPull={async (rebase) => {
            const res = await window.workspaceApi.pullCurrentBranch(repoDir, { rebase })
            setPullPushMode(null)
            await refreshTabRepo(activeTab.id)
            if (!res.ok && res.conflicts?.length) {
              await openConflictModalForRepo('remote', res.message)
            } else {
              showToast(res.message, 'ok')
            }
          }}
          onPush={async (forceWithLease, pushTags) => {
            await runAction(() => window.workspaceApi.pushCurrentBranch(repoDir, { forceWithLease, pushTags }))
            setPullPushMode(null)
          }}
        />
      )}

      {remotesModalOpen && repoDir && (
        <RemotesModal
          remotes={remotes}
          onAddRemote={(name, url) => runAction(() => window.workspaceApi.addGitRemote(repoDir, name, url))}
          onSetRemoteUrl={(name, url) => runAction(() => window.workspaceApi.setGitRemoteUrl(repoDir, name, url))}
          onRemoveRemote={(name) => runAction(() => window.workspaceApi.removeGitRemote(repoDir, name))}
          onClose={() => setRemotesModalOpen(false)}
        />
      )}

      {cloneModalOpen && (
        <CloneRepoModal
          onClose={() => setCloneModalOpen(false)}
          onClone={async (url, parentDir, folderName) => {
            try {
              const res = await window.workspaceApi.cloneGitRepository(url, parentDir, folderName)
              await addWorkspace(res.path)
              const tab = openGitTab(res.path, { focus: true })
              await refreshTabRepo(tab.id)
              setCloneModalOpen(false)
              showToast(res.message, 'ok')
            } catch (err) {
              showToast(err instanceof Error ? err.message : 'Clone repository thất bại', 'err')
            }
          }}
        />
      )}

      {confirmState && (
        <ConfirmDialog
          title={confirmState.title}
          message={confirmState.message}
          confirmLabel={confirmState.confirmLabel}
          danger={confirmState.danger}
          secondaryLabel={confirmState.secondaryLabel}
          onSecondary={confirmState.onSecondary}
          onConfirm={confirmState.onConfirm}
          onClose={() => setConfirmState(null)}
        />
      )}

      {aiPreviewState && repoDir && (
        <AiCommitPreviewModal
          result={aiPreviewState.result}
          filesToCommit={aiPreviewState.files}
          needsStageAll={aiPreviewState.needsStageAll}
          onRegenerate={async () => {
            const jobId = `git-regen-${Date.now()}`
            const nextRes = await window.workspaceApi.aiGenerateCommitMessage(
              repoDir,
              buildAiCommitRequest(jobId, true)
            )
            setAiPreviewState((prev) => (prev ? { ...prev, result: nextRes } : null))
          }}
          onConfirm={async (message, opts) => {
            const ok = await executeCommit(message, {
              amend: false,
              pushAfter: opts.pushAfter,
              stageAll: opts.stageAll
            })
            if (ok) setAiPreviewState(null)
          }}
          onClose={() => setAiPreviewState(null)}
        />
      )}

      {aiSplitPlan && repoDir && activeTab && (
        <AiSplitCommitModal
          groups={aiSplitPlan.groups}
          provider={aiSplitPlan.provider}
          model={aiSplitPlan.model}
          onExecute={async (groups) => {
            const res = await window.workspaceApi.executeCommitPlan(repoDir, groups)
            for (const c of res.committed) {
              pushRecentCommitMessage(c.message)
            }
            await refreshTabRepo(activeTab.id)
            if (!res.failed) {
              showToast(`Đã thực thi sạch ${res.committed.length} atomic commits!`, 'ok')
            }
            return res
          }}
          onClose={() => setAiSplitPlan(null)}
        />
      )}

      {conflictModal && activeTab && (
        <MergeConflictModal
          result={conflictModal.result}
          worktreePath={null}
          operationState={opState?.state ?? 'merge'}
          autoRunAllOnOpen={conflictModal.autoRunAll}
          themeName={themeName}
          onClose={() => setConflictModal(null)}
          onMinimizeToBanner={() => setConflictModal(null)}
          onUpdateResult={(next) =>
            setConflictModal((prev) => (prev ? { ...prev, result: next, autoRunAll: false } : null))
          }
          onRetryAutoCommitMain={async () => {}}
          onAskAiMerge={
            // Only hand off to a chat session working in this very repo/worktree, never another repo's session.
            activeSession && repoDir && samePath(activeSession.worktreePath || activeSession.workspacePath, repoDir)
              ? async (prompt) => {
                  await sendPrompt({ sessionId: activeSession.id, prompt })
                  showToast('Đã gửi yêu cầu xử lý xung đột tới phiên AI Studio!', 'ok')
                }
              : undefined
          }
          onMergedDone={async () => {
            setConflictModal(null)
            await refreshTabRepo(activeTab.id)
            showToast('Đã hoàn tất giải quyết xung đột!', 'ok')
          }}
        />
      )}
    </div>
  )
}
