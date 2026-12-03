import { create } from 'zustand'

/** Kích thước các panel trong Git Studio; được lưu lại giữa các lần mở app (từ PR #2). */
export interface GitLayoutState {
  sidebarWidth: number
  workingListWidth: number
  stagedRatio: number
  composerHeight: number
  historyDetailHeight: number
  historyFilesWidth: number
}

export const DEFAULT_GIT_LAYOUT: GitLayoutState = {
  sidebarWidth: 256,
  workingListWidth: 320,
  stagedRatio: 0.48,
  composerHeight: 138,
  historyDetailHeight: 280,
  historyFilesWidth: 320
}

const STORAGE_KEY = 'aict:git-layout:v1'

const clamp = (v: unknown, lo: number, hi: number, d: number): number => {
  const n = typeof v === 'number' && Number.isFinite(v) ? v : d
  return Math.min(hi, Math.max(lo, n))
}

export function clampGitLayout(l: Partial<GitLayoutState>): GitLayoutState {
  const d = DEFAULT_GIT_LAYOUT
  return {
    sidebarWidth: Math.round(clamp(l.sidebarWidth, 170, 420, d.sidebarWidth)),
    workingListWidth: Math.round(clamp(l.workingListWidth, 210, 560, d.workingListWidth)),
    stagedRatio: clamp(l.stagedRatio, 0.2, 0.8, d.stagedRatio),
    composerHeight: Math.round(clamp(l.composerHeight, 108, 320, d.composerHeight)),
    historyDetailHeight: Math.round(clamp(l.historyDetailHeight, 160, 560, d.historyDetailHeight)),
    historyFilesWidth: Math.round(clamp(l.historyFilesWidth, 210, 540, d.historyFilesWidth))
  }
}

function load(): GitLayoutState {
  try {
    return clampGitLayout(JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}') as Partial<GitLayoutState>)
  } catch {
    return { ...DEFAULT_GIT_LAYOUT }
  }
}

interface GitLayoutStore {
  layout: GitLayoutState
  updateLayout: (patch: Partial<GitLayoutState>) => void
  resetLayout: () => void
}

export const useGitLayoutStore = create<GitLayoutStore>((set, get) => ({
  layout: typeof localStorage === 'undefined' ? { ...DEFAULT_GIT_LAYOUT } : load(),
  updateLayout: (patch) => {
    const layout = clampGitLayout({ ...get().layout, ...patch })
    set({ layout })
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(layout))
    } catch {
      // storage full or unavailable: layout still applies for this session
    }
  },
  resetLayout: () => get().updateLayout(DEFAULT_GIT_LAYOUT)
}))
