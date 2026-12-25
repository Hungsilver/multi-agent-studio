import { useEffect, useState } from 'react'
import { FolderPlus, Play, Plus, X } from 'lucide-react'
import { PROVIDER_LIST, PROVIDERS } from '@shared/constants/providers'
import type { ProviderId } from '@shared/types/ai'
import type { RepoSummary } from '@shared/types/git'
import { useAiStore } from '../../stores/useAiStore'
import { MAX_CONTESTANTS, useCompareStore, type Comparison, type Contestant } from '../../stores/useCompareStore'
import { getDefaultModelForProvider, getModelsForProvider, useSettingsStore } from '../../stores/useSettingsStore'
import { CustomSelect } from '../common/CustomSelect'

export function CompareForm(): React.JSX.Element {
  const workspaces = useSettingsStore((s) => s.workspaces)
  const addWorkspace = useSettingsStore((s) => s.addWorkspace)
  const cliStatuses = useSettingsStore((s) => s.cliStatuses)
  const showToast = useSettingsStore((s) => s.showToast)
  const start = useCompareStore((s) => s.start)

  const [prompt, setPrompt] = useState('')
  const [workspacePath, setWorkspacePath] = useState(() => useAiStore.getState().activeDetail?.session.workspacePath ?? workspaces[0]?.path ?? '')
  const [mode, setMode] = useState<Comparison['mode']>('edit')
  const [picked, setPicked] = useState<Contestant[] | null>(null)
  const [repo, setRepo] = useState<RepoSummary | null>(null)
  const [starting, setStarting] = useState(false)

  const installed = PROVIDER_LIST.filter((p) => cliStatuses.find((c) => c.provider === p.id)?.installed)
  const contestants: Contestant[] = picked ?? installed.slice(0, 2).map((p) => ({ provider: p.id, model: '' }))

  useEffect(() => {
    setRepo(null)
    if (!workspacePath) return
    let stale = false
    void window.workspaceApi.getRepoSummary(workspacePath).then((r) => { if (!stale) setRepo(r) }).catch(() => {})
    return () => { stale = true }
  }, [workspacePath])

  const notRepo = repo !== null && !repo.isRepo
  const effectiveMode = notRepo ? 'plan' : mode
  const update = (i: number, patch: Partial<Contestant>): void => setPicked(contestants.map((c, j) => (j === i ? { ...c, ...patch } : c)))

  const submit = async (): Promise<void> => {
    setStarting(true)
    try {
      await start({ prompt: prompt.trim(), workspacePath, mode: effectiveMode, contestants })
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không bắt đầu được', 'err')
    } finally {
      setStarting(false)
    }
  }

  const canStart = Boolean(prompt.trim() && workspacePath) && contestants.length >= 2 && !starting

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <form
        className="mx-auto max-w-2xl space-y-5"
        onSubmit={(e) => {
          e.preventDefault()
          if (canStart) void submit()
        }}
      >
        <h1 className="text-lg font-semibold">Giao một việc cho nhiều AI, giữ bản tốt nhất</h1>

        <textarea
          autoFocus
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && canStart) {
              e.preventDefault()
              void submit()
            }
          }}
          rows={6}
          aria-label="Yêu cầu"
          placeholder="Mô tả việc cần làm…"
          className="w-full resize-y rounded-xl border p-3.5 text-[13.5px] leading-relaxed outline-none focus:border-[var(--accent)]"
          style={{ backgroundColor: 'var(--bg)' }}
        />

        <div className="flex flex-wrap items-center gap-2">
          <CustomSelect<string>
            value={workspacePath}
            onChange={setWorkspacePath}
            ariaLabel="Dự án"
            placeholder="Chọn dự án"
            menuMinWidth={320}
            options={workspaces.map((w) => ({ value: w.path, label: w.name, description: w.path }))}
          />
          <button type="button" className="btn-ghost rounded-lg border p-1.5 cursor-pointer" title="Thêm dự án" aria-label="Thêm dự án"
            onClick={() => void addWorkspace().then((w) => { if (w) setWorkspacePath(w.path) })}>
            <FolderPlus className="w-4 h-4" />
          </button>
          <div role="radiogroup" aria-label="Kiểu so sánh" className="ml-auto flex rounded-lg border p-0.5 text-xs" style={{ backgroundColor: 'var(--bg)' }}>
            {([['edit', 'Sửa code'], ['plan', 'Chỉ trả lời']] as const).map(([value, label]) => (
              <button
                key={value}
                type="button"
                role="radio"
                aria-checked={effectiveMode === value}
                disabled={value === 'edit' && notRepo}
                onClick={() => setMode(value)}
                className="rounded-md px-3 py-1.5 font-medium cursor-pointer disabled:cursor-not-allowed disabled:opacity-40"
                style={effectiveMode === value ? { backgroundColor: 'var(--accent-soft)', color: 'var(--accent)' } : { color: 'var(--muted)' }}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        {notRepo && <p className="text-xs" style={{ color: 'var(--muted)' }}>Thư mục này chưa phải Git repository nên các AI chỉ đọc và trả lời, không sửa code.</p>}
        {effectiveMode === 'edit' && (repo?.dirtyCount ?? 0) > 0 && (
          <p className="text-xs" style={{ color: 'var(--warn)' }}>
            Dự án có {repo!.dirtyCount} file chưa commit. Các AI làm từ commit gần nhất nên sẽ không thấy những thay đổi này.
          </p>
        )}

        <ul className="grid gap-2 sm:grid-cols-2">
          {contestants.map((c, i) => {
            const def = getDefaultModelForProvider(cliStatuses, c.provider).model
            return (
              <li key={i} className="flex items-center gap-2 rounded-xl border p-2" style={{ backgroundColor: 'var(--glass)' }}>
                <span className="h-7 w-1 shrink-0 rounded-full" style={{ backgroundColor: PROVIDERS[c.provider].color }} />
                <CustomSelect<ProviderId>
                  value={c.provider}
                  onChange={(provider) => update(i, { provider, model: '' })}
                  ariaLabel={`AI ${i + 1}`}
                  options={PROVIDER_LIST.map((p) => ({ value: p.id, label: p.shortName, description: p.name, disabled: !installed.includes(p) }))}
                />
                <CustomSelect<string>
                  value={c.model}
                  onChange={(model) => update(i, { model })}
                  ariaLabel={`Model của AI ${i + 1}`}
                  className="min-w-0 flex-1"
                  menuMinWidth={260}
                  options={[
                    { value: '', label: def ? `Mặc định (${def})` : 'Mặc định' },
                    ...getModelsForProvider(cliStatuses, c.provider).map((m) => ({ value: m, label: m }))
                  ]}
                />
                {contestants.length > 2 && (
                  <button type="button" className="btn-ghost rounded p-1 cursor-pointer" aria-label={`Bỏ AI ${i + 1}`} title="Bỏ" onClick={() => setPicked(contestants.filter((_, j) => j !== i))}>
                    <X className="w-3.5 h-3.5" />
                  </button>
                )}
              </li>
            )
          })}
          {contestants.length < MAX_CONTESTANTS && installed.length > 0 && (
            <li>
              <button
                type="button"
                onClick={() => {
                  const next = installed.find((p) => !contestants.some((c) => c.provider === p.id)) ?? installed[0]
                  setPicked([...contestants, { provider: next.id, model: '' }])
                }}
                className="btn-ghost flex h-full min-h-12 w-full items-center justify-center gap-1.5 rounded-xl border border-dashed text-xs cursor-pointer"
                style={{ color: 'var(--muted)' }}
              >
                <Plus className="w-3.5 h-3.5" />
                Thêm AI
              </button>
            </li>
          )}
        </ul>
        {cliStatuses.length === 0 && <p className="text-xs" style={{ color: 'var(--muted)' }}>Đang tìm các AI đã cài…</p>}
        {cliStatuses.length > 0 && installed.length === 0 && (
          <p className="text-xs" style={{ color: 'var(--warn)' }}>Chưa cài CLI nào. Vào Cài đặt để cài Claude Code, Codex hoặc Antigravity.</p>
        )}

        <button
          type="submit"
          disabled={!canStart}
          className="flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold text-white glass-primary cursor-pointer disabled:cursor-not-allowed disabled:opacity-40"
          style={{ backgroundColor: 'var(--accent-fill)' }}
        >
          <Play className="w-4 h-4" />
          {starting ? 'Đang chuẩn bị…' : 'Bắt đầu so sánh'}
        </button>
      </form>
    </div>
  )
}
