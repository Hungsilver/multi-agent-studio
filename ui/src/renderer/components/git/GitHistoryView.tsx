import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useVirtualizer } from '@tanstack/react-virtual'
import { ResizeHandle } from '../common/ResizeHandle'
import { DEFAULT_GIT_LAYOUT, useGitLayoutStore } from '../../stores/useGitLayoutStore'
import {
  Archive,
  Columns2,
  Copy,
  FileCode2,
  FileDiff,
  GitBranch,
  GitCommit,
  GitCompare,
  History,
  MoreHorizontal,
  RotateCcw,
  Search,
  Tag,
  Undo2,
  X
} from 'lucide-react'
import type {
  BranchInfo,
  CommitDetail,
  CommitNode,
  CommitRangeDiff,
  DiffResult,
  GitGraphQuery,
  ReflogEntry
} from '@shared/types/git'
import { parseUnifiedDiff } from '@shared/utils/diff-hunks'
import { detectMonacoLanguage } from '../../lib/monaco-language'
import { CustomSelect } from '../common/CustomSelect'
import { MonacoDiffView } from '../common/MonacoDiffView'

const LANE_COLORS = ['#6366F1', '#10A37F', '#3B82F6', '#F59E0B', '#EC4899', '#8B5CF6', '#14B8A6']

interface GitHistoryViewProps {
  mode: 'history' | 'reflog'
  dirtyCount: number
  commits: CommitNode[]
  branches: BranchInfo[]
  reflog: ReflogEntry[]
  query: GitGraphQuery
  selectedCommit: CommitNode | null
  compareCommit: CommitNode | null
  commitDetail: CommitDetail | null
  commitRangeDiff: CommitRangeDiff | null
  commitFileDiff: DiffResult | null
  selectedStashDiff: { ref: string; diff: string } | null
  isDark: boolean
  onJumpToWorkingCopy: () => void
  onChangeQuery: (patch: Partial<GitGraphQuery>) => void
  onSelectCommit: (commit: CommitNode) => void
  onCompareWithSelected: (commit: CommitNode) => void
  onClearCompare: () => void
  onSelectCommitFile: (hash: string, filePath: string) => void
  onSelectCompareFile: (fromHash: string, toHash: string, filePath: string) => void
  onCloseStashDiff: () => void
  onApplyStash: (ref: string, pop: boolean) => void
  onDropStash: (ref: string) => void
  onCreateBranchAt: (hash: string) => void
  onCreateTagAt: (hash: string) => void
  onCherryPick: (hash: string) => void
  onRevertCommit: (hash: string) => void
  onCheckoutCommit: (hash: string) => void
  onResetCommit: (commit: CommitNode) => void
  onCopySha: (hash: string) => void
  onCopyPatch: (hash: string) => void
  onViewFileHistory: (filePath: string) => void
  onRefreshReflog: () => void
}

function parseRefPills(refsStr: string): Array<{ label: string; kind: 'head' | 'tag' | 'remote' | 'local' }> {
  if (!refsStr.trim()) return []
  return refsStr
    .split(',')
    .map((r) => r.trim())
    .filter(Boolean)
    .map((r) => {
      if (r.startsWith('HEAD -> ')) {
        return { label: r.replace('HEAD -> ', 'HEAD: '), kind: 'head' as const }
      }
      if (r.startsWith('tag: ')) {
        return { label: r.replace('tag: ', ''), kind: 'tag' as const }
      }
      if (r.includes('/')) {
        return { label: r, kind: 'remote' as const }
      }
      return { label: r, kind: 'local' as const }
    })
}

export function GitHistoryView({
  mode,
  dirtyCount,
  commits,
  branches,
  reflog,
  query,
  selectedCommit,
  compareCommit,
  commitDetail,
  commitRangeDiff,
  commitFileDiff,
  selectedStashDiff,
  isDark,
  onJumpToWorkingCopy,
  onChangeQuery,
  onSelectCommit,
  onCompareWithSelected,
  onClearCompare,
  onSelectCommitFile,
  onSelectCompareFile,
  onCloseStashDiff,
  onApplyStash,
  onDropStash,
  onCreateBranchAt,
  onCreateTagAt,
  onCherryPick,
  onRevertCommit,
  onCheckoutCommit,
  onResetCommit,
  onCopySha,
  onCopyPatch,
  onViewFileHistory,
  onRefreshReflog
}: GitHistoryViewProps): React.JSX.Element {
  const [searchInput, setSearchInput] = useState(query.search ?? '')
  const [authorInput, setAuthorInput] = useState(query.author ?? '')
  const [fileFilterInput, setFileFilterInput] = useState('')
  const [inspectorDiffMode, setInspectorDiffMode] = useState<'sideBySide' | 'hunks'>('sideBySide')
  const [selectedCommitFile, setSelectedCommitFile] = useState<string>('')
  const detailHeight = useGitLayoutStore((s) => s.layout.historyDetailHeight)
  const listRef = useRef<HTMLDivElement>(null)
  // Chỉ dựng các dòng đang thấy: đồ thị có thể lên hàng nghìn commit sau vài lần "Tải thêm"
  const rowVirtualizer = useVirtualizer({
    count: commits.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 31,
    overscan: 24
  })
  const virtualRows = rowVirtualizer.getVirtualItems()
  const padTop = virtualRows[0]?.start ?? 0
  const padBottom = virtualRows.length ? rowVirtualizer.getTotalSize() - virtualRows[virtualRows.length - 1].end : 0
  const filesWidth = useGitLayoutStore((s) => s.layout.historyFilesWidth)
  const updateLayout = useGitLayoutStore((s) => s.updateLayout)

  const [menuCommit, setMenuCommit] = useState<CommitNode | null>(null)
  const [menuPos, setMenuPos] = useState<{ top: number; left: number } | null>(null)
  const menuRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    setSearchInput(query.search ?? '')
    setAuthorInput(query.author ?? '')
  }, [query.search, query.author])

  useEffect(() => {
    if (commitRangeDiff) {
      setSelectedCommitFile(commitRangeDiff.files[0]?.path ?? '')
    } else {
      setSelectedCommitFile(commitDetail?.files[0]?.path ?? '')
    }
  }, [commitDetail, commitRangeDiff])

  useEffect(() => {
    if (!menuCommit) return
    const onDown = (e: MouseEvent): void => {
      if (menuRef.current?.contains(e.target as Node)) return
      setMenuCommit(null)
    }
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') setMenuCommit(null)
    }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [menuCommit])

  const openContextMenu = (commit: CommitNode, x: number, y: number): void => {
    const width = 248
    const height = 340
    const left = Math.max(8, Math.min(window.innerWidth - width - 8, x))
    const top = Math.max(8, Math.min(window.innerHeight - height - 8, y))
    setMenuCommit(commit)
    setMenuPos({ top, left })
  }

  const branchOptions = useMemo(
    () => [
      { value: '__all__', label: 'Tất cả nhánh (--all)' },
      { value: '__head__', label: 'Nhánh hiện tại (HEAD)' },
      ...branches
        .filter((b) => b.kind === 'local' || b.kind === 'remote')
        .map((b) => ({
          value: b.name,
          label: b.name,
          badge: b.kind === 'remote' ? 'remote' : b.current ? 'HEAD' : undefined
        }))
    ],
    [branches]
  )

  const activeInspectorFiles = useMemo(() => {
    const list = commitRangeDiff ? commitRangeDiff.files : commitDetail?.files ?? []
    const fq = fileFilterInput.trim().toLowerCase()
    if (!fq) return list
    return list.filter((f) => f.path.toLowerCase().includes(fq))
  }, [commitRangeDiff, commitDetail, fileFilterInput])

  const parsedCommitHunks = useMemo(
    () => (commitFileDiff?.unifiedDiff ? parseUnifiedDiff(commitFileDiff.unifiedDiff) : null),
    [commitFileDiff?.unifiedDiff]
  )

  if (mode === 'reflog') {
    return (
      <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
        <div
          className="px-3 py-2 border-b flex items-center justify-between gap-2 text-xs shrink-0"
          style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)' }}
        >
          <div className="flex items-center gap-2">
            <History className="w-4 h-4" style={{ color: 'var(--accent)' }} />
            <span className="font-semibold">Git Reflog — Lịch sử di chuyển HEAD (khôi phục commit sau Reset / Rebase)</span>
          </div>
          <button
            type="button"
            onClick={onRefreshReflog}
            className="px-2.5 py-1 rounded-lg border btn-ghost cursor-pointer"
            style={{ borderColor: 'var(--border)' }}
          >
            Làm mới Reflog
          </button>
        </div>

        <div className="flex-1 overflow-y-auto min-h-0">
          <table className="w-full text-xs border-collapse">
            <thead className="sticky top-0 z-10" style={{ backgroundColor: 'var(--header)' }}>
              <tr className="text-left border-b" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
                <th className="py-1.5 px-3 w-28">Selector</th>
                <th className="py-1.5 px-2 w-24">SHA</th>
                <th className="py-1.5 px-2 w-32">Hành động</th>
                <th className="py-1.5 px-2">Mô tả</th>
                <th className="py-1.5 px-2 w-28">Thời gian</th>
                <th className="py-1.5 px-3 text-right w-44">Khôi phục</th>
              </tr>
            </thead>
            <tbody>
              {reflog.map((entry, idx) => (
                <tr key={`${entry.selector}-${idx}`} className="border-b hover:bg-white/5" style={{ borderColor: 'var(--border)' }}>
                  <td className="px-3 py-1.5 font-mono text-[11px]" style={{ color: 'var(--accent)' }}>
                    {entry.selector}
                  </td>
                  <td className="px-2 py-1.5 font-mono text-[11px]" style={{ color: 'var(--muted)' }}>
                    {entry.shortHash}
                  </td>
                  <td className="px-2 py-1.5 font-medium">{entry.action}</td>
                  <td className="px-2 py-1.5 truncate max-w-[360px]">{entry.subject}</td>
                  <td className="px-2 py-1.5 font-mono text-[11px]" style={{ color: 'var(--muted)' }}>
                    {entry.date}
                  </td>
                  <td className="px-3 py-1.5 text-right space-x-1.5">
                    <button
                      type="button"
                      onClick={() => onCreateBranchAt(entry.hash)}
                      className="px-2 py-0.5 rounded border text-[11px] btn-ghost cursor-pointer"
                      style={{ borderColor: 'var(--border)' }}
                    >
                      Tạo nhánh
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        onResetCommit({
                          hash: entry.hash,
                          shortHash: entry.shortHash,
                          author: '',
                          date: entry.date,
                          refs: entry.selector,
                          subject: entry.subject,
                          isMerge: false,
                          col: 0,
                          colorIndex: 0,
                          lanes: 1,
                          segments: []
                        })
                      }
                      className="px-2 py-0.5 rounded border text-[11px] btn-ghost cursor-pointer"
                      style={{ borderColor: 'var(--warn)', color: 'var(--warn)' }}
                    >
                      Reset về đây
                    </button>
                  </td>
                </tr>
              ))}
              {reflog.length === 0 && (
                <tr>
                  <td colSpan={6} className="py-8 text-center" style={{ color: 'var(--muted)' }}>
                    Chưa có bản ghi Reflog nào.
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>
    )
  }

  return (
    <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
      {/* Filter / Search Bar */}
      <div
        className="px-3 py-2 border-b flex flex-wrap items-center gap-2 text-xs shrink-0"
        style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)' }}
      >
        <CustomSelect<string>
          value={query.branch || '__all__'}
          onChange={(val) => onChangeQuery({ branch: val })}
          className="w-52"
          menuMinWidth={240}
          options={branchOptions}
        />

        <div
          className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg border flex-1 min-w-[180px]"
          style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
        >
          <Search className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--muted)' }} />
          <input
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') onChangeQuery({ search: searchInput })
            }}
            placeholder="Tìm commit message hoặc SHA (Enter)..."
            className="w-full bg-transparent outline-none text-xs"
            style={{ color: 'var(--text)' }}
          />
          {searchInput && (
            <button
              type="button"
              onClick={() => {
                setSearchInput('')
                onChangeQuery({ search: '' })
              }}
              className="opacity-60 hover:opacity-100 cursor-pointer"
            >
              <X className="w-3 h-3" />
            </button>
          )}
        </div>

        <input
          value={authorInput}
          onChange={(e) => setAuthorInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') onChangeQuery({ author: authorInput })
          }}
          placeholder="Tác giả..."
          className="px-2.5 py-1 rounded-lg border w-32 outline-none text-xs"
          style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--text)' }}
        />

        {query.filePath && (
          <span
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border font-mono text-[11px]"
            style={{ backgroundColor: 'var(--accent-soft)', borderColor: 'var(--accent)', color: 'var(--accent)' }}
          >
            <FileDiff className="w-3 h-3" />
            <span className="truncate max-w-[160px]">{query.filePath}</span>
            <button
              type="button"
              onClick={() => onChangeQuery({ filePath: '' })}
              className="hover:opacity-75 cursor-pointer"
              title="Bỏ lọc theo file"
            >
              <X className="w-3 h-3" />
            </button>
          </span>
        )}

        <label className="inline-flex items-center gap-1.5 cursor-pointer px-1.5" style={{ color: 'var(--muted)' }}>
          <input
            type="checkbox"
            checked={Boolean(query.firstParent)}
            onChange={(e) => onChangeQuery({ firstParent: e.target.checked })}
          />
          <span>First-parent</span>
        </label>

        <button
          type="button"
          onClick={() => onChangeQuery({ search: searchInput, author: authorInput })}
          className="px-2.5 py-1 rounded-lg border btn-ghost cursor-pointer font-medium"
          style={{ borderColor: 'var(--border)' }}
        >
          Lọc
        </button>

        <button
          type="button"
          onClick={() => onChangeQuery({ count: (query.count ?? 150) + 150 })}
          className="px-2 py-1 rounded-lg border btn-ghost cursor-pointer"
          style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
          title="Tải thêm 150 commit nữa"
        >
          Tải thêm ({commits.length})
        </button>
      </div>

      {/* Commit Graph Table */}
      <div ref={listRef} className="flex-1 overflow-y-auto min-h-0">
        <table className="w-full text-xs border-collapse">
          <thead className="sticky top-0 z-10" style={{ backgroundColor: 'var(--header)' }}>
            <tr className="text-left border-b" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
              <th className="py-1.5 px-3 w-28">Graph</th>
              <th className="py-1.5 px-2">Nội dung Commit (Ctrl+Click để so sánh 2 commit)</th>
              <th className="py-1.5 px-2 w-36">Tác giả</th>
              <th className="py-1.5 px-2 w-32">Thời gian</th>
              <th className="py-1.5 px-2 w-10 text-right"></th>
            </tr>
          </thead>
          <tbody>
            {dirtyCount > 0 && (
              <tr
                onClick={onJumpToWorkingCopy}
                className="border-b cursor-pointer hover:brightness-110 transition-colors"
                style={{ borderColor: 'var(--border)', backgroundColor: 'rgba(245, 158, 11, 0.08)' }}
                title="Bấm để mở File Status xử lý các thay đổi chưa commit"
              >
                <td className="px-3 py-1.5">
                  <div className="flex items-center gap-1.5">
                    <span className="w-2.5 h-2.5 rounded-full border-2 border-dashed inline-block" style={{ borderColor: 'var(--warn)' }} />
                    <span className="text-[10px] font-mono" style={{ color: 'var(--warn)' }}>
                      WIP
                    </span>
                  </div>
                </td>
                <td className="px-2 py-1.5 font-medium" style={{ color: 'var(--warn)' }}>
                  Uncommitted changes ({dirtyCount} file chưa commit) — Bấm để Stage &amp; Commit
                </td>
                <td className="px-2 py-1.5" style={{ color: 'var(--muted)' }}>
                  Working Copy
                </td>
                <td className="px-2 py-1.5 font-mono text-[11px]" style={{ color: 'var(--muted)' }}>
                  Hiện tại
                </td>
                <td className="px-2 py-1.5" />
              </tr>
            )}

            {padTop > 0 && <tr aria-hidden="true" style={{ height: padTop }} />}
            {virtualRows.map((vr) => {
              const c = commits[vr.index]
              const rowH = 30
              const laneW = 14
              const svgW = Math.max(26, c.lanes * laneW + 10)
              const isSelected = selectedCommit?.hash === c.hash
              const isCompared = compareCommit?.hash === c.hash
              const pills = parseRefPills(c.refs)
              const nodeColor = LANE_COLORS[c.colorIndex % LANE_COLORS.length]

              return (
                <tr
                  key={c.hash}
                  ref={rowVirtualizer.measureElement}
                  data-index={vr.index}
                  data-git-commit-row={c.shortHash}
                  onClick={(e) => {
                    if ((e.ctrlKey || e.metaKey) && selectedCommit && selectedCommit.hash !== c.hash) {
                      onCompareWithSelected(c)
                    } else {
                      onSelectCommit(c)
                    }
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault()
                    if (!selectedCommit) onSelectCommit(c)
                    openContextMenu(c, e.clientX, e.clientY)
                  }}
                  className="group border-b cursor-pointer transition-colors"
                  style={{
                    borderColor: 'var(--border)',
                    backgroundColor: isSelected ? 'var(--sel)' : isCompared ? 'var(--accent-soft)' : 'transparent'
                  }}
                >
                  <td className="px-3 py-0 align-middle">
                    <svg width={svgW} height={rowH} className="block">
                      {c.segments.map((s, idx) => {
                        const x1 = 8 + s.fromCol * laneW
                        const x2 = 8 + s.toCol * laneW
                        const y1 = s.kind === 2 ? rowH / 2 : 0
                        const y2 = s.kind === 1 ? rowH / 2 : rowH
                        const col = LANE_COLORS[s.colorIndex % LANE_COLORS.length]
                        if (x1 === x2) {
                          return <line key={idx} x1={x1} y1={y1} x2={x2} y2={y2} stroke={col} strokeWidth={2} />
                        }
                        const midY = (y1 + y2) / 2
                        return (
                          <path
                            key={idx}
                            d={`M ${x1} ${y1} C ${x1} ${midY}, ${x2} ${midY}, ${x2} ${y2}`}
                            fill="none"
                            stroke={col}
                            strokeWidth={2}
                          />
                        )
                      })}
                      <circle
                        cx={8 + c.col * laneW}
                        cy={rowH / 2}
                        r={c.isMerge ? 4.5 : 4}
                        fill={c.isMerge ? 'var(--bg)' : nodeColor}
                        stroke={nodeColor}
                        strokeWidth={c.isMerge ? 2 : 0}
                      />
                    </svg>
                  </td>
                  <td className="px-2 py-1 truncate max-w-[460px]">
                    <span className="font-mono text-[11px] mr-2 opacity-75">{c.shortHash}</span>
                    {pills.map((p, idx) => (
                      <span
                        key={idx}
                        className="mr-1.5 px-1.5 py-0.2 rounded text-[10px] font-semibold border"
                        style={{
                          backgroundColor:
                            p.kind === 'head'
                              ? 'var(--accent-soft)'
                              : p.kind === 'tag'
                                ? 'rgba(245, 158, 11, 0.16)'
                                : p.kind === 'remote'
                                  ? 'rgba(16, 163, 127, 0.14)'
                                  : 'var(--surface-elevated)',
                          borderColor:
                            p.kind === 'head'
                              ? 'var(--accent)'
                              : p.kind === 'tag'
                                ? 'rgba(245, 158, 11, 0.45)'
                                : p.kind === 'remote'
                                  ? 'rgba(16, 163, 127, 0.4)'
                                  : 'var(--border)',
                          color:
                            p.kind === 'head'
                              ? 'var(--accent)'
                              : p.kind === 'tag'
                                ? 'var(--warn)'
                                : p.kind === 'remote'
                                  ? 'var(--ok)'
                                  : 'var(--text)'
                        }}
                      >
                        {p.label}
                      </span>
                    ))}
                    <span className={isSelected ? 'font-medium' : ''}>{c.subject}</span>
                  </td>
                  <td className="px-2 py-1 truncate" style={{ color: 'var(--muted)' }}>
                    {c.author}
                  </td>
                  <td className="px-2 py-1 font-mono text-[11px] whitespace-nowrap" style={{ color: 'var(--muted)' }}>
                    {c.date}
                  </td>
                  <td className="px-2 py-1 text-right">
                    <button
                      type="button"
                      data-commit-menu-btn={c.shortHash}
                      onClick={(e) => {
                        e.stopPropagation()
                        if (!selectedCommit) onSelectCommit(c)
                        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect()
                        openContextMenu(c, rect.right - 230, rect.bottom + 4)
                      }}
                      className="opacity-0 group-hover:opacity-100 focus:opacity-100 p-1 rounded btn-ghost cursor-pointer"
                      title="Thao tác với Commit này"
                    >
                      <MoreHorizontal className="w-3.5 h-3.5" />
                    </button>
                  </td>
                </tr>
              )
            })}
            {padBottom > 0 && <tr aria-hidden="true" style={{ height: padBottom }} />}
            {commits.length === 0 && (
              <tr>
                <td colSpan={5} className="py-8 text-center" style={{ color: 'var(--muted)' }}>
                  Không tìm thấy commit nào khớp bộ lọc.
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>

      {/* Bottom Stash Preview OR Commit / Range Diff Inspector */}
      {selectedStashDiff ? (
        <div
          className="border-t flex flex-col shrink-0"
          style={{ height: `${detailHeight}px`, borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}
        >
          <ResizeHandle
            direction="vertical"
            dataResizeHandle="git-history-detail"
            onDragDelta={(dy) => updateLayout({ historyDetailHeight: useGitLayoutStore.getState().layout.historyDetailHeight - dy })}
            onReset={() => updateLayout({ historyDetailHeight: DEFAULT_GIT_LAYOUT.historyDetailHeight })}
            title="Kéo để chỉnh chiều cao khung chi tiết (Double-click đặt lại)"
          />
          <div className="px-3 py-1.5 border-b flex items-center justify-between text-xs" style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}>
            <span className="font-semibold flex items-center gap-1.5">
              <Archive className="w-3.5 h-3.5" style={{ color: 'var(--info)' }} />
              <span>Stash Patch: {selectedStashDiff.ref}</span>
            </span>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => onApplyStash(selectedStashDiff.ref, false)}
                className="px-2 py-0.5 rounded border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)' }}
              >
                Apply
              </button>
              <button
                type="button"
                onClick={() => onApplyStash(selectedStashDiff.ref, true)}
                className="px-2 py-0.5 rounded border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--ok)' }}
              >
                Pop
              </button>
              <button
                type="button"
                onClick={() => onDropStash(selectedStashDiff.ref)}
                className="px-2 py-0.5 rounded border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--err)' }}
              >
                Drop
              </button>
              <button type="button" onClick={onCloseStashDiff} className="p-1 rounded btn-ghost cursor-pointer">
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
          <pre className="flex-1 overflow-auto p-3 font-mono text-[11px] leading-relaxed whitespace-pre-wrap" style={{ backgroundColor: 'var(--bg)' }}>
            {selectedStashDiff.diff || '(Stash trống)'}
          </pre>
        </div>
      ) : (
        selectedCommit && (
          <div
            data-git-commit-inspector="true"
            className="border-t flex flex-col shrink-0"
            style={{ height: `${detailHeight}px`, borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}
          >
            <ResizeHandle
              direction="vertical"
              dataResizeHandle="git-history-detail"
              onDragDelta={(dy) => updateLayout({ historyDetailHeight: useGitLayoutStore.getState().layout.historyDetailHeight - dy })}
              onReset={() => updateLayout({ historyDetailHeight: DEFAULT_GIT_LAYOUT.historyDetailHeight })}
              title="Kéo để chỉnh chiều cao khung chi tiết (Double-click đặt lại)"
            />
            <div className="flex-1 flex min-h-0 overflow-hidden">
              {/* Left: Metadata & Files */}
              <div className="shrink-0 flex flex-col min-h-0" style={{ width: `${filesWidth}px`, borderColor: 'var(--border)' }}>
                {commitRangeDiff && compareCommit ? (
                  <div className="p-2.5 border-b text-[11px] space-y-1 shrink-0" style={{ borderColor: 'var(--border)', backgroundColor: 'var(--header)' }}>
                    <div className="flex items-center justify-between gap-1">
                      <span className="font-semibold flex items-center gap-1" style={{ color: 'var(--accent)' }}>
                        <GitCompare className="w-3.5 h-3.5" />
                        <span>So sánh 2 Commit</span>
                      </span>
                      <button type="button" onClick={onClearCompare} className="p-0.5 rounded btn-ghost cursor-pointer" title="Thoát chế độ so sánh">
                        <X className="w-3.5 h-3.5" />
                      </button>
                    </div>
                    <div className="font-mono text-[10.5px]" style={{ color: 'var(--muted)' }}>
                      {selectedCommit.shortHash} ↔ {compareCommit.shortHash}
                    </div>
                  </div>
                ) : (
                  <div className="p-2.5 border-b text-[11px] space-y-1 overflow-y-auto max-h-36 shrink-0" style={{ borderColor: 'var(--border)', backgroundColor: 'var(--header)' }}>
                    <div className="flex items-center justify-between gap-1">
                      <span className="font-mono font-semibold" style={{ color: 'var(--accent)' }}>
                        {selectedCommit.hash.slice(0, 12)}
                      </span>
                      <button
                        type="button"
                        onClick={() => onCopySha(selectedCommit.hash)}
                        className="p-0.5 rounded btn-ghost cursor-pointer"
                        title="Sao chép SHA đầy đủ"
                      >
                        <Copy className="w-3 h-3" />
                      </button>
                    </div>
                    <div className="whitespace-pre-wrap font-mono text-[10.5px] leading-snug" style={{ color: 'var(--muted)' }}>
                      {commitDetail?.info || 'Đang tải thông tin commit…'}
                    </div>
                  </div>
                )}

                <div className="px-2 py-1 border-b flex items-center justify-between gap-1.5" style={{ borderColor: 'var(--border)' }}>
                  <span className="text-[10.5px] font-semibold shrink-0" style={{ color: 'var(--muted)' }}>
                    Files ({activeInspectorFiles.length})
                  </span>
                  <input
                    value={fileFilterInput}
                    onChange={(e) => setFileFilterInput(e.target.value)}
                    placeholder="Lọc file..."
                    className="w-full px-1.5 py-0.5 rounded border outline-none text-[10.5px]"
                    style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--text)' }}
                  />
                </div>

                <div className="flex-1 overflow-y-auto p-1.5 space-y-0.5">
                  {activeInspectorFiles.map((f) => {
                    const active = selectedCommitFile === f.path
                    return (
                      <div
                        key={f.path}
                        className="group flex items-center justify-between gap-1 px-2 py-1 rounded text-[11px] font-mono cursor-pointer btn-ghost"
                        style={{ backgroundColor: active ? 'var(--sel)' : 'transparent' }}
                        onClick={() => {
                          setSelectedCommitFile(f.path)
                          if (commitRangeDiff && compareCommit) {
                            onSelectCompareFile(selectedCommit.hash, compareCommit.hash, f.path)
                          } else {
                            onSelectCommitFile(selectedCommit.hash, f.path)
                          }
                        }}
                      >
                        <div className="flex items-center gap-1.5 min-w-0 flex-1">
                          <span
                            className="font-bold shrink-0"
                            style={{
                              color: f.code === 'D' ? 'var(--err)' : f.code === 'A' ? 'var(--ok)' : 'var(--warn)'
                            }}
                          >
                            {f.code}
                          </span>
                          <span className="truncate">{f.path}</span>
                        </div>
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation()
                            onViewFileHistory(f.path)
                          }}
                          className="opacity-0 group-hover:opacity-100 p-0.5 rounded btn-ghost cursor-pointer shrink-0"
                          title="Xem lịch sử riêng file này"
                        >
                          <History className="w-3 h-3" />
                        </button>
                      </div>
                    )
                  })}
                </div>
              </div>

              <ResizeHandle
                direction="horizontal"
                dataResizeHandle="git-history-files"
                onDragDelta={(dx) => updateLayout({ historyFilesWidth: useGitLayoutStore.getState().layout.historyFilesWidth + dx })}
                onReset={() => updateLayout({ historyFilesWidth: DEFAULT_GIT_LAYOUT.historyFilesWidth })}
                title="Kéo để chỉnh chiều rộng danh sách file (Double-click đặt lại)"
              />

              {/* Right: Commit File Diff */}
              <div className="flex-1 flex flex-col min-w-0 min-h-0" style={{ backgroundColor: 'var(--bg)' }}>
                {commitFileDiff ? (
                  <>
                    <div
                      className="px-3 py-1 border-b flex items-center justify-between text-[11px] shrink-0"
                      style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
                    >
                      <span className="font-mono truncate">{commitFileDiff.path}</span>
                      <div className="flex items-center rounded border p-0.5" style={{ borderColor: 'var(--border)', backgroundColor: 'var(--bg)' }}>
                        <button
                          type="button"
                          onClick={() => setInspectorDiffMode('sideBySide')}
                          className="flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer"
                          style={{
                            backgroundColor: inspectorDiffMode === 'sideBySide' ? 'var(--sel)' : 'transparent',
                            color: inspectorDiffMode === 'sideBySide' ? 'var(--text)' : 'var(--muted)'
                          }}
                        >
                          <Columns2 className="w-3 h-3" />
                          <span>Side-by-Side</span>
                        </button>
                        <button
                          type="button"
                          onClick={() => setInspectorDiffMode('hunks')}
                          className="flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer"
                          style={{
                            backgroundColor: inspectorDiffMode === 'hunks' ? 'var(--sel)' : 'transparent',
                            color: inspectorDiffMode === 'hunks' ? 'var(--text)' : 'var(--muted)'
                          }}
                        >
                          <FileCode2 className="w-3 h-3" />
                          <span>Unified</span>
                        </button>
                      </div>
                    </div>

                    <div className="flex-1 min-h-0 overflow-y-auto">
                      {commitFileDiff.isBinary ? (
                        <div className="p-6 text-center text-xs" style={{ color: 'var(--muted)' }}>
                          {commitFileDiff.modified || 'File nhị phân không thể hiển thị diff.'}
                        </div>
                      ) : inspectorDiffMode === 'hunks' && parsedCommitHunks && parsedCommitHunks.hunks.length > 0 ? (
                        <div className="p-2.5 space-y-2.5 font-mono text-[11px]">
                          {parsedCommitHunks.hunks.map((hunk) => (
                            <div key={hunk.index} className="rounded-lg border overflow-hidden" style={{ borderColor: 'var(--border)' }}>
                              <div className="px-2.5 py-1 border-b" style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)', color: 'var(--info)' }}>
                                {hunk.header}
                              </div>
                              <div className="overflow-x-auto leading-5">
                                {hunk.lines.map((line, idx) => (
                                  <div
                                    key={idx}
                                    className="flex whitespace-pre px-2"
                                    style={{
                                      backgroundColor:
                                        line.type === 'add'
                                          ? 'rgba(16, 163, 127, 0.14)'
                                          : line.type === 'del'
                                            ? 'rgba(239, 68, 68, 0.14)'
                                            : 'transparent',
                                      color:
                                        line.type === 'add'
                                          ? 'var(--ok)'
                                          : line.type === 'del'
                                            ? 'var(--err)'
                                            : 'var(--text)'
                                    }}
                                  >
                                    {(line.type === 'add' ? '+' : line.type === 'del' ? '-' : ' ') + line.content}
                                  </div>
                                ))}
                              </div>
                            </div>
                          ))}
                        </div>
                      ) : (
                        <MonacoDiffView
                          original={commitFileDiff.original}
                          modified={commitFileDiff.modified}
                          language={detectMonacoLanguage(commitFileDiff.path)}
                          theme={isDark ? 'vs-dark' : 'light'}
                          sideBySide
                          fontSize={12}
                        />
                      )}
                    </div>
                  </>
                ) : (
                  <div className="h-full flex items-center justify-center text-xs" style={{ color: 'var(--muted)' }}>
                    Chọn một file để xem nội dung thay đổi của commit
                  </div>
                )}
              </div>
            </div>
          </div>
        )
      )}

      {/* Commit Context Action Portal Menu */}
      {menuCommit &&
        menuPos &&
        typeof document !== 'undefined' &&
        createPortal(
          <div
            ref={menuRef}
            role="menu"
            data-git-commit-menu="true"
            className="fixed z-[130] w-64 rounded-xl border shadow-2xl p-1.5 space-y-0.5 text-xs"
            style={{
              top: `${menuPos.top}px`,
              left: `${menuPos.left}px`,
              backgroundColor: 'var(--surface-elevated)',
              borderColor: 'var(--border)',
              color: 'var(--text)'
            }}
          >
            <div className="px-2.5 py-1 text-[10.5px] font-mono border-b mb-1" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
              Commit {menuCommit.shortHash}
            </div>
            {selectedCommit && selectedCommit.hash !== menuCommit.hash && (
              <button
                type="button"
                onClick={() => {
                  const target = menuCommit
                  setMenuCommit(null)
                  onCompareWithSelected(target)
                }}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
              >
                <GitCompare className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
                <span>So sánh với {selectedCommit.shortHash}</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                const target = menuCommit.hash
                setMenuCommit(null)
                onCreateBranchAt(target)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <GitBranch className="w-3.5 h-3.5" style={{ color: 'var(--ok)' }} />
              <span>Tạo nhánh từ commit này…</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const target = menuCommit.hash
                setMenuCommit(null)
                onCreateTagAt(target)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <Tag className="w-3.5 h-3.5" style={{ color: 'var(--warn)' }} />
              <span>Tạo Tag tại commit này…</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const target = menuCommit.hash
                setMenuCommit(null)
                onCherryPick(target)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <GitCommit className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
              <span>Cherry-pick commit</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const target = menuCommit.hash
                setMenuCommit(null)
                onRevertCommit(target)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <Undo2 className="w-3.5 h-3.5" style={{ color: 'var(--info)' }} />
              <span>Revert commit (tạo commit đảo)</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const target = menuCommit.hash
                setMenuCommit(null)
                onCheckoutCommit(target)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <GitBranch className="w-3.5 h-3.5" style={{ color: 'var(--muted)' }} />
              <span>Checkout commit (Detached HEAD)</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const c = menuCommit
                setMenuCommit(null)
                onResetCommit(c)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
              style={{ color: 'var(--err)' }}
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span>Reset nhánh về commit này…</span>
            </button>
            <div className="border-t my-1" style={{ borderColor: 'var(--border)' }} />
            <button
              type="button"
              onClick={() => {
                const h = menuCommit.hash
                setMenuCommit(null)
                onCopySha(h)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <Copy className="w-3.5 h-3.5" />
              <span>Sao chép SHA đầy đủ</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const h = menuCommit.hash
                setMenuCommit(null)
                onCopyPatch(h)
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
            >
              <FileDiff className="w-3.5 h-3.5" />
              <span>Sao chép Patch (`format-patch`)</span>
            </button>
          </div>,
          document.body
        )}
    </div>
  )
}
