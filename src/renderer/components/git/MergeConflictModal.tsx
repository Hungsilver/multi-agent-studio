import { useEffect, useMemo, useState } from 'react'
import {
  AlertTriangle,
  Bot,
  Check,
  CheckCircle2,
  FileWarning,
  GitMerge,
  Minimize2,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Undo2,
  X
} from 'lucide-react'
import { THEMES } from '@shared/constants/themes'
import type { ProviderId } from '@shared/types/ai'
import type { AiConflictResolveResult, MergeWorktreeResult } from '@shared/types/git'
import type { ThemeName } from '@shared/types/workspace'
import { DEFAULT_GIT_LAYOUT, useGitStore } from '../../stores/useGitStore'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { CustomSelect } from '../common/CustomSelect'
import { MonacoCodeView } from '../common/MonacoCodeView'
import { MonacoDiffView } from '../common/MonacoDiffView'
import { ResizeHandle } from '../common/ResizeHandle'

interface MergeConflictModalProps {
  result: MergeWorktreeResult
  worktreePath: string | null
  themeName: ThemeName
  onClose: () => void
  onMinimizeToBanner: () => void
  onUpdateResult: (next: MergeWorktreeResult) => void
  onRetryAutoCommitMain: () => Promise<void>
  onAskAiMerge: (prompt: string) => Promise<void>
  onMergedDone: (opts: { removeWorktree: boolean }) => Promise<void>
}

const CONFLICT_MARKER_RE = /^(<{7}|={7}|>{7})(\s|$)/m
const CONFLICT_BLOCK_RE = /^<{7}(?:\s|$)/gm

function countLocalMarkers(content: string): number {
  const m = content.match(CONFLICT_BLOCK_RE)
  return m ? m.length : CONFLICT_MARKER_RE.test(content) ? 1 : 0
}

function guessLang(filePath: string): string {
  const ext = filePath.split('.').pop()?.toLowerCase() ?? ''
  const map: Record<string, string> = {
    ts: 'typescript',
    tsx: 'typescript',
    js: 'javascript',
    jsx: 'javascript',
    json: 'json',
    css: 'css',
    html: 'html',
    md: 'markdown',
    cs: 'csharp',
    py: 'python',
    sql: 'sql'
  }
  return map[ext] ?? 'plaintext'
}

export function MergeConflictModal({
  result,
  worktreePath,
  themeName,
  onClose,
  onMinimizeToBanner,
  onUpdateResult,
  onRetryAutoCommitMain,
  onAskAiMerge,
  onMergedDone
}: MergeConflictModalProps): React.JSX.Element {
  const showToast = useSettingsStore((s) => s.showToast)
  const conflictListWidth = useGitStore((s) => s.layout.conflictListWidth)
  const updateLayout = useGitStore((s) => s.updateLayout)

  const isDark = THEMES[themeName]?.isDark ?? true
  const monacoTheme = isDark ? 'vs-dark' : 'light'

  const [selectedFile, setSelectedFile] = useState<string>(result.conflicts[0]?.filePath ?? '')
  const [editorTab, setEditorTab] = useState<'edit' | 'diff' | 'ai-preview' | 'three-way'>('edit')
  const [drafts, setDrafts] = useState<Record<string, string>>({})
  const [busy, setBusy] = useState(false)
  const [aiBusyFile, setAiBusyFile] = useState<string | null>(null)
  const [aiBatchBusy, setAiBatchBusy] = useState(false)
  const [aiProvider, setAiProvider] = useState<ProviderId | 'auto'>('auto')
  const [proposalsByFile, setProposalsByFile] = useState<Record<string, AiConflictResolveResult>>({})
  const [resolvedInSession, setResolvedInSession] = useState<string[]>([])
  const [removeAfter, setRemoveAfter] = useState(true)

  useEffect(() => {
    setDrafts((prev) => {
      const next: Record<string, string> = {}
      for (const c of result.conflicts) {
        next[c.filePath] = prev[c.filePath] ?? c.mergedContent
      }
      return next
    })
  }, [result.conflicts])

  useEffect(() => {
    if (result.conflicts.length > 0 && !result.conflicts.some((c) => c.filePath === selectedFile)) {
      setSelectedFile(result.conflicts[0].filePath)
    }
  }, [result.conflicts, selectedFile])

  const activeConflict = useMemo(
    () => result.conflicts.find((c) => c.filePath === selectedFile) ?? result.conflicts[0] ?? null,
    [result.conflicts, selectedFile]
  )

  const activeDraft = activeConflict ? drafts[activeConflict.filePath] ?? activeConflict.mergedContent : ''
  const activeDraftMarkers = useMemo(() => countLocalMarkers(activeDraft), [activeDraft])
  const activeProposal = activeConflict ? proposalsByFile[activeConflict.filePath] ?? null : null

  const markResolvedFile = (filePath: string): void => {
    setResolvedInSession((prev) => (prev.includes(filePath) ? prev : [...prev, filePath]))
    setProposalsByFile((prev) => {
      const next = { ...prev }
      delete next[filePath]
      return next
    })
  }

  const handleResolveOne = async (
    strategy: 'ours' | 'theirs' | 'custom',
    overrideContent?: string,
    overrideFilePath?: string
  ): Promise<void> => {
    const targetPath = overrideFilePath ?? activeConflict?.filePath
    if (!targetPath) return
    setBusy(true)
    try {
      const content =
        strategy === 'custom'
          ? overrideContent ?? drafts[targetPath] ?? activeConflict?.mergedContent
          : undefined
      const { remaining } = await window.workspaceApi.resolveMergeConflictFile(
        result.repoRoot,
        targetPath,
        strategy,
        content
      )
      markResolvedFile(targetPath)
      onUpdateResult({ ...result, conflicts: remaining })
      if (remaining.length > 0) {
        setSelectedFile(remaining[0].filePath)
        setEditorTab('edit')
      }
      showToast(`Đã xử lý xung đột & stage file ${targetPath}`, 'ok')
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Lỗi xử lý file xung đột', 'err')
    } finally {
      setBusy(false)
    }
  }

  const handleReopenFile = async (filePath: string): Promise<void> => {
    setBusy(true)
    try {
      const { remaining } = await window.workspaceApi.reopenConflictFile(result.repoRoot, filePath)
      setResolvedInSession((prev) => prev.filter((p) => p !== filePath))
      onUpdateResult({ ...result, conflicts: remaining })
      setSelectedFile(filePath)
      setEditorTab('edit')
      showToast(`Đã khôi phục xung đột gốc cho ${filePath}`, 'info')
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không khôi phục được file', 'err')
    } finally {
      setBusy(false)
    }
  }

  const handleAiProposeOne = async (targetPath: string): Promise<void> => {
    setAiBusyFile(targetPath)
    try {
      const proposal = await window.workspaceApi.aiResolveConflictFile(result.repoRoot, targetPath, {
        provider: aiProvider === 'auto' ? undefined : aiProvider
      })
      setProposalsByFile((prev) => ({ ...prev, [targetPath]: proposal }))
      setSelectedFile(targetPath)
      setEditorTab('ai-preview')
      showToast(
        proposal.hasRemainingMarkers
          ? `AI đã tạo đề xuất cho ${targetPath} nhưng vẫn còn marker — hãy kiểm tra kỹ!`
          : `AI (${proposal.provider.toUpperCase()}) đã tạo đề xuất an toàn cho ${targetPath} — hãy xem Diff trước khi Áp dụng.`,
        proposal.hasRemainingMarkers ? 'info' : 'ok'
      )
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'AI đề xuất sửa conflict thất bại', 'err')
    } finally {
      setAiBusyFile(null)
    }
  }

  const handleAiProposeAll = async (): Promise<void> => {
    if (result.conflicts.length === 0) return
    setAiBatchBusy(true)
    let ok = 0
    for (const c of result.conflicts) {
      if (proposalsByFile[c.filePath]) {
        ok++
        continue
      }
      setAiBusyFile(c.filePath)
      try {
        const proposal = await window.workspaceApi.aiResolveConflictFile(result.repoRoot, c.filePath, {
          provider: aiProvider === 'auto' ? undefined : aiProvider
        })
        setProposalsByFile((prev) => ({ ...prev, [c.filePath]: proposal }))
        ok++
      } catch {
        // tiếp tục các file còn lại
      }
    }
    setAiBusyFile(null)
    setAiBatchBusy(false)
    setEditorTab('ai-preview')
    showToast(`AI đã chuẩn bị đề xuất cho ${ok}/${result.conflicts.length} file. Hãy duyệt Diff từng file trước khi Áp dụng!`, 'ok')
  }

  const handleRefreshStatus = async (): Promise<void> => {
    setBusy(true)
    try {
      const st = await window.workspaceApi.getMergeConflictStatus(result.repoRoot)
      onUpdateResult({ ...result, conflicts: st.conflicts })
      showToast(
        st.conflicts.length === 0 ? 'Tất cả xung đột đã được giải quyết — sẵn sàng Hoàn tất Merge!' : `Còn ${st.conflicts.length} file xung đột`,
        st.conflicts.length === 0 ? 'ok' : 'info'
      )
    } finally {
      setBusy(false)
    }
  }

  const handleFinalize = async (): Promise<void> => {
    setBusy(true)
    try {
      await window.workspaceApi.finalizeWorktreeMerge(
        result.repoRoot,
        'complete',
        `merge: hợp nhất nhánh ${result.sourceBranch} vào ${result.targetBranch}`
      )
      await onMergedDone({ removeWorktree: removeAfter })
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không hoàn tất được Merge', 'err')
    } finally {
      setBusy(false)
    }
  }

  const handleAbort = async (): Promise<void> => {
    setBusy(true)
    try {
      await window.workspaceApi.finalizeWorktreeMerge(result.repoRoot, 'abort')
      showToast('Đã hủy Merge và khôi phục nhánh sạch sẽ.', 'info')
      onClose()
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Lỗi hủy Merge', 'err')
    } finally {
      setBusy(false)
    }
  }

  const handleAiResolveInSession = async (): Promise<void> => {
    const fileList = result.conflicts.map((c) => `- ${c.filePath}`).join('\n')
    const prompt = [
      `Đang merge nhánh \`${result.sourceBranch}\` vào \`${result.targetBranch}\` tại \`${result.repoRoot}\` và bị xung đột ở các file sau:`,
      fileList,
      '',
      'Hãy đọc từng file đang chứa conflict markers (`<<<<<<<`, `=======`, `>>>>>>>`), hợp nhất logic của cả hai khung sao cho không mất thay đổi của bên nào, ghi lại file sạch sẽ, kiểm tra syntax/test rồi chạy `git add <file>`.'
    ].join('\n')
    onMinimizeToBanner()
    await onAskAiMerge(prompt)
  }

  if (result.status === 'merged') {
    return (
      <div className="fixed inset-0 z-[130] flex items-center justify-center bg-black/60 p-4">
        <div
          role="dialog"
          aria-label="Merge Worktree thành công"
          className="w-full max-w-md rounded-2xl border shadow-2xl p-5 space-y-4 text-xs"
          style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 font-semibold text-sm">
              <CheckCircle2 className="w-4 h-4" style={{ color: 'var(--ok)' }} />
              <span>Merge sạch sẽ — Không có xung đột</span>
            </div>
            <button type="button" onClick={onClose} className="p-1 rounded btn-ghost cursor-pointer">
              <X className="w-4 h-4" />
            </button>
          </div>

          <div
            className="p-3 rounded-xl border text-[11.5px] space-y-1"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
          >
            <div className="font-mono font-semibold" style={{ color: 'var(--ok)' }}>
              {result.sourceBranch} → {result.targetBranch}
            </div>
            <div style={{ color: 'var(--muted)' }}>{result.message}</div>
          </div>

          <label className="flex items-center gap-2 cursor-pointer" style={{ color: 'var(--muted)' }}>
            <input
              type="checkbox"
              checked={removeAfter}
              onChange={(e) => setRemoveAfter(e.target.checked)}
              disabled={!worktreePath}
            />
            <span>Dọn Worktree &amp; đóng khung phụ ngay</span>
          </label>

          <div className="flex justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={() => {
                setBusy(true)
                void onMergedDone({ removeWorktree: false }).finally(() => setBusy(false))
              }}
              className="px-3 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)' }}
            >
              Giữ lại khung &amp; đóng
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setBusy(true)
                void onMergedDone({ removeWorktree: removeAfter }).finally(() => setBusy(false))
              }}
              className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-50"
              style={{ backgroundColor: 'var(--ok)' }}
            >
              <GitMerge className="w-3.5 h-3.5" />
              <span>{busy ? 'Đang hoàn tất…' : 'Hoàn tất'}</span>
            </button>
          </div>
        </div>
      </div>
    )
  }

  if (result.status === 'main-dirty') {
    return (
      <div className="fixed inset-0 z-[130] flex items-center justify-center bg-black/60 p-4">
        <div
          className="w-full max-w-lg rounded-2xl border shadow-2xl p-5 space-y-4 text-xs"
          style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 font-semibold text-sm">
              <FileWarning className="w-4 h-4" style={{ color: 'var(--warn)' }} />
              <span>Nhánh chính đang có thay đổi chưa commit</span>
            </div>
            <button type="button" onClick={onClose} className="p-1 rounded btn-ghost cursor-pointer">
              <X className="w-4 h-4" />
            </button>
          </div>

          <p style={{ color: 'var(--muted)' }}>
            Trước khi merge <code className="font-mono px-1 rounded bg-subtle">{result.sourceBranch}</code> vào{' '}
            <code className="font-mono px-1 rounded bg-subtle">{result.targetBranch}</code>, nhánh chính cần lưu lại các thay đổi hiện tại để không bị mất code và có thể rollback an toàn:
          </p>

          <div
            className="max-h-36 overflow-y-auto rounded-lg border p-2.5 font-mono text-[11px] space-y-1"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
          >
            {(result.dirtyFiles ?? []).map((f) => (
              <div key={f} className="truncate">{f}</div>
            ))}
          </div>

          <div className="flex justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)' }}
            >
              Để sau
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setBusy(true)
                void onRetryAutoCommitMain().finally(() => setBusy(false))
              }}
              className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-50"
              style={{ backgroundColor: 'var(--accent)' }}
            >
              <GitMerge className="w-3.5 h-3.5" />
              <span>{busy ? 'Đang xử lý…' : 'Tự commit tạm & Tiếp tục Merge'}</span>
            </button>
          </div>
        </div>
      </div>
    )
  }

  const allResolved = result.conflicts.length === 0

  return (
    <div className="fixed inset-0 z-[130] flex items-center justify-center bg-black/70 p-4">
      <div
        role="dialog"
        aria-label="Xử lý xung đột Merge Code"
        className="w-full max-w-6xl h-[86vh] rounded-2xl border shadow-2xl flex flex-col overflow-hidden text-xs"
        style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
      >
        {/* Header */}
        <div
          className="px-4 py-2.5 border-b flex flex-wrap items-center justify-between gap-2 shrink-0"
          style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
        >
          <div className="flex items-center gap-2.5 min-w-0">
            {allResolved ? (
              <CheckCircle2 className="w-4 h-4 shrink-0" style={{ color: 'var(--ok)' }} />
            ) : (
              <AlertTriangle className="w-4 h-4 shrink-0" style={{ color: 'var(--warn)' }} />
            )}
            <div className="min-w-0">
              <div className="text-sm font-semibold truncate">
                {allResolved
                  ? 'Đã giải quyết hết xung đột — Sẵn sàng hoàn tất Merge'
                  : `Giải quyết xung đột An toàn (${result.conflicts.length} file)`}
              </div>
              <div className="text-[11px] font-mono truncate" style={{ color: 'var(--muted)' }}>
                {result.sourceBranch} → {result.targetBranch}
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5 shrink-0">
            {!allResolved && (
              <>
                <CustomSelect<ProviderId | 'auto'>
                  value={aiProvider}
                  onChange={setAiProvider}
                  className="w-28 py-1"
                  menuMinWidth={160}
                  options={[
                    { value: 'auto', label: 'AI: Tự động' },
                    { value: 'claude', label: 'Claude' },
                    { value: 'codex', label: 'Codex' },
                    { value: 'agy', label: 'Antigravity' }
                  ]}
                />

                {activeConflict && (
                  <button
                    type="button"
                    data-ai-resolve-file-btn="true"
                    disabled={busy || Boolean(aiBusyFile) || aiBatchBusy}
                    onClick={() => void handleAiProposeOne(activeConflict.filePath)}
                    className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg font-medium text-white cursor-pointer disabled:opacity-50"
                    style={{ backgroundColor: 'var(--accent)' }}
                    title="AI đọc Base/Ours/Theirs và đề xuất bản merge an toàn để bạn xem Diff trước (không tự ghi file)"
                  >
                    <Bot className="w-3.5 h-3.5" />
                    <span>{aiBusyFile === activeConflict.filePath ? 'AI đang phân tích…' : 'AI đề xuất sửa (An toàn)'}</span>
                  </button>
                )}

                {result.conflicts.length > 1 && (
                  <button
                    type="button"
                    data-ai-resolve-all-btn="true"
                    disabled={busy || Boolean(aiBusyFile) || aiBatchBusy}
                    onClick={() => void handleAiProposeAll()}
                    className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border font-medium btn-ghost cursor-pointer disabled:opacity-50"
                    style={{
                      borderColor: 'color-mix(in srgb, var(--accent) 45%, transparent)',
                      color: 'var(--accent)'
                    }}
                    title="Tạo đề xuất AI cho tất cả file xung đột để duyệt từng file"
                  >
                    <Sparkles className="w-3.5 h-3.5" />
                    <span>{aiBatchBusy ? 'Đang tạo tất cả…' : 'AI đề xuất tất cả'}</span>
                  </button>
                )}

                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleAiResolveInSession()}
                  className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer"
                  style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                  title="Đưa danh sách xung đột vào Agent Chat để xử lý kèm test toàn workspace"
                >
                  <span>Gửi sang Chat</span>
                </button>
              </>
            )}

            <button
              type="button"
              disabled={busy}
              onClick={() => void handleRefreshStatus()}
              className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)' }}
              title="Kiểm tra lại danh sách file xung đột trên Git"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${busy ? 'animate-spin' : ''}`} />
              <span>Kiểm tra lại</span>
            </button>
            <button
              type="button"
              onClick={onMinimizeToBanner}
              className="flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
              title="Thu gọn về thanh trạng thái (giữ nguyên phiên Merge)"
            >
              <Minimize2 className="w-3.5 h-3.5" />
              <span>Thu gọn</span>
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 flex min-h-0 overflow-hidden">
          {/* Left File List (Resizable) */}
          <div
            data-git-conflict-list="true"
            className="shrink-0 flex flex-col min-h-0"
            style={{ width: `${conflictListWidth}px`, backgroundColor: 'var(--bg)' }}
          >
            <div className="px-3 py-2 border-b font-semibold text-[11px]" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
              File xung đột còn lại ({result.conflicts.length})
            </div>
            <div className="flex-1 overflow-y-auto p-1.5 space-y-1">
              {result.conflicts.map((c) => {
                const active = activeConflict?.filePath === c.filePath
                const prop = proposalsByFile[c.filePath]
                return (
                  <button
                    key={c.filePath}
                    type="button"
                    onClick={() => {
                      setSelectedFile(c.filePath)
                      if (proposalsByFile[c.filePath]) setEditorTab('ai-preview')
                    }}
                    className="w-full text-left px-2.5 py-2 rounded-lg font-mono text-[11px] flex items-center justify-between gap-1.5 cursor-pointer btn-ghost"
                    style={{
                      backgroundColor: active ? 'var(--sel)' : 'transparent',
                      color: active ? 'var(--text)' : 'var(--muted)'
                    }}
                    title={c.filePath}
                  >
                    <span className="truncate">{c.filePath}</span>
                    <span className="flex items-center gap-1 shrink-0">
                      {prop && (
                        <span
                          className="px-1.5 py-0.2 rounded text-[9.5px] font-sans font-semibold"
                          style={{
                            backgroundColor: prop.hasRemainingMarkers ? 'var(--err-bg)' : 'var(--accent-soft)',
                            color: prop.hasRemainingMarkers ? 'var(--err)' : 'var(--accent)'
                          }}
                        >
                          AI
                        </span>
                      )}
                      {typeof c.conflictBlocksCount === 'number' && c.conflictBlocksCount > 0 && (
                        <span
                          className="px-1.5 py-0.2 rounded-full text-[9.5px] font-bold"
                          style={{ backgroundColor: 'var(--err-bg)', color: 'var(--err)' }}
                        >
                          {c.conflictBlocksCount}
                        </span>
                      )}
                    </span>
                  </button>
                )
              })}

              {allResolved && (
                <div className="p-3 text-center space-y-2" style={{ color: 'var(--ok)' }}>
                  <CheckCircle2 className="w-6 h-6 mx-auto" />
                  <div>Không còn file xung đột nào. Hãy bấm &quot;Hoàn tất Merge &amp; Commit&quot; ở bên dưới.</div>
                </div>
              )}

              {resolvedInSession.length > 0 && (
                <div className="pt-2 mt-2 border-t space-y-1" style={{ borderColor: 'var(--border)' }}>
                  <div className="px-1.5 text-[10px] font-semibold uppercase" style={{ color: 'var(--ok)' }}>
                    Đã xử lý ({resolvedInSession.length})
                  </div>
                  {resolvedInSession.map((fp) => (
                    <div
                      key={fp}
                      className="flex items-center justify-between gap-1 px-2 py-1 rounded-lg text-[10.5px] font-mono"
                      style={{ backgroundColor: 'var(--surface)', color: 'var(--muted)' }}
                    >
                      <span className="truncate flex items-center gap-1">
                        <Check className="w-3 h-3 shrink-0" style={{ color: 'var(--ok)' }} />
                        {fp}
                      </span>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleReopenFile(fp)}
                        className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border text-[10px] font-sans btn-ghost cursor-pointer shrink-0"
                        style={{ borderColor: 'var(--border)', color: 'var(--warn)' }}
                        title="Khôi phục lại conflict gốc (checkout -m) để xử lý lại"
                      >
                        <Undo2 className="w-2.5 h-2.5" />
                        <span>Hoàn tác</span>
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>

          <ResizeHandle
            direction="horizontal"
            dataResizeHandle="git-conflict-list"
            onDragDelta={(dx) => updateLayout({ conflictListWidth: useGitStore.getState().layout.conflictListWidth + dx })}
            onReset={() => updateLayout({ conflictListWidth: DEFAULT_GIT_LAYOUT.conflictListWidth })}
            title="Kéo để chỉnh chiều rộng danh sách file xung đột"
          />

          {/* Right Conflict Editor / Diff / AI Preview / 3-Way */}
          <div className="flex-1 flex flex-col min-w-0 min-h-0">
            {activeConflict ? (
              <>
                <div
                  className="px-3 py-2 border-b flex flex-wrap items-center justify-between gap-2 shrink-0"
                  style={{ borderColor: 'var(--border)' }}
                >
                  <div className="flex items-center gap-1 rounded-lg border p-0.5 flex-wrap" style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}>
                    <button
                      type="button"
                      onClick={() => setEditorTab('edit')}
                      className="px-2.5 py-1 rounded text-[11px] font-medium cursor-pointer"
                      style={{
                        backgroundColor: editorTab === 'edit' ? 'var(--sel)' : 'transparent',
                        color: editorTab === 'edit' ? 'var(--text)' : 'var(--muted)'
                      }}
                    >
                      Sửa trực tiếp
                    </button>
                    <button
                      type="button"
                      onClick={() => setEditorTab('diff')}
                      className="px-2.5 py-1 rounded text-[11px] font-medium cursor-pointer"
                      style={{
                        backgroundColor: editorTab === 'diff' ? 'var(--sel)' : 'transparent',
                        color: editorTab === 'diff' ? 'var(--text)' : 'var(--muted)'
                      }}
                    >
                      Ours ↔ Theirs
                    </button>
                    <button
                      type="button"
                      onClick={() => setEditorTab('three-way')}
                      className="px-2.5 py-1 rounded text-[11px] font-medium cursor-pointer"
                      style={{
                        backgroundColor: editorTab === 'three-way' ? 'var(--sel)' : 'transparent',
                        color: editorTab === 'three-way' ? 'var(--text)' : 'var(--muted)'
                      }}
                    >
                      3-Way (Base)
                    </button>
                    {activeProposal && (
                      <button
                        type="button"
                        data-ai-preview-tab="true"
                        onClick={() => setEditorTab('ai-preview')}
                        className="flex items-center gap-1 px-2.5 py-1 rounded text-[11px] font-semibold cursor-pointer"
                        style={{
                          backgroundColor: editorTab === 'ai-preview' ? 'var(--accent-soft)' : 'transparent',
                          color: 'var(--accent)'
                        }}
                      >
                        <Sparkles className="w-3 h-3" />
                        <span>Xem trước Diff AI</span>
                      </button>
                    )}
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    {activeDraftMarkers > 0 ? (
                      <span
                        data-conflict-marker-badge="dirty"
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10.5px] font-semibold"
                        style={{ backgroundColor: 'var(--err-bg)', color: 'var(--err)' }}
                      >
                        <ShieldAlert className="w-3 h-3" />
                        Còn {activeDraftMarkers} vùng xung đột
                      </span>
                    ) : (
                      <span
                        data-conflict-marker-badge="clean"
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10.5px] font-semibold"
                        style={{ backgroundColor: 'rgba(16,163,127,0.14)', color: 'var(--ok)' }}
                      >
                        <ShieldCheck className="w-3 h-3" />
                        Sạch marker
                      </span>
                    )}

                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleResolveOne('ours')}
                      className="px-2 py-1 rounded-lg border btn-ghost cursor-pointer font-medium"
                      style={{ borderColor: 'var(--border)' }}
                    >
                      {worktreePath ? 'Giữ Nhánh chính' : `Giữ ${result.targetBranch} (Ours)`}
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleResolveOne('theirs')}
                      className="px-2 py-1 rounded-lg border btn-ghost cursor-pointer font-medium"
                      style={{ borderColor: 'var(--border)' }}
                    >
                      {worktreePath ? 'Giữ Worktree' : `Giữ ${result.sourceBranch} (Theirs)`}
                    </button>
                    <button
                      type="button"
                      data-save-resolved-btn="true"
                      disabled={busy || activeDraftMarkers > 0}
                      onClick={() => void handleResolveOne('custom')}
                      className="px-2.5 py-1 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-40"
                      style={{ backgroundColor: 'var(--accent)' }}
                      title={
                        activeDraftMarkers > 0
                          ? 'Còn ký hiệu xung đột (<<<<<<< / ======= / >>>>>>>) — hãy xử lý hết trước khi lưu'
                          : 'Lưu nội dung đã sửa & git add'
                      }
                    >
                      Lưu bản đã sửa
                    </button>
                  </div>
                </div>

                {/* Safe AI Proposal Review Banner */}
                {editorTab === 'ai-preview' && activeProposal && (
                  <div
                    data-ai-proposal-banner="true"
                    className="px-3 py-2.5 border-b flex flex-wrap items-center justify-between gap-2 text-[11.5px] shrink-0"
                    style={{
                      backgroundColor: activeProposal.warnings.length > 0 ? 'var(--err-bg)' : 'var(--accent-soft)',
                      borderColor: activeProposal.warnings.length > 0 ? 'var(--err)' : 'var(--accent)'
                    }}
                  >
                    <div className="space-y-1 flex-1 min-w-[260px]">
                      <div className="flex items-center gap-2 font-semibold">
                        {activeProposal.hasRemainingMarkers ? (
                          <ShieldAlert className="w-4 h-4 shrink-0" style={{ color: 'var(--err)' }} />
                        ) : (
                          <ShieldCheck className="w-4 h-4 shrink-0" style={{ color: 'var(--ok)' }} />
                        )}
                        <span>
                          Đề xuất từ AI ({activeProposal.provider.toUpperCase()}
                          {activeProposal.model ? ` · ${activeProposal.model}` : ''}) — Chưa ghi xuống file
                        </span>
                      </div>
                      <div style={{ color: 'var(--text)' }}>{activeProposal.explanation}</div>
                      {activeProposal.warnings.map((w, i) => (
                        <div key={i} className="font-medium" style={{ color: 'var(--err)' }}>
                          ⚠ {w}
                        </div>
                      ))}
                    </div>

                    <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                      <button
                        type="button"
                        data-ai-apply-btn="true"
                        disabled={busy || activeProposal.hasRemainingMarkers}
                        onClick={() => void handleResolveOne('custom', activeProposal.resolvedContent, activeConflict.filePath)}
                        className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-40"
                        style={{ backgroundColor: 'var(--ok)' }}
                      >
                        <Check className="w-3.5 h-3.5" />
                        <span>Áp dụng &amp; Stage</span>
                      </button>

                      <button
                        type="button"
                        onClick={() => {
                          setDrafts((prev) => ({
                            ...prev,
                            [activeConflict.filePath]: activeProposal.resolvedContent
                          }))
                          setEditorTab('edit')
                          showToast('Đã nạp đề xuất AI vào trình chỉnh sửa — hãy kiểm tra rồi bấm Lưu.', 'info')
                        }}
                        className="px-2.5 py-1.5 rounded-lg border font-medium btn-ghost cursor-pointer"
                        style={{ borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}
                      >
                        Đưa vào trình sửa
                      </button>

                      <button
                        type="button"
                        onClick={() => {
                          setProposalsByFile((prev) => {
                            const next = { ...prev }
                            delete next[activeConflict.filePath]
                            return next
                          })
                          setEditorTab('edit')
                        }}
                        className="px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer"
                        style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                      >
                        Bỏ đề xuất
                      </button>
                    </div>
                  </div>
                )}

                <div className="flex-1 min-h-0">
                  {editorTab === 'edit' && (
                    <MonacoCodeView
                      key={activeConflict.filePath}
                      value={activeDraft}
                      language={guessLang(activeConflict.filePath)}
                      theme={monacoTheme}
                      readOnly={false}
                      onChange={(val) =>
                        setDrafts((prev) => ({
                          ...prev,
                          [activeConflict.filePath]: val
                        }))
                      }
                      onSave={() => {
                        if (activeDraftMarkers === 0) void handleResolveOne('custom')
                      }}
                    />
                  )}

                  {editorTab === 'diff' && (
                    <MonacoDiffView
                      original={activeConflict.oursContent}
                      modified={activeConflict.theirsContent}
                      language={guessLang(activeConflict.filePath)}
                      theme={monacoTheme}
                      sideBySide
                    />
                  )}

                  {editorTab === 'ai-preview' && activeProposal && (
                    <MonacoDiffView
                      original={activeConflict.mergedContent}
                      modified={activeProposal.resolvedContent}
                      language={guessLang(activeConflict.filePath)}
                      theme={monacoTheme}
                      sideBySide
                    />
                  )}

                  {editorTab === 'three-way' && (
                    <div className="h-full grid grid-cols-3 divide-x min-h-0" style={{ borderColor: 'var(--border)' }}>
                      <div className="flex flex-col min-h-0">
                        <div className="px-2.5 py-1 border-b text-[11px] font-semibold" style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)', color: 'var(--muted)' }}>
                          BASE (Gốc chung :1:)
                        </div>
                        <div className="flex-1 min-h-0">
                          <MonacoCodeView
                            value={activeConflict.baseContent ?? '(Không có bản gốc chung — có thể file mới thêm ở cả 2 nhánh)'}
                            language={guessLang(activeConflict.filePath)}
                            theme={monacoTheme}
                            readOnly
                          />
                        </div>
                      </div>
                      <div className="flex flex-col min-h-0">
                        <div className="px-2.5 py-1 border-b text-[11px] font-semibold" style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)', color: 'var(--info)' }}>
                          OURS ({result.targetBranch})
                        </div>
                        <div className="flex-1 min-h-0">
                          <MonacoCodeView
                            value={activeConflict.oursContent}
                            language={guessLang(activeConflict.filePath)}
                            theme={monacoTheme}
                            readOnly
                          />
                        </div>
                      </div>
                      <div className="flex flex-col min-h-0">
                        <div className="px-2.5 py-1 border-b text-[11px] font-semibold" style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)', color: 'var(--ok)' }}>
                          THEIRS ({result.sourceBranch})
                        </div>
                        <div className="flex-1 min-h-0">
                          <MonacoCodeView
                            value={activeConflict.theirsContent}
                            language={guessLang(activeConflict.filePath)}
                            theme={monacoTheme}
                            readOnly
                          />
                        </div>
                      </div>
                    </div>
                  )}
                </div>
              </>
            ) : (
              <div className="flex-1 flex flex-col items-center justify-center p-6 text-center space-y-2" style={{ color: 'var(--muted)' }}>
                <CheckCircle2 className="w-8 h-8" style={{ color: 'var(--ok)' }} />
                <div className="text-sm font-semibold" style={{ color: 'var(--text)' }}>
                  Mọi file xung đột đã được đánh dấu hoàn tất (staged).
                </div>
                <div>Bấm &quot;Hoàn tất Merge &amp; Commit&quot; để chốt vào nhánh {result.targetBranch}.</div>
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div
          className="px-4 py-2.5 border-t flex items-center justify-between gap-3 shrink-0"
          style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
        >
          <label className="flex items-center gap-2 cursor-pointer" style={{ color: 'var(--muted)' }}>
            <input
              type="checkbox"
              checked={removeAfter}
              onChange={(e) => setRemoveAfter(e.target.checked)}
              disabled={!worktreePath}
            />
            <span>Dọn Worktree &amp; đóng khung phụ sau khi Merge xong</span>
          </label>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleAbort()}
              className="px-3 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)', color: 'var(--err)' }}
            >
              <span className="inline-flex items-center gap-1">
                <RotateCcw className="w-3.5 h-3.5" />
                Hủy Merge (Rollback)
              </span>
            </button>
            <button
              type="button"
              data-finalize-merge-btn="true"
              disabled={busy || !allResolved}
              onClick={() => void handleFinalize()}
              className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-40"
              style={{ backgroundColor: 'var(--ok)' }}
            >
              <GitMerge className="w-3.5 h-3.5" />
              <span>Hoàn tất Merge &amp; Commit</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}
