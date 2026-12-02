import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  Archive,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  FileDiff,
  Folder,
  FolderGit2,
  FolderOpen,
  GitBranch,
  GitMerge,
  Globe,
  History,
  Pencil,
  Play,
  Plus,
  RotateCcw,
  Search,
  Tag,
  TerminalSquare,
  Trash2,
  Upload,
  X
} from 'lucide-react'
import type { BranchInfo, RemoteInfo, StashEntry, WorktreeInfo } from '@shared/types/git'
import type { GitMainTab } from '../../stores/useGitStore'

export type { GitMainTab }

interface GitSidebarProps {
  activeTab: GitMainTab
  onChangeTab: (tab: GitMainTab) => void
  changesCount: number
  conflictCount: number
  branches: BranchInfo[]
  remotes: RemoteInfo[]
  stashes: StashEntry[]
  worktrees: WorktreeInfo[]
  selectedStashRef: string | null
  onCheckoutBranch: (name: string, isRemote: boolean) => void
  onCreateBranch: () => void
  onRenameBranch: (oldName: string) => void
  onDeleteBranch: (name: string) => void
  onDeleteRemoteBranch: (remote: string, branch: string) => void
  onMergeBranch: (sourceRef: string) => void
  onRebaseBranch: (targetRef: string) => void
  onSelectStash: (ref: string) => void
  onApplyStash: (ref: string, pop: boolean) => void
  onDropStash: (ref: string) => void
  onCreateTag: () => void
  onPushTag: (tagName: string) => void
  onDeleteTag: (name: string) => void
  onDeleteRemoteTag: (tagName: string) => void
  onOpenRemotesModal: () => void
  onOpenWorktreeInTab: (wtPath: string) => void
  onRemoveWorktree: (worktreePath: string) => void
}

interface BranchTreeFolder {
  name: string
  fullPath: string
  children: Map<string, BranchTreeFolder>
  branches: BranchInfo[]
}

function buildBranchTree(list: BranchInfo[]): BranchTreeFolder {
  const root: BranchTreeFolder = { name: '', fullPath: '', children: new Map(), branches: [] }
  for (const b of list) {
    const parts = b.name.split('/').filter(Boolean)
    if (parts.length <= 1) {
      root.branches.push(b)
      continue
    }
    let node = root
    let curPath = ''
    for (let i = 0; i < parts.length - 1; i++) {
      const seg = parts[i]
      curPath = curPath ? `${curPath}/${seg}` : seg
      if (!node.children.has(seg)) {
        node.children.set(seg, { name: seg, fullPath: curPath, children: new Map(), branches: [] })
      }
      node = node.children.get(seg)!
    }
    node.branches.push(b)
  }
  return root
}

function SectionHeader({
  title,
  count,
  open,
  onToggle,
  onAdd,
  addTitle
}: {
  title: string
  count?: number
  open: boolean
  onToggle: () => void
  onAdd?: () => void
  addTitle?: string
}): React.JSX.Element {
  return (
    <div
      className="flex items-center justify-between px-1.5 py-1 text-[10.5px] font-semibold uppercase tracking-wider"
      style={{ color: 'var(--muted)' }}
    >
      <button type="button" onClick={onToggle} className="flex items-center gap-1 flex-1 text-left cursor-pointer hover:opacity-80">
        {open ? <ChevronDown className="w-3 h-3 shrink-0" /> : <ChevronRight className="w-3 h-3 shrink-0" />}
        <span>{title}</span>
        {typeof count === 'number' && <span className="opacity-70 font-normal">({count})</span>}
      </button>
      {onAdd && (
        <button type="button" onClick={onAdd} title={addTitle} className="p-0.5 rounded btn-ghost cursor-pointer">
          <Plus className="w-3 h-3" />
        </button>
      )}
    </div>
  )
}

type SidebarContextMenuState =
  | { kind: 'local-branch'; branch: BranchInfo; x: number; y: number }
  | { kind: 'remote-branch'; branch: BranchInfo; x: number; y: number }
  | { kind: 'tag'; name: string; x: number; y: number }
  | { kind: 'stash'; stash: StashEntry; x: number; y: number }
  | { kind: 'worktree'; wt: WorktreeInfo; x: number; y: number }

export function GitSidebar({
  activeTab,
  onChangeTab,
  changesCount,
  conflictCount,
  branches,
  remotes,
  stashes,
  worktrees,
  selectedStashRef,
  onCheckoutBranch,
  onCreateBranch,
  onRenameBranch,
  onDeleteBranch,
  onDeleteRemoteBranch,
  onMergeBranch,
  onRebaseBranch,
  onSelectStash,
  onApplyStash,
  onDropStash,
  onCreateTag,
  onPushTag,
  onDeleteTag,
  onDeleteRemoteTag,
  onOpenRemotesModal,
  onOpenWorktreeInTab,
  onRemoveWorktree
}: GitSidebarProps): React.JSX.Element {
  const [filterText, setFilterText] = useState('')
  const [openBranches, setOpenBranches] = useState(true)
  const [openRemotes, setOpenRemotes] = useState(false)
  const [openTags, setOpenTags] = useState(true)
  const [openStashes, setOpenStashes] = useState(true)
  const [openWorktrees, setOpenWorktrees] = useState(true)
  const [collapsedFolders, setCollapsedFolders] = useState<Record<string, boolean>>({})
  const [ctxMenu, setCtxMenu] = useState<SidebarContextMenuState | null>(null)
  const menuRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    if (!ctxMenu) return
    const onDown = (e: MouseEvent): void => {
      if (menuRef.current?.contains(e.target as Node)) return
      setCtxMenu(null)
    }
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') setCtxMenu(null)
    }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [ctxMenu])

  const q = filterText.trim().toLowerCase()
  const localBranches = useMemo(
    () => branches.filter((b) => b.kind === 'local' && (!q || b.name.toLowerCase().includes(q))),
    [branches, q]
  )
  const remoteBranches = useMemo(
    () => branches.filter((b) => b.kind === 'remote' && (!q || b.name.toLowerCase().includes(q))),
    [branches, q]
  )
  const tags = useMemo(
    () => branches.filter((b) => b.kind === 'tag' && (!q || b.name.toLowerCase().includes(q))),
    [branches, q]
  )

  const localTree = useMemo(() => buildBranchTree(localBranches), [localBranches])
  const remoteTree = useMemo(() => buildBranchTree(remoteBranches), [remoteBranches])

  const toggleFolder = (key: string): void => {
    setCollapsedFolders((prev) => ({ ...prev, [key]: !prev[key] }))
  }

  const renderBranchLeaf = (b: BranchInfo, depth: number, isRemote: boolean): React.JSX.Element => {
    const shortLabel = b.name.split('/').pop() || b.name
    return (
      <div
        key={b.name}
        onDoubleClick={() => {
          if (!b.current) onCheckoutBranch(b.name, isRemote)
        }}
        onContextMenu={(e) => {
          e.preventDefault()
          setCtxMenu({
            kind: isRemote ? 'remote-branch' : 'local-branch',
            branch: b,
            x: e.clientX,
            y: e.clientY
          })
        }}
        className="group relative flex items-center justify-between gap-1 py-1 pr-2 rounded-md cursor-pointer btn-ghost"
        style={{
          paddingLeft: `${8 + depth * 12}px`,
          backgroundColor: b.current ? 'var(--sel)' : 'transparent',
          color: b.current ? 'var(--accent)' : isRemote ? 'var(--muted)' : 'var(--text)'
        }}
        title={`${b.name}${b.track ? ` (${b.track})` : ''} — Double-click Checkout · Chuột phải xem thao tác`}
      >
        <span className="flex items-center gap-1.5 truncate flex-1">
          {isRemote ? <Globe className="w-3 h-3 shrink-0" /> : <GitBranch className="w-3 h-3 shrink-0" />}
          <span className={`truncate ${b.current ? 'font-semibold' : ''}`}>{shortLabel}</span>
        </span>
        {b.track && (
          <span className="text-[9.5px] font-mono opacity-75 group-hover:opacity-0 shrink-0">
            {b.track.replace(/[\[\]]/g, '')}
          </span>
        )}
        {!b.current && (
          <div
            className="opacity-0 group-hover:opacity-100 pointer-events-none group-hover:pointer-events-auto transition-opacity absolute right-1 flex items-center gap-0.5 px-1 py-0.5 rounded border shadow"
            style={{ backgroundColor: 'var(--surface-elevated)', borderColor: 'var(--border)' }}
          >
            <button
              type="button"
              onClick={() => onCheckoutBranch(b.name, isRemote)}
              className="p-0.5 rounded btn-ghost cursor-pointer"
              title="Checkout"
            >
              <Play className="w-2.5 h-2.5" />
            </button>
            <button
              type="button"
              onClick={() => onMergeBranch(b.name)}
              className="p-0.5 rounded btn-ghost cursor-pointer"
              title={`Merge ${b.name} vào nhánh hiện tại`}
            >
              <GitMerge className="w-2.5 h-2.5" />
            </button>
            {!isRemote && (
              <button
                type="button"
                onClick={() => onRebaseBranch(b.name)}
                className="p-0.5 rounded btn-ghost cursor-pointer"
                title={`Rebase lên ${b.name}`}
              >
                <RotateCcw className="w-2.5 h-2.5" />
              </button>
            )}
          </div>
        )}
      </div>
    )
  }

  const renderTreeFolder = (folder: BranchTreeFolder, depth: number, scope: string, isRemote: boolean): React.ReactNode => {
    const folderEntries = Array.from(folder.children.values()).sort((a, b) => a.name.localeCompare(b.name))
    return (
      <>
        {folderEntries.map((child) => {
          const key = `${scope}:${child.fullPath}`
          const isCollapsed = q ? false : Boolean(collapsedFolders[key])
          return (
            <div key={key}>
              <button
                type="button"
                onClick={() => toggleFolder(key)}
                className="w-full flex items-center gap-1.5 py-1 pr-2 rounded-md text-left btn-ghost cursor-pointer"
                style={{ paddingLeft: `${8 + depth * 12}px`, color: 'var(--muted)' }}
              >
                {isCollapsed ? (
                  <ChevronRight className="w-3 h-3 shrink-0" />
                ) : (
                  <ChevronDown className="w-3 h-3 shrink-0" />
                )}
                {isCollapsed ? (
                  <Folder className="w-3 h-3 shrink-0" />
                ) : (
                  <FolderOpen className="w-3 h-3 shrink-0" />
                )}
                <span className="truncate font-medium">{child.name}</span>
              </button>
              {!isCollapsed && renderTreeFolder(child, depth + 1, scope, isRemote)}
            </div>
          )
        })}
        {folder.branches.map((b) => renderBranchLeaf(b, depth, isRemote))}
      </>
    )
  }

  return (
    <aside
      aria-label="SourceTree Sidebar"
      className="w-64 shrink-0 border-r flex flex-col min-h-0 overflow-hidden text-xs select-none"
      style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)' }}
    >
      {/* Quick Ref Filter */}
      <div className="p-2 border-b" style={{ borderColor: 'var(--border)' }}>
        <div
          className="flex items-center gap-1.5 px-2 py-1 rounded-lg border"
          style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
        >
          <Search className="w-3 h-3 shrink-0" style={{ color: 'var(--muted)' }} />
          <input
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
            placeholder="Lọc branch / tag..."
            className="w-full bg-transparent outline-none text-[11px]"
            style={{ color: 'var(--text)' }}
          />
          {filterText && (
            <button type="button" onClick={() => setFilterText('')} className="opacity-60 hover:opacity-100 cursor-pointer">
              <X className="w-3 h-3" />
            </button>
          )}
        </div>
      </div>

      <div className="flex-1 overflow-y-auto p-2 space-y-3">
        {/* WORKSPACE VIEWS */}
        <div className="space-y-1">
          <div className="px-2 py-0.5 text-[10.5px] font-semibold uppercase tracking-wider" style={{ color: 'var(--muted)' }}>
            Workspace
          </div>
          <button
            type="button"
            data-git-tab="status"
            onClick={() => onChangeTab('status')}
            className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg font-medium cursor-pointer transition-colors"
            style={{
              backgroundColor: activeTab === 'status' ? 'var(--sel)' : 'transparent',
              color: activeTab === 'status' ? 'var(--accent)' : 'var(--text)'
            }}
          >
            <span className="flex items-center gap-2">
              <FileDiff className="w-3.5 h-3.5" />
              <span>File Status</span>
            </span>
            {conflictCount > 0 ? (
              <span
                className="px-1.5 py-0.2 rounded-full text-[10px] font-mono font-semibold text-white"
                style={{ backgroundColor: 'var(--err)' }}
              >
                !{conflictCount}
              </span>
            ) : (
              changesCount > 0 && (
                <span
                  className="px-1.5 py-0.2 rounded-full text-[10px] font-mono font-semibold"
                  style={{ backgroundColor: 'var(--accent-soft)', color: 'var(--accent)' }}
                >
                  {changesCount}
                </span>
              )
            )}
          </button>

          <button
            type="button"
            data-git-tab="history"
            onClick={() => onChangeTab('history')}
            className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg font-medium cursor-pointer transition-colors"
            style={{
              backgroundColor: activeTab === 'history' ? 'var(--sel)' : 'transparent',
              color: activeTab === 'history' ? 'var(--accent)' : 'var(--text)'
            }}
          >
            <span className="flex items-center gap-2">
              <History className="w-3.5 h-3.5" />
              <span>History (Graph)</span>
            </span>
          </button>

          <button
            type="button"
            data-git-tab="reflog"
            onClick={() => onChangeTab('reflog')}
            className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg font-medium cursor-pointer transition-colors"
            style={{
              backgroundColor: activeTab === 'reflog' ? 'var(--sel)' : 'transparent',
              color: activeTab === 'reflog' ? 'var(--accent)' : 'var(--text)'
            }}
          >
            <span className="flex items-center gap-2">
              <TerminalSquare className="w-3.5 h-3.5" />
              <span>Reflog (Khôi phục)</span>
            </span>
          </button>
        </div>

        {/* LOCAL BRANCHES */}
        <div className="space-y-0.5">
          <SectionHeader
            title="Branches"
            count={localBranches.length}
            open={openBranches}
            onToggle={() => setOpenBranches((o) => !o)}
            onAdd={onCreateBranch}
            addTitle="Tạo nhánh mới"
          />
          {openBranches && renderTreeFolder(localTree, 0, 'local', false)}
        </div>

        {/* REMOTES */}
        <div className="space-y-0.5">
          <SectionHeader
            title="Remotes"
            count={remoteBranches.length}
            open={openRemotes}
            onToggle={() => setOpenRemotes((o) => !o)}
            onAdd={onOpenRemotesModal}
            addTitle="Quản lý Remotes"
          />
          {openRemotes && (
            <div className="space-y-0.5">
              {remotes.length > 0 && (
                <div className="px-2 py-0.5 text-[10px] flex flex-wrap gap-1" style={{ color: 'var(--muted)' }}>
                  {remotes.map((r) => (
                    <span
                      key={r.name}
                      className="px-1.5 py-0.2 rounded border font-mono"
                      style={{ borderColor: 'var(--border)', backgroundColor: 'var(--bg)' }}
                      title={r.fetchUrl}
                    >
                      {r.name}
                    </span>
                  ))}
                </div>
              )}
              {renderTreeFolder(remoteTree, 0, 'remote', true)}
            </div>
          )}
        </div>

        {/* TAGS */}
        <div className="space-y-0.5">
          <SectionHeader
            title="Tags"
            count={tags.length}
            open={openTags}
            onToggle={() => setOpenTags((o) => !o)}
            onAdd={onCreateTag}
            addTitle="Tạo Tag mới"
          />
          {openTags &&
            (tags.length === 0 ? (
              <div className="px-2 py-1 text-[10.5px]" style={{ color: 'var(--muted)' }}>
                Chưa có tag nào
              </div>
            ) : (
              tags.map((t) => (
                <div
                  key={t.name}
                  onContextMenu={(e) => {
                    e.preventDefault()
                    setCtxMenu({ kind: 'tag', name: t.name, x: e.clientX, y: e.clientY })
                  }}
                  className="group flex items-center justify-between gap-1 px-2 py-1 rounded-md btn-ghost cursor-pointer"
                >
                  <span className="flex items-center gap-1.5 truncate">
                    <Tag className="w-3 h-3 shrink-0" style={{ color: 'var(--warn)' }} />
                    <span className="truncate font-mono text-[11px]">{t.name}</span>
                  </span>
                  <button
                    type="button"
                    onClick={() => onDeleteTag(t.name)}
                    className="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-red-500/20 hover:text-red-400 cursor-pointer"
                    title="Xóa Tag"
                  >
                    <Trash2 className="w-2.5 h-2.5" />
                  </button>
                </div>
              ))
            ))}
        </div>

        {/* STASHES */}
        <div className="space-y-0.5">
          <SectionHeader
            title="Stashes"
            count={stashes.length}
            open={openStashes}
            onToggle={() => setOpenStashes((o) => !o)}
          />
          {openStashes &&
            (stashes.length === 0 ? (
              <div className="px-2 py-1 text-[10.5px]" style={{ color: 'var(--muted)' }}>
                Không có stash nào
              </div>
            ) : (
              stashes.map((st) => {
                const sel = selectedStashRef === st.ref
                return (
                  <div
                    key={st.ref}
                    onClick={() => onSelectStash(st.ref)}
                    onContextMenu={(e) => {
                      e.preventDefault()
                      setCtxMenu({ kind: 'stash', stash: st, x: e.clientX, y: e.clientY })
                    }}
                    className="group relative flex flex-col gap-0.5 px-2 py-1.5 rounded-md cursor-pointer btn-ghost"
                    style={{ backgroundColor: sel ? 'var(--sel)' : 'transparent' }}
                    title={`${st.ref}: ${st.message}`}
                  >
                    <div className="flex items-center gap-1.5 min-w-0">
                      <Archive className="w-3 h-3 shrink-0" style={{ color: 'var(--info)' }} />
                      <span className="truncate font-medium">{st.message}</span>
                    </div>
                    <div className="flex items-center justify-between text-[10px]" style={{ color: 'var(--muted)' }}>
                      <span className="font-mono">{st.ref}</span>
                      <span>{st.date}</span>
                    </div>
                  </div>
                )
              })
            ))}
        </div>

        {/* WORKTREES */}
        <div className="space-y-0.5">
          <SectionHeader
            title="Worktrees"
            count={worktrees.length}
            open={openWorktrees}
            onToggle={() => setOpenWorktrees((o) => !o)}
          />
          {openWorktrees &&
            worktrees.map((w) => (
              <div
                key={w.path}
                onDoubleClick={() => onOpenWorktreeInTab(w.path)}
                onContextMenu={(e) => {
                  e.preventDefault()
                  setCtxMenu({ kind: 'worktree', wt: w, x: e.clientX, y: e.clientY })
                }}
                className="group p-1.5 rounded-md border flex items-center justify-between gap-1 text-[11px] cursor-pointer hover:opacity-90"
                style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
                title="Double-click để mở Worktree này ở Tab Git mới"
              >
                <div className="min-w-0">
                  <div className="font-medium truncate flex items-center gap-1">
                    <FolderGit2 className="w-3 h-3 shrink-0" style={{ color: 'var(--accent)' }} />
                    <span className="truncate">{w.branch}</span>
                  </div>
                  <div className="text-[9.5px] truncate" style={{ color: 'var(--muted)' }}>
                    {w.path}
                  </div>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation()
                      onOpenWorktreeInTab(w.path)
                    }}
                    className="opacity-0 group-hover:opacity-100 p-0.5 rounded btn-ghost cursor-pointer"
                    title="Mở ở Tab Git mới"
                  >
                    <ExternalLink className="w-3 h-3" />
                  </button>
                  {!w.isMain && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        onRemoveWorktree(w.path)
                      }}
                      className="text-red-400 hover:opacity-75 cursor-pointer"
                      title="Xóa Worktree"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  )}
                </div>
              </div>
            ))}
        </div>
      </div>

      {/* Sidebar Context Menu */}
      {ctxMenu &&
        typeof document !== 'undefined' &&
        createPortal(
          <div
            ref={menuRef}
            className="fixed z-[140] w-56 rounded-xl border shadow-2xl p-1.5 space-y-0.5 text-xs"
            style={{
              left: `${Math.max(8, Math.min(window.innerWidth - 232, ctxMenu.x))}px`,
              top: `${Math.max(8, Math.min(window.innerHeight - 260, ctxMenu.y))}px`,
              backgroundColor: 'var(--surface-elevated)',
              borderColor: 'var(--border)',
              color: 'var(--text)'
            }}
          >
            {ctxMenu.kind === 'local-branch' && (
              <>
                <div className="px-2.5 py-1 text-[10.5px] font-mono border-b mb-1 truncate" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
                  {ctxMenu.branch.name}
                </div>
                {!ctxMenu.branch.current && (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        onCheckoutBranch(ctxMenu.branch.name, false)
                        setCtxMenu(null)
                      }}
                      className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    >
                      <Play className="w-3.5 h-3.5" style={{ color: 'var(--ok)' }} />
                      <span>Checkout nhánh này</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        onMergeBranch(ctxMenu.branch.name)
                        setCtxMenu(null)
                      }}
                      className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    >
                      <GitMerge className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
                      <span>Merge vào nhánh hiện tại</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        onRebaseBranch(ctxMenu.branch.name)
                        setCtxMenu(null)
                      }}
                      className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    >
                      <RotateCcw className="w-3.5 h-3.5" style={{ color: 'var(--info)' }} />
                      <span>Rebase nhánh hiện tại lên đây</span>
                    </button>
                  </>
                )}
                <button
                  type="button"
                  onClick={() => {
                    onRenameBranch(ctxMenu.branch.name)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                >
                  <Pencil className="w-3.5 h-3.5" />
                  <span>Đổi tên nhánh…</span>
                </button>
                {!ctxMenu.branch.current && (
                  <button
                    type="button"
                    onClick={() => {
                      onDeleteBranch(ctxMenu.branch.name)
                      setCtxMenu(null)
                    }}
                    className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    style={{ color: 'var(--err)' }}
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    <span>Xóa nhánh</span>
                  </button>
                )}
              </>
            )}

            {ctxMenu.kind === 'remote-branch' && (
              <>
                <div className="px-2.5 py-1 text-[10.5px] font-mono border-b mb-1 truncate" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
                  {ctxMenu.branch.name}
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onCheckoutBranch(ctxMenu.branch.name, true)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                >
                  <Play className="w-3.5 h-3.5" style={{ color: 'var(--ok)' }} />
                  <span>Checkout nhánh local từ remote</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onMergeBranch(ctxMenu.branch.name)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                >
                  <GitMerge className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
                  <span>Merge vào nhánh hiện tại</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const slash = ctxMenu.branch.name.indexOf('/')
                    const remote = slash > 0 ? ctxMenu.branch.name.slice(0, slash) : 'origin'
                    const br = slash > 0 ? ctxMenu.branch.name.slice(slash + 1) : ctxMenu.branch.name
                    onDeleteRemoteBranch(remote, br)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                  style={{ color: 'var(--err)' }}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Xóa nhánh trên Remote</span>
                </button>
              </>
            )}

            {ctxMenu.kind === 'tag' && (
              <>
                <div className="px-2.5 py-1 text-[10.5px] font-mono border-b mb-1 truncate" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
                  Tag: {ctxMenu.name}
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onPushTag(ctxMenu.name)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                >
                  <Upload className="w-3.5 h-3.5" style={{ color: 'var(--ok)' }} />
                  <span>Push Tag lên origin</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onDeleteTag(ctxMenu.name)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                  style={{ color: 'var(--err)' }}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Xóa Tag (Local)</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onDeleteRemoteTag(ctxMenu.name)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                  style={{ color: 'var(--err)' }}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Xóa Tag trên origin</span>
                </button>
              </>
            )}

            {ctxMenu.kind === 'stash' && (
              <>
                <div className="px-2.5 py-1 text-[10.5px] font-mono border-b mb-1 truncate" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
                  {ctxMenu.stash.ref}
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onSelectStash(ctxMenu.stash.ref)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                >
                  <FileDiff className="w-3.5 h-3.5" />
                  <span>Xem Patch Stash</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onApplyStash(ctxMenu.stash.ref, false)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                >
                  <Play className="w-3.5 h-3.5" />
                  <span>Apply (giữ lại Stash)</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onApplyStash(ctxMenu.stash.ref, true)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                  style={{ color: 'var(--ok)' }}
                >
                  <Play className="w-3.5 h-3.5" />
                  <span>Pop (Apply và xóa Stash)</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onDropStash(ctxMenu.stash.ref)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                  style={{ color: 'var(--err)' }}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Xóa Stash (Drop)</span>
                </button>
              </>
            )}

            {ctxMenu.kind === 'worktree' && (
              <>
                <div className="px-2.5 py-1 text-[10.5px] font-mono border-b mb-1 truncate" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
                  {ctxMenu.wt.branch}
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onOpenWorktreeInTab(ctxMenu.wt.path)
                    setCtxMenu(null)
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                >
                  <ExternalLink className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
                  <span>Mở ở Tab Git mới</span>
                </button>
                {!ctxMenu.wt.isMain && (
                  <button
                    type="button"
                    onClick={() => {
                      onRemoveWorktree(ctxMenu.wt.path)
                      setCtxMenu(null)
                    }}
                    className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left btn-ghost cursor-pointer"
                    style={{ color: 'var(--err)' }}
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    <span>Xóa Worktree</span>
                  </button>
                )}
              </>
            )}
          </div>,
          document.body
        )}
    </aside>
  )
}
