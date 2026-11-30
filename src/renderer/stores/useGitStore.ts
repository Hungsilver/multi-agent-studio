import { create } from 'zustand'
import type {
  BranchInfo,
  CommitDetail,
  CommitNode,
  DiffResult,
  FileChange,
  GitGraphQuery,
  RepoOperationState,
  RepoSummary,
  StashEntry,
  WorktreeInfo
} from '@shared/types/git'

export const GIT_OVERVIEW_TAB_ID = '__overview__'
const STORAGE_KEY = 'mas-git-workspace-v1'

export function normalizeGitDirKey(dir: string): string {
  return dir.replace(/[\\/]+$/, '').toLowerCase()
}

export interface GitRepoState {
  dir: string
  summary: RepoSummary | null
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
  activeSubTab: 'status' | 'history'
  commitDraft: string
}

export interface GitLayoutState {
  sidebarWidth: number
  sidebarCollapsed: boolean
  splitPaneRatio: number
  workingListWidth: number
  stagedRatio: number
  composerHeight: number
  historyDetailHeight: number
  historyFilesWidth: number
  conflictListWidth: number
}

export const DEFAULT_GIT_LAYOUT: GitLayoutState = {
  sidebarWidth: 248,
  sidebarCollapsed: false,
  splitPaneRatio: 0.5,
  workingListWidth: 320,
  stagedRatio: 0.48,
  composerHeight: 138,
  historyDetailHeight: 280,
  historyFilesWidth: 320,
  conflictListWidth: 256
}

const DEFAULT_GRAPH_QUERY: GitGraphQuery = {
  count: 150,
  branch: '__all__',
  search: '',
  author: '',
  filePath: '',
  firstParent: false
}

function clamp(val: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, val))
}

function clampLayout(patch: Partial<GitLayoutState>, prev: GitLayoutState): GitLayoutState {
  const merged = { ...prev, ...patch }
  return {
    sidebarWidth: Math.round(clamp(merged.sidebarWidth, 170, 420)),
    sidebarCollapsed: Boolean(merged.sidebarCollapsed),
    splitPaneRatio: clamp(merged.splitPaneRatio, 0.25, 0.75),
    workingListWidth: Math.round(clamp(merged.workingListWidth, 210, 560)),
    stagedRatio: clamp(merged.stagedRatio, 0.2, 0.8),
    composerHeight: Math.round(clamp(merged.composerHeight, 108, 320)),
    historyDetailHeight: Math.round(clamp(merged.historyDetailHeight, 160, 560)),
    historyFilesWidth: Math.round(clamp(merged.historyFilesWidth, 210, 540)),
    conflictListWidth: Math.round(clamp(merged.conflictListWidth, 180, 440))
  }
}

function createEmptyRepoState(dir: string): GitRepoState {
  return {
    dir,
    summary: null,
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
    activeSubTab: 'status',
    commitDraft: ''
  }
}

interface PersistedGitPrefs {
  openRepoDirs: string[]
  activeRepoDir: string
  splitRepoDir: string | null
  layout: GitLayoutState
}

function loadPersistedPrefs(): PersistedGitPrefs {
  try {
    if (typeof window === 'undefined' || !window.localStorage) {
      return { openRepoDirs: [], activeRepoDir: '', splitRepoDir: null, layout: { ...DEFAULT_GIT_LAYOUT } }
    }
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) {
      return { openRepoDirs: [], activeRepoDir: '', splitRepoDir: null, layout: { ...DEFAULT_GIT_LAYOUT } }
    }
    const parsed = JSON.parse(raw) as Partial<PersistedGitPrefs>
    const openRepoDirs = Array.isArray(parsed.openRepoDirs)
      ? Array.from(new Set(parsed.openRepoDirs.filter((x): x is string => typeof x === 'string' && x.trim().length > 0)))
      : []
    const activeRepoDir = typeof parsed.activeRepoDir === 'string' ? parsed.activeRepoDir : ''
    const splitRepoDir = typeof parsed.splitRepoDir === 'string' && parsed.splitRepoDir.trim() ? parsed.splitRepoDir : null
    const layout = clampLayout(parsed.layout ?? {}, DEFAULT_GIT_LAYOUT)
    return { openRepoDirs, activeRepoDir, splitRepoDir, layout }
  } catch {
    return { openRepoDirs: [], activeRepoDir: '', splitRepoDir: null, layout: { ...DEFAULT_GIT_LAYOUT } }
  }
}

function savePersistedPrefs(state: {
  openRepoDirs: string[]
  activeRepoDir: string
  splitRepoDir: string | null
  layout: GitLayoutState
}): void {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return
    window.localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({
        openRepoDirs: state.openRepoDirs,
        activeRepoDir: state.activeRepoDir,
        splitRepoDir: state.splitRepoDir,
        layout: state.layout
      })
    )
  } catch {
    // ignore storage quota errors
  }
}

interface GitState {
  // Multi-repo workspace state
  openRepoDirs: string[]
  activeRepoDir: string
  splitRepoDir: string | null
  reposByDir: Record<string, GitRepoState>
  layout: GitLayoutState

  // Backward-compatible active repo mirrors (dùng cho ChangesInspector & legacy callers)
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

  // Multi-repo actions
  seedOpenRepos: (dirs: string[], preferredActive?: string) => void
  openRepoTab: (dir: string, activate?: boolean) => void
  closeRepoTab: (dir: string) => void
  setActiveRepoDir: (dirOrOverview: string) => void
  setSplitRepoDir: (dir: string | null) => void
  setRepoSubTab: (dir: string, subTab: 'status' | 'history') => void
  setRepoCommitDraft: (dir: string, draft: string) => void
  updateLayout: (patch: Partial<GitLayoutState>) => void
  resetLayout: () => void
  refreshAllRepoSummaries: (dirs: string[], includeDetails?: boolean) => Promise<void>

  // Repo Git data actions
  ensureSummaryForDir: (dir: string, includeDetails?: boolean) => Promise<void>
  refreshWorking: (dir: string) => Promise<void>
  refreshFullRepo: (dir: string, queryOverride?: GitGraphQuery) => Promise<void>
  setGraphQuery: (dir: string, patch: Partial<GitGraphQuery>) => Promise<void>
  selectCommit: (dir: string, commit: CommitNode | null) => Promise<void>
  openCommitFileDiff: (dir: string, hash: string, filePath: string) => Promise<void>
  openStashDiff: (dir: string, ref: string) => Promise<void>
  clearStashDiff: (dir?: string) => void
  openWorkingDiff: (dir: string, change: FileChange) => Promise<void>
  openTurnFileDiff: (dir: string, preTreeHash: string, postTreeHash: string | null, filePath: string) => Promise<void>
  clearDiff: (dir?: string) => void
}

const repoReqSeqMap = new Map<string, number>()
const commitReqSeqMap = new Map<string, number>()
const fileDiffReqSeqMap = new Map<string, number>()

function nextSeq(map: Map<string, number>, key: string): number {
  const next = (map.get(key) ?? 0) + 1
  map.set(key, next)
  return next
}

function mirrorFieldsFromRepo(repo: GitRepoState | undefined): Partial<GitState> {
  if (!repo) {
    return {
      currentDir: '',
      summary: null,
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
      loading: false
    }
  }
  return {
    currentDir: repo.dir,
    summary: repo.summary,
    changes: repo.changes,
    branches: repo.branches,
    worktrees: repo.worktrees,
    stashes: repo.stashes,
    opState: repo.opState,
    commits: repo.commits,
    graphQuery: repo.graphQuery,
    selectedCommit: repo.selectedCommit,
    commitDetail: repo.commitDetail,
    commitFileDiff: repo.commitFileDiff,
    selectedStashDiff: repo.selectedStashDiff,
    activeDiff: repo.activeDiff,
    selectedFile: repo.selectedFile,
    loading: repo.loading
  }
}

function patchRepo(
  state: GitState,
  dir: string,
  updater: (cur: GitRepoState) => GitRepoState,
  mirrorToTopLevel?: boolean
): Partial<GitState> {
  const key = normalizeGitDirKey(dir)
  const existing = state.reposByDir[key] ?? createEmptyRepoState(dir)
  const updated = updater({ ...existing, dir: existing.dir || dir })
  const nextReposByDir = { ...state.reposByDir, [key]: updated }
  const shouldMirror =
    mirrorToTopLevel ??
    (normalizeGitDirKey(state.activeRepoDir) === key ||
      (state.activeRepoDir === '' && normalizeGitDirKey(state.currentDir) === key) ||
      normalizeGitDirKey(state.currentDir) === key)

  return {
    reposByDir: nextReposByDir,
    ...(updated.summary ? { summaryByDir: { ...state.summaryByDir, [key]: updated.summary } } : {}),
    ...(shouldMirror ? mirrorFieldsFromRepo(updated) : {})
  }
}

const initialPrefs = loadPersistedPrefs()

export const useGitStore = create<GitState>((set, get) => ({
  openRepoDirs: initialPrefs.openRepoDirs,
  activeRepoDir: initialPrefs.activeRepoDir,
  splitRepoDir: initialPrefs.splitRepoDir,
  reposByDir: {},
  layout: initialPrefs.layout,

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

  seedOpenRepos: (dirs, preferredActive) => {
    const clean = dirs.filter((d) => Boolean(d?.trim()))
    const cur = get()
    const seen = new Set(cur.openRepoDirs.map((d) => normalizeGitDirKey(d)))
    const nextOpen = [...cur.openRepoDirs]

    if (nextOpen.length === 0) {
      for (const d of clean) {
        const k = normalizeGitDirKey(d)
        if (!seen.has(k)) {
          seen.add(k)
          nextOpen.push(d)
        }
      }
    } else if (preferredActive && !seen.has(normalizeGitDirKey(preferredActive))) {
      nextOpen.push(preferredActive)
    }

    let nextActive = cur.activeRepoDir
    if (!nextActive && nextOpen.length > 0) {
      nextActive = preferredActive || nextOpen[0]
    }
    if (nextActive && nextActive !== GIT_OVERVIEW_TAB_ID) {
      const k = normalizeGitDirKey(nextActive)
      if (!nextOpen.some((d) => normalizeGitDirKey(d) === k)) {
        nextOpen.push(nextActive)
      }
    }

    const activeRepo = nextActive && nextActive !== GIT_OVERVIEW_TAB_ID ? cur.reposByDir[normalizeGitDirKey(nextActive)] : undefined
    set({
      openRepoDirs: nextOpen,
      activeRepoDir: nextActive,
      ...(activeRepo ? mirrorFieldsFromRepo(activeRepo) : {})
    })
    savePersistedPrefs({ openRepoDirs: nextOpen, activeRepoDir: nextActive, splitRepoDir: cur.splitRepoDir, layout: cur.layout })
  },

  openRepoTab: (dir, activate = true) => {
    if (!dir?.trim()) return
    const key = normalizeGitDirKey(dir)
    const cur = get()
    const existing = cur.openRepoDirs.find((d) => normalizeGitDirKey(d) === key)
    const nextOpen = existing ? cur.openRepoDirs : [...cur.openRepoDirs, dir]
    const nextActive = activate ? existing || dir : cur.activeRepoDir
    const repoObj = cur.reposByDir[key] ?? createEmptyRepoState(existing || dir)

    set({
      openRepoDirs: nextOpen,
      activeRepoDir: nextActive,
      reposByDir: { ...cur.reposByDir, [key]: repoObj },
      ...(activate ? mirrorFieldsFromRepo(repoObj) : {})
    })
    savePersistedPrefs({ openRepoDirs: nextOpen, activeRepoDir: nextActive, splitRepoDir: cur.splitRepoDir, layout: cur.layout })
  },

  closeRepoTab: (dir) => {
    const key = normalizeGitDirKey(dir)
    const cur = get()
    const nextOpen = cur.openRepoDirs.filter((d) => normalizeGitDirKey(d) !== key)
    let nextActive = cur.activeRepoDir
    if (normalizeGitDirKey(cur.activeRepoDir) === key) {
      nextActive = nextOpen[0] ?? GIT_OVERVIEW_TAB_ID
    }
    let nextSplit = cur.splitRepoDir
    if (nextSplit && normalizeGitDirKey(nextSplit) === key) {
      nextSplit = null
    }
    const repoObj = nextActive !== GIT_OVERVIEW_TAB_ID ? cur.reposByDir[normalizeGitDirKey(nextActive)] : undefined
    set({
      openRepoDirs: nextOpen,
      activeRepoDir: nextActive,
      splitRepoDir: nextSplit,
      ...mirrorFieldsFromRepo(repoObj)
    })
    savePersistedPrefs({ openRepoDirs: nextOpen, activeRepoDir: nextActive, splitRepoDir: nextSplit, layout: cur.layout })
  },

  setActiveRepoDir: (dirOrOverview) => {
    const cur = get()
    let nextOpen = cur.openRepoDirs
    let target = dirOrOverview
    if (dirOrOverview && dirOrOverview !== GIT_OVERVIEW_TAB_ID) {
      const key = normalizeGitDirKey(dirOrOverview)
      const matched = cur.openRepoDirs.find((d) => normalizeGitDirKey(d) === key)
      if (matched) {
        target = matched
      } else {
        nextOpen = [...cur.openRepoDirs, dirOrOverview]
      }
    }
    const repoObj = target !== GIT_OVERVIEW_TAB_ID ? cur.reposByDir[normalizeGitDirKey(target)] : undefined
    set({
      openRepoDirs: nextOpen,
      activeRepoDir: target,
      ...(repoObj ? mirrorFieldsFromRepo(repoObj) : { currentDir: target === GIT_OVERVIEW_TAB_ID ? '' : target })
    })
    savePersistedPrefs({ openRepoDirs: nextOpen, activeRepoDir: target, splitRepoDir: cur.splitRepoDir, layout: cur.layout })
  },

  setSplitRepoDir: (dir) => {
    const cur = get()
    const nextSplit = dir?.trim() ? dir : null
    set({ splitRepoDir: nextSplit })
    savePersistedPrefs({ openRepoDirs: cur.openRepoDirs, activeRepoDir: cur.activeRepoDir, splitRepoDir: nextSplit, layout: cur.layout })
  },

  setRepoSubTab: (dir, subTab) => {
    set((s) => patchRepo(s, dir, (r) => ({ ...r, activeSubTab: subTab })))
  },

  setRepoCommitDraft: (dir, draft) => {
    set((s) => patchRepo(s, dir, (r) => ({ ...r, commitDraft: draft })))
  },

  updateLayout: (patch) => {
    const cur = get()
    const nextLayout = clampLayout(patch, cur.layout)
    set({ layout: nextLayout })
    savePersistedPrefs({
      openRepoDirs: cur.openRepoDirs,
      activeRepoDir: cur.activeRepoDir,
      splitRepoDir: cur.splitRepoDir,
      layout: nextLayout
    })
  },

  resetLayout: () => {
    const cur = get()
    const nextLayout = { ...DEFAULT_GIT_LAYOUT }
    set({ layout: nextLayout })
    savePersistedPrefs({
      openRepoDirs: cur.openRepoDirs,
      activeRepoDir: cur.activeRepoDir,
      splitRepoDir: cur.splitRepoDir,
      layout: nextLayout
    })
  },

  refreshAllRepoSummaries: async (dirs, includeDetails = true) => {
    const unique = Array.from(new Map(dirs.filter(Boolean).map((d) => [normalizeGitDirKey(d), d])).values())
    await Promise.all(
      unique.map(async (dir) => {
        try {
          const [summary, opState] = await Promise.all([
            window.workspaceApi.getRepoSummary(dir, includeDetails),
            window.workspaceApi.getRepoOperationState(dir)
          ])
          set((s) => patchRepo(s, dir, (r) => ({ ...r, summary, opState })))
        } catch {
          // ignore unavailable dirs
        }
      })
    )
  },

  ensureSummaryForDir: async (dir, includeDetails = false) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const summary = await window.workspaceApi.getRepoSummary(dir, includeDetails)
    set((s) => ({
      ...patchRepo(s, dir, (r) => ({ ...r, summary })),
      summaryByDir: { ...s.summaryByDir, [key]: summary }
    }))
  },

  refreshWorking: async (dir) => {
    if (!dir) return
    const [summary, changes, opState] = await Promise.all([
      window.workspaceApi.getRepoSummary(dir),
      window.workspaceApi.getWorkingChanges(dir),
      window.workspaceApi.getRepoOperationState(dir)
    ])
    set((s) =>
      patchRepo(
        s,
        dir,
        (r) => ({ ...r, summary, changes, opState }),
        true
      )
    )
  },

  refreshFullRepo: async (dir, queryOverride) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const seq = nextSeq(repoReqSeqMap, key)
    const existing = get().reposByDir[key]
    const nextQuery = queryOverride ?? existing?.graphQuery ?? { ...DEFAULT_GRAPH_QUERY }

    set((s) =>
      patchRepo(s, dir, (r) => ({
        ...r,
        loading: true,
        graphQuery: nextQuery
      }))
    )

    try {
      const [summary, changes, branches, worktrees, stashes, opState, commits] = await Promise.all([
        window.workspaceApi.getRepoSummary(dir, true),
        window.workspaceApi.getWorkingChanges(dir),
        window.workspaceApi.listBranches(dir),
        window.workspaceApi.listWorktrees(dir),
        window.workspaceApi.listGitStashes(dir),
        window.workspaceApi.getRepoOperationState(dir),
        window.workspaceApi.getCommitGraph(dir, nextQuery)
      ])
      if (seq !== repoReqSeqMap.get(key)) return

      const latestRepo = get().reposByDir[key]
      const prevSel = latestRepo?.selectedCommit ?? null
      const stillExists = prevSel ? commits.find((c) => c.hash === prevSel.hash) ?? null : null
      const prevFile = latestRepo?.selectedFile ?? null
      const nextFile =
        (prevFile ? changes.find((c) => c.path === prevFile.path && c.staged === prevFile.staged) : null) ??
        changes[0] ??
        null
      const nextActiveDiff = nextFile
        ? await window.workspaceApi.getFileDiff(dir, nextFile.path, nextFile.staged, nextFile.code)
        : null
      if (seq !== repoReqSeqMap.get(key)) return

      set((s) =>
        patchRepo(s, dir, (r) => ({
          ...r,
          summary,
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
      )
    } catch {
      if (seq === repoReqSeqMap.get(key)) {
        set((s) => patchRepo(s, dir, (r) => ({ ...r, loading: false })))
      }
    }
  },

  setGraphQuery: async (dir, patch) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const curQuery = get().reposByDir[key]?.graphQuery ?? { ...DEFAULT_GRAPH_QUERY }
    const nextQuery: GitGraphQuery = { ...curQuery, ...patch }
    set((s) => patchRepo(s, dir, (r) => ({ ...r, graphQuery: nextQuery })))
    const seq = nextSeq(repoReqSeqMap, key)
    const commits = await window.workspaceApi.getCommitGraph(dir, nextQuery)
    if (seq !== repoReqSeqMap.get(key)) return
    set((s) => patchRepo(s, dir, (r) => ({ ...r, commits })))
  },

  selectCommit: async (dir, commit) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const seq = nextSeq(commitReqSeqMap, key)
    if (!commit) {
      set((s) =>
        patchRepo(s, dir, (r) => ({ ...r, selectedCommit: null, commitDetail: null, commitFileDiff: null }))
      )
      return
    }
    set((s) =>
      patchRepo(s, dir, (r) => ({
        ...r,
        selectedCommit: commit,
        selectedStashDiff: null,
        commitDetail: null,
        commitFileDiff: null
      }))
    )
    const detail = await window.workspaceApi.getCommitDetail(dir, commit.hash)
    if (seq !== commitReqSeqMap.get(key)) return
    set((s) => patchRepo(s, dir, (r) => ({ ...r, commitDetail: detail })))
    if (detail.files.length > 0) {
      const firstFile = detail.files[0].path
      const diff = await window.workspaceApi.getCommitFileDiff(dir, commit.hash, firstFile)
      if (seq !== commitReqSeqMap.get(key)) return
      set((s) => patchRepo(s, dir, (r) => ({ ...r, commitFileDiff: diff })))
    }
  },

  openCommitFileDiff: async (dir, hash, filePath) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const seq = nextSeq(commitReqSeqMap, key)
    const diff = await window.workspaceApi.getCommitFileDiff(dir, hash, filePath)
    if (seq !== commitReqSeqMap.get(key)) return
    set((s) => patchRepo(s, dir, (r) => ({ ...r, commitFileDiff: diff })))
  },

  openStashDiff: async (dir, ref) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    set((s) =>
      patchRepo(s, dir, (r) => ({
        ...r,
        selectedStashDiff: { ref, diff: 'Đang tải nội dung patch Stash…' },
        selectedCommit: null,
        commitDetail: null,
        commitFileDiff: null
      }))
    )
    const diff = await window.workspaceApi.getGitStashDiff(dir, ref)
    const curRef = get().reposByDir[key]?.selectedStashDiff?.ref
    if (curRef === ref) {
      set((s) => patchRepo(s, dir, (r) => ({ ...r, selectedStashDiff: { ref, diff } })))
    }
  },

  clearStashDiff: (dir) => {
    const target = dir || get().activeRepoDir || get().currentDir
    if (!target || target === GIT_OVERVIEW_TAB_ID) {
      set({ selectedStashDiff: null })
      return
    }
    set((s) => patchRepo(s, target, (r) => ({ ...r, selectedStashDiff: null })))
  },

  openWorkingDiff: async (dir, change) => {
    if (!dir) return
    const key = normalizeGitDirKey(dir)
    const seq = nextSeq(fileDiffReqSeqMap, key)
    const diff = await window.workspaceApi.getFileDiff(dir, change.path, change.staged, change.code)
    if (seq !== fileDiffReqSeqMap.get(key)) return
    set((s) => patchRepo(s, dir, (r) => ({ ...r, activeDiff: diff, selectedFile: change }), true))
  },

  openTurnFileDiff: async (dir, preTreeHash, postTreeHash, filePath) => {
    if (!dir) return
    const diff = await window.workspaceApi.getTurnFileDiff(dir, preTreeHash, postTreeHash, filePath)
    const change: FileChange = { path: filePath, code: 'M', staged: false }
    set((s) => patchRepo(s, dir, (r) => ({ ...r, activeDiff: diff, selectedFile: change }), true))
  },

  clearDiff: (dir) => {
    const target = dir || get().activeRepoDir || get().currentDir
    if (!target || target === GIT_OVERVIEW_TAB_ID) {
      set({ activeDiff: null, selectedFile: null })
      return
    }
    set((s) => patchRepo(s, target, (r) => ({ ...r, activeDiff: null, selectedFile: null }), true))
  }
}))
