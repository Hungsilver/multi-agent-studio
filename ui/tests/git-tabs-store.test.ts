import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useGitStore } from '../src/renderer/stores/useGitStore'

function installMockWindowAndStorage() {
  const storage = new Map<string, string>()
  const mockLocalStorage = {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => {
      storage.set(key, String(value))
    },
    removeItem: (key: string) => {
      storage.delete(key)
    },
    clear: () => {
      storage.clear()
    }
  }

  const mockWorkspaceApi = {
    getRepoSummary: vi.fn(async (dir: string) => ({
      isRepo: true,
      root: dir,
      branch: dir.includes('alpha') ? 'main' : 'feat/tabs',
      upstream: 'origin/main',
      ahead: 1,
      behind: 0,
      dirtyCount: 2,
      stagedCount: 1,
      unstagedCount: 1,
      untrackedCount: 0,
      conflictCount: 0,
      stashCount: 1,
      additions: 5,
      deletions: 2
    })),
    getWorkingChanges: vi.fn(async () => []),
    listBranches: vi.fn(async () => []),
    listGitRemotes: vi.fn(async () => []),
    listWorktrees: vi.fn(async () => []),
    listGitStashes: vi.fn(async () => []),
    getRepoOperationState: vi.fn(async () => ({ operation: 'none', hasConflicts: false, conflictCount: 0 })),
    getCommitGraph: vi.fn(async () => []),
    listGitReflog: vi.fn(async () => []),
    getFileDiff: vi.fn(async () => null)
  }

  ;(globalThis as unknown as Record<string, unknown>).window = {
    localStorage: mockLocalStorage,
    workspaceApi: mockWorkspaceApi
  }

  return { storage, mockWorkspaceApi }
}

describe('useGitStore Multi-Tab Git Studio state', () => {
  let ctx: ReturnType<typeof installMockWindowAndStorage>

  beforeEach(() => {
    ctx = installMockWindowAndStorage()
    useGitStore.getState().resetGitTabsForTest()
  })

  afterEach(() => {
    delete (globalThis as unknown as Record<string, unknown>).window
  })

  it('opens multiple repository tabs, focuses existing unless allowDuplicate=true, and isolates per-tab state', () => {
    const store = useGitStore.getState()
    const tabA = store.openGitTab('D:\\repos\\alpha\\')
    const tabB = store.openGitTab('D:\\repos\\beta')

    expect(useGitStore.getState().gitTabs).toHaveLength(2)
    expect(useGitStore.getState().activeGitTabId).toBe(tabB.id)

    // Re-opening same dir focuses existing tab without duplicating
    const refocused = useGitStore.getState().openGitTab('d:/repos/alpha')
    expect(refocused.id).toBe(tabA.id)
    expect(useGitStore.getState().gitTabs).toHaveLength(2)
    expect(useGitStore.getState().activeGitTabId).toBe(tabA.id)

    // Duplicate same repo explicitly
    const dupA = useGitStore.getState().duplicateGitTab(tabA.id)
    expect(dupA).not.toBeNull()
    expect(useGitStore.getState().gitTabs).toHaveLength(3)
    expect(dupA!.repoDir).toBe(tabA.repoDir)

    // Per-tab state remains completely isolated
    useGitStore.getState().patchTabState(tabA.id, { commitDraft: 'fix: draft on A', fileTreeMode: true })
    useGitStore.getState().patchTabState(tabB.id, { commitDraft: 'feat: draft on B', fileTreeMode: false })
    expect(useGitStore.getState().tabStates[tabA.id].commitDraft).toBe('fix: draft on A')
    expect(useGitStore.getState().tabStates[tabB.id].commitDraft).toBe('feat: draft on B')
    expect(useGitStore.getState().tabStates[dupA!.id].commitDraft).toBe('')
  })

  it('supports pin/unpin, reorder, close other, close to right, and reopen closed tab', () => {
    const s = useGitStore.getState()
    const t1 = s.openGitTab('D:\\repos\\one')
    const t2 = s.openGitTab('D:\\repos\\two')
    const t3 = s.openGitTab('D:\\repos\\three')

    useGitStore.getState().togglePinGitTab(t3.id)
    expect(useGitStore.getState().gitTabs[0].id).toBe(t3.id)
    expect(useGitStore.getState().gitTabs[0].pinned).toBe(true)

    // Reorder unpinned tabs (indices 1 <-> 2)
    useGitStore.getState().reorderGitTabs(1, 2)
    expect(useGitStore.getState().gitTabs.map((t) => t.id)).toEqual([t3.id, t2.id, t1.id])

    // Close t1 and reopen it
    useGitStore.getState().closeGitTab(t1.id)
    expect(useGitStore.getState().gitTabs.map((t) => t.id)).toEqual([t3.id, t2.id])
    const reopened = useGitStore.getState().reopenClosedGitTab()
    expect(reopened?.id).toBe(t1.id)
    expect(useGitStore.getState().gitTabs).toHaveLength(3)

    // Close tabs to right of t2 (only t1 is to the right)
    useGitStore.getState().closeGitTabsToRight(t2.id)
    expect(useGitStore.getState().gitTabs.map((t) => t.id)).toEqual([t3.id, t2.id])

    // Close other tabs around t2 — pinned t3 stays open too
    const t4 = useGitStore.getState().openGitTab('D:\\repos\\four')
    expect(useGitStore.getState().gitTabs.map((t) => t.id)).toEqual([t3.id, t2.id, t4.id])
    useGitStore.getState().closeOtherGitTabs(t2.id)
    expect(useGitStore.getState().gitTabs.map((t) => t.id)).toEqual([t3.id, t2.id])
  })

  it('refreshes per-tab repository state concurrently and persists config/recent messages', async () => {
    const tAlpha = useGitStore.getState().openGitTab('D:\\repos\\alpha', { initialSubView: 'history' })
    const tBeta = useGitStore.getState().openGitTab('D:\\repos\\beta', { initialSubView: 'status' })

    await Promise.all([
      useGitStore.getState().refreshTabRepo(tAlpha.id),
      useGitStore.getState().refreshTabRepo(tBeta.id)
    ])

    expect(useGitStore.getState().tabStates[tAlpha.id].summary?.branch).toBe('main')
    expect(useGitStore.getState().tabStates[tBeta.id].summary?.branch).toBe('feat/tabs')
    expect(ctx.mockWorkspaceApi.getRepoSummary).toHaveBeenCalledTimes(2)

    useGitStore.getState().updateGitAiConfig({ commitStyle: 'concise', previewBeforeAutoCommit: false })
    useGitStore.getState().pushRecentCommitMessage('feat(git): multi-tab studio')
    useGitStore.getState().handleGitAiProgress({
      jobId: 'job-1',
      repoRoot: 'D:\\repos\\alpha',
      kind: 'resolve-conflict',
      stage: 'resolving',
      message: 'Đang sửa conflict...'
    })

    expect(useGitStore.getState().gitAiConfig.commitStyle).toBe('concise')
    expect(useGitStore.getState().recentCommitMessages[0]).toBe('feat(git): multi-tab studio')
    expect(useGitStore.getState().aiProgressByJobId['job-1']?.stage).toBe('resolving')
    expect(ctx.storage.get('aict:git-tabs:v1')).toBeTruthy()
    expect(ctx.storage.get('aict:git-ai-config:v1')).toContain('concise')
  })
})
