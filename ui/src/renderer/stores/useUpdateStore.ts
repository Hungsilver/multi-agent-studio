import { create } from 'zustand'
import { formatIpcError } from '../lib/os-actions'
import { useAiStore } from './useAiStore'
import { useSettingsStore } from './useSettingsStore'
import { useTerminalStore } from './useTerminalStore'
import { askConfirm } from '../lib/confirm'

type UpdatePhase = 'idle' | 'checking' | 'up-to-date' | 'available' | 'downloading' | 'ready' | 'installing' | 'error'

interface UpdateState {
  phase: UpdatePhase
  version: string | null
  notes: string | null
  percent: number
  error: string | null
  /** Look for a new version and, in the installed app, download it in the background. */
  check: () => Promise<void>
  install: () => Promise<void>
}

const BUSY: UpdatePhase[] = ['checking', 'downloading', 'installing']

export const useUpdateStore = create<UpdateState>((set, get) => ({
  phase: 'idle',
  version: null,
  notes: null,
  percent: 0,
  error: null,

  check: async () => {
    const before = get()
    if (BUSY.includes(before.phase)) return
    // A version that is already downloaded stays installable while we look for a newer one.
    const ready = before.phase === 'ready'
    if (!ready) set({ phase: 'checking', error: null })
    try {
      const found = await window.workspaceApi.checkAppUpdate()
      if (get().phase === 'installing') return
      if (!found) {
        if (!ready) set({ phase: 'up-to-date' })
        return
      }
      if (ready && found.version === before.version) return
      set({ version: found.version, notes: found.notes })
      const { installMode } = await window.workspaceApi.getAppVersion()
      if (installMode === 'source') {
        set({ phase: 'available' })
        return
      }
      set({ phase: 'downloading', percent: 0 })
      const { version } = await window.workspaceApi.downloadAppUpdate()
      set({ phase: 'ready', version })
    } catch (err) {
      if (get().phase === 'installing') return
      if (ready) set({ phase: 'ready', version: before.version, notes: before.notes })
      else set({ phase: 'error', error: formatIpcError(err) })
    }
  },

  install: async () => {
    if (get().phase !== 'ready') return
    const turns = useAiStore.getState().sessions.filter((s) => s.status === 'running').length
    const terminals = useTerminalStore.getState().tabs.filter((t) => !t.exited).length
    const busy = [turns && `${turns} phiên AI đang chạy`, terminals && `${terminals} terminal đang mở`].filter(Boolean)
    if (busy.length > 0) {
      const ok = await askConfirm(`Khởi động lại sẽ dừng ${busy.join(' và ')}. Tiếp tục cập nhật?`, { confirmLabel: 'Khởi động lại' })
      if (!ok || get().phase !== 'ready') return
    }
    set({ phase: 'installing' })
    try {
      await window.workspaceApi.installAppUpdate()
    } catch (err) {
      set({ phase: 'ready' })
      useSettingsStore.getState().showToast(formatIpcError(err), 'err')
    }
  }
}))
