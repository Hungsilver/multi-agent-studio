import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { DevAppRuntime } from '../src/shared/types/apps'
import { useAppsStore } from '../src/renderer/stores/useAppsStore'

const app = (running: boolean): DevAppRuntime => ({ id: 'bff', name: 'bff', port: 7171, running }) as DevAppRuntime

describe('useAppsStore.refreshApps', () => {
  let replies: ((apps: DevAppRuntime[]) => void)[]

  beforeEach(() => {
    vi.useFakeTimers()
    replies = []
    vi.stubGlobal('window', {
      workspaceApi: { listDevApps: () => new Promise<DevAppRuntime[]>((resolve) => replies.push(resolve)) }
    })
    useAppsStore.setState({ apps: [app(false)], pendingMap: {}, failedMap: {}, loading: false })
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  const startDone = (): void => {
    useAppsStore.getState().markPending(['bff'], 'start')
    useAppsStore.getState().markPending(['bff'], 'start', true)
  }

  it('clears "starting" even when every scan is slower than the poll interval', async () => {
    startDone()
    const first = useAppsStore.getState().refreshApps(undefined, true)
    void useAppsStore.getState().refreshApps(undefined, true)
    replies[0]([app(true)])
    await first
    expect(useAppsStore.getState().pendingMap).toEqual({})
    expect(useAppsStore.getState().apps[0].running).toBe(true)
  })

  it('ignores a result older than the one already shown', async () => {
    const older = useAppsStore.getState().refreshApps()
    const newer = useAppsStore.getState().refreshApps(undefined, true)
    replies[1]([app(true)])
    await newer
    replies[0]([app(false)])
    await older
    expect(useAppsStore.getState().apps[0].running).toBe(true)
    expect(useAppsStore.getState().loading).toBe(false)
  })

  it('does not finish a restart from a scan requested before it completed', async () => {
    useAppsStore.getState().markPending(['bff'], 'restart')
    const stale = useAppsStore.getState().refreshApps(undefined, true)
    vi.advanceTimersByTime(1500)
    useAppsStore.getState().markPending(['bff'], 'restart', true)
    replies[0]([app(true)])
    await stale
    expect(useAppsStore.getState().pendingMap.bff).toBeDefined()
  })
})
