import { useEffect, useRef } from 'react'
import { FolderGit2, FolderPlus } from 'lucide-react'
import { useAiStore } from '../../stores/useAiStore'
import { DEFAULT_GIT_LAYOUT, GIT_OVERVIEW_TAB_ID, useGitStore } from '../../stores/useGitStore'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { ResizeHandle } from '../common/ResizeHandle'
import { GitMultiRepoOverview } from './GitMultiRepoOverview'
import { GitRepoPane } from './GitRepoPane'
import { GitRepoTabBar } from './GitRepoTabBar'

export function GitWorkspace({ initialDir }: { initialDir?: string } = {}): React.JSX.Element {
  const workspaces = useSettingsStore((s) => s.workspaces)
  const addWorkspace = useSettingsStore((s) => s.addWorkspace)
  const activeSession = useAiStore((s) => s.activeDetail?.session)

  const openRepoDirs = useGitStore((s) => s.openRepoDirs)
  const activeRepoDir = useGitStore((s) => s.activeRepoDir)
  const splitRepoDir = useGitStore((s) => s.splitRepoDir)
  const layout = useGitStore((s) => s.layout)
  const seedOpenRepos = useGitStore((s) => s.seedOpenRepos)
  const openRepoTab = useGitStore((s) => s.openRepoTab)
  const setActiveRepoDir = useGitStore((s) => s.setActiveRepoDir)
  const setSplitRepoDir = useGitStore((s) => s.setSplitRepoDir)
  const updateLayout = useGitStore((s) => s.updateLayout)
  const refreshAllRepoSummaries = useGitStore((s) => s.refreshAllRepoSummaries)

  const splitContainerRef = useRef<HTMLDivElement | null>(null)

  const preferred = initialDir || activeSession?.worktreePath || activeSession?.workspacePath || workspaces[0]?.path || ''

  useEffect(() => {
    const initialSeeds = [preferred, ...workspaces.slice(0, 4).map((w) => w.path)].filter(Boolean)
    if (initialSeeds.length > 0) {
      seedOpenRepos(initialSeeds, preferred)
    }
  }, [preferred, workspaces, seedOpenRepos])

  useEffect(() => {
    if (openRepoDirs.length > 0) {
      void refreshAllRepoSummaries(openRepoDirs, false)
    }
  }, [openRepoDirs, refreshAllRepoSummaries])

  const effectivePrimaryDir =
    activeRepoDir && activeRepoDir !== GIT_OVERVIEW_TAB_ID
      ? activeRepoDir
      : openRepoDirs[0] || preferred

  const showOverview = activeRepoDir === GIT_OVERVIEW_TAB_ID || (!effectivePrimaryDir && workspaces.length === 0)

  return (
    <div className="flex-1 flex flex-col min-h-0 overflow-hidden" style={{ backgroundColor: 'var(--bg)' }}>
      <GitRepoTabBar />

      {showOverview ? (
        workspaces.length === 0 && openRepoDirs.length === 0 ? (
          <div className="flex-1 flex flex-col items-center justify-center p-8 text-center gap-3 text-xs" style={{ color: 'var(--muted)' }}>
            <FolderGit2 className="w-10 h-10 opacity-40" />
            <div className="text-sm font-semibold" style={{ color: 'var(--text)' }}>
              Chưa mở Git repository nào
            </div>
            <div>Hãy thêm một hoặc nhiều thư mục Git để làm việc song song theo phong cách SourceTree.</div>
            <button
              type="button"
              onClick={() =>
                void addWorkspace().then((ws) => {
                  if (ws) openRepoTab(ws.path, true)
                })
              }
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl text-white font-semibold cursor-pointer"
              style={{ backgroundColor: 'var(--accent)' }}
            >
              <FolderPlus className="w-4 h-4" />
              <span>Thêm Git Repository</span>
            </button>
          </div>
        ) : (
          <GitMultiRepoOverview />
        )
      ) : splitRepoDir ? (
        <div ref={splitContainerRef} data-git-dual-split="true" className="flex-1 flex min-h-0 overflow-hidden">
          <div
            className="flex flex-col min-w-0 min-h-0 overflow-hidden shrink-0"
            style={{ width: `calc(${Math.round(layout.splitPaneRatio * 1000) / 10}% - 3px)` }}
          >
            <GitRepoPane
              key={effectivePrimaryDir}
              repoDir={effectivePrimaryDir}
              isSplitPane
              onChangePaneRepo={(next) => setActiveRepoDir(next)}
            />
          </div>

          <ResizeHandle
            direction="horizontal"
            dataResizeHandle="git-dual-split"
            onDragDelta={(dx) => {
              const total = splitContainerRef.current?.clientWidth || 1200
              const cur = useGitStore.getState().layout.splitPaneRatio
              updateLayout({ splitPaneRatio: cur + dx / Math.max(300, total) })
            }}
            onReset={() => updateLayout({ splitPaneRatio: DEFAULT_GIT_LAYOUT.splitPaneRatio })}
            title="Kéo để chỉnh tỉ lệ giữa 2 repository (Double-click đặt lại 50/50)"
          />

          <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
            <GitRepoPane
              key={`right:${splitRepoDir}`}
              repoDir={splitRepoDir}
              isSplitPane
              onChangePaneRepo={(next) => {
                openRepoTab(next, false)
                setSplitRepoDir(next)
              }}
              onCloseSplitPane={() => setSplitRepoDir(null)}
            />
          </div>
        </div>
      ) : (
        <GitRepoPane
          key={effectivePrimaryDir}
          repoDir={effectivePrimaryDir}
          onChangePaneRepo={(next) => setActiveRepoDir(next)}
        />
      )}
    </div>
  )
}
