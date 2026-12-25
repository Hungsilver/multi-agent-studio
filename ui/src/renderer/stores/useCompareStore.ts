import { create } from 'zustand'
import { PROVIDERS } from '@shared/constants/providers'
import type { AiSession, ProviderId } from '@shared/types/ai'
import { useAiStore } from './useAiStore'
import { useSettingsStore } from './useSettingsStore'

export interface Contestant {
  provider: ProviderId
  model: string
}

export interface Comparison {
  id: string
  prompt: string
  workspacePath: string
  /** edit: mỗi AI sửa code trong worktree riêng. plan: chỉ đọc và trả lời, dùng chung thư mục. */
  mode: 'edit' | 'plan'
  sessionIds: string[]
  createdAt: string
  winnerId?: string
  /** Worktree đã dọn: vẫn xem lại được câu trả lời và diff, không chọn được nữa. */
  cleaned?: boolean
}

export const MAX_CONTESTANTS = 4
const STORAGE_KEY = 'mas:comparisons:v1'
const MAX_SAVED = 30

function load(): Comparison[] {
  if (typeof window === 'undefined' || !window.localStorage) return []
  try {
    const raw: unknown = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? '[]')
    return Array.isArray(raw) ? raw.filter((c): c is Comparison => typeof c?.id === 'string' && Array.isArray(c.sessionIds)) : []
  } catch {
    return []
  }
}

function save(comparisons: Comparison[]): Comparison[] {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(comparisons))
  } catch {
    // hết chỗ lưu: vẫn dùng được trong lần chạy này
  }
  return comparisons
}

const refreshSessions = async (): Promise<void> => useAiStore.setState({ sessions: await window.workspaceApi.listSessions() })

interface CompareState {
  comparisons: Comparison[]
  activeId: string | null
  /** Lý do một AI không bắt đầu được, theo sessionId. */
  startErrors: Record<string, string>
  setActive: (id: string | null) => void
  start: (req: { prompt: string; workspacePath: string; mode: Comparison['mode']; contestants: Contestant[] }) => Promise<void>
  patch: (id: string, patch: Partial<Comparison>) => void
  /** Xóa worktree cùng nhánh của mọi AI trong lần so sánh; trả về các worktree không xóa được. */
  cleanWorktrees: (id: string) => Promise<string[]>
  remove: (id: string) => Promise<void>
}

async function dropWorktree(s: AiSession): Promise<void> {
  if (s.worktreePath) await window.workspaceApi.removeWorktree(s.workspacePath, s.worktreePath, true, true)
}

export const useCompareStore = create<CompareState>((set, get) => ({
  comparisons: load(),
  activeId: null,
  startErrors: {},

  setActive: (activeId) => set({ activeId }),

  start: async ({ prompt, workspacePath, mode, contestants }) => {
    const api = window.workspaceApi
    const id = crypto.randomUUID()
    const title = prompt.split('\n')[0].slice(0, 48)
    const created: AiSession[] = []
    try {
      // Lần lượt: tạo nhiều worktree cùng lúc trên một repo sẽ tranh khóa của Git
      for (const [i, c] of contestants.entries()) {
        created.push(
          await api.createSession({
            workspacePath,
            provider: c.provider,
            model: c.model,
            permissionMode: mode,
            title: `${title} · ${PROVIDERS[c.provider].shortName}`,
            useWorktree: mode === 'edit',
            worktreeBranchName: mode === 'edit' ? `ss-${id.slice(0, 6)}-${i + 1}-${c.provider}` : undefined
          })
        )
      }
    } catch (err) {
      // Thiếu một AI thì không còn là so sánh: gỡ những gì vừa tạo, đều chưa có thay đổi nào
      for (const s of created) {
        await dropWorktree(s).catch(() => {})
        await api.deleteSession(s.id).catch(() => {})
      }
      throw err
    }
    const entry: Comparison = { id, prompt, workspacePath, mode, sessionIds: created.map((s) => s.id), createdAt: new Date().toISOString() }
    set((s) => ({ comparisons: save([entry, ...s.comparisons].slice(0, MAX_SAVED)), activeId: id }))
    await refreshSessions()
    await Promise.all(
      created.map((s) =>
        useAiStore
          .getState()
          .sendPrompt({ sessionId: s.id, prompt })
          .catch((err) => set((st) => ({ startErrors: { ...st.startErrors, [s.id]: err instanceof Error ? err.message : String(err) } })))
      )
    )
  },

  patch: (id, patch) => set((s) => ({ comparisons: save(s.comparisons.map((c) => (c.id === id ? { ...c, ...patch } : c))) })),

  cleanWorktrees: async (id) => {
    const ids = get().comparisons.find((c) => c.id === id)?.sessionIds ?? []
    const failed: string[] = []
    for (const s of useAiStore.getState().sessions.filter((x) => ids.includes(x.id))) {
      await dropWorktree(s).catch((err: { code?: string }) => {
        // Đã bị xóa từ trước ở màn Git thì coi như xong
        if (err?.code !== 'NOT_FOUND') failed.push(s.worktreePath ?? s.title)
      })
    }
    if (failed.length === 0) get().patch(id, { cleaned: true })
    return failed
  },

  remove: async (id) => {
    const cmp = get().comparisons.find((c) => c.id === id)
    if (!cmp) return
    if (cmp.mode === 'edit' && !cmp.cleaned) {
      const failed = await get().cleanWorktrees(id)
      if (failed.length > 0) throw new Error(`Không xóa được worktree: ${failed.join(', ')}`)
    }
    const existing = new Set(useAiStore.getState().sessions.map((s) => s.id))
    for (const sid of cmp.sessionIds) if (existing.has(sid)) await useAiStore.getState().deleteSession(sid)
    set((s) => ({ comparisons: save(s.comparisons.filter((c) => c.id !== id)), activeId: s.activeId === id ? null : s.activeId }))
    useSettingsStore.getState().showToast('Đã xóa lần so sánh', 'ok')
  }
}))
