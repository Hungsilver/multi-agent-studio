import { create } from 'zustand'
import type { HealthChecks, HealthSnapshot } from '@shared/types/health'

/** Một điểm mỗi 2 giây: 2 phút gần nhất. */
export const HISTORY = 60
export const SAMPLE_MS = 2000
const CHECKS_TTL_MS = 30 * 60_000

export interface HealthPoint {
  cpu: number
  mem: number
  net: number
}

interface HealthState {
  snapshot: HealthSnapshot | null
  history: HealthPoint[]
  checks: HealthChecks | null
  checksError: string | null
  checksLoading: boolean
  checksAt: number
  sample: (keepHistory: boolean) => Promise<void>
  loadChecks: (force?: boolean) => Promise<void>
}

let sampling = false

export const useHealthStore = create<HealthState>((set, get) => ({
  snapshot: null,
  history: [],
  checks: null,
  checksError: null,
  checksLoading: false,
  checksAt: 0,

  sample: async (keepHistory) => {
    if (sampling) return
    sampling = true
    try {
      const snapshot = await window.workspaceApi.getHealthSnapshot()
      const point = { cpu: snapshot.cpu, mem: (snapshot.memUsed / snapshot.memTotal) * 100, net: (snapshot.netDown ?? 0) + (snapshot.netUp ?? 0) }
      set((s) => ({ snapshot, history: keepHistory ? [...s.history, point].slice(-HISTORY) : [] }))
    } catch {
      // giữ số đo trước, lần sau thử lại
    } finally {
      sampling = false
    }
  },

  loadChecks: async (force = false) => {
    if (get().checksLoading || (!force && Date.now() - get().checksAt < CHECKS_TTL_MS)) return
    set({ checksLoading: true, checksError: null })
    try {
      set({ checks: await window.workspaceApi.getHealthChecks(), checksAt: Date.now() })
    } catch (err) {
      set({ checksError: err instanceof Error ? err.message : String(err) })
    } finally {
      set({ checksLoading: false })
    }
  }
}))
