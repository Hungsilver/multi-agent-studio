import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAiStore } from '../src/renderer/stores/useAiStore'
import { useTerminalStore } from '../src/renderer/stores/useTerminalStore'
import { useUpdateStore } from '../src/renderer/stores/useUpdateStore'

const confirm = vi.hoisted(() => vi.fn())
vi.mock('../src/renderer/lib/confirm', () => ({ askConfirm: confirm }))

describe('useUpdateStore', () => {
  const api = {
    checkAppUpdate: vi.fn(),
    getAppVersion: vi.fn(),
    downloadAppUpdate: vi.fn(),
    installAppUpdate: vi.fn()
  }

  beforeEach(() => {
    vi.resetAllMocks()
    vi.stubGlobal('window', { workspaceApi: api })
    api.checkAppUpdate.mockResolvedValue({ version: '2.0.0', notes: 'n' })
    api.getAppVersion.mockResolvedValue({ installMode: 'packaged' })
    api.downloadAppUpdate.mockResolvedValue({ version: '2.0.0' })
    useAiStore.setState({ sessions: [] })
    useTerminalStore.setState({ tabs: [] })
    useUpdateStore.setState({ phase: 'idle', version: null, notes: null, percent: 0, error: null })
  })
  afterEach(() => vi.unstubAllGlobals())

  const state = () => useUpdateStore.getState()

  it('downloads a new version without asking', async () => {
    await state().check()
    expect(state()).toMatchObject({ phase: 'ready', version: '2.0.0' })
    expect(api.installAppUpdate).not.toHaveBeenCalled()
  })

  it('does not download when running from source', async () => {
    api.getAppVersion.mockResolvedValue({ installMode: 'source' })
    await state().check()
    expect(state().phase).toBe('available')
    expect(api.downloadAppUpdate).not.toHaveBeenCalled()
  })

  it('keeps a downloaded version installable when a later check fails', async () => {
    await state().check()
    api.checkAppUpdate.mockRejectedValue(new Error('offline'))
    await state().check()
    expect(state()).toMatchObject({ phase: 'ready', version: '2.0.0' })
  })

  it('keeps the older download when fetching a newer one fails', async () => {
    await state().check()
    api.checkAppUpdate.mockResolvedValue({ version: '2.1.0', notes: null })
    api.downloadAppUpdate.mockRejectedValue(new Error('offline'))
    await state().check()
    expect(state()).toMatchObject({ phase: 'ready', version: '2.0.0', notes: 'n' })
  })

  it('asks before stopping running work, and installs only on yes', async () => {
    await state().check()
    useTerminalStore.setState({ tabs: [{ id: 'p', exited: false }, { id: 'q', exited: true }] as never })
    useAiStore.setState({ sessions: [{ id: 's', status: 'running' }] as never })
    confirm.mockReturnValue(false)
    await state().install()
    expect(confirm.mock.calls[0][0]).toContain('1 phiên AI đang chạy và 1 terminal đang mở')
    expect(api.installAppUpdate).not.toHaveBeenCalled()
    confirm.mockReturnValue(true)
    await state().install()
    expect(api.installAppUpdate).toHaveBeenCalledOnce()
  })

  it('installs without a question when nothing is running', async () => {
    await state().check()
    await state().install()
    expect(confirm).not.toHaveBeenCalled()
    expect(api.installAppUpdate).toHaveBeenCalledOnce()
  })
})
