import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ResizeHandle } from '../common/ResizeHandle'
import { DEFAULT_GIT_LAYOUT, useGitLayoutStore } from '../../stores/useGitLayoutStore'
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Code2,
  Columns2,
  Copy,
  FileCode2,
  Folder,
  FolderOpen,
  FolderTree,
  GitCommit,
  History,
  Layers,
  List,
  Minus,
  Plus,
  RotateCcw,
  Search,
  ShieldBan,
  Sparkles,
  X,
  Zap
} from 'lucide-react'
import type { DiffResult, FileChange, HunkAction, RepoOperationState } from '@shared/types/git'
import { parseUnifiedDiff } from '@shared/utils/diff-hunks'
import { detectMonacoLanguage } from '../../lib/monaco-language'
import { openInExplorerWithToast, openInVsCodeWithToast } from '../../lib/os-actions'
import { MonacoDiffView } from '../common/MonacoDiffView'

interface GitWorkingCopyViewProps {
  repoDir: string
  changes: FileChange[]
  selectedFile: FileChange | null
  selectedFilePaths: string[]
  activeDiff: DiffResult | null
  opState: RepoOperationState | null
  isDark: boolean
  diffMode: 'hunks' | 'sideBySide'
  fileTreeMode: boolean
  commitDraft: string
  amend: boolean
  pushAfter: boolean
  recentCommitMessages: string[]
  aiBusyLabel: string | null
  onChangeDiffMode: (mode: 'hunks' | 'sideBySide') => void
  onChangeFileTreeMode: (tree: boolean) => void
  onChangeSelectedFilePaths: (keys: string[]) => void
  onChangeCommitDraft: (msg: string) => void
  onToggleAmend: (checked: boolean) => void
  onChangePushAfter: (checked: boolean) => void
  onSelectFile: (change: FileChange) => void
  onStageFiles: (paths: string[], stage: boolean, all?: boolean) => Promise<void>
  onDiscardFile: (change: FileChange) => Promise<void>
  onDiscardFilesBatch: (items: FileChange[]) => Promise<void>
  onApplyHunk: (filePath: string, staged: boolean, action: HunkAction, hunkIndex: number, expectedHunk: string[]) => Promise<void>
  onApplyLines: (
    filePath: string,
    staged: boolean,
    action: HunkAction,
    hunkIndex: number,
    selectedLineIndices: number[],
    expectedHunk: string[]
  ) => Promise<void>
  onCommit: (message: string, opts: { amend: boolean; pushAfter: boolean }) => Promise<boolean>
  onResolveConflicts: () => void
  onAiAutoResolveAllConflicts: () => void
  onOpAction: (op: 'merge' | 'rebase' | 'cherry-pick' | 'revert', action: 'continue' | 'abort') => Promise<void>
  onAiGenerateMessage: () => Promise<void>
  onAiAutoCommit: () => Promise<void>
  onAiSplitCommit: () => Promise<void>
  onCancelAi: () => void
  onViewFileHistory: (filePath: string) => void
  onAddToGitignore: (pattern: string) => Promise<void>
}

interface FileTreeNode {
  name: string
  path: string
  dirs: Map<string, FileTreeNode>
  files: FileChange[]
}

function buildFileTree(items: FileChange[]): FileTreeNode {
  const root: FileTreeNode = { name: '', path: '', dirs: new Map(), files: [] }
  for (const item of items) {
    const parts = item.path.split('/').filter(Boolean)
    if (parts.length <= 1) {
      root.files.push(item)
      continue
    }
    let cur = root
    let curPath = ''
    for (let i = 0; i < parts.length - 1; i++) {
      const seg = parts[i]
      curPath = curPath ? `${curPath}/${seg}` : seg
      if (!cur.dirs.has(seg)) {
        cur.dirs.set(seg, { name: seg, path: curPath, dirs: new Map(), files: [] })
      }
      cur = cur.dirs.get(seg)!
    }
    cur.files.push(item)
  }
  return root
}

const COMMIT_PREFIXES = ['feat:', 'fix:', 'refactor:', 'chore:', 'docs:', 'test:']

export function GitWorkingCopyView({
  repoDir,
  changes,
  selectedFile,
  selectedFilePaths,
  activeDiff,
  opState,
  isDark,
  diffMode,
  fileTreeMode,
  commitDraft,
  amend,
  pushAfter,
  recentCommitMessages,
  aiBusyLabel,
  onChangeDiffMode,
  onChangeFileTreeMode,
  onChangeSelectedFilePaths,
  onChangeCommitDraft,
  onToggleAmend,
  onChangePushAfter,
  onSelectFile,
  onStageFiles,
  onDiscardFile,
  onDiscardFilesBatch,
  onApplyHunk,
  onApplyLines,
  onCommit,
  onResolveConflicts,
  onAiAutoResolveAllConflicts,
  onOpAction,
  onAiGenerateMessage,
  onAiAutoCommit,
  onAiSplitCommit,
  onCancelAi,
  onViewFileHistory,
  onAddToGitignore
}: GitWorkingCopyViewProps): React.JSX.Element {
  const layout = useGitLayoutStore((s) => s.layout)
  const updateLayout = useGitLayoutStore((s) => s.updateLayout)
  const listsContainerRef = useRef<HTMLDivElement>(null)
  const [filterText, setFilterText] = useState('')
  const [busy, setBusy] = useState(false)
  const [selectedLinesByHunk, setSelectedLinesByHunk] = useState<Record<number, number[]>>({})
  const [lastPickedLine, setLastPickedLine] = useState<{ hunkIndex: number; lineIndex: number } | null>(null)
  const [autoMenuOpen, setAutoMenuOpen] = useState(false)
  const [recentMenuOpen, setRecentMenuOpen] = useState(false)
  const [collapsedDirs, setCollapsedDirs] = useState<Record<string, boolean>>({})
  const [fileMenu, setFileMenu] = useState<{ x: number; y: number; file: FileChange } | null>(null)

  const autoMenuRef = useRef<HTMLDivElement | null>(null)
  const recentMenuRef = useRef<HTMLDivElement | null>(null)
  const fileMenuRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    setSelectedLinesByHunk({})
    setLastPickedLine(null)
  }, [activeDiff?.path, selectedFile?.staged, activeDiff?.unifiedDiff])

  useEffect(() => {
    const onDown = (e: MouseEvent): void => {
      if (autoMenuRef.current && !autoMenuRef.current.contains(e.target as Node)) setAutoMenuOpen(false)
      if (recentMenuRef.current && !recentMenuRef.current.contains(e.target as Node)) setRecentMenuOpen(false)
      if (fileMenuRef.current && !fileMenuRef.current.contains(e.target as Node)) setFileMenu(null)
    }
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') {
        setAutoMenuOpen(false)
        setRecentMenuOpen(false)
        setFileMenu(null)
      }
    }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [])

  const filtered = useMemo(() => {
    const q = filterText.trim().toLowerCase()
    if (!q) return changes
    return changes.filter((c) => c.path.toLowerCase().includes(q))
  }, [changes, filterText])

  const stagedFiles = useMemo(() => filtered.filter((c) => c.staged), [filtered])
  const unstagedFiles = useMemo(() => filtered.filter((c) => !c.staged), [filtered])
  const conflictCount = useMemo(() => changes.filter((c) => c.code === 'U').length, [changes])

  const stagedTree = useMemo(() => buildFileTree(stagedFiles), [stagedFiles])
  const unstagedTree = useMemo(() => buildFileTree(unstagedFiles), [unstagedFiles])

  const parsedHunks = useMemo(
    () => (activeDiff?.unifiedDiff ? parseUnifiedDiff(activeDiff.unifiedDiff) : null),
    [activeDiff?.unifiedDiff]
  )

  const firstLineLen = (commitDraft.split(/\r?\n/)[0] || '').length
  const totalStagedCount = changes.filter((c) => c.staged).length

  const fileKey = (c: FileChange): string => `${c.path}:${c.staged}`
  const selectedKeySet = useMemo(() => new Set(selectedFilePaths), [selectedFilePaths])

  const selectedUnstagedItems = useMemo(
    () => unstagedFiles.filter((c) => selectedKeySet.has(fileKey(c))),
    [unstagedFiles, selectedKeySet]
  )
  const selectedStagedItems = useMemo(
    () => stagedFiles.filter((c) => selectedKeySet.has(fileKey(c))),
    [stagedFiles, selectedKeySet]
  )

  const handleRowClick = (c: FileChange, list: FileChange[], e: React.MouseEvent): void => {
    const k = fileKey(c)
    if (e.shiftKey && selectedFile && selectedFile.staged === c.staged) {
      const a = list.findIndex((x) => fileKey(x) === fileKey(selectedFile))
      const b = list.findIndex((x) => fileKey(x) === k)
      if (a >= 0 && b >= 0) {
        const [start, end] = a <= b ? [a, b] : [b, a]
        onChangeSelectedFilePaths(list.slice(start, end + 1).map(fileKey))
      }
    } else if (e.ctrlKey || e.metaKey) {
      const next = selectedKeySet.has(k)
        ? selectedFilePaths.filter((x) => x !== k)
        : [...selectedFilePaths, k]
      onChangeSelectedFilePaths(next)
    } else {
      onChangeSelectedFilePaths([k])
    }
    onSelectFile(c)
  }

  const toggleHunkLine = (hunkIndex: number, lineIndex: number, selectable: boolean, e: React.MouseEvent): void => {
    if (!selectable || !parsedHunks) return
    const hunk = parsedHunks.hunks[hunkIndex]
    if (!hunk) return

    const cur = new Set(selectedLinesByHunk[hunkIndex] ?? [])
    if (e.shiftKey && lastPickedLine && lastPickedLine.hunkIndex === hunkIndex) {
      const [start, end] =
        lastPickedLine.lineIndex <= lineIndex
          ? [lastPickedLine.lineIndex, lineIndex]
          : [lineIndex, lastPickedLine.lineIndex]
      for (let i = start; i <= end; i++) {
        const ln = hunk.lines[i]
        if (ln && (ln.type === 'add' || ln.type === 'del')) {
          cur.add(i)
        }
      }
    } else if (cur.has(lineIndex)) {
      cur.delete(lineIndex)
    } else {
      cur.add(lineIndex)
    }

    setLastPickedLine({ hunkIndex, lineIndex })
    setSelectedLinesByHunk((prev) => ({ ...prev, [hunkIndex]: Array.from(cur).sort((a, b) => a - b) }))
  }

  const submitCommit = async (): Promise<void> => {
    if (!commitDraft.trim() || (!amend && totalStagedCount === 0)) return
    setBusy(true)
    try {
      const ok = await onCommit(commitDraft, { amend, pushAfter })
      if (ok) {
        onChangeCommitDraft('')
      }
    } finally {
      setBusy(false)
    }
  }

  const renderFileRow = (c: FileChange, list: FileChange[], idx: number, depth = 0): React.JSX.Element => {
    const isPrimarySelected = selectedFile?.path === c.path && selectedFile?.staged === c.staged
    const isMultiSelected = selectedKeySet.has(fileKey(c))
    const codeColor =
      c.code === 'U'
        ? 'var(--err)'
        : c.code === 'D'
          ? 'var(--err)'
          : c.staged
            ? 'var(--ok)'
            : c.code === '?' || c.code === 'A'
              ? 'var(--info)'
              : 'var(--warn)'

    const displayName = fileTreeMode ? c.path.split('/').pop() || c.path : c.path

    return (
      <div
        key={`${c.path}-${c.staged}-${idx}`}
        onClick={(e) => handleRowClick(c, list, e)}
        onContextMenu={(e) => {
          e.preventDefault()
          onSelectFile(c)
          setFileMenu({ x: e.clientX, y: e.clientY, file: c })
        }}
        className="group flex items-center justify-between gap-1.5 py-1.5 pr-2 rounded-lg border cursor-pointer btn-ghost text-xs"
        style={{
          paddingLeft: `${8 + depth * 12}px`,
          backgroundColor: isPrimarySelected ? 'var(--sel)' : isMultiSelected ? 'var(--accent-soft)' : 'var(--bg)',
          borderColor: isPrimarySelected ? 'var(--accent)' : 'var(--border)'
        }}
      >
        <div className="flex items-center gap-1.5 min-w-0 flex-1">
          <span className="font-mono font-bold w-3.5 text-center shrink-0" style={{ color: codeColor }}>
            {c.code}
          </span>
          <span className="truncate font-mono text-[11px]" title={c.path}>
            {displayName}
          </span>
          {(c.additions !== undefined || c.deletions !== undefined) && (
            <span className="text-[10px] font-mono shrink-0 opacity-75">
              <span style={{ color: 'var(--ok)' }}>+{c.additions ?? 0}</span>{' '}
              <span style={{ color: 'var(--err)' }}>-{c.deletions ?? 0}</span>
            </span>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {!c.staged && c.code !== 'U' && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation()
                void onDiscardFile(c)
              }}
              className="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-red-500/20 hover:text-red-400 cursor-pointer"
              title="Discard (Hoàn tác thay đổi file này)"
            >
              <RotateCcw className="w-3 h-3" />
            </button>
          )}
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation()
              void onStageFiles([c.path], !c.staged)
            }}
            className="px-1.5 py-0.5 rounded border text-[10px] font-medium cursor-pointer btn-ghost"
            style={{
              borderColor: 'var(--border)',
              color: c.staged ? 'var(--muted)' : 'var(--ok)'
            }}
            title={c.staged ? 'Bỏ Stage (Unstage)' : 'Stage file này'}
          >
            {c.staged ? <Minus className="w-3 h-3" /> : <Plus className="w-3 h-3" />}
          </button>
        </div>
      </div>
    )
  }

  const renderTree = (node: FileTreeNode, list: FileChange[], scope: string, depth = 0): React.ReactNode => {
    const dirs = Array.from(node.dirs.values()).sort((a, b) => a.name.localeCompare(b.name))
    return (
      <>
        {dirs.map((d) => {
          const key = `${scope}:${d.path}`
          const collapsed = Boolean(collapsedDirs[key])
          return (
            <div key={key} className="space-y-1">
              <button
                type="button"
                onClick={() => setCollapsedDirs((prev) => ({ ...prev, [key]: !prev[key] }))}
                className="w-full flex items-center gap-1.5 py-1 pr-2 rounded-md text-left text-[11px] btn-ghost cursor-pointer"
                style={{ paddingLeft: `${8 + depth * 12}px`, color: 'var(--muted)' }}
              >
                {collapsed ? <ChevronRight className="w-3 h-3 shrink-0" /> : <ChevronDown className="w-3 h-3 shrink-0" />}
                {collapsed ? <Folder className="w-3 h-3 shrink-0" /> : <FolderOpen className="w-3 h-3 shrink-0" />}
                <span className="truncate font-mono">{d.name}</span>
              </button>
              {!collapsed && renderTree(d, list, scope, depth + 1)}
            </div>
          )
        })}
        {node.files.map((f, idx) => renderFileRow(f, list, idx, depth))}
      </>
    )
  }

  return (
    <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
      {/* Active Git Operation / Conflict Banner */}
      {((opState && opState.state !== 'none') || conflictCount > 0) && (
        <div
          className="px-3 py-2 border-b flex flex-wrap items-center justify-between gap-2 text-xs shrink-0"
          style={{
            backgroundColor: conflictCount > 0 ? 'var(--err-bg)' : 'var(--accent-soft)',
            borderColor: conflictCount > 0 ? 'var(--err)' : 'var(--accent)',
            color: 'var(--text)'
          }}
        >
          <div className="flex items-center gap-2">
            <AlertTriangle className="w-4 h-4 shrink-0" style={{ color: conflictCount > 0 ? 'var(--err)' : 'var(--accent)' }} />
            <span>
              <strong>
                {opState?.state && opState.state !== 'none'
                  ? `Đang tiến hành ${opState.state.toUpperCase()}`
                  : 'Đang có xung đột Merge'}
              </strong>
              {conflictCount > 0 ? ` — Còn ${conflictCount} file xung đột cần xử lý.` : ' — Có thể Tiếp tục hoặc Hủy.'}
            </span>
          </div>
          <div className="flex items-center gap-1.5 flex-wrap">
            {conflictCount > 0 && (
              <>
                <button
                  type="button"
                  onClick={onAiAutoResolveAllConflicts}
                  className="flex items-center gap-1 px-2.5 py-1 rounded-md text-white font-semibold cursor-pointer"
                  style={{ backgroundColor: 'var(--accent)' }}
                  title="Mở Conflict Resolver và chạy AI tự động hợp nhất tất cả file xung đột"
                >
                  <Zap className="w-3.5 h-3.5" />
                  <span>AI Auto Sửa ({conflictCount})</span>
                </button>
                <button
                  type="button"
                  onClick={onResolveConflicts}
                  className="px-2.5 py-1 rounded-md text-white font-semibold cursor-pointer"
                  style={{ backgroundColor: 'var(--err)' }}
                >
                  Giải quyết xung đột ({conflictCount})
                </button>
              </>
            )}
            {opState && opState.state !== 'none' && (
              <>
                <button
                  type="button"
                  disabled={conflictCount > 0}
                  onClick={() => void onOpAction(opState.state as 'merge' | 'rebase' | 'cherry-pick' | 'revert', 'continue')}
                  className="px-2.5 py-1 rounded-md border font-medium cursor-pointer disabled:opacity-40"
                  style={{ borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}
                >
                  Tiếp tục ({opState.state})
                </button>
                <button
                  type="button"
                  onClick={() => void onOpAction(opState.state as 'merge' | 'rebase' | 'cherry-pick' | 'revert', 'abort')}
                  className="px-2.5 py-1 rounded-md border font-medium cursor-pointer"
                  style={{ borderColor: 'var(--border)', backgroundColor: 'var(--surface)', color: 'var(--err)' }}
                >
                  Hủy ({opState.state})
                </button>
              </>
            )}
          </div>
        </div>
      )}

      {/* Split Left (Staged/Unstaged Lists) + Right (Hunk/Line/Monaco Diff Viewer) */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* File Lists */}
        <div
          className="shrink-0 flex flex-col min-h-0"
          style={{ width: `${layout.workingListWidth}px`, backgroundColor: 'var(--surface)', borderColor: 'var(--border)' }}
        >
          <div className="p-2 border-b flex items-center gap-1.5" style={{ borderColor: 'var(--border)' }}>
            <div
              className="flex-1 flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-xs"
              style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
            >
              <Search className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--muted)' }} />
              <input
                value={filterText}
                onChange={(e) => setFilterText(e.target.value)}
                placeholder="Lọc file thay đổi..."
                className="w-full bg-transparent outline-none text-xs"
                style={{ color: 'var(--text)' }}
              />
            </div>
            <button
              type="button"
              onClick={() => onChangeFileTreeMode(!fileTreeMode)}
              className="p-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{
                borderColor: fileTreeMode ? 'var(--accent)' : 'var(--border)',
                color: fileTreeMode ? 'var(--accent)' : 'var(--muted)'
              }}
              title={fileTreeMode ? 'Đang xem dạng cây thư mục (bấm để xem danh sách phẳng)' : 'Chuyển sang xem dạng cây thư mục'}
            >
              {fileTreeMode ? <FolderTree className="w-3.5 h-3.5" /> : <List className="w-3.5 h-3.5" />}
            </button>
          </div>

          <div ref={listsContainerRef} className="flex-1 flex flex-col min-h-0" style={{ borderColor: 'var(--border)' }}>
            {/* Staged Files */}
            <div className="flex flex-col min-h-0 p-2 space-y-1.5 overflow-hidden" style={{ flex: `${layout.stagedRatio} 1 0%` }}>
              <div className="flex items-center justify-between text-[11px] font-semibold gap-1">
                <span style={{ color: 'var(--ok)' }}>Staged ({stagedFiles.length})</span>
                <div className="flex items-center gap-1">
                  {selectedStagedItems.length > 1 && (
                    <button
                      type="button"
                      onClick={() =>
                        void onStageFiles(
                          selectedStagedItems.map((c) => c.path),
                          false,
                          false
                        )
                      }
                      className="px-1.5 py-0.5 rounded border text-[10px] btn-ghost cursor-pointer"
                      style={{ borderColor: 'var(--warn)', color: 'var(--warn)' }}
                    >
                      Unstage ({selectedStagedItems.length})
                    </button>
                  )}
                  {stagedFiles.length > 0 && (
                    <button
                      type="button"
                      onClick={() => void onStageFiles([], false, true)}
                      className="px-1.5 py-0.5 rounded border text-[10px] btn-ghost cursor-pointer"
                      style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                    >
                      Unstage All
                    </button>
                  )}
                </div>
              </div>
              <div className="flex-1 overflow-y-auto space-y-1">
                {stagedFiles.length === 0 ? (
                  <div className="text-[11px] py-4 text-center" style={{ color: 'var(--muted)' }}>
                    Chưa có file nào được Stage
                  </div>
                ) : fileTreeMode ? (
                  renderTree(stagedTree, stagedFiles, 'staged')
                ) : (
                  stagedFiles.map((c, idx) => renderFileRow(c, stagedFiles, idx))
                )}
              </div>
            </div>

            <ResizeHandle
              direction="vertical"
              dataResizeHandle="git-staged-split"
              onDragDelta={(dy) => {
                const total = listsContainerRef.current?.clientHeight || 400
                updateLayout({ stagedRatio: useGitLayoutStore.getState().layout.stagedRatio + dy / Math.max(150, total) })
              }}
              onReset={() => updateLayout({ stagedRatio: DEFAULT_GIT_LAYOUT.stagedRatio })}
              title="Kéo để chia lại chiều cao Staged / Unstaged (Double-click đặt lại)"
            />

            {/* Unstaged Files */}
            <div className="flex flex-col min-h-0 p-2 space-y-1.5 overflow-hidden" style={{ flex: `${1 - layout.stagedRatio} 1 0%` }}>
              <div className="flex items-center justify-between text-[11px] font-semibold gap-1">
                <span style={{ color: 'var(--warn)' }}>Unstaged ({unstagedFiles.length})</span>
                <div className="flex items-center gap-1">
                  {selectedUnstagedItems.length > 1 && (
                    <>
                      <button
                        type="button"
                        onClick={() =>
                          void onStageFiles(
                            selectedUnstagedItems.map((c) => c.path),
                            true,
                            false
                          )
                        }
                        className="px-1.5 py-0.5 rounded border text-[10px] btn-ghost cursor-pointer"
                        style={{ borderColor: 'var(--ok)', color: 'var(--ok)' }}
                      >
                        Stage ({selectedUnstagedItems.length})
                      </button>
                      <button
                        type="button"
                        onClick={() => void onDiscardFilesBatch(selectedUnstagedItems.filter((c) => c.code !== 'U'))}
                        className="px-1.5 py-0.5 rounded border text-[10px] btn-ghost cursor-pointer"
                        style={{ borderColor: 'var(--err)', color: 'var(--err)' }}
                      >
                        Discard
                      </button>
                    </>
                  )}
                  {unstagedFiles.length > 0 && (
                    <button
                      type="button"
                      onClick={() => void onStageFiles([], true, true)}
                      className="px-1.5 py-0.5 rounded border text-[10px] btn-ghost cursor-pointer"
                      style={{ borderColor: 'var(--border)', color: 'var(--ok)' }}
                    >
                      Stage All
                    </button>
                  )}
                </div>
              </div>
              <div className="flex-1 overflow-y-auto space-y-1">
                {unstagedFiles.length === 0 ? (
                  <div className="text-[11px] py-4 text-center" style={{ color: 'var(--muted)' }}>
                    {stagedFiles.length > 0 ? 'Không còn file Unstaged' : 'Working tree sạch!'}
                  </div>
                ) : fileTreeMode ? (
                  renderTree(unstagedTree, unstagedFiles, 'unstaged')
                ) : (
                  unstagedFiles.map((c, idx) => renderFileRow(c, unstagedFiles, idx))
                )}
              </div>
            </div>
          </div>
        </div>

        <ResizeHandle
          direction="horizontal"
          dataResizeHandle="git-working-list"
          onDragDelta={(dx) => updateLayout({ workingListWidth: useGitLayoutStore.getState().layout.workingListWidth + dx })}
          onReset={() => updateLayout({ workingListWidth: DEFAULT_GIT_LAYOUT.workingListWidth })}
          title="Kéo để chỉnh chiều rộng danh sách file thay đổi (Double-click đặt lại)"
        />

        {/* Interactive Diff / Hunk & Line Staging Pane */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0" style={{ backgroundColor: 'var(--bg)' }}>
          {selectedFile && activeDiff ? (
            <>
              <div
                className="px-3 py-1.5 border-b flex items-center justify-between gap-2 text-xs shrink-0"
                style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <span
                    className="px-1.5 py-0.5 rounded text-[10px] font-semibold shrink-0"
                    style={{
                      backgroundColor: selectedFile.staged ? 'rgba(16,163,127,0.16)' : 'rgba(245,158,11,0.16)',
                      color: selectedFile.staged ? 'var(--ok)' : 'var(--warn)'
                    }}
                  >
                    {selectedFile.staged ? 'STAGED' : 'UNSTAGED'}
                  </span>
                  <span className="font-mono truncate">{activeDiff.path}</span>
                  {diffMode === 'hunks' && parsedHunks && parsedHunks.hunks.length > 0 && (
                    <span className="hidden xl:inline text-[10.5px]" style={{ color: 'var(--muted)' }}>
                      (Click / Shift+Click vào dòng +/- để Stage hoặc Discard từng dòng)
                    </span>
                  )}
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  <div
                    className="flex items-center rounded-md border p-0.5"
                    style={{ borderColor: 'var(--border)', backgroundColor: 'var(--bg)' }}
                  >
                    <button
                      type="button"
                      onClick={() => onChangeDiffMode('hunks')}
                      className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] cursor-pointer"
                      style={{
                        backgroundColor: diffMode === 'hunks' ? 'var(--sel)' : 'transparent',
                        color: diffMode === 'hunks' ? 'var(--text)' : 'var(--muted)'
                      }}
                    >
                      <FileCode2 className="w-3 h-3" />
                      <span>Hunk / Line</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => onChangeDiffMode('sideBySide')}
                      className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] cursor-pointer"
                      style={{
                        backgroundColor: diffMode === 'sideBySide' ? 'var(--sel)' : 'transparent',
                        color: diffMode === 'sideBySide' ? 'var(--text)' : 'var(--muted)'
                      }}
                    >
                      <Columns2 className="w-3 h-3" />
                      <span>Side-by-Side</span>
                    </button>
                  </div>

                  <button
                    type="button"
                    onClick={() => onViewFileHistory(selectedFile.path)}
                    className="p-1 rounded-md border btn-ghost cursor-pointer"
                    style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                    title="Xem lịch sử commit của file này"
                  >
                    <History className="w-3.5 h-3.5" />
                  </button>

                  <button
                    type="button"
                    onClick={() => void onStageFiles([selectedFile.path], !selectedFile.staged)}
                    className="px-2 py-1 rounded-md border text-[11px] font-medium btn-ghost cursor-pointer"
                    style={{ borderColor: 'var(--border)', color: selectedFile.staged ? 'var(--muted)' : 'var(--ok)' }}
                  >
                    {selectedFile.staged ? 'Unstage File' : 'Stage File'}
                  </button>

                  <button
                    type="button"
                    onClick={() => void openInVsCodeWithToast(`${repoDir}\\${selectedFile.path.replace(/\//g, '\\')}`)}
                    className="p-1 rounded-md border btn-ghost cursor-pointer"
                    style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                    title="Mở trong VS Code"
                  >
                    <Code2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>

              <div className="flex-1 min-h-0 overflow-y-auto">
                {activeDiff.isBinary ? (
                  <div className="p-6 text-center text-xs" style={{ color: 'var(--muted)' }}>
                    {activeDiff.modified || 'File nhị phân không thể hiển thị diff.'}
                  </div>
                ) : diffMode === 'sideBySide' || !parsedHunks || parsedHunks.hunks.length === 0 ? (
                  <div className="h-full min-h-[240px]">
                    <MonacoDiffView
                      original={activeDiff.original}
                      modified={activeDiff.modified}
                      language={detectMonacoLanguage(activeDiff.path)}
                      theme={isDark ? 'vs-dark' : 'light'}
                      sideBySide
                      fontSize={12}
                    />
                  </div>
                ) : (
                  <div className="p-3 space-y-3 font-mono text-[11.5px]">
                    {parsedHunks.hunks.map((hunk) => {
                      const selectedInHunk = selectedLinesByHunk[hunk.index] ?? []
                      const hasLineSel = selectedInHunk.length > 0

                      return (
                        <div
                          key={hunk.index}
                          data-git-hunk={hunk.index}
                          className="rounded-xl border overflow-hidden"
                          style={{ borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}
                        >
                          {/* Hunk Header & SourceTree Per-Hunk / Per-Line Action Buttons */}
                          <div
                            className="px-3 py-1.5 border-b flex flex-wrap items-center justify-between gap-2 text-[11px]"
                            style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
                          >
                            <span className="truncate font-mono" style={{ color: 'var(--info)' }}>
                              {hunk.header}
                            </span>
                            <div className="flex items-center gap-1.5 shrink-0 font-sans">
                              {hasLineSel && !selectedFile.staged && (
                                <>
                                  <button
                                    type="button"
                                    data-line-action="stage"
                                    onClick={() =>
                                      void onApplyLines(selectedFile.path, false, 'stage', hunk.index, selectedInHunk, hunk.rawLines)
                                    }
                                    className="px-2 py-0.5 rounded text-[10.5px] font-semibold text-white cursor-pointer"
                                    style={{ backgroundColor: 'var(--ok)' }}
                                  >
                                    Stage {selectedInHunk.length} dòng
                                  </button>
                                  <button
                                    type="button"
                                    data-line-action="discard"
                                    onClick={() =>
                                      void onApplyLines(selectedFile.path, false, 'discard', hunk.index, selectedInHunk, hunk.rawLines)
                                    }
                                    className="px-2 py-0.5 rounded text-[10.5px] font-semibold text-white cursor-pointer"
                                    style={{ backgroundColor: 'var(--err)' }}
                                  >
                                    Discard {selectedInHunk.length} dòng
                                  </button>
                                </>
                              )}
                              {hasLineSel && selectedFile.staged && (
                                <button
                                  type="button"
                                  data-line-action="unstage"
                                  onClick={() =>
                                    void onApplyLines(selectedFile.path, true, 'unstage', hunk.index, selectedInHunk, hunk.rawLines)
                                  }
                                  className="px-2 py-0.5 rounded text-[10.5px] font-semibold text-white cursor-pointer"
                                  style={{ backgroundColor: 'var(--warn)' }}
                                >
                                  Unstage {selectedInHunk.length} dòng
                                </button>
                              )}

                              {!selectedFile.staged ? (
                                <>
                                  <button
                                    type="button"
                                    data-hunk-action="stage"
                                    onClick={() => void onApplyHunk(selectedFile.path, false, 'stage', hunk.index, hunk.rawLines)}
                                    className="px-2 py-0.5 rounded border text-[10.5px] font-semibold cursor-pointer btn-ghost"
                                    style={{ borderColor: 'var(--ok)', color: 'var(--ok)' }}
                                  >
                                    Stage Hunk
                                  </button>
                                  <button
                                    type="button"
                                    data-hunk-action="discard"
                                    onClick={() => void onApplyHunk(selectedFile.path, false, 'discard', hunk.index, hunk.rawLines)}
                                    className="px-2 py-0.5 rounded border text-[10.5px] font-semibold cursor-pointer hover:bg-red-500/20"
                                    style={{ borderColor: 'var(--err)', color: 'var(--err)' }}
                                  >
                                    Discard Hunk
                                  </button>
                                </>
                              ) : (
                                <button
                                  type="button"
                                  data-hunk-action="unstage"
                                  onClick={() => void onApplyHunk(selectedFile.path, true, 'unstage', hunk.index, hunk.rawLines)}
                                  className="px-2 py-0.5 rounded border text-[10.5px] font-semibold cursor-pointer btn-ghost"
                                  style={{ borderColor: 'var(--warn)', color: 'var(--warn)' }}
                                >
                                  Unstage Hunk
                                </button>
                              )}
                            </div>
                          </div>

                          {/* Diff Lines with Line Selection */}
                          <div className="overflow-x-auto leading-5">
                            {hunk.lines.map((line, lineIdx) => {
                              const selectable = line.type === 'add' || line.type === 'del'
                              const linePicked = selectedInHunk.includes(lineIdx)
                              const bg = linePicked
                                ? 'rgba(99, 102, 241, 0.24)'
                                : line.type === 'add'
                                  ? 'rgba(16, 163, 127, 0.14)'
                                  : line.type === 'del'
                                    ? 'rgba(239, 68, 68, 0.14)'
                                    : 'transparent'
                              const prefix = line.type === 'add' ? '+' : line.type === 'del' ? '-' : ' '
                              const txtColor =
                                line.type === 'add'
                                  ? 'var(--ok)'
                                  : line.type === 'del'
                                    ? 'var(--err)'
                                    : 'var(--text)'
                              return (
                                <div
                                  key={lineIdx}
                                  onClick={(e) => toggleHunkLine(hunk.index, lineIdx, selectable, e)}
                                  className={`flex items-stretch whitespace-pre ${selectable ? 'cursor-pointer hover:brightness-110' : ''}`}
                                  style={{ backgroundColor: bg }}
                                  title={selectable ? 'Click / Shift+Click để chọn dòng này' : undefined}
                                >
                                  <span
                                    className="w-5 text-center select-none shrink-0 border-r"
                                    style={{
                                      borderColor: 'var(--border)',
                                      color: linePicked ? 'var(--accent)' : 'transparent'
                                    }}
                                  >
                                    {selectable ? (linePicked ? '✓' : '·') : ''}
                                  </span>
                                  <span
                                    className="w-10 px-1.5 text-right select-none shrink-0 border-r opacity-50"
                                    style={{ borderColor: 'var(--border)' }}
                                  >
                                    {line.oldLine ?? ''}
                                  </span>
                                  <span
                                    className="w-10 px-1.5 text-right select-none shrink-0 border-r opacity-50"
                                    style={{ borderColor: 'var(--border)' }}
                                  >
                                    {line.newLine ?? ''}
                                  </span>
                                  <span className="px-2 flex-1" style={{ color: txtColor }}>
                                    {prefix}
                                    {line.content}
                                  </span>
                                </div>
                              )
                            })}
                          </div>
                        </div>
                      )
                    })}
                  </div>
                )}
              </div>
            </>
          ) : (
            <div className="flex-1 flex flex-col items-center justify-center text-xs gap-1.5" style={{ color: 'var(--muted)' }}>
              <Check className="w-6 h-6 opacity-50" />
              <span>Chọn một file bên trái để xem Diff hoặc Stage/Discard từng Hunk / từng dòng</span>
            </div>
          )}
        </div>
      </div>

      <ResizeHandle
        direction="vertical"
        dataResizeHandle="git-composer-height"
        onDragDelta={(dy) => updateLayout({ composerHeight: useGitLayoutStore.getState().layout.composerHeight - dy })}
        onReset={() => updateLayout({ composerHeight: DEFAULT_GIT_LAYOUT.composerHeight })}
        title="Kéo để chỉnh chiều cao khung Commit (Double-click đặt lại)"
      />

      {/* Bottom SourceTree Commit Composer + AI Auto Commit */}
      <div
        className="border-t p-3 shrink-0 space-y-2 text-xs"
        style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)' }}
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-1 flex-wrap">
            {COMMIT_PREFIXES.map((prefix) => (
              <button
                key={prefix}
                type="button"
                onClick={() => {
                  const trimmed = commitDraft.trimStart()
                  const withoutOld = trimmed.replace(/^(feat|fix|refactor|chore|docs|test):\s*/i, '')
                  onChangeCommitDraft(`${prefix} ${withoutOld}`)
                }}
                className="px-1.5 py-0.5 rounded border font-mono text-[10.5px] btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
              >
                {prefix}
              </button>
            ))}

            {recentCommitMessages.length > 0 && (
              <div ref={recentMenuRef} className="relative">
                <button
                  type="button"
                  onClick={() => setRecentMenuOpen((o) => !o)}
                  className="flex items-center gap-1 px-2 py-0.5 rounded border text-[10.5px] btn-ghost cursor-pointer"
                  style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                  title="Chọn lại commit message gần đây"
                >
                  <History className="w-3 h-3" />
                  <span>Gần đây</span>
                </button>
                {recentMenuOpen && (
                  <div
                    className="absolute left-0 bottom-full mb-1 w-80 max-h-56 overflow-y-auto rounded-xl border shadow-2xl p-1.5 z-50 space-y-0.5"
                    style={{ backgroundColor: 'var(--surface-elevated)', borderColor: 'var(--border)' }}
                  >
                    {recentCommitMessages.map((m, idx) => (
                      <button
                        key={idx}
                        type="button"
                        onClick={() => {
                          onChangeCommitDraft(m)
                          setRecentMenuOpen(false)
                        }}
                        className="w-full text-left px-2 py-1.5 rounded-lg text-[11px] font-mono truncate btn-ghost cursor-pointer"
                        title={m}
                      >
                        {m.split(/\r?\n/)[0]}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>

          <div className="flex items-center gap-1.5">
            {aiBusyLabel ? (
              <div className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg border" style={{ borderColor: 'var(--accent)', backgroundColor: 'var(--accent-soft)' }}>
                <Sparkles className="w-3.5 h-3.5 animate-pulse" style={{ color: 'var(--accent)' }} />
                <span className="text-[11px] font-medium" style={{ color: 'var(--accent)' }}>
                  {aiBusyLabel}
                </span>
                <button
                  type="button"
                  onClick={onCancelAi}
                  className="px-1.5 py-0.5 rounded text-[10.5px] font-semibold hover:bg-red-500/20 cursor-pointer"
                  style={{ color: 'var(--err)' }}
                >
                  Dừng
                </button>
              </div>
            ) : (
              <>
                <button
                  type="button"
                  data-git-ai-msg-btn="true"
                  disabled={changes.length === 0}
                  onClick={() => void onAiGenerateMessage()}
                  className="flex items-center gap-1 px-2.5 py-1 rounded-lg border font-medium btn-ghost cursor-pointer disabled:opacity-45"
                  style={{
                    borderColor: 'color-mix(in srgb, var(--accent) 45%, transparent)',
                    color: 'var(--accent)'
                  }}
                  title="Nhờ AI đọc diff và viết sẵn Commit Message"
                >
                  <Sparkles className="w-3.5 h-3.5" />
                  <span>AI Viết Message</span>
                </button>

                <div ref={autoMenuRef} className="relative flex items-center">
                  <button
                    type="button"
                    data-git-ai-auto-commit-btn="true"
                    disabled={changes.length === 0 || conflictCount > 0}
                    onClick={() => void onAiAutoCommit()}
                    className="flex items-center gap-1 px-2.5 py-1 rounded-l-lg border font-semibold cursor-pointer disabled:opacity-45"
                    style={{
                      borderColor: 'var(--accent)',
                      backgroundColor: 'var(--accent-soft)',
                      color: 'var(--accent)'
                    }}
                    title="AI tự Stage (nếu cần), sinh message và thực hiện Commit"
                  >
                    <Zap className="w-3.5 h-3.5" />
                    <span>AI Auto Commit</span>
                  </button>
                  <button
                    type="button"
                    disabled={changes.length === 0 || conflictCount > 0}
                    onClick={() => setAutoMenuOpen((o) => !o)}
                    className="px-1.5 py-1 rounded-r-lg border border-l-0 font-semibold cursor-pointer disabled:opacity-45"
                    style={{
                      borderColor: 'var(--accent)',
                      backgroundColor: 'var(--accent-soft)',
                      color: 'var(--accent)'
                    }}
                    title="Tùy chọn AI Commit"
                  >
                    ▾
                  </button>

                  {autoMenuOpen && (
                    <div
                      className="absolute right-0 bottom-full mb-1.5 w-64 rounded-xl border shadow-2xl p-1.5 z-50 space-y-0.5"
                      style={{ backgroundColor: 'var(--surface-elevated)', borderColor: 'var(--border)' }}
                    >
                      <button
                        type="button"
                        onClick={() => {
                          setAutoMenuOpen(false)
                          void onAiAutoCommit()
                        }}
                        className="w-full flex items-center gap-2 px-2.5 py-2 rounded-lg text-left btn-ghost cursor-pointer"
                      >
                        <Zap className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
                        <div>
                          <div className="font-medium">Auto Commit (1 Commit)</div>
                          <div className="text-[10px]" style={{ color: 'var(--muted)' }}>
                            Tự stage + sinh message + commit
                          </div>
                        </div>
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setAutoMenuOpen(false)
                          void onAiSplitCommit()
                        }}
                        className="w-full flex items-center gap-2 px-2.5 py-2 rounded-lg text-left btn-ghost cursor-pointer"
                      >
                        <Layers className="w-3.5 h-3.5" style={{ color: 'var(--info)' }} />
                        <div>
                          <div className="font-medium">AI Chia Nhóm Atomic Commits</div>
                          <div className="text-[10px]" style={{ color: 'var(--muted)' }}>
                            Tự tách các thay đổi lớn thành nhiều commit nhỏ
                          </div>
                        </div>
                      </button>
                    </div>
                  )}
                </div>
              </>
            )}
          </div>
        </div>

        <div className="flex items-start gap-2.5">
          <div className="flex-1 space-y-1">
            <textarea
              value={commitDraft}
              onChange={(e) => onChangeCommitDraft(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
                  e.preventDefault()
                  void submitCommit()
                }
              }}
              placeholder="Nhập Commit message (tiêu đề ngắn ở dòng đầu · Ctrl+Enter để Commit)..."
              className="w-full p-2 rounded-xl border outline-none resize-none text-xs"
              style={{ height: `${Math.max(44, layout.composerHeight - 70)}px`, backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--text)' }}
            />
          </div>

          <div className="w-56 shrink-0 flex flex-col gap-1.5">
            <button
              type="button"
              data-git-commit-btn="true"
              disabled={busy || !commitDraft.trim() || (!amend && totalStagedCount === 0)}
              onClick={() => void submitCommit()}
              className="w-full py-2 px-3 rounded-xl text-white font-semibold flex items-center justify-center gap-1.5 cursor-pointer disabled:opacity-45"
              style={{ backgroundColor: 'var(--accent)' }}
            >
              <GitCommit className="w-3.5 h-3.5" />
              <span>
                {busy
                  ? 'Đang commit…'
                  : amend
                    ? 'Amend Commit'
                    : `Commit (${totalStagedCount} file)`}
              </span>
            </button>

            <div className="flex items-center justify-between gap-2 text-[11px]" style={{ color: 'var(--muted)' }}>
              <label className="inline-flex items-center gap-1 cursor-pointer">
                <input
                  type="checkbox"
                  data-git-amend-checkbox="true"
                  checked={amend}
                  onChange={(e) => onToggleAmend(e.target.checked)}
                />
                <span>Amend</span>
              </label>
              <label className="inline-flex items-center gap-1 cursor-pointer">
                <input
                  type="checkbox"
                  checked={pushAfter}
                  onChange={(e) => onChangePushAfter(e.target.checked)}
                />
                <span>Commit &amp; Push</span>
              </label>
              <span
                className="font-mono text-[10px]"
                style={{ color: firstLineLen > 72 ? 'var(--warn)' : 'var(--muted)' }}
              >
                {firstLineLen}/72
              </span>
            </div>
          </div>
        </div>
      </div>

      {/* File Context Menu */}
      {fileMenu &&
        typeof document !== 'undefined' &&
        createPortal(
          <div
            ref={fileMenuRef}
            className="fixed z-[140] w-56 rounded-xl border shadow-2xl p-1.5 space-y-0.5 text-xs"
            style={{
              left: `${Math.max(8, Math.min(window.innerWidth - 232, fileMenu.x))}px`,
              top: `${Math.max(8, Math.min(window.innerHeight - 250, fileMenu.y))}px`,
              backgroundColor: 'var(--surface-elevated)',
              borderColor: 'var(--border)',
              color: 'var(--text)'
            }}
          >
            <div className="px-2.5 py-1 text-[10.5px] font-mono border-b mb-1 truncate" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
              {fileMenu.file.path}
            </div>
            <button
              type="button"
              onClick={() => {
                void onStageFiles([fileMenu.file.path], !fileMenu.file.staged)
                setFileMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              {fileMenu.file.staged ? <Minus className="w-3.5 h-3.5" /> : <Plus className="w-3.5 h-3.5" />}
              <span>{fileMenu.file.staged ? 'Bỏ Stage (Unstage)' : 'Stage file này'}</span>
            </button>
            {!fileMenu.file.staged && fileMenu.file.code !== 'U' && (
              <button
                type="button"
                onClick={() => {
                  void onDiscardFile(fileMenu.file)
                  setFileMenu(null)
                }}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                style={{ color: 'var(--err)' }}
              >
                <RotateCcw className="w-3.5 h-3.5" />
                <span>Hoàn tác (Discard)</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                onViewFileHistory(fileMenu.file.path)
                setFileMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <History className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
              <span>Xem lịch sử file này</span>
            </button>
            <button
              type="button"
              onClick={() => {
                void onAddToGitignore(fileMenu.file.path)
                setFileMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <ShieldBan className="w-3.5 h-3.5" style={{ color: 'var(--warn)' }} />
              <span>Thêm vào .gitignore</span>
            </button>
            <div className="border-t my-1" style={{ borderColor: 'var(--border)' }} />
            <button
              type="button"
              onClick={() => {
                void openInVsCodeWithToast(`${repoDir}\\${fileMenu.file.path.replace(/\//g, '\\')}`)
                setFileMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <Code2 className="w-3.5 h-3.5" />
              <span>Mở trong VS Code</span>
            </button>
            <button
              type="button"
              onClick={() => {
                void openInExplorerWithToast(`${repoDir}\\${fileMenu.file.path.replace(/\//g, '\\')}`)
                setFileMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              <span>Mở vị trí file (Explorer)</span>
            </button>
            <button
              type="button"
              onClick={() => {
                void navigator.clipboard.writeText(fileMenu.file.path)
                setFileMenu(null)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <Copy className="w-3.5 h-3.5" />
              <span>Sao chép đường dẫn</span>
            </button>
          </div>,
          document.body
        )}
    </div>
  )
}
