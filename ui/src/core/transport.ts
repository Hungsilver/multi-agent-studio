/**
 * Transport between the UI and the Rust core.
 *
 * - `tauri`: in the desktop app, `invoke('rpc')` + one batched push event.
 * - `ws`:    in a plain browser during development, the same router over the
 *            dev bridge WebSocket (only compiled into debug builds of the app).
 *
 * Both speak the same protocol, so UI code cannot tell them apart.
 */

export interface RpcError extends Error {
  code: string
  details?: string
}

export interface Transport {
  readonly kind: 'tauri' | 'ws'
  call(method: string, args: unknown[]): Promise<unknown>
  subscribe(channel: string, cb: (payload: unknown) => void): () => void
}

type Listener = (payload: unknown) => void

class ListenerMap {
  private map = new Map<string, Set<Listener>>()
  add(channel: string, cb: Listener): () => void {
    let set = this.map.get(channel)
    if (!set) {
      set = new Set()
      this.map.set(channel, set)
    }
    set.add(cb)
    return () => set!.delete(cb)
  }
  dispatch(channel: string, items: unknown[]): void {
    const set = this.map.get(channel)
    if (!set || set.size === 0) return
    for (const item of items) {
      for (const cb of set) {
        try {
          cb(item)
        } catch (err) {
          console.error(`[push:${channel}] listener failed`, err)
        }
      }
    }
  }
}

export function toRpcError(raw: unknown): RpcError {
  if (raw instanceof Error) return Object.assign(raw, { code: (raw as Partial<RpcError>).code ?? 'INTERNAL' })
  if (raw && typeof raw === 'object' && 'message' in raw) {
    const r = raw as { code?: string; message: string; details?: string }
    return Object.assign(new Error(r.message), { code: r.code ?? 'INTERNAL', details: r.details })
  }
  return Object.assign(new Error(String(raw)), { code: 'INTERNAL' })
}

interface PushBatch {
  channel: string
  items: unknown[]
}

export async function createTauriTransport(): Promise<Transport> {
  const { invoke } = await import('@tauri-apps/api/core')
  const { listen } = await import('@tauri-apps/api/event')
  const listeners = new ListenerMap()
  await listen<PushBatch>('mas://push', (e) => listeners.dispatch(e.payload.channel, e.payload.items))
  return {
    kind: 'tauri',
    async call(method, args) {
      try {
        return await invoke('rpc', { method, args })
      } catch (err) {
        throw toRpcError(err)
      }
    },
    subscribe: (channel, cb) => listeners.add(channel, cb)
  }
}

export function createWsTransport(url: string): Transport {
  const listeners = new ListenerMap()
  const pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: unknown) => void }>()
  let nextId = 1
  let socket: WebSocket | null = null
  let opening: Promise<WebSocket> | null = null
  let retryMs = 500

  const open = (): Promise<WebSocket> => {
    if (socket && socket.readyState === WebSocket.OPEN) return Promise.resolve(socket)
    if (opening) return opening
    opening = new Promise((resolve, reject) => {
      const ws = new WebSocket(url)
      ws.onopen = () => {
        socket = ws
        opening = null
        retryMs = 500
        resolve(ws)
      }
      ws.onerror = () => {
        opening = null
        reject(Object.assign(new Error(`Không kết nối được dev bridge tại ${url}`), { code: 'BRIDGE' }))
      }
      ws.onclose = () => {
        socket = null
        for (const p of pending.values()) p.reject(Object.assign(new Error('Dev bridge đã ngắt kết nối'), { code: 'BRIDGE' }))
        pending.clear()
        // Reconnect in the background (with backoff) so pushes resume after a core restart.
        setTimeout(() => void open().catch(() => undefined), retryMs)
        retryMs = Math.min(retryMs * 2, 10_000)
      }
      ws.onmessage = (ev) => {
        const msg = JSON.parse(String(ev.data)) as
          | { id: number; ok: true; result: unknown }
          | { id: number; ok: false; error: unknown }
          | PushBatch
        if ('channel' in msg) {
          listeners.dispatch(msg.channel, msg.items)
          return
        }
        const p = pending.get(msg.id)
        if (!p) return
        pending.delete(msg.id)
        if (msg.ok) p.resolve(msg.result)
        else p.reject(toRpcError(msg.error))
      }
    })
    return opening
  }

  return {
    kind: 'ws',
    async call(method, args) {
      const ws = await open()
      const id = nextId++
      return new Promise((resolve, reject) => {
        pending.set(id, { resolve, reject })
        ws.send(JSON.stringify({ id, method, args }))
      })
    },
    subscribe(channel, cb) {
      void open().catch(() => undefined)
      return listeners.add(channel, cb)
    }
  }
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

/** Dev bridge URL: `?bridge=ws://127.0.0.1:17420/?token=...` or `VITE_MAS_BRIDGE`. */
export function bridgeUrl(): string | null {
  const fromQuery = new URLSearchParams(window.location.search).get('bridge')
  if (fromQuery) {
    sessionStorage.setItem('mas-bridge', fromQuery)
    return fromQuery
  }
  return sessionStorage.getItem('mas-bridge') ?? (import.meta.env.VITE_MAS_BRIDGE as string | undefined) ?? null
}
