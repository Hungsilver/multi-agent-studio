import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AiSession } from '../src/shared/types/ai'
import { loadQueue, useAiStore } from '../src/renderer/stores/useAiStore'
import { useCompareStore } from '../src/renderer/stores/useCompareStore'

const session = (id: string, status: AiSession['status'] = 'running'): AiSession =>
  ({ id, status, title: id, provider: 'claude', workspacePath: 'C:/w', worktreePath: `C:/w/${id}`, createdAt: '', updatedAt: '' }) as AiSession

const api = {
  sendPrompt: vi.fn(), getSessionDetail: vi.fn(), listSessions: vi.fn(), stopRun: vi.fn(),
  createSession: vi.fn(), deleteSession: vi.fn(), removeWorktree: vi.fn()
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.resetAllMocks()
  vi.stubGlobal('window', { workspaceApi: api })
  api.getSessionDetail.mockResolvedValue({ session: session('s', 'idle'), turns: [], memory: {}, providerStates: [] })
  api.listSessions.mockResolvedValue([session('s', 'idle')])
  api.deleteSession.mockResolvedValue(undefined)
  api.removeWorktree.mockResolvedValue(undefined)
  useAiStore.setState({ sessions: [session('s')], queueBySession: {}, detailsBySessionId: {}, activeSessionId: null, activeDetail: null })
  useCompareStore.setState({ comparisons: [], activeId: null, startErrors: {} })
})
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

const queue = (): string[] => (useAiStore.getState().queueBySession.s ?? []).map((q) => q.prompt)

describe('prompt queue', () => {
  it('sends one queued prompt each time the session finishes', async () => {
    useAiStore.getState().enqueuePrompt({ sessionId: 's', prompt: 'một' })
    useAiStore.getState().enqueuePrompt({ sessionId: 's', prompt: 'hai' })
    useAiStore.getState().handleSessionStatus('s', 'idle')
    await vi.advanceTimersByTimeAsync(600)
    expect(api.sendPrompt).toHaveBeenCalledExactlyOnceWith({ sessionId: 's', prompt: 'một' })
    expect(queue()).toEqual(['hai'])
  })

  it('waits when the next orchestrator phase starts right away', async () => {
    useAiStore.getState().enqueuePrompt({ sessionId: 's', prompt: 'một' })
    api.listSessions.mockResolvedValue([session('s')])
    useAiStore.getState().handleSessionStatus('s', 'idle')
    useAiStore.getState().handleSessionStatus('s', 'running')
    await vi.advanceTimersByTimeAsync(600)
    expect(api.sendPrompt).not.toHaveBeenCalled()
    expect(queue()).toEqual(['một'])
  })

  it('keeps the queue after Dừng, after an error and when sending fails', async () => {
    useAiStore.getState().enqueuePrompt({ sessionId: 's', prompt: 'một' })
    await useAiStore.getState().stopRun('s')
    useAiStore.getState().handleSessionStatus('s', 'idle')
    useAiStore.getState().handleSessionStatus('s', 'error')
    await vi.advanceTimersByTimeAsync(600)
    expect(api.sendPrompt).not.toHaveBeenCalled()
    api.sendPrompt.mockRejectedValue(Object.assign(new Error('bận'), { code: 'BUSY' }))
    await useAiStore.getState().sendNextQueued('s')
    expect(queue()).toEqual(['một'])
  })
})

describe('saved queue', () => {
  it('survives a restart and ignores broken data', () => {
    const data = new Map<string, string>()
    const localStorage = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v) }
    vi.stubGlobal('window', { workspaceApi: api, localStorage })
    useAiStore.getState().enqueuePrompt({ sessionId: 's', prompt: 'một' })
    expect(loadQueue().s.map((q) => q.prompt)).toEqual(['một'])
    useAiStore.getState().removeQueued('s', loadQueue().s[0].id)
    expect(loadQueue()).toEqual({})
    data.set('mas:prompt-queue:v1', '{hỏng')
    expect(loadQueue()).toEqual({})
  })
})

describe('compare', () => {
  const req = { prompt: 'Sửa lỗi', workspacePath: 'C:/w', mode: 'edit' as const, contestants: [{ provider: 'claude' as const, model: '' }, { provider: 'codex' as const, model: '' }] }

  it('gives every AI its own worktree and the same prompt', async () => {
    api.createSession.mockResolvedValueOnce(session('a')).mockResolvedValueOnce(session('b'))
    await useCompareStore.getState().start(req)
    expect(api.createSession.mock.calls.every(([r]) => r.useWorktree)).toBe(true)
    expect(api.sendPrompt.mock.calls.map(([p]) => p)).toEqual([{ sessionId: 'a', prompt: 'Sửa lỗi' }, { sessionId: 'b', prompt: 'Sửa lỗi' }])
    expect(useCompareStore.getState().comparisons[0].sessionIds).toEqual(['a', 'b'])
  })

  it('undoes the sessions it created when one cannot be created', async () => {
    api.createSession.mockResolvedValueOnce(session('a')).mockRejectedValueOnce(new Error('hỏng'))
    await expect(useCompareStore.getState().start(req)).rejects.toThrow('hỏng')
    expect(api.removeWorktree).toHaveBeenCalledWith('C:/w', 'C:/w/a', true, true)
    expect(api.deleteSession).toHaveBeenCalledExactlyOnceWith('a')
    expect(useCompareStore.getState().comparisons).toEqual([])
  })
})
