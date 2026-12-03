import { useEffect, useMemo, useState } from 'react'
import {
  AlertTriangle,
  CheckCircle2,
  FileWarning,
  GitMerge,
  Minimize2,
  RefreshCw,
  RotateCcw,
  Sparkles,
  Trash2,
  Undo2,
  X,
  Zap
} from 'lucide-react'
import { THEMES } from '@shared/constants/themes'
import type {
  AiResolveConflictResult,
  MergeWorktreeResult,
  RepoOperationState
} from '@shared/types/git'
import type { ThemeName } from '@shared/types/workspace'
import {
  countConflictMarkers,
  parseConflictBlocks,
  resolveSingleConflictBlock,
  type ConflictBlockChoice
} from '@shared/utils/conflict-parser'
import { detectMonacoLanguage } from '../../lib/monaco-language'
import { useGitStore } from '../../stores/useGitStore'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { MonacoCodeView } from '../common/MonacoCodeView'
import { MonacoDiffView } from '../common/MonacoDiffView'

interface MergeConflictModalProps {
  result: MergeWorktreeResult
  worktreePath: string | null
  operationState?: RepoOperationState['state']
  autoRunAllOnOpen?: boolean
  themeName: ThemeName
  onClose: () => void
  onMinimizeToBanner: () => void
  onUpdateResult: (next: MergeWorktreeResult) => void
  onRetryAutoCommitMain: () => Promise<void>
  onAskAiMerge?: (prompt: string) => Promise<void>
  onMergedDone: (opts: { removeWorktree: boolean }) => Promise<void>
}

function opDisplayName(op?: RepoOperationState['state']): string {
  if (op === 'rebase') return 'Rebase'
  if (op === 'cherry-pick') return 'Cherry-pick'
  if (op === 'revert') return 'Revert'
  return 'Merge'
}

export function MergeConflictModal({
  result,
  worktreePath,
  operationState = 'merge',
  autoRunAllOnOpen = false,
  themeName,
  onClose,
  onMinimizeToBanner,
  onUpdateResult,
  onRetryAutoCommitMain,
  onAskAiMerge,
  onMergedDone
}: MergeConflictModalProps): React.JSX.Element {
  const showToast = useSettingsStore((s) => s.showToast)
  const gitAiConfig = useGitStore((s) => s.gitAiConfig)
  const updateGitAiConfig = useGitStore((s) => s.updateGitAiConfig)
  const aiProgressByJobId = useGitStore((s) => s.aiProgressByJobId)

  const isDark = THEMES[themeName]?.isDark ?? true
  const monacoTheme = isDark ? 'vs-dark' : 'light'
  const opLabel = opDisplayName(operationState)

  const [selectedFile, setSelectedFile] = useState<string>(result.conflicts[0]?.filePath ?? '')
  const [editorTab, setEditorTab] = useState<'blocks' | 'edit' | 'diff'>('blocks')
  const [diffCompareMode, setDiffCompareMode] = useState<'ours-theirs' | 'ours-merged' | 'theirs-merged' | 'base-merged'>('ours-theirs')
  const [drafts, setDrafts] = useState<Record<string, string>>({})
  const [aiResultsByFile, setAiResultsByFile] = useState<
    Record<string, AiResolveConflictResult & { autoStaged?: boolean; skippedReason?: string }>
  >({})
  const [busy, setBusy] = useState(false)
  const [aiJobId, setAiJobId] = useState<string | null>(null)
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
  const activeBlocks = useMemo(() => {
    if (!activeConflict || activeConflict.conflictKind === 'binary' || activeConflict.conflictKind === 'delete-modify') {
      return []
    }
    return parseConflictBlocks(activeDraft)
  }, [activeConflict, activeDraft])

  const activeMarkerCount = useMemo(() => {
    if (!activeConflict || activeConflict.conflictKind === 'binary' || activeConflict.conflictKind === 'delete-modify') {
      return 0
    }
    return countConflictMarkers(activeDraft)
  }, [activeConflict, activeDraft])

  const activeAiMeta = activeConflict ? aiResultsByFile[activeConflict.filePath] : undefined
  const activeProgress = aiJobId ? aiProgressByJobId[aiJobId] : undefined

  const handleResolveOne = async (strategy: 'ours' | 'theirs' | 'custom' | 'delete'): Promise<void> => {
    if (!activeConflict) return
    setBusy(true)
    try {
      const content = strategy === 'custom' ? activeDraft : undefined
      const { remaining } = await window.workspaceApi.resolveMergeConflictFile(
        result.repoRoot,
        activeConflict.filePath,
        strategy,
        content
      )
      onUpdateResult({ ...result, conflicts: remaining })
      if (remaining.length > 0) {
        setSelectedFile(remaining[0].filePath)
      }
      showToast(`Đã xử lý xung đột file ${activeConflict.filePath}`, 'ok')
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Lỗi xử lý file xung đột', 'err')
    } finally {
      setBusy(false)
    }
  }

  const handleResolveBlockChoice = (blockIndex: number, choice: ConflictBlockChoice): void => {
    if (!activeConflict) return
    try {
      const nextText = resolveSingleConflictBlock(activeDraft, blockIndex, choice)
      setDrafts((prev) => ({ ...prev, [activeConflict.filePath]: nextText }))
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không thể cập nhật khối xung đột', 'err')
    }
  }

  const handleAiResolveCurrentFile = async (): Promise<void> => {
    if (!activeConflict) return
    const jobId = `conflict-one-${Date.now()}`
    setAiJobId(jobId)
    setBusy(true)
    try {
      const res = await window.workspaceApi.aiResolveConflictFile(result.repoRoot, activeConflict.filePath, {
        provider: gitAiConfig.provider === 'auto' ? undefined : gitAiConfig.provider,
        model: gitAiConfig.model || undefined,
        operation: operationState,
        sourceBranch: result.sourceBranch,
        targetBranch: result.targetBranch,
        jobId
      })
      setDrafts((prev) => ({ ...prev, [activeConflict.filePath]: res.resolvedContent }))
      setAiResultsByFile((prev) => ({ ...prev, [activeConflict.filePath]: res }))
      setEditorTab('edit')
      showToast(
        `AI đã đề xuất hợp nhất ${activeConflict.filePath} (độ tin cậy: ${res.confidence}). Hãy kiểm tra rồi bấm "Lưu bản đã sửa".`,
        'ok'
      )
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'AI xử lý xung đột thất bại', 'err')
    } finally {
      setBusy(false)
      setAiJobId(null)
    }
  }

  const handleAiResolveAll = async (): Promise<void> => {
    if (result.conflicts.length === 0) return
    const jobId = `conflict-all-${Date.now()}`
    setAiJobId(jobId)
    setBusy(true)
    try {
      const res = await window.workspaceApi.aiResolveAllConflicts(result.repoRoot, {
        provider: gitAiConfig.provider === 'auto' ? undefined : gitAiConfig.provider,
        model: gitAiConfig.model || undefined,
        operation: operationState,
        sourceBranch: result.sourceBranch,
        targetBranch: result.targetBranch,
        autoStageHighConfidence: gitAiConfig.autoStageHighConfidenceConflicts,
        jobId
      })

      setAiResultsByFile((prev) => {
        const next = { ...prev }
        for (const item of res.results) {
          next[item.filePath] = item
        }
        return next
      })
      setDrafts((prev) => {
        const next = { ...prev }
        for (const item of res.results) {
          if (!item.autoStaged && !item.skippedReason) {
            next[item.filePath] = item.resolvedContent
          }
        }
        return next
      })

      onUpdateResult({ ...result, conflicts: res.remaining })
      if (res.remaining.length > 0) {
        setSelectedFile(res.remaining[0].filePath)
        setEditorTab('edit')
      }

      const autoStagedCount = res.results.filter((r) => r.autoStaged).length
      const needReviewCount = res.remaining.length
      showToast(
        needReviewCount === 0
          ? `AI đã tự động sửa & stage sạch ${autoStagedCount} file xung đột!`
          : `AI đã tự stage ${autoStagedCount} file; còn ${needReviewCount} file cần bạn xem lại.`,
        needReviewCount === 0 ? 'ok' : 'info'
      )
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'AI Auto sửa conflict gặp lỗi', 'err')
    } finally {
      setBusy(false)
      setAiJobId(null)
    }
  }

  const handleUndoAiForFile = async (filePath: string): Promise<void> => {
    const meta = aiResultsByFile[filePath]
    if (!meta) return
    setBusy(true)
    try {
      const { remaining } = await window.workspaceApi.unresolveConflictFile(
        result.repoRoot,
        filePath,
        meta.backupContent
      )
      setDrafts((prev) => ({ ...prev, [filePath]: meta.backupContent }))
      setAiResultsByFile((prev) => {
        const next = { ...prev }
        delete next[filePath]
        return next
      })
      onUpdateResult({ ...result, conflicts: remaining })
      setSelectedFile(filePath)
      showToast(`Đã hoàn tác bản AI sửa của ${filePath}`, 'info')
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không thể hoàn tác file', 'err')
    } finally {
      setBusy(false)
    }
  }

  useEffect(() => {
    if (autoRunAllOnOpen && result.status === 'conflict' && result.conflicts.length > 0) {
      void handleAiResolveAll()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoRunAllOnOpen])

  const handleRefreshStatus = async (): Promise<void> => {
    setBusy(true)
    try {
      const st = await window.workspaceApi.getMergeConflictStatus(result.repoRoot)
      onUpdateResult({ ...result, conflicts: st.conflicts })
      showToast(
        st.conflicts.length === 0
          ? `Tất cả xung đột đã được giải quyết — sẵn sàng hoàn tất ${opLabel}!`
          : `Còn ${st.conflicts.length} file xung đột`,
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
        operationState === 'merge' ? `merge: hợp nhất nhánh ${result.sourceBranch} vào ${result.targetBranch}` : undefined
      )
      await onMergedDone({ removeWorktree: removeAfter })
    } catch (err) {
      showToast(err instanceof Error ? err.message : `Không hoàn tất được ${opLabel}`, 'err')
    } finally {
      setBusy(false)
    }
  }

  const handleAbort = async (): Promise<void> => {
    setBusy(true)
    try {
      await window.workspaceApi.finalizeWorktreeMerge(result.repoRoot, 'abort')
      showToast(`Đã hủy ${opLabel} và khôi phục trạng thái sạch sẽ.`, 'info')
      onClose()
    } catch (err) {
      showToast(err instanceof Error ? err.message : `Lỗi hủy ${opLabel}`, 'err')
    } finally {
      setBusy(false)
    }
  }

  const handleAskAiChat = async (): Promise<void> => {
    if (!onAskAiMerge) return
    const fileList = result.conflicts.map((c) => `- ${c.filePath}`).join('\n')
    const prompt = [
      `Đang ${opLabel.toLowerCase()} nhánh \`${result.sourceBranch}\` vào \`${result.targetBranch}\` tại \`${result.repoRoot}\` và bị xung đột ở các file sau:`,
      fileList,
      '',
      'Hãy đọc từng file đang chứa conflict markers (`<<<<<<<`, `=======`, `>>>>>>>`), hợp nhất logic của cả hai bên sao cho không mất thay đổi của bên nào, ghi lại file sạch sẽ, kiểm tra syntax/test rồi chạy `git add <file>`.'
    ].join('\n')
    try {
      await onAskAiMerge(prompt)
      onMinimizeToBanner()
    } catch (err) {
      // Keep the dialog open so the conflict is not lost from view.
      showToast(`Không gửi được yêu cầu tới phiên AI: ${err instanceof Error ? err.message : String(err)}`, 'err')
    }
  }

  if (result.status === 'merged') {
    return (
      <div className="fixed inset-0 z-[130] flex items-center justify-center bg-black/60 p-4">
        <div
          role="dialog"
          aria-label="Merge thành công"
          className="w-full max-w-md rounded-2xl border shadow-2xl p-5 space-y-4 text-xs"
          style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 font-semibold text-sm">
              <CheckCircle2 className="w-4 h-4" style={{ color: 'var(--ok)' }} />
              <span>{opLabel} sạch sẽ — Không có xung đột</span>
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

          {worktreePath && (
            <label className="flex items-center gap-2 cursor-pointer" style={{ color: 'var(--muted)' }}>
              <input type="checkbox" checked={removeAfter} onChange={(e) => setRemoveAfter(e.target.checked)} />
              <span>Dọn Worktree &amp; đóng khung phụ ngay</span>
            </label>
          )}

          <div className="flex justify-end gap-2 pt-1">
            {worktreePath && (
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
            )}
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setBusy(true)
                void onMergedDone({ removeWorktree: Boolean(worktreePath && removeAfter) }).finally(() => setBusy(false))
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
              <div key={f} className="truncate">
                {f}
              </div>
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
  const autoStagedItems = Object.values(aiResultsByFile).filter((x) => x.autoStaged)

  return (
    <div className="fixed inset-0 z-[130] flex items-center justify-center bg-black/70 p-4">
      <div
        role="dialog"
        aria-label="Xử lý xung đột Git"
        className="w-full max-w-6xl h-[86vh] rounded-2xl border shadow-2xl flex flex-col overflow-hidden text-xs"
        style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
      >
        {/* Header */}
        <div
          className="px-4 py-3 border-b flex flex-wrap items-center justify-between gap-2 shrink-0"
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
                  ? `Đã giải quyết hết xung đột — Sẵn sàng hoàn tất ${opLabel}`
                  : `Giải quyết xung đột ${opLabel} (${result.conflicts.length} file)`}
              </div>
              <div className="text-[11px] font-mono truncate" style={{ color: 'var(--muted)' }}>
                {result.sourceBranch} → {result.targetBranch}
              </div>
            </div>
          </div>

          <div className="flex items-center gap-1.5 flex-wrap shrink-0">
            {!allResolved && (
              <>
                <label className="hidden xl:inline-flex items-center gap-1.5 px-2 py-1 rounded-lg border cursor-pointer text-[11px]" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
                  <input
                    type="checkbox"
                    checked={gitAiConfig.autoStageHighConfidenceConflicts}
                    onChange={(e) => updateGitAiConfig({ autoStageHighConfidenceConflicts: e.target.checked })}
                  />
                  <span>Tự stage tin cậy cao</span>
                </label>

                {activeConflict && activeConflict.conflictKind !== 'binary' && activeConflict.conflictKind !== 'delete-modify' && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleAiResolveCurrentFile()}
                    className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg border font-medium cursor-pointer btn-ghost disabled:opacity-45"
                    style={{
                      borderColor: 'color-mix(in srgb, var(--accent) 45%, transparent)',
                      color: 'var(--accent)'
                    }}
                    title="Dùng AI phân tích và đề xuất hợp nhất riêng file đang chọn"
                  >
                    <Sparkles className="w-3.5 h-3.5" />
                    <span>AI Sửa File Này</span>
                  </button>
                )}

                <button
                  type="button"
                  data-git-ai-resolve-all-btn="true"
                  disabled={busy}
                  onClick={() => void handleAiResolveAll()}
                  className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-45"
                  style={{ backgroundColor: 'var(--accent)' }}
                  title="Tự động chạy AI giải quyết toàn bộ file conflict trong repo"
                >
                  <Zap className="w-3.5 h-3.5" />
                  <span>AI Auto Sửa Tất Cả</span>
                </button>
              </>
            )}

            {aiJobId && (
              <button
                type="button"
                onClick={() => void window.workspaceApi.aiCancelGitJob(aiJobId)}
                className="px-2.5 py-1.5 rounded-lg border font-semibold cursor-pointer"
                style={{ borderColor: 'var(--err)', color: 'var(--err)' }}
              >
                Dừng AI
              </button>
            )}

            {!allResolved && onAskAiMerge && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleAskAiChat()}
                className="hidden lg:flex items-center gap-1 px-2 py-1.5 rounded-lg border btn-ghost cursor-pointer"
                style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                title="Thu gọn hộp thoại và chuyển sang phiên chat AI Studio để xử lý kèm build/test"
              >
                <span>Gửi sang Chat</span>
              </button>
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
              title="Thu gọn về thanh trạng thái"
            >
              <Minimize2 className="w-3.5 h-3.5" />
              <span>Thu gọn</span>
            </button>
          </div>
        </div>

        {/* Live AI Progress Bar */}
        {aiJobId && (
          <div
            className="px-4 py-1.5 border-b flex items-center justify-between gap-2 text-[11px] shrink-0"
            style={{ backgroundColor: 'var(--accent-soft)', borderColor: 'var(--accent)', color: 'var(--accent)' }}
          >
            <span className="flex items-center gap-1.5 font-medium">
              <Sparkles className="w-3.5 h-3.5 animate-spin" />
              <span>{activeProgress?.message || 'AI đang phân tích & hợp nhất xung đột…'}</span>
            </span>
            {activeProgress?.total ? (
              <span className="font-mono">
                {(activeProgress.completed ?? 0) + 1}/{activeProgress.total}
              </span>
            ) : null}
          </div>
        )}

        {/* Body */}
        <div className="flex-1 flex min-h-0 overflow-hidden">
          {/* Left File List */}
          <div
            className="w-72 shrink-0 border-r flex flex-col min-h-0"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
          >
            <div className="px-3 py-2 border-b font-semibold text-[11px]" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
              File xung đột còn lại ({result.conflicts.length})
            </div>
            <div className="flex-1 overflow-y-auto p-1.5 space-y-1">
              {result.conflicts.map((c) => {
                const active = activeConflict?.filePath === c.filePath
                const aiMeta = aiResultsByFile[c.filePath]
                return (
                  <div
                    key={c.filePath}
                    onClick={() => setSelectedFile(c.filePath)}
                    className="px-2.5 py-2 rounded-lg cursor-pointer btn-ghost space-y-1"
                    style={{
                      backgroundColor: active ? 'var(--sel)' : 'transparent',
                      color: active ? 'var(--text)' : 'var(--muted)'
                    }}
                    title={c.filePath}
                  >
                    <div className="font-mono text-[11px] truncate">{c.filePath}</div>
                    <div className="flex items-center gap-1 flex-wrap text-[10px]">
                      {c.conflictKind === 'binary' ? (
                        <span className="px-1.5 py-0.2 rounded border" style={{ borderColor: 'var(--warn)', color: 'var(--warn)' }}>
                          Binary
                        </span>
                      ) : c.conflictKind === 'delete-modify' ? (
                        <span className="px-1.5 py-0.2 rounded border" style={{ borderColor: 'var(--err)', color: 'var(--err)' }}>
                          Delete/Modify
                        </span>
                      ) : (
                        <span className="px-1.5 py-0.2 rounded border" style={{ borderColor: 'var(--border)' }}>
                          {c.conflictCount ?? parseConflictBlocks(c.mergedContent).length} khối
                        </span>
                      )}
                      {aiMeta && !aiMeta.skippedReason && (
                        <span
                          className="px-1.5 py-0.2 rounded font-medium"
                          style={{
                            backgroundColor: aiMeta.confidence === 'high' ? 'rgba(16,163,127,0.16)' : 'rgba(245,158,11,0.16)',
                            color: aiMeta.confidence === 'high' ? 'var(--ok)' : 'var(--warn)'
                          }}
                        >
                          AI: {aiMeta.confidence}
                        </span>
                      )}
                    </div>
                  </div>
                )
              })}

              {autoStagedItems.length > 0 && (
                <div className="pt-2 border-t space-y-1" style={{ borderColor: 'var(--border)' }}>
                  <div className="px-1.5 text-[10px] font-semibold uppercase" style={{ color: 'var(--ok)' }}>
                    AI đã tự Stage ({autoStagedItems.length})
                  </div>
                  {autoStagedItems.map((item) => (
                    <div
                      key={item.filePath}
                      className="px-2 py-1.5 rounded-lg border flex items-center justify-between gap-1 text-[10.5px]"
                      style={{ borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}
                    >
                      <span className="font-mono truncate" title={item.explanation}>
                        ✓ {item.filePath}
                      </span>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleUndoAiForFile(item.filePath)}
                        className="shrink-0 px-1.5 py-0.5 rounded border btn-ghost cursor-pointer flex items-center gap-0.5"
                        style={{ borderColor: 'var(--border)', color: 'var(--warn)' }}
                        title="Hoàn tác về trạng thái conflict ban đầu"
                      >
                        <Undo2 className="w-2.5 h-2.5" />
                        <span>Hoàn tác</span>
                      </button>
                    </div>
                  ))}
                </div>
              )}

              {allResolved && (
                <div className="p-4 text-center space-y-2" style={{ color: 'var(--ok)' }}>
                  <CheckCircle2 className="w-6 h-6 mx-auto" />
                  <div>Không còn file xung đột nào. Hãy bấm &quot;Hoàn tất {opLabel}&quot; ở bên dưới.</div>
                </div>
              )}
            </div>
          </div>

          {/* Right Conflict Editor / Blocks / 3-Way Diff */}
          <div className="flex-1 flex flex-col min-w-0 min-h-0">
            {activeConflict ? (
              activeConflict.conflictKind === 'binary' || activeConflict.conflictKind === 'delete-modify' ? (
                <div className="flex-1 flex flex-col items-center justify-center p-8 text-center space-y-4">
                  <FileWarning className="w-10 h-10" style={{ color: 'var(--warn)' }} />
                  <div className="space-y-1 max-w-md">
                    <div className="text-sm font-semibold">
                      {activeConflict.conflictKind === 'binary'
                        ? `Xung đột file nhị phân: ${activeConflict.filePath}`
                        : `Xung đột Delete / Modify: ${activeConflict.filePath}`}
                    </div>
                    <p style={{ color: 'var(--muted)' }}>
                      {activeConflict.conflictKind === 'binary'
                        ? 'Git không thể trộn tự động file nhị phân. Hãy chọn giữ phiên bản của nhánh hiện tại (Ours) hoặc nhánh đến (Theirs).'
                        : 'Một nhánh đã sửa file này trong khi nhánh kia đã xóa file. Hãy chọn phiên bản muốn giữ lại hoặc xóa hẳn file.'}
                    </p>
                  </div>
                  <div className="flex flex-wrap items-center justify-center gap-2">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleResolveOne('ours')}
                      className="px-3.5 py-2 rounded-xl border font-semibold btn-ghost cursor-pointer"
                      style={{ borderColor: 'var(--border)' }}
                    >
                      Giữ {result.targetBranch} (Ours)
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleResolveOne('theirs')}
                      className="px-3.5 py-2 rounded-xl border font-semibold btn-ghost cursor-pointer"
                      style={{ borderColor: 'var(--border)' }}
                    >
                      Lấy {result.sourceBranch} (Theirs)
                    </button>
                    {activeConflict.conflictKind === 'delete-modify' && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleResolveOne('delete')}
                        className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl font-semibold text-white cursor-pointer"
                        style={{ backgroundColor: 'var(--err)' }}
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                        <span>Xóa file (`git rm`)</span>
                      </button>
                    )}
                  </div>
                </div>
              ) : (
                <>
                  <div
                    className="px-3 py-2 border-b flex flex-wrap items-center justify-between gap-2 shrink-0"
                    style={{ borderColor: 'var(--border)' }}
                  >
                    <div className="flex items-center gap-1 rounded-lg border p-0.5" style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}>
                      <button
                        type="button"
                        onClick={() => setEditorTab('blocks')}
                        className="px-2.5 py-1 rounded text-[11px] font-medium cursor-pointer"
                        style={{
                          backgroundColor: editorTab === 'blocks' ? 'var(--sel)' : 'transparent',
                          color: editorTab === 'blocks' ? 'var(--text)' : 'var(--muted)'
                        }}
                      >
                        Từng Khối ({activeBlocks.length})
                      </button>
                      <button
                        type="button"
                        onClick={() => setEditorTab('edit')}
                        className="px-2.5 py-1 rounded text-[11px] font-medium cursor-pointer"
                        style={{
                          backgroundColor: editorTab === 'edit' ? 'var(--sel)' : 'transparent',
                          color: editorTab === 'edit' ? 'var(--text)' : 'var(--muted)'
                        }}
                      >
                        Bản Merge (Monaco)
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
                        So sánh 3 chiều
                      </button>
                    </div>

                    <div className="flex flex-wrap items-center gap-1.5">
                      <span
                        className="px-2 py-0.5 rounded font-mono text-[10.5px] border"
                        style={{
                          borderColor: activeMarkerCount > 0 ? 'var(--warn)' : 'var(--ok)',
                          color: activeMarkerCount > 0 ? 'var(--warn)' : 'var(--ok)'
                        }}
                      >
                        {activeMarkerCount > 0 ? `Còn ${activeMarkerCount} markers` : 'Sạch markers ✓'}
                      </span>

                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleResolveOne('ours')}
                        className="px-2.5 py-1 rounded-lg border btn-ghost cursor-pointer font-medium"
                        style={{ borderColor: 'var(--border)' }}
                      >
                        {worktreePath ? 'Giữ Nhánh chính' : `Giữ ${result.targetBranch}`}
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleResolveOne('theirs')}
                        className="px-2.5 py-1 rounded-lg border btn-ghost cursor-pointer font-medium"
                        style={{ borderColor: 'var(--border)' }}
                      >
                        {worktreePath ? 'Giữ Worktree' : `Giữ ${result.sourceBranch}`}
                      </button>
                      <button
                        type="button"
                        disabled={busy || activeMarkerCount > 0}
                        onClick={() => void handleResolveOne('custom')}
                        className="px-2.5 py-1 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-45"
                        style={{ backgroundColor: 'var(--accent)' }}
                        title={activeMarkerCount > 0 ? 'Cần xử lý hết các khối conflict trước khi lưu' : 'Lưu bản đã sửa và Stage file'}
                      >
                        Lưu bản đã sửa
                      </button>
                    </div>
                  </div>

                  {/* AI Explanation Banner for active file */}
                  {activeAiMeta && !activeAiMeta.skippedReason && (
                    <div
                      className="px-3 py-2 border-b flex items-start justify-between gap-2 text-[11px] shrink-0"
                      style={{
                        backgroundColor: 'rgba(16, 163, 127, 0.09)',
                        borderColor: 'var(--border)'
                      }}
                    >
                      <div className="space-y-0.5 min-w-0">
                        <div className="font-semibold flex items-center gap-1.5" style={{ color: 'var(--ok)' }}>
                          <Sparkles className="w-3.5 h-3.5 shrink-0" />
                          <span>
                            AI ({activeAiMeta.provider.toUpperCase()} · Tin cậy: {activeAiMeta.confidence}): {activeAiMeta.explanation}
                          </span>
                        </div>
                        {activeAiMeta.decisions.length > 0 && (
                          <div className="flex flex-wrap gap-2" style={{ color: 'var(--muted)' }}>
                            {activeAiMeta.decisions.map((d, i) => (
                              <span key={i}>• {d}</span>
                            ))}
                          </div>
                        )}
                      </div>
                      <button
                        type="button"
                        onClick={() => {
                          setDrafts((prev) => ({ ...prev, [activeConflict.filePath]: activeAiMeta.backupContent }))
                          setAiResultsByFile((prev) => {
                            const next = { ...prev }
                            delete next[activeConflict.filePath]
                            return next
                          })
                        }}
                        className="shrink-0 px-2 py-0.5 rounded border btn-ghost cursor-pointer flex items-center gap-1"
                        style={{ borderColor: 'var(--border)', color: 'var(--warn)' }}
                      >
                        <RotateCcw className="w-3 h-3" />
                        <span>Khôi phục gốc</span>
                      </button>
                    </div>
                  )}

                  <div className="flex-1 min-h-0 flex flex-col">
                    {editorTab === 'blocks' ? (
                      <div className="flex-1 overflow-y-auto p-3 space-y-3">
                        {activeBlocks.length === 0 ? (
                          <div className="p-6 text-center space-y-2" style={{ color: 'var(--ok)' }}>
                            <CheckCircle2 className="w-7 h-7 mx-auto" />
                            <div className="font-semibold">File này không còn khối conflict marker nào!</div>
                            <div style={{ color: 'var(--muted)' }}>
                              Bạn có thể kiểm tra lại ở tab &quot;Bản Merge (Monaco)&quot; rồi bấm &quot;Lưu bản đã sửa&quot;.
                            </div>
                          </div>
                        ) : (
                          activeBlocks.map((block) => (
                            <div
                              key={block.index}
                              data-conflict-block={block.index}
                              className="rounded-xl border overflow-hidden"
                              style={{ borderColor: 'var(--border)', backgroundColor: 'var(--bg)' }}
                            >
                              <div
                                className="px-3 py-1.5 border-b flex flex-wrap items-center justify-between gap-2"
                                style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
                              >
                                <span className="font-semibold text-[11px]">
                                  Khối xung đột #{block.index + 1} (dòng {block.startLine + 1}–{block.endLine + 1})
                                </span>
                                <div className="flex flex-wrap items-center gap-1">
                                  <button
                                    type="button"
                                    onClick={() => handleResolveBlockChoice(block.index, 'ours')}
                                    className="px-2 py-0.5 rounded border text-[10.5px] font-medium btn-ghost cursor-pointer"
                                    style={{ borderColor: 'var(--ok)', color: 'var(--ok)' }}
                                  >
                                    Giữ Ours
                                  </button>
                                  <button
                                    type="button"
                                    onClick={() => handleResolveBlockChoice(block.index, 'theirs')}
                                    className="px-2 py-0.5 rounded border text-[10.5px] font-medium btn-ghost cursor-pointer"
                                    style={{ borderColor: 'var(--info)', color: 'var(--info)' }}
                                  >
                                    Giữ Theirs
                                  </button>
                                  <button
                                    type="button"
                                    onClick={() => handleResolveBlockChoice(block.index, 'both-ours-first')}
                                    className="px-2 py-0.5 rounded border text-[10.5px] font-medium btn-ghost cursor-pointer"
                                    style={{ borderColor: 'var(--border)' }}
                                  >
                                    Cả 2 (Ours → Theirs)
                                  </button>
                                  <button
                                    type="button"
                                    onClick={() => handleResolveBlockChoice(block.index, 'both-theirs-first')}
                                    className="px-2 py-0.5 rounded border text-[10.5px] font-medium btn-ghost cursor-pointer"
                                    style={{ borderColor: 'var(--border)' }}
                                  >
                                    Cả 2 (Theirs → Ours)
                                  </button>
                                </div>
                              </div>

                              <div className="grid grid-cols-2 divide-x font-mono text-[11px]" style={{ borderColor: 'var(--border)' }}>
                                <div className="p-2.5 overflow-x-auto" style={{ backgroundColor: 'rgba(16, 163, 127, 0.06)' }}>
                                  <div className="text-[10px] font-sans font-semibold mb-1" style={{ color: 'var(--ok)' }}>
                                    OURS ({block.oursLabel})
                                  </div>
                                  <pre className="whitespace-pre-wrap break-words">{block.oursText || '(trống)'}</pre>
                                </div>
                                <div className="p-2.5 overflow-x-auto" style={{ backgroundColor: 'rgba(59, 130, 246, 0.06)' }}>
                                  <div className="text-[10px] font-sans font-semibold mb-1" style={{ color: 'var(--info)' }}>
                                    THEIRS ({block.theirsLabel})
                                  </div>
                                  <pre className="whitespace-pre-wrap break-words">{block.theirsText || '(trống)'}</pre>
                                </div>
                              </div>

                              {block.baseText !== null && (
                                <div className="p-2.5 border-t font-mono text-[11px] overflow-x-auto" style={{ borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}>
                                  <div className="text-[10px] font-sans font-semibold mb-1" style={{ color: 'var(--muted)' }}>
                                    BASE (tổ tiên chung)
                                  </div>
                                  <pre className="whitespace-pre-wrap break-words">{block.baseText || '(trống)'}</pre>
                                </div>
                              )}
                            </div>
                          ))
                        )}
                      </div>
                    ) : editorTab === 'edit' ? (
                      <MonacoCodeView
                        key={activeConflict.filePath}
                        value={activeDraft}
                        language={detectMonacoLanguage(activeConflict.filePath)}
                        theme={monacoTheme}
                        readOnly={false}
                        onChange={(val) =>
                          setDrafts((prev) => ({
                            ...prev,
                            [activeConflict.filePath]: val
                          }))
                        }
                        onSave={() => void handleResolveOne('custom')}
                      />
                    ) : (
                      <div className="flex-1 flex flex-col min-h-0">
                        <div className="px-3 py-1.5 border-b flex items-center gap-1.5 text-[11px] shrink-0" style={{ borderColor: 'var(--border)', backgroundColor: 'var(--bg)' }}>
                          <span style={{ color: 'var(--muted)' }}>Chế độ so sánh:</span>
                          {(
                            [
                              { id: 'ours-theirs', label: 'Ours ↔ Theirs' },
                              { id: 'ours-merged', label: 'Ours ↔ Bản Merge' },
                              { id: 'theirs-merged', label: 'Theirs ↔ Bản Merge' },
                              ...(activeConflict.baseContent
                                ? [{ id: 'base-merged' as const, label: 'Base ↔ Bản Merge' }]
                                : [])
                            ] as Array<{ id: 'ours-theirs' | 'ours-merged' | 'theirs-merged' | 'base-merged'; label: string }>
                          ).map((opt) => (
                            <button
                              key={opt.id}
                              type="button"
                              onClick={() => setDiffCompareMode(opt.id)}
                              className="px-2 py-0.5 rounded border cursor-pointer"
                              style={{
                                borderColor: diffCompareMode === opt.id ? 'var(--accent)' : 'var(--border)',
                                backgroundColor: diffCompareMode === opt.id ? 'var(--accent-soft)' : 'transparent',
                                color: diffCompareMode === opt.id ? 'var(--accent)' : 'var(--muted)'
                              }}
                            >
                              {opt.label}
                            </button>
                          ))}
                        </div>
                        <div className="flex-1 min-h-0">
                          <MonacoDiffView
                            original={
                              diffCompareMode === 'base-merged'
                                ? activeConflict.baseContent ?? ''
                                : diffCompareMode === 'theirs-merged'
                                  ? activeConflict.theirsContent
                                  : activeConflict.oursContent
                            }
                            modified={diffCompareMode === 'ours-theirs' ? activeConflict.theirsContent : activeDraft}
                            language={detectMonacoLanguage(activeConflict.filePath)}
                            theme={monacoTheme}
                            sideBySide
                          />
                        </div>
                      </div>
                    )}
                  </div>
                </>
              )
            ) : (
              <div className="flex-1 flex flex-col items-center justify-center p-6 text-center space-y-2" style={{ color: 'var(--muted)' }}>
                <CheckCircle2 className="w-8 h-8" style={{ color: 'var(--ok)' }} />
                <div className="text-sm font-semibold" style={{ color: 'var(--text)' }}>
                  Mọi file xung đột đã được đánh dấu hoàn tất (staged).
                </div>
                <div>Bấm &quot;Hoàn tất {opLabel}&quot; để chốt vào nhánh {result.targetBranch}.</div>
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div
          className="px-4 py-3 border-t flex items-center justify-between gap-3 shrink-0"
          style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
        >
          {worktreePath ? (
            <label className="flex items-center gap-2 cursor-pointer" style={{ color: 'var(--muted)' }}>
              <input type="checkbox" checked={removeAfter} onChange={(e) => setRemoveAfter(e.target.checked)} />
              <span>Dọn Worktree &amp; đóng khung phụ sau khi Merge xong</span>
            </label>
          ) : (
            <span className="text-[11px]" style={{ color: 'var(--muted)' }}>
              Hoàn tất hoặc hủy {opLabel} trực tiếp trên repository hiện tại.
            </span>
          )}

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleAbort()}
              className="px-3 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)', color: 'var(--err)' }}
            >
              Hủy {opLabel} (Rollback)
            </button>
            <button
              type="button"
              disabled={busy || !allResolved}
              onClick={() => void handleFinalize()}
              className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg font-semibold text-white cursor-pointer disabled:opacity-40"
              style={{ backgroundColor: 'var(--ok)' }}
            >
              <GitMerge className="w-3.5 h-3.5" />
              <span>Hoàn tất {opLabel}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}
