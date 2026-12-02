import { create } from 'zustand'
import type { ProviderId } from '@shared/types/ai'
import type { WorkspaceApi } from '@shared/types/ipc'
import type {
  AiCommitLanguage,
  AiCommitStyle,
  BranchInfo,
  CommitDetail,
  CommitNode,
  CommitRangeDiff,
  DiffResult,
  FileChange,
  GitAiProgressEvent,
  GitGraphQuery,
  ReflogEntry,
  RemoteInfo,
  RepoOperationState,
  RepoSummary,
  StashEntry,
  WorktreeInfo
} from '@shared/types/git'

export type GitMainTab = 'status' | 'history' | 'reflog'

export interface GitTabDescriptor {
  id: string
  repoDir: string
  title: string
  pinned?: boolean
  activeSubView: GitMainTab
}

export interface GitTabState {
  summary: RepoSummary | null
  changes: FileChange[]
  branches: BranchInfo[]
  remotes: RemoteInfo[]
  worktrees: WorktreeInfo[]
  stashes: StashEntry[]
  reflog: ReflogEntry[]
  opState: RepoOperationState | null
  commits: CommitNode[]
  graphQuery: GitGraphQuery
  selectedCommit: CommitNode | null
  compareCommit: CommitNode | null
  commitDetail: CommitDetail | null
  commitRangeDiff: CommitRangeDiff | null
  commitFileDiff: DiffResult | null
  selectedStashDiff: { ref: string; diff: string } | null
  activeDiff: DiffResult | null
  selectedFile: FileChange | null
  selectedFilePaths: string[]
  diffMode: 'hunks' | 'sideBySide'
  fileTreeMode: boolean
  commitDraft: string
  amend: boolean
  pushAfter: boolean
  loading: boolean
  fetching: boolean
  activeAiJobId: string | null
}

export interface GitAiConfig {
  provider: ProviderId | 'auto'
  model: string
  commitStyle: AiCommitStyle
  commitLanguage: AiCommitLanguage
  previewBeforeAutoCommit: boolean
  autoStageHighConfidenceConflicts: boolean
}

function getWorkspaceApi(): WorkspaceApi {
  return (window as unknown as { workspaceApi: WorkspaceApi }).workspaceApi
}

export function normalizeGitDirKey(dir: string): string {
  return dir.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
}

function repoBaseName(dir: string): string {
  const clean = dir.replace(/[\\/]+$/, '')
  return clean.split(/[\\/]/).filter(Boolean).pop() || clean || 'Repo'
}

function makeGitTabId(): string {
  return `gittab-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`
}

export const DEFAULT_GRAPH_QUERY: GitGraphQuery = {
  count: 150,
  branch: '__all__',
  search: '',
  author: '',
  filePath: '',
  firstParent: false
}

export const DEFAULT_GIT_AI_CONFIG: GitAiConfig = {
  provider: 'auto',
  model: '',
  commitStyle: 'conventional',
  commitLanguage: 'auto',
  previewBeforeAutoCommit: true,
  autoStageHighConfidenceConflicts: true
}

export function createEmptyGitTabState(): GitTabState {
  return {
    summary: null,
    changes: [],
    branches: [],
    remotes: [],
    worktrees: [],
    stashes: [],
    reflog: [],
    opState: null,
    commits: [],
    graphQuery: { ...DEFAULT_GRAPH_QUERY },
    selectedCommit: null,
    compareCommit: null,
    commitDetail: null,
    commitRangeDiff: null,
    commitFileDiff: null,
    selectedStashDiff: null,
    activeDiff: null,
    selectedFile: null,
    selectedFilePaths: [],
    diffMode: 'hunks',
    fileTreeMode: false,
    commitDraft: '',
    amend: false,
    pushAfter: false,
    loading: false,
    fetching: false,
    activeAiJobId: null
  }
}

const GIT_TABS_STORAGE_KEY = 'aict:git-tabs:v1'
const GIT_AI_STORAGE_KEY = 'aict:git-ai-config:v1'
const GIT_RECENT_MSGS_KEY = 'aict:git-recent-commit-msgs:v1'

function loadPersistedGitTabs(): { tabs: GitTabDescriptor[]; activeTabId: string | null } {
  if (typeof window === 'undefined' || !window.localStorage) {
    return { tabs: [], activeTabId: null }
  }
  try {
    const raw = window.localStorage.getItem(GIT_TABS_STORAGE_KEY)
    if (!raw) return { tabs: [], activeTabId: null }
    const parsed = JSON.parse(raw) as { tabs?: GitTabDescriptor[]; activeTabId?: string | null }
    const tabs = (parsed.tabs ?? [])
      .filter((t) => t && typeof t.id === 'string' && typeof t.repoDir === 'string' && t.repoDir.trim())
      .map((t) => ({
        id: t.id,
        repoDir: t.repoDir,
        title: t.title || repoBaseName(t.repoDir),
        pinned: Boolean(t.pinned),
        activeSubView: (t.activeSubView === 'history' || t.activeSubView === 'reflog' ? t.activeSubView : 'status') as GitMainTab
      }))
    const activeTabId = parsed.activeTabId && tabs.some((t) => t.id === parsed.activeTabId) ? parsed.activeTabId : tabs[0]?.id ?? null
    return { tabs, activeTabId }
  } catch {
    return { tabs: [], activeTabId: null }
  }
}

function persistGitTabs(tabs: GitTabDescriptor[], activeTabId: string | null): void {
  if (typeof window === 'undefined' || !window.localStorage) return
  try {
    window.localStorage.setItem(GIT_TABS_STORAGE_KEY, JSON.stringify({ tabs, activeTabId }))
  } catch {
    // ignore storage quota errors
  }
}

function loadGitAiConfig(): GitAiConfig {
  if (typeof window === 'undefined' || !window.localStorage) return { ...DEFAULT_GIT_AI_CONFIG }
  try {
    const raw = window.localStorage.getItem(GIT_AI_STORAGE_KEY)
    if (!raw) return { ...DEFAULT_GIT_AI_CONFIG }
    return { ...DEFAULT_GIT_AI_CONFIG, ...(JSON.parse(raw) as Partial<GitAiConfig>) }
  } catch {
    return { ...DEFAULT_GIT_AI_CONFIG }
  }
}

function persistGitAiConfig(cfg: GitAiConfig): void {
  if (typeof window === 'undefined' || !window.localStorage) return
  try {
    window.localStorage.setItem(GIT_AI_STORAGE_KEY, JSON.stringify(cfg))
  } catch {
    // ignore
  }
}

function loadRecentCommitMessages(): string[] {
  if (typeof window === 'undefined' || !window.localStorage) return []
  try {
    const raw = window.localStorage.getItem(GIT_RECENT_MSGS_KEY)
    if (!raw) return []
    const arr = JSON.parse(raw) as unknown
    return Array.isArray(arr) ? arr.filter((x): x is string => typeof x === 'string' && x.trim().length > 0).slice(0, 15) : []
  } catch {
    return []
  }
}

function persistRecentCommitMessages(msgs: string[]): void {
  if (typeof window === 'undefined' || !window.localStorage) return
  try {
    window.localStorage.setItem(GIT_RECENT_MSGS_KEY, JSON.stringify(msgs.slice(0, 15)))
  } catch {
    // ignore
  }
}

interface GitState {
  // Legacy / shared AI-inspector fields (kept backward-compatible for ChangesInspector / SmartComposer / CheckpointsPanel)
  currentDir: string
  summary: RepoSummary | null
  summaryByDir: Record<string, RepoSummary>
  changes: FileChange[]
  branches: BranchInfo[]
  worktrees: WorktreeInfo[]
  stashes: StashEntry[]
  opState: RepoOperationState | null
  commits: CommitNode[]
  graphQuery: GitGraphQuery
  selectedCommit: CommitNode | null
  commitDetail: CommitDetail | null
  commitFileDiff: DiffResult | null
  selectedStashDiff: { ref: string; diff: string } | null
  activeDiff: DiffResult | null
  selectedFile: FileChange | null
  loading: boolean

  // Multi-tab Git Studio state
  gitTabs: GitTabDescriptor[]
  activeGitTabId: string | null
  closedGitTabs: GitTabDescriptor[]
  tabStates: Record<string, GitTabState>
  gitAiConfig: GitAiConfig
  recentCommitMessages: string[]
  aiProgressByJobId: Record<string, GitAiProgressEvent>

  // Legacy actions
  ensureSummaryForDir: (dir: string) => Promise<void>
  refreshWorking: (dir: string) => Promise<void>
  refreshFullRepo: (dir: string, queryOverride?: GitGraphQuery) => Promise<void>
  setGraphQuery: (dir: string, patch: Partial<GitGraphQuery>) => Promise<void>
  selectCommit: (dir: string, commit: CommitNode | null) => Promise<void>
  openCommitFileDiff: (dir: string, hash: string, filePath: string) => Promise<void>
  openStashDiff: (dir: string, ref: string) => Promise<void>
  clearStashDiff: () => void
  openWorkingDiff: (dir: string, change: FileChange) => Promise<void>
  openTurnFileDiff: (dir: string, preTreeHash: string, postTreeHash: string | null, filePath: string) => Promise<void>
  clearDiff: () => void

  // Multi-tab Git Studio actions
  openGitTab: (
    repoDir: string,
    opts?: { focus?: boolean; allowDuplicate?: boolean; initialSubView?: GitMainTab; title?: string }
  ) => GitTabDescriptor
  closeGitTab: (tabId: string) => GitTabDescriptor | null
  reopenClosedGitTab: () => GitTabDescriptor | null
  closeOtherGitTabs: (tabId: string) => void
  closeGitTabsToRight: (tabId: string) => void
  togglePinGitTab: (tabId: string) => void
  reorderGitTabs: (fromIndex: number, toIndex: number) => void
  duplicateGitTab: (tabId: string) => GitTabDescriptor | null
  setActiveGitTab: (tabId: string) => void
  setTabSubView: (tabId: string, subView: GitMainTab) => void
  patchTabState: (tabId: string, patch: Partial<GitTabState>) => void
  refreshTabRepo: (tabId: string, queryOverride?: GitGraphQuery) => Promise<void>
  refreshAllTabSummaries: () => Promise<void>
  setTabGraphQuery: (tabId: string, patch: Partial<GitGraphQuery>) => Promise<void>
  selectTabCommit: (tabId: string, commit: CommitNode | null) => Promise<void>
  compareTabCommit: (tabId: string, fromCommit: CommitNode, toCommit: CommitNode) => Promise<void>
  clearTabCompare: (tabId: string) => void
  openTabCommitFileDiff: (tabId: string, hash: string, filePath: string) => Promise<void>
  openTabCommitRangeFileDiff: (tabId: string, fromHash: string, toHash: string, filePath: string) => Promise<void>
  openTabWorkingDiff: (tabId: string, change: FileChange) => Promise<void>
  openTabStashDiff: (tabId: string, ref: string) => Promise<void>
  clearTabStashDiff: (tabId: string) => void
  loadTabReflog: (tabId: string) => Promise<void>
  pushRecentCommitMessage: (msg: string) => void
  updateGitAiConfig: (patch: Partial<GitAiConfig>) => void
  handleGitAiProgress: (ev: GitAiProgressEvent) => void
  resetGitTabsForTest: () => void
}

let repoReqSeq = 0
let commitReqSeq = 0
let fileDiffReqSeq = 0
const tabRepoSeq: Record<string, number> = {}
const tabCommitSeq: Record<string, number> = {}
const tabFileDiffSeq: Record<string, number> = {}

const persistedTabs = loadPersistedGitTabs()
const initialTabStates: Record<string, GitTabState> = {}
for (const t of persistedTabs.tabs) {
  initialTabStates[t.id] = createEmptyGitTabState()
}

function updateTabStateMap(
  state: GitState,
  tabId: string,
  updater: (prev: GitTabState) => GitTabState
): Record<string, GitTabState> {
  const prev = state.tabStates[tabId] ?? createEmptyGitTabState()
  return {
    ...state.tabStates,
    [tabId]: updater(prev)
  }
}

export const useGitStore = create<GitState>((set, get) => ({
  currentDir: '',
  summary: null,
  summaryByDir: {},
  changes: [],
  branches: [],
  worktrees: [],
  stashes: [],
  opState: null,
  commits: [],
  graphQuery: { ...DEFAULT_GRAPH_QUERY },
  selectedCommit: null,
  commitDetail: null,
  commitFileDiff: null,
  selectedStashDiff: null,
  activeDiff: null,
  selectedFile: null,
  loading: false,

  gitTabs: persistedTabs.tabs,
  activeGitTabId: persistedTabs.activeTabId,
  closedGitTabs: [],
  tabStates: initialTabStates,
  gitAiConfig: loadGitAiConfig(),
  recentCommitMessages: loadRecentCommitMessages(),
  aiProgressByJobId: {},

  ensureSummaryForDir: async (dir) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const summary = await getWorkspaceApi().getRepoSummary(dir)
    set((s) => ({
      summaryByDir: { ...s.summaryByDir, [key]: summary },
      ...(normalizeGitDirKey(s.currentDir) === key ? { summary } : {})
    }))
  },

  refreshWorking: async (dir) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const [summary, changes, opState] = await Promise.all([
      getWorkspaceApi().getRepoSummary(dir),
      getWorkspaceApi().getWorkingChanges(dir),
      getWorkspaceApi().getRepoOperationState(dir)
    ])
    set((s) => {
      const nextTabStates = { ...s.tabStates }
      for (const tab of s.gitTabs) {
        if (normalizeGitDirKey(tab.repoDir) === key) {
          const prev = nextTabStates[tab.id] ?? createEmptyGitTabState()
          nextTabStates[tab.id] = { ...prev, summary, changes, opState }
        }
      }
      return {
        currentDir: dir,
        summary,
        summaryByDir: { ...s.summaryByDir, [key]: summary },
        changes,
        opState,
        tabStates: nextTabStates
      }
    })
  },

  refreshFullRepo: async (dir, queryOverride) => {
    if (!dir) return
    const seq = ++repoReqSeq
    const key = normalizeGitDirKey(dir)
    const dirChanged = key !== normalizeGitDirKey(get().currentDir)
    const nextQuery = queryOverride ?? (dirChanged ? { ...DEFAULT_GRAPH_QUERY } : get().graphQuery)

    set({
      loading: true,
      currentDir: dir,
      graphQuery: nextQuery,
      ...(dirChanged
        ? {
            selectedFile: null,
            activeDiff: null,
            selectedCommit: null,
            commitDetail: null,
            commitFileDiff: null,
            selectedStashDiff: null
          }
        : {})
    })
    try {
      const [summary, changes, branches, worktrees, stashes, opState, commits] = await Promise.all([
        getWorkspaceApi().getRepoSummary(dir),
        getWorkspaceApi().getWorkingChanges(dir),
        getWorkspaceApi().listBranches(dir),
        getWorkspaceApi().listWorktrees(dir),
        getWorkspaceApi().listGitStashes(dir),
        getWorkspaceApi().getRepoOperationState(dir),
        getWorkspaceApi().getCommitGraph(dir, nextQuery)
      ])
      if (seq !== repoReqSeq || normalizeGitDirKey(get().currentDir) !== key) return

      const prevSel = dirChanged ? null : get().selectedCommit
      const stillExists = prevSel ? commits.find((c) => c.hash === prevSel.hash) ?? null : null
      const prevFile = dirChanged ? null : get().selectedFile
      const nextFile =
        (prevFile ? changes.find((c) => c.path === prevFile.path && c.staged === prevFile.staged) : null) ??
        changes[0] ??
        null
      const nextActiveDiff = nextFile
        ? await getWorkspaceApi().getFileDiff(dir, nextFile.path, nextFile.staged, nextFile.code)
        : null
      if (seq !== repoReqSeq || normalizeGitDirKey(get().currentDir) !== key) return

      set((s) => ({
        summary,
        summaryByDir: { ...s.summaryByDir, [key]: summary },
        changes,
        branches,
        worktrees,
        stashes,
        opState,
        commits,
        selectedCommit: stillExists,
        ...(stillExists ? {} : { commitDetail: null, commitFileDiff: null }),
        selectedFile: nextFile,
        activeDiff: nextActiveDiff,
        loading: false
      }))
    } catch {
      if (seq === repoReqSeq) {
        set({ loading: false })
      }
    }
  },

  setGraphQuery: async (dir, patch) => {
    const nextQuery: GitGraphQuery = { ...get().graphQuery, ...patch }
    set({ graphQuery: nextQuery })
    if (!dir) return
    const seq = ++repoReqSeq
    const key = normalizeGitDirKey(dir)
    const commits = await getWorkspaceApi().getCommitGraph(dir, nextQuery)
    if (seq !== repoReqSeq || normalizeGitDirKey(get().currentDir) !== key) return
    set({ commits })
  },

  selectCommit: async (dir, commit) => {
    const seq = ++commitReqSeq
    if (!commit) {
      set({ selectedCommit: null, commitDetail: null, commitFileDiff: null })
      return
    }
    const key = normalizeGitDirKey(dir)
    set({ selectedCommit: commit, selectedStashDiff: null, commitDetail: null, commitFileDiff: null })
    const detail = await getWorkspaceApi().getCommitDetail(dir, commit.hash)
    if (seq !== commitReqSeq || normalizeGitDirKey(get().currentDir) !== key) return
    set({ commitDetail: detail })
    if (detail.files.length > 0) {
      const firstFile = detail.files[0].path
      const diff = await getWorkspaceApi().getCommitFileDiff(dir, commit.hash, firstFile)
      if (seq !== commitReqSeq || normalizeGitDirKey(get().currentDir) !== key) return
      set({ commitFileDiff: diff })
    }
  },

  openCommitFileDiff: async (dir, hash, filePath) => {
    const seq = ++commitReqSeq
    const key = normalizeGitDirKey(dir)
    const diff = await getWorkspaceApi().getCommitFileDiff(dir, hash, filePath)
    if (seq !== commitReqSeq || normalizeGitDirKey(get().currentDir) !== key) return
    set({ commitFileDiff: diff })
  },

  openStashDiff: async (dir, ref) => {
    const key = normalizeGitDirKey(dir)
    set({
      selectedStashDiff: { ref, diff: 'Đang tải nội dung patch Stash…' },
      selectedCommit: null,
      commitDetail: null,
      commitFileDiff: null
    })
    const diff = await getWorkspaceApi().getGitStashDiff(dir, ref)
    if (normalizeGitDirKey(get().currentDir) === key && get().selectedStashDiff?.ref === ref) {
      set({ selectedStashDiff: { ref, diff } })
    }
  },

  clearStashDiff: () => set({ selectedStashDiff: null }),

  openWorkingDiff: async (dir, change) => {
    const seq = ++fileDiffReqSeq
    const key = normalizeGitDirKey(dir)
    const diff = await getWorkspaceApi().getFileDiff(dir, change.path, change.staged, change.code)
    if (seq !== fileDiffReqSeq || normalizeGitDirKey(get().currentDir) !== key) return
    set({ activeDiff: diff, selectedFile: change })
  },

  openTurnFileDiff: async (dir, preTreeHash, postTreeHash, filePath) => {
    const diff = await getWorkspaceApi().getTurnFileDiff(dir, preTreeHash, postTreeHash, filePath)
    set({ activeDiff: diff, selectedFile: { path: filePath, code: 'M', staged: false } })
  },

  clearDiff: () => set({ activeDiff: null, selectedFile: null }),

  // === Multi-Tab Git Studio ===
  openGitTab: (repoDir, opts = {}) => {
    const cleanDir = repoDir.trim()
    const key = normalizeGitDirKey(cleanDir)
    const tabs = get().gitTabs
    if (!opts.allowDuplicate) {
      const existing = tabs.find((t) => normalizeGitDirKey(t.repoDir) === key)
      if (existing) {
        const nextTabs = opts.initialSubView
          ? tabs.map((t) => (t.id === existing.id ? { ...t, activeSubView: opts.initialSubView! } : t))
          : tabs
        const nextActive = opts.focus !== false ? existing.id : get().activeGitTabId
        set({ gitTabs: nextTabs, activeGitTabId: nextActive })
        persistGitTabs(nextTabs, nextActive)
        return existing
      }
    }

    const created: GitTabDescriptor = {
      id: makeGitTabId(),
      repoDir: cleanDir,
      title: opts.title || repoBaseName(cleanDir),
      pinned: false,
      activeSubView: opts.initialSubView ?? 'status'
    }
    const nextTabs = [...tabs, created]
    const nextActive = opts.focus !== false ? created.id : get().activeGitTabId ?? created.id
    set((s) => ({
      gitTabs: nextTabs,
      activeGitTabId: nextActive,
      tabStates: {
        ...s.tabStates,
        [created.id]: s.tabStates[created.id] ?? createEmptyGitTabState()
      }
    }))
    persistGitTabs(nextTabs, nextActive)
    return created
  },

  closeGitTab: (tabId) => {
    const { gitTabs, activeGitTabId, closedGitTabs, tabStates } = get()
    const idx = gitTabs.findIndex((t) => t.id === tabId)
    if (idx === -1) return null
    const removed = gitTabs[idx]
    const nextTabs = gitTabs.filter((t) => t.id !== tabId)
    const nextActive =
      activeGitTabId === tabId
        ? nextTabs[Math.min(idx, nextTabs.length - 1)]?.id ?? null
        : activeGitTabId
    const nextStates = { ...tabStates }
    delete nextStates[tabId]
    const nextClosed = [removed, ...closedGitTabs].slice(0, 15)
    set({
      gitTabs: nextTabs,
      activeGitTabId: nextActive,
      closedGitTabs: nextClosed,
      tabStates: nextStates
    })
    persistGitTabs(nextTabs, nextActive)
    return removed
  },

  reopenClosedGitTab: () => {
    const { closedGitTabs, gitTabs } = get()
    if (closedGitTabs.length === 0) return null
    const [head, ...rest] = closedGitTabs
    const existing = gitTabs.find((t) => t.id === head.id)
    if (existing) {
      set({ activeGitTabId: existing.id, closedGitTabs: rest })
      persistGitTabs(gitTabs, existing.id)
      return existing
    }
    const nextTabs = [...gitTabs, head]
    set((s) => ({
      gitTabs: nextTabs,
      activeGitTabId: head.id,
      closedGitTabs: rest,
      tabStates: {
        ...s.tabStates,
        [head.id]: s.tabStates[head.id] ?? createEmptyGitTabState()
      }
    }))
    persistGitTabs(nextTabs, head.id)
    return head
  },

  closeOtherGitTabs: (tabId) => {
    const { gitTabs, closedGitTabs, tabStates } = get()
    if (!gitTabs.some((t) => t.id === tabId)) return
    const nextTabs = gitTabs.filter((t) => t.id === tabId || t.pinned)
    const removed = gitTabs.filter((t) => t.id !== tabId && !t.pinned)
    const nextStates: Record<string, GitTabState> = {}
    for (const t of nextTabs) {
      nextStates[t.id] = tabStates[t.id] ?? createEmptyGitTabState()
    }
    set({
      gitTabs: nextTabs,
      activeGitTabId: tabId,
      closedGitTabs: [...removed.reverse(), ...closedGitTabs].slice(0, 15),
      tabStates: nextStates
    })
    persistGitTabs(nextTabs, tabId)
  },

  closeGitTabsToRight: (tabId) => {
    const { gitTabs, activeGitTabId, closedGitTabs, tabStates } = get()
    const idx = gitTabs.findIndex((t) => t.id === tabId)
    if (idx === -1) return
    const nextTabs = gitTabs.filter((t, i) => i <= idx || t.pinned)
    const removed = gitTabs.filter((t, i) => i > idx && !t.pinned)
    const nextActive = activeGitTabId && nextTabs.some((t) => t.id === activeGitTabId) ? activeGitTabId : tabId
    const nextStates: Record<string, GitTabState> = {}
    for (const t of nextTabs) {
      nextStates[t.id] = tabStates[t.id] ?? createEmptyGitTabState()
    }
    set({
      gitTabs: nextTabs,
      activeGitTabId: nextActive,
      closedGitTabs: [...removed.reverse(), ...closedGitTabs].slice(0, 15),
      tabStates: nextStates
    })
    persistGitTabs(nextTabs, nextActive)
  },

  togglePinGitTab: (tabId) => {
    const { gitTabs, activeGitTabId } = get()
    const toggled = gitTabs.map((t) => (t.id === tabId ? { ...t, pinned: !t.pinned } : t))
    const pinned = toggled.filter((t) => t.pinned)
    const unpinned = toggled.filter((t) => !t.pinned)
    const nextTabs = [...pinned, ...unpinned]
    set({ gitTabs: nextTabs })
    persistGitTabs(nextTabs, activeGitTabId)
  },

  reorderGitTabs: (fromIndex, toIndex) => {
    const { gitTabs, activeGitTabId } = get()
    if (
      fromIndex === toIndex ||
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= gitTabs.length ||
      toIndex >= gitTabs.length
    ) {
      return
    }
    const next = [...gitTabs]
    const [moved] = next.splice(fromIndex, 1)
    next.splice(toIndex, 0, moved)
    set({ gitTabs: next })
    persistGitTabs(next, activeGitTabId)
  },

  duplicateGitTab: (tabId) => {
    const src = get().gitTabs.find((t) => t.id === tabId)
    if (!src) return null
    return get().openGitTab(src.repoDir, {
      focus: true,
      allowDuplicate: true,
      initialSubView: src.activeSubView === 'status' ? 'history' : 'status',
      title: src.title
    })
  },

  setActiveGitTab: (tabId) => {
    const { gitTabs } = get()
    if (!gitTabs.some((t) => t.id === tabId)) return
    set({ activeGitTabId: tabId })
    persistGitTabs(gitTabs, tabId)
  },

  setTabSubView: (tabId, subView) => {
    const nextTabs = get().gitTabs.map((t) => (t.id === tabId ? { ...t, activeSubView: subView } : t))
    set({ gitTabs: nextTabs })
    persistGitTabs(nextTabs, get().activeGitTabId)
  },

  patchTabState: (tabId, patch) => {
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, ...patch }))
    }))
  },

  refreshTabRepo: async (tabId, queryOverride) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab || !tab.repoDir) return
    const dir = tab.repoDir
    const key = normalizeGitDirKey(dir)
    const seq = (tabRepoSeq[tabId] = (tabRepoSeq[tabId] ?? 0) + 1)
    const curState = get().tabStates[tabId] ?? createEmptyGitTabState()
    const nextQuery = queryOverride ?? curState.graphQuery

    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({
        ...prev,
        loading: true,
        graphQuery: nextQuery
      }))
    }))

    try {
      const [summary, changes, branches, remotes, worktrees, stashes, opState, commits] = await Promise.all([
        getWorkspaceApi().getRepoSummary(dir, true),
        getWorkspaceApi().getWorkingChanges(dir),
        getWorkspaceApi().listBranches(dir),
        getWorkspaceApi().listGitRemotes(dir),
        getWorkspaceApi().listWorktrees(dir),
        getWorkspaceApi().listGitStashes(dir),
        getWorkspaceApi().getRepoOperationState(dir),
        getWorkspaceApi().getCommitGraph(dir, nextQuery)
      ])
      if (seq !== tabRepoSeq[tabId]) return

      const latest = get().tabStates[tabId] ?? createEmptyGitTabState()
      const stillExists = latest.selectedCommit
        ? commits.find((c) => c.hash === latest.selectedCommit!.hash) ?? null
        : null
      const nextFile =
        (latest.selectedFile
          ? changes.find((c) => c.path === latest.selectedFile!.path && c.staged === latest.selectedFile!.staged)
          : null) ??
        changes[0] ??
        null
      const nextActiveDiff = nextFile
        ? await getWorkspaceApi().getFileDiff(dir, nextFile.path, nextFile.staged, nextFile.code)
        : null
      if (seq !== tabRepoSeq[tabId]) return

      const validPathSet = new Set(changes.map((c) => `${c.path}:${c.staged}`))
      const nextSelectedPaths = latest.selectedFilePaths.filter((k) => validPathSet.has(k))

      set((s) => ({
        summaryByDir: { ...s.summaryByDir, [key]: summary },
        tabStates: updateTabStateMap(s, tabId, (prev) => ({
          ...prev,
          summary,
          changes,
          branches,
          remotes,
          worktrees,
          stashes,
          opState,
          commits,
          selectedCommit: stillExists,
          ...(stillExists ? {} : { commitDetail: null, commitFileDiff: null }),
          selectedFile: nextFile,
          selectedFilePaths: nextSelectedPaths,
          activeDiff: nextActiveDiff,
          loading: false
        }))
      }))
    } catch {
      if (seq === tabRepoSeq[tabId]) {
        set((s) => ({
          tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, loading: false }))
        }))
      }
    }
  },

  refreshAllTabSummaries: async () => {
    const tabs = get().gitTabs
    if (tabs.length === 0) return
    const uniqueDirs = Array.from(new Set(tabs.map((t) => t.repoDir).filter(Boolean)))
    const results = await Promise.all(
      uniqueDirs.map(async (dir) => {
        try {
          const [summary, opState] = await Promise.all([
            getWorkspaceApi().getRepoSummary(dir),
            getWorkspaceApi().getRepoOperationState(dir)
          ])
          return { dir, key: normalizeGitDirKey(dir), summary, opState }
        } catch {
          return null
        }
      })
    )

    set((s) => {
      const nextSummaryByDir = { ...s.summaryByDir }
      const nextTabStates = { ...s.tabStates }
      for (const item of results) {
        if (!item) continue
        nextSummaryByDir[item.key] = item.summary
        for (const tab of s.gitTabs) {
          if (normalizeGitDirKey(tab.repoDir) === item.key) {
            const prev = nextTabStates[tab.id] ?? createEmptyGitTabState()
            nextTabStates[tab.id] = { ...prev, summary: item.summary, opState: item.opState }
          }
        }
      }
      return { summaryByDir: nextSummaryByDir, tabStates: nextTabStates }
    })
  },

  setTabGraphQuery: async (tabId, patch) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    const cur = get().tabStates[tabId] ?? createEmptyGitTabState()
    const nextQuery: GitGraphQuery = { ...cur.graphQuery, ...patch }
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, graphQuery: nextQuery }))
    }))
    const seq = (tabRepoSeq[tabId] = (tabRepoSeq[tabId] ?? 0) + 1)
    const commits = await getWorkspaceApi().getCommitGraph(tab.repoDir, nextQuery)
    if (seq !== tabRepoSeq[tabId]) return
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, commits }))
    }))
  },

  selectTabCommit: async (tabId, commit) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    const seq = (tabCommitSeq[tabId] = (tabCommitSeq[tabId] ?? 0) + 1)
    if (!commit) {
      set((s) => ({
        tabStates: updateTabStateMap(s, tabId, (prev) => ({
          ...prev,
          selectedCommit: null,
          compareCommit: null,
          commitDetail: null,
          commitRangeDiff: null,
          commitFileDiff: null
        }))
      }))
      return
    }
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({
        ...prev,
        selectedCommit: commit,
        compareCommit: null,
        commitRangeDiff: null,
        selectedStashDiff: null,
        commitDetail: null,
        commitFileDiff: null
      }))
    }))

    const detail = await getWorkspaceApi().getCommitDetail(tab.repoDir, commit.hash)
    if (seq !== tabCommitSeq[tabId]) return
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, commitDetail: detail }))
    }))
    if (detail.files.length > 0) {
      const diff = await getWorkspaceApi().getCommitFileDiff(tab.repoDir, commit.hash, detail.files[0].path)
      if (seq !== tabCommitSeq[tabId]) return
      set((s) => ({
        tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, commitFileDiff: diff }))
      }))
    }
  },

  compareTabCommit: async (tabId, fromCommit, toCommit) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    const seq = (tabCommitSeq[tabId] = (tabCommitSeq[tabId] ?? 0) + 1)
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({
        ...prev,
        selectedCommit: fromCommit,
        compareCommit: toCommit,
        selectedStashDiff: null,
        commitRangeDiff: null,
        commitFileDiff: null
      }))
    }))

    const rangeDiff = await getWorkspaceApi().getCommitRangeDiff(tab.repoDir, fromCommit.hash, toCommit.hash)
    if (seq !== tabCommitSeq[tabId]) return
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, commitRangeDiff: rangeDiff }))
    }))
    if (rangeDiff.files.length > 0) {
      const diff = await getWorkspaceApi().getCommitRangeFileDiff(
        tab.repoDir,
        fromCommit.hash,
        toCommit.hash,
        rangeDiff.files[0].path
      )
      if (seq !== tabCommitSeq[tabId]) return
      set((s) => ({
        tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, commitFileDiff: diff }))
      }))
    }
  },

  clearTabCompare: (tabId) => {
    const cur = get().tabStates[tabId]
    if (!cur?.selectedCommit) {
      set((s) => ({
        tabStates: updateTabStateMap(s, tabId, (prev) => ({
          ...prev,
          compareCommit: null,
          commitRangeDiff: null
        }))
      }))
      return
    }
    void get().selectTabCommit(tabId, cur.selectedCommit)
  },

  openTabCommitFileDiff: async (tabId, hash, filePath) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    const seq = (tabCommitSeq[tabId] = (tabCommitSeq[tabId] ?? 0) + 1)
    const diff = await getWorkspaceApi().getCommitFileDiff(tab.repoDir, hash, filePath)
    if (seq !== tabCommitSeq[tabId]) return
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, commitFileDiff: diff }))
    }))
  },

  openTabCommitRangeFileDiff: async (tabId, fromHash, toHash, filePath) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    const seq = (tabCommitSeq[tabId] = (tabCommitSeq[tabId] ?? 0) + 1)
    const diff = await getWorkspaceApi().getCommitRangeFileDiff(tab.repoDir, fromHash, toHash, filePath)
    if (seq !== tabCommitSeq[tabId]) return
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, commitFileDiff: diff }))
    }))
  },

  openTabWorkingDiff: async (tabId, change) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    const seq = (tabFileDiffSeq[tabId] = (tabFileDiffSeq[tabId] ?? 0) + 1)
    const diff = await getWorkspaceApi().getFileDiff(tab.repoDir, change.path, change.staged, change.code)
    if (seq !== tabFileDiffSeq[tabId]) return
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({
        ...prev,
        activeDiff: diff,
        selectedFile: change
      }))
    }))
  },

  openTabStashDiff: async (tabId, ref) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({
        ...prev,
        selectedStashDiff: { ref, diff: 'Đang tải nội dung patch Stash…' },
        selectedCommit: null,
        compareCommit: null,
        commitDetail: null,
        commitRangeDiff: null,
        commitFileDiff: null
      }))
    }))
    const diff = await getWorkspaceApi().getGitStashDiff(tab.repoDir, ref)
    set((s) => {
      const cur = s.tabStates[tabId]
      if (cur?.selectedStashDiff?.ref !== ref) return s
      return {
        tabStates: updateTabStateMap(s, tabId, (prev) => ({
          ...prev,
          selectedStashDiff: { ref, diff }
        }))
      }
    })
  },

  clearTabStashDiff: (tabId) => {
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, selectedStashDiff: null }))
    }))
  },

  loadTabReflog: async (tabId) => {
    const tab = get().gitTabs.find((t) => t.id === tabId)
    if (!tab) return
    const entries = await getWorkspaceApi().listGitReflog(tab.repoDir, 100)
    set((s) => ({
      tabStates: updateTabStateMap(s, tabId, (prev) => ({ ...prev, reflog: entries }))
    }))
  },

  pushRecentCommitMessage: (msg) => {
    const clean = msg.trim()
    if (!clean) return
    const next = [clean, ...get().recentCommitMessages.filter((m) => m !== clean)].slice(0, 15)
    persistRecentCommitMessages(next)
    set({ recentCommitMessages: next })
  },

  updateGitAiConfig: (patch) => {
    const next = { ...get().gitAiConfig, ...patch }
    persistGitAiConfig(next)
    set({ gitAiConfig: next })
  },

  handleGitAiProgress: (ev) => {
    set((s) => ({
      aiProgressByJobId: {
        ...s.aiProgressByJobId,
        [ev.jobId]: ev
      }
    }))
  },

  resetGitTabsForTest: () => {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(GIT_TABS_STORAGE_KEY)
      window.localStorage.removeItem(GIT_AI_STORAGE_KEY)
      window.localStorage.removeItem(GIT_RECENT_MSGS_KEY)
    }
    set({
      gitTabs: [],
      activeGitTabId: null,
      closedGitTabs: [],
      tabStates: {},
      gitAiConfig: { ...DEFAULT_GIT_AI_CONFIG },
      recentCommitMessages: [],
      aiProgressByJobId: {}
    })
  }
}))
