import { useEffect, useState } from 'react'
import { CheckCircle2, FileCode2, GitCommit, Layers, RefreshCw, Sparkles, X, Zap } from 'lucide-react'
import type {
  AiCommitLanguage,
  AiCommitPlanGroup,
  AiCommitStyle,
  AiExecuteCommitPlanResult,
  AiGenerateCommitResult,
  FileChange
} from '@shared/types/git'
import type { ProviderId } from '@shared/types/ai'
import { PROVIDERS } from '@shared/constants/providers'
import type { GitAiConfig } from '../../stores/useGitStore'
import { useSettingsStore } from '../../stores/useSettingsStore'

export function GitAiSettingsPopover({
  config,
  onChange,
  onClose
}: {
  config: GitAiConfig
  onChange: (patch: Partial<GitAiConfig>) => void
  onClose: () => void
}): React.JSX.Element {
  const cliStatuses = useSettingsStore((s) => s.cliStatuses)

  const selectedStatus =
    config.provider === 'auto'
      ? cliStatuses.find((s) => s.installed)
      : cliStatuses.find((s) => s.provider === config.provider)

  const models = selectedStatus?.models ?? []

  return (
    <div
      className="w-80 rounded-xl border shadow-2xl p-3 space-y-3 text-xs"
      style={{ backgroundColor: 'var(--surface-elevated)', borderColor: 'var(--border)', color: 'var(--text)' }}
      onMouseDown={(e) => e.stopPropagation()}
    >
      <div className="flex items-center justify-between">
        <span className="font-semibold flex items-center gap-1.5">
          <Sparkles className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
          <span>Cấu hình AI cho Git Studio</span>
        </span>
        <button type="button" onClick={onClose} className="p-0.5 rounded btn-ghost cursor-pointer">
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      <div className="space-y-1">
        <label className="text-[11px] font-medium" style={{ color: 'var(--muted)' }}>
          AI CLI Provider
        </label>
        <div className="grid grid-cols-4 gap-1">
          {(['auto', 'agy', 'claude', 'codex'] as const).map((p) => {
            const st = p === 'auto' ? null : cliStatuses.find((s) => s.provider === p)
            const installed = p === 'auto' || Boolean(st?.installed)
            const active = config.provider === p
            return (
              <button
                key={p}
                type="button"
                disabled={!installed}
                onClick={() => onChange({ provider: p, model: '' })}
                className="py-1 px-1.5 rounded-lg border text-[11px] font-medium cursor-pointer disabled:opacity-40"
                style={{
                  borderColor: active ? 'var(--accent)' : 'var(--border)',
                  backgroundColor: active ? 'var(--accent-soft)' : 'var(--bg)',
                  color: active ? 'var(--accent)' : 'var(--text)'
                }}
                title={p === 'auto' ? 'Tự chọn CLI mặc định sẵn có' : `${PROVIDERS[p].name}${installed ? '' : ' (chưa cài)'}`}
              >
                {p === 'auto' ? 'Auto' : PROVIDERS[p].shortName}
              </button>
            )
          })}
        </div>
      </div>

      {models.length > 0 && (
        <div className="space-y-1">
          <label className="text-[11px] font-medium" style={{ color: 'var(--muted)' }}>
            Model
          </label>
          <select
            value={config.model}
            onChange={(e) => onChange({ model: e.target.value })}
            className="w-full px-2 py-1.5 rounded-lg border outline-none text-xs"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--text)' }}
          >
            <option value="">Mặc định của CLI ({selectedStatus?.defaultModel || 'auto'})</option>
            {models.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
        </div>
      )}

      <div className="grid grid-cols-2 gap-2">
        <div className="space-y-1">
          <label className="text-[11px] font-medium" style={{ color: 'var(--muted)' }}>
            Style Commit
          </label>
          <select
            value={config.commitStyle}
            onChange={(e) => onChange({ commitStyle: e.target.value as AiCommitStyle })}
            className="w-full px-2 py-1.5 rounded-lg border outline-none text-xs"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--text)' }}
          >
            <option value="conventional">Conventional</option>
            <option value="concise">Ngắn gọn (1 dòng)</option>
            <option value="detailed">Chi tiết (kèm body)</option>
            <option value="repo-style">Theo lịch sử repo</option>
          </select>
        </div>
        <div className="space-y-1">
          <label className="text-[11px] font-medium" style={{ color: 'var(--muted)' }}>
            Ngôn ngữ
          </label>
          <select
            value={config.commitLanguage}
            onChange={(e) => onChange({ commitLanguage: e.target.value as AiCommitLanguage })}
            className="w-full px-2 py-1.5 rounded-lg border outline-none text-xs"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--text)' }}
          >
            <option value="auto">Tự động theo repo</option>
            <option value="vi">Tiếng Việt</option>
            <option value="en">English</option>
          </select>
        </div>
      </div>

      <div className="space-y-1.5 pt-1 border-t" style={{ borderColor: 'var(--border)' }}>
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={config.previewBeforeAutoCommit}
            onChange={(e) => onChange({ previewBeforeAutoCommit: e.target.checked })}
          />
          <span>Xem trước message trước khi Auto Commit</span>
        </label>
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={config.autoStageHighConfidenceConflicts}
            onChange={(e) => onChange({ autoStageHighConfidenceConflicts: e.target.checked })}
          />
          <span>Tự động Stage conflict có độ tin cậy cao</span>
        </label>
      </div>
    </div>
  )
}

export function AiCommitPreviewModal({
  result,
  filesToCommit,
  needsStageAll,
  onRegenerate,
  onConfirm,
  onClose
}: {
  result: AiGenerateCommitResult
  filesToCommit: FileChange[]
  needsStageAll: boolean
  onRegenerate: () => Promise<void>
  onConfirm: (message: string, opts: { pushAfter: boolean; stageAll: boolean }) => Promise<void>
  onClose: () => void
}): React.JSX.Element {
  const [message, setMessage] = useState(result.fullMessage)
  const [pushAfter, setPushAfter] = useState(false)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    setMessage(result.fullMessage)
  }, [result.fullMessage])

  return (
    <div className="fixed inset-0 z-[135] flex items-center justify-center bg-black/60 backdrop-blur-sm p-4" onClick={onClose}>
      <div
        role="dialog"
        aria-label="Xác nhận AI Auto Commit"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg rounded-2xl border shadow-2xl p-5 space-y-4 text-xs"
        style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 font-semibold text-sm">
            <Zap className="w-4 h-4" style={{ color: 'var(--accent)' }} />
            <span>Xác nhận AI Auto Commit</span>
            <span
              className="px-1.5 py-0.5 rounded text-[10px] font-mono border"
              style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
            >
              {result.provider.toUpperCase()}
              {result.model ? ` · ${result.model}` : ''}
            </span>
          </div>
          <button type="button" onClick={onClose} className="p-1 rounded-lg btn-ghost cursor-pointer">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="space-y-1">
          <div className="flex items-center justify-between text-[11px]" style={{ color: 'var(--muted)' }}>
            <span>
              {needsStageAll
                ? `Sẽ tự động Stage & Commit ${filesToCommit.length} file:`
                : `Sẽ Commit ${filesToCommit.length} file đã Stage:`}
            </span>
          </div>
          <div
            className="max-h-28 overflow-y-auto rounded-lg border p-2 font-mono text-[11px] space-y-0.5"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
          >
            {filesToCommit.map((f, i) => (
              <div key={`${f.path}-${i}`} className="flex items-center gap-1.5 truncate">
                <span style={{ color: f.staged ? 'var(--ok)' : 'var(--warn)' }}>{f.code}</span>
                <span className="truncate">{f.path}</span>
              </div>
            ))}
          </div>
        </div>

        <div className="space-y-1">
          <div className="flex items-center justify-between">
            <label className="font-medium" style={{ color: 'var(--muted)' }}>
              Commit Message (có thể chỉnh sửa trước khi Commit)
            </label>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setBusy(true)
                void onRegenerate().finally(() => setBusy(false))
              }}
              className="flex items-center gap-1 px-2 py-0.5 rounded border btn-ghost cursor-pointer text-[11px]"
              style={{ borderColor: 'var(--border)' }}
            >
              <RefreshCw className={`w-3 h-3 ${busy ? 'animate-spin' : ''}`} />
              <span>Viết lại</span>
            </button>
          </div>
          <textarea
            rows={4}
            value={message}
            onChange={(e) => setMessage(e.target.value)}
            className="w-full p-2.5 rounded-xl border outline-none font-mono text-xs resize-y"
            style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)', color: 'var(--text)' }}
          />
        </div>

        <div className="flex items-center justify-between gap-2 pt-1">
          <label className="flex items-center gap-2 cursor-pointer" style={{ color: 'var(--muted)' }}>
            <input type="checkbox" checked={pushAfter} onChange={(e) => setPushAfter(e.target.checked)} />
            <span>Push lên remote sau khi Commit</span>
          </label>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)' }}
            >
              Hủy
            </button>
            <button
              type="button"
              disabled={busy || !message.trim()}
              onClick={() => {
                setBusy(true)
                void onConfirm(message.trim(), { pushAfter, stageAll: needsStageAll }).finally(() => setBusy(false))
              }}
              className="flex items-center gap-1.5 px-4 py-1.5 rounded-lg text-white font-semibold cursor-pointer disabled:opacity-50"
              style={{ backgroundColor: 'var(--accent)' }}
            >
              <GitCommit className="w-3.5 h-3.5" />
              <span>{busy ? 'Đang commit…' : 'Xác nhận Commit'}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}

export function AiSplitCommitModal({
  groups: initialGroups,
  provider,
  model,
  onExecute,
  onClose
}: {
  groups: AiCommitPlanGroup[]
  provider: ProviderId
  model: string
  onExecute: (selectedGroups: Array<{ message: string; files: string[] }>) => Promise<AiExecuteCommitPlanResult>
  onClose: () => void
}): React.JSX.Element {
  const [items, setItems] = useState<Array<AiCommitPlanGroup & { enabled: boolean }>>(() =>
    initialGroups.map((g) => ({ ...g, enabled: true }))
  )
  const [busy, setBusy] = useState(false)
  const [execResult, setExecResult] = useState<AiExecuteCommitPlanResult | null>(null)

  const enabledCount = items.filter((g) => g.enabled && g.message.trim() && g.files.length > 0).length

  return (
    <div className="fixed inset-0 z-[135] flex items-center justify-center bg-black/65 backdrop-blur-sm p-4" onClick={onClose}>
      <div
        role="dialog"
        aria-label="AI Chia nhóm Atomic Commits"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-3xl max-h-[85vh] rounded-2xl border shadow-2xl flex flex-col overflow-hidden text-xs"
        style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
      >
        <div
          className="px-4 py-3 border-b flex items-center justify-between gap-2 shrink-0"
          style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
        >
          <div className="flex items-center gap-2 font-semibold text-sm">
            <Layers className="w-4 h-4" style={{ color: 'var(--accent)' }} />
            <span>AI Đề xuất Chia Nhóm Atomic Commits ({items.length} nhóm)</span>
            <span className="px-1.5 py-0.5 rounded text-[10px] font-mono border" style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}>
              {provider.toUpperCase()}
              {model ? ` · ${model}` : ''}
            </span>
          </div>
          <button type="button" onClick={onClose} className="p-1 rounded-lg btn-ghost cursor-pointer">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-4 space-y-3">
          {execResult && (
            <div
              className="p-3 rounded-xl border space-y-1.5"
              style={{
                backgroundColor: execResult.failed ? 'var(--err-bg)' : 'rgba(16,163,127,0.12)',
                borderColor: execResult.failed ? 'var(--err)' : 'var(--ok)'
              }}
            >
              <div className="font-semibold flex items-center gap-1.5">
                <CheckCircle2 className="w-4 h-4" style={{ color: execResult.failed ? 'var(--warn)' : 'var(--ok)' }} />
                <span>Đã hoàn tất {execResult.committed.length} commit</span>
              </div>
              {execResult.committed.map((c, idx) => (
                <div key={idx} className="font-mono text-[11px]" style={{ color: 'var(--muted)' }}>
                  ✓ {c.summary} ({c.files.length} file)
                </div>
              ))}
              {execResult.failed && (
                <div className="text-[11px]" style={{ color: 'var(--err)' }}>
                  Lỗi ở nhóm #{execResult.failed.index + 1}: {execResult.failed.error}
                </div>
              )}
            </div>
          )}

          {items.map((g, idx) => (
            <div
              key={g.id}
              className="rounded-xl border p-3 space-y-2"
              style={{
                backgroundColor: 'var(--bg)',
                borderColor: g.enabled ? 'var(--border)' : 'color-mix(in srgb, var(--border) 50%, transparent)',
                opacity: g.enabled ? 1 : 0.55
              }}
            >
              <div className="flex items-center justify-between gap-2">
                <label className="flex items-center gap-2 font-semibold cursor-pointer">
                  <input
                    type="checkbox"
                    checked={g.enabled}
                    disabled={busy || Boolean(execResult && !execResult.failed)}
                    onChange={(e) =>
                      setItems((prev) => prev.map((it, i) => (i === idx ? { ...it, enabled: e.target.checked } : it)))
                    }
                  />
                  <span>
                    Commit #{idx + 1}: {g.title}
                  </span>
                </label>
                <span className="text-[11px] font-mono" style={{ color: 'var(--muted)' }}>
                  {g.files.length} file
                </span>
              </div>

              {g.rationale && (
                <div className="text-[11px]" style={{ color: 'var(--muted)' }}>
                  {g.rationale}
                </div>
              )}

              <textarea
                rows={2}
                value={g.message}
                disabled={busy}
                onChange={(e) =>
                  setItems((prev) => prev.map((it, i) => (i === idx ? { ...it, message: e.target.value } : it)))
                }
                className="w-full p-2 rounded-lg border outline-none font-mono text-xs resize-y"
                style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
              />

              <div className="flex flex-wrap gap-1">
                {g.files.map((f) => (
                  <span
                    key={f}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded border font-mono text-[10.5px]"
                    style={{ backgroundColor: 'var(--surface)', borderColor: 'var(--border)', color: 'var(--text)' }}
                  >
                    <FileCode2 className="w-3 h-3 shrink-0" style={{ color: 'var(--info)' }} />
                    <span>{f}</span>
                  </span>
                ))}
              </div>
            </div>
          ))}
        </div>

        <div
          className="px-4 py-3 border-t flex items-center justify-between gap-2 shrink-0"
          style={{ backgroundColor: 'var(--header)', borderColor: 'var(--border)' }}
        >
          <span style={{ color: 'var(--muted)' }}>
            Sẽ tạo tuần tự {enabledCount} commit theo thứ tự trên.
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 rounded-lg border btn-ghost cursor-pointer"
              style={{ borderColor: 'var(--border)' }}
            >
              {execResult && !execResult.failed ? 'Đóng' : 'Hủy'}
            </button>
            {(!execResult || execResult.failed) && (
              <button
                type="button"
                disabled={busy || enabledCount === 0}
                onClick={() => {
                  const chosen = items
                    .filter((g) => g.enabled && g.message.trim() && g.files.length > 0)
                    .map((g) => ({ message: g.message.trim(), files: g.files }))
                  setBusy(true)
                  void onExecute(chosen)
                    .then((res) => setExecResult(res))
                    .finally(() => setBusy(false))
                }}
                className="flex items-center gap-1.5 px-4 py-1.5 rounded-lg text-white font-semibold cursor-pointer disabled:opacity-50"
                style={{ backgroundColor: 'var(--accent)' }}
              >
                <GitCommit className="w-3.5 h-3.5" />
                <span>{busy ? 'Đang thực thi…' : `Thực thi ${enabledCount} Commit`}</span>
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}
