import type { WorkspaceApi } from '@shared/types/ipc'
import { bridgeUrl, createTauriTransport, createWsTransport, isTauri, type Transport } from './transport'

/**
 * `WorkspaceApi` backed by the Rust core. Method names are the RPC method
 * names; listeners map to push channels. Keeping the existing interface means
 * every UI module works unchanged on top of the new core.
 */

const PUSH_CHANNELS: Record<string, string> = {
  onAiEvent: 'ai:event',
  onAiSessionStatus: 'ai:status',
  onPtyData: 'pty:data',
  onPtyExit: 'pty:exit',
  onAppsAlert: 'apps:alert',
  onGitAiProgress: 'git:aiProgress',
  onNoteDocked: 'note:docked',
  onUpdateProgress: 'app:updateProgress'
}

/** Methods whose callers do not await a result (typing into a terminal). */
const FIRE_AND_FORGET = new Set(['writePty', 'resizePty'])

export function createWorkspaceApi(transport: Transport): WorkspaceApi {
  const cache = new Map<string, unknown>()
  return new Proxy({} as WorkspaceApi, {
    get(_t, prop) {
      if (typeof prop !== 'string') return undefined
      if (prop === 'then') return undefined // not a thenable
      const hit = cache.get(prop)
      if (hit) return hit
      let fn: unknown
      const channel = PUSH_CHANNELS[prop]
      if (channel) {
        fn = (cb: (payload: unknown) => void) => transport.subscribe(channel, cb)
      } else if (FIRE_AND_FORGET.has(prop)) {
        fn = (...args: unknown[]) => {
          transport.call(prop, args).catch((err) => console.warn(`[${prop}]`, err))
        }
      } else {
        fn = (...args: unknown[]) => transport.call(prop, args.map((a) => (a === undefined ? null : a)))
      }
      cache.set(prop, fn)
      return fn
    }
  })
}

export let transport: Transport | null = null

/** Install `window.workspaceApi` before React renders. */
export async function installWorkspaceApi(): Promise<Transport> {
  if (isTauri()) {
    transport = await createTauriTransport()
  } else {
    const url = bridgeUrl()
    if (!url) {
      throw Object.assign(
        new Error('Không tìm thấy lõi ứng dụng. Mở bằng app Tauri, hoặc thêm ?bridge=ws://127.0.0.1:17420/?token=... khi phát triển.'),
        { code: 'NO_CORE' }
      )
    }
    transport = createWsTransport(url)
  }
  window.workspaceApi = createWorkspaceApi(transport)
  return transport
}
