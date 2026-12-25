import { useEffect, useMemo, useState } from 'react'
import { Check, ExternalLink, Square, Trophy } from 'lucide-react'
import { PROVIDERS } from '@shared/constants/providers'
import { THEMES } from '@shared/constants/themes'
import type { AiTurn } from '@shared/types/ai'
import type { DiffResult, FileChange, MergeWorktreeResult } from '@shared/types/git'
import { turnPlainText } from '@shared/utils/turn-state'
import { askConfirm } from '../../lib/confirm'
import { detectMonacoLanguage } from '../../lib/monaco-language'
import { useAiStore, type SessionDetailData } from '../../stores/useAiStore'
import { useCompareStore, type Comparison } from '../../stores/useCompareStore'
import { getDefaultModelForProvider, useSettingsStore } from '../../stores/useSettingsStore'
import { MessageMarkdown } from '../ai/MessageMarkdown'
import { CustomSelect } from '../common/CustomSelect'
import { MonacoDiffView } from '../common/MonacoDiffView'
import { MergeConflictModal } from '../git/MergeConflictModal'

interface Entry {
  id: string
  detail: SessionDetailData | undefined
  running: boolean
  failed: boolean
  stopped: boolean
  ms: number
  tokens: number
  cost: number | null
  files: FileChange[]
}

const sum = (turns: AiTurn[], pick: (t: AiTurn) => number | null | undefined): number => turns.reduce((n, t) => n + (pick(t) ?? 0), 0)
const lines = (files: FileChange[], key: 'additions' | 'deletions'): number => files.reduce((n, f) => n + (f[key] ?? 0), 0)

/** Trees before the first turn and after the last one: everything this AI changed. */
function treeRange(turns: AiTurn[]): { pre: string; post: string } | null {
  const pre = turns[0]?.preTreeHash
  const post = turns[turns.length - 1]?.postTreeHash
  return pre && post ? { pre, post } : null
}

function seconds(ms: number): string {
  const s = Math.round(ms / 1000)
  return s < 60 ? `${s} giây` : `${Math.floor(s / 60)} phút ${s % 60} giây`
}

function Metric({ label, value, best }: { label: string; value: string; best?: boolean }): React.JSX.Element {
  return (
    <div className="min-w-0">
      <dt className="text-[10.5px]" style={{ color: 'var(--muted)' }}>{label}</dt>
      <dd className="truncate text-[13px] font-semibold tabular-nums" style={best ? { color: 'var(--ok)' } : undefined} title={best ? 'Tốt nhất ở mục này' : undefined}>{value}</dd>
    </div>
  )
}

function FileDiff({ dir, range, path, isDark }: { dir: string; range: { pre: string; post: string } | null; path: string; isDark: boolean }): React.JSX.Element {
  const [diff, setDiff] = useState<DiffResult | null>(null)
  const pre = range?.pre
  const post = range?.post
  useEffect(() => {
    setDiff(null)
    if (!pre || !post) return
    let stale = false
    void window.workspaceApi.getTurnFileDiff(dir, pre, post, path).then((d) => { if (!stale) setDiff(d) }).catch(() => {})
    return () => { stale = true }
  }, [dir, pre, post, path])
  if (!diff) return <div className="h-full" />
  if (diff.isBinary) return <p className="p-4 text-xs" style={{ color: 'var(--muted)' }}>File nhị phân, không xem được diff.</p>
  return <MonacoDiffView original={diff.original} modified={diff.modified} language={detectMonacoLanguage(path)} theme={isDark ? 'vs-dark' : 'light'} sideBySide={false} fontSize={12} />
}

export function CompareResult({ comparison }: { comparison: Comparison }): React.JSX.Element {
  const { mode, workspacePath, sessionIds } = comparison
  const details = useAiStore((s) => s.detailsBySessionId)
  const sessions = useAiStore((s) => s.sessions)
  const ensureSessionDetail = useAiStore((s) => s.ensureSessionDetail)
  const stopRun = useAiStore((s) => s.stopRun)
  const selectSession = useAiStore((s) => s.selectSession)
  const setActiveTab = useSettingsStore((s) => s.setActiveTab)
  const showToast = useSettingsStore((s) => s.showToast)
  const theme = useSettingsStore((s) => s.settings.theme)
  const cliStatuses = useSettingsStore((s) => s.cliStatuses)
  const startErrors = useCompareStore((s) => s.startErrors)
  const patch = useCompareStore((s) => s.patch)
  const cleanWorktrees = useCompareStore((s) => s.cleanWorktrees)

  const [view, setView] = useState<'answer' | 'changes'>('answer')
  const [file, setFile] = useState('')
  const [filesById, setFilesById] = useState<Record<string, FileChange[]>>({})
  const [now, setNow] = useState(Date.now())
  const [merge, setMerge] = useState<{ sessionId: string; result: MergeWorktreeResult } | null>(null)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    sessionIds.forEach((id) => void ensureSessionDetail(id))
  }, [sessionIds, ensureSessionDetail])

  // Diff đọc từ repo gốc (kho object dùng chung) nên vẫn xem được sau khi worktree đã dọn
  const rangeKey = sessionIds.map((id) => Object.values(treeRange(details[id]?.turns ?? []) ?? {}).join('-')).join('|')
  useEffect(() => {
    if (mode !== 'edit') return
    let stale = false
    void Promise.all(
      sessionIds.map(async (id): Promise<[string, FileChange[]]> => {
        const range = treeRange(details[id]?.turns ?? [])
        return [id, range ? await window.workspaceApi.getTurnDiff(workspacePath, range.pre, range.post).catch(() => []) : []]
      })
    ).then((all) => { if (!stale) setFilesById(Object.fromEntries(all)) })
    return () => { stale = true }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rangeKey, mode, workspacePath])

  const entries: Entry[] = sessionIds.map((id) => {
    const detail = details[id]
    const turns = detail?.turns ?? []
    const last = turns[turns.length - 1]
    const running = sessions.find((s) => s.id === id)?.status === 'running'
    return {
      id,
      detail,
      running,
      failed: !running && (Boolean(startErrors[id]) || last?.status === 'error'),
      stopped: !running && last?.status === 'stopped',
      ms: running && last ? Math.max(0, now - new Date(last.createdAt).getTime()) : sum(turns, (t) => t.durationMs),
      tokens: sum(turns, (t) => t.outputTokens),
      cost: turns.some((t) => t.costUsd != null) ? sum(turns, (t) => t.costUsd) : null,
      files: filesById[id] ?? []
    }
  })

  const anyRunning = entries.some((e) => e.running)
  useEffect(() => {
    if (!anyRunning) return
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [anyRunning])

  const allFiles = useMemo(() => Array.from(new Set(Object.values(filesById).flat().map((f) => f.path))).sort(), [filesById])
  const shownFile = allFiles.includes(file) ? file : allFiles[0] ?? ''

  // Chỉ nêu "tốt nhất" khi mọi AI đã xong và có số để so
  const done = entries.filter((e) => !e.running && !e.failed && !e.stopped)
  const bestOf = (pick: (e: Entry) => number | null): string | null => {
    const vals = done.map((e) => ({ id: e.id, v: pick(e) }))
    if (anyRunning || vals.length < 2 || vals.some((x) => !x.v)) return null
    const min = Math.min(...vals.map((x) => x.v!))
    const winners = vals.filter((x) => x.v === min)
    return winners.length === 1 ? winners[0].id : null
  }
  const fastest = bestOf((e) => e.ms)
  const cheapest = bestOf((e) => e.cost)

  const openSession = (id: string): void => {
    void selectSession(id)
    setActiveTab('ai')
  }

  const pickWinner = async (id: string, autoCommitMain = false): Promise<void> => {
    const s = details[id]?.session
    if (!s?.worktreePath || !s.worktreeBranch) return
    setBusy(true)
    try {
      const result = await window.workspaceApi.prepareAndMergeWorktree(workspacePath, s.worktreePath, s.worktreeBranch, {
        autoCommitWorktree: true,
        autoCommitMain,
        commitMessage: comparison.prompt.split('\n')[0].slice(0, 72)
      })
      setMerge({ sessionId: id, result })
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Không gộp được', 'err')
    } finally {
      setBusy(false)
    }
  }

  const clean = async (): Promise<void> => {
    const failed = await cleanWorktrees(comparison.id)
    if (failed.length > 0) showToast(`Chưa xóa được: ${failed.join(', ')}`, 'err')
  }

  const isDark = THEMES[theme]?.isDark ?? true

  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <header className="flex items-start gap-3 border-b px-4 py-3" style={{ backgroundColor: 'var(--header)' }}>
        <div className="min-w-0 flex-1">
          <h1 className="line-clamp-2 whitespace-pre-wrap text-sm font-semibold" title={comparison.prompt}>{comparison.prompt}</h1>
          <p className="mt-0.5 truncate text-[11px]" style={{ color: 'var(--muted)' }}>{workspacePath}</p>
        </div>
        {anyRunning && (
          <button type="button" onClick={() => entries.filter((e) => e.running).forEach((e) => void stopRun(e.id))}
            className="flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold text-white glass-primary cursor-pointer" style={{ backgroundColor: 'var(--err-fill)' }}>
            <Square className="w-3.5 h-3.5 fill-current" />
            Dừng tất cả
          </button>
        )}
        {mode === 'edit' && !comparison.cleaned && !anyRunning && (
          <button type="button" className="btn-ghost shrink-0 rounded-lg border px-2.5 py-1.5 text-xs cursor-pointer" title="Xóa thư mục làm việc và nhánh riêng của các AI, giữ lại hội thoại và diff"
            onClick={() => void askConfirm(`Xóa worktree và nhánh của ${sessionIds.length} AI?${comparison.winnerId ? '' : ' Code chưa gộp sẽ mất.'} Hội thoại và diff vẫn xem lại được.`, { danger: true, confirmLabel: 'Dọn' }).then((ok) => { if (ok) return clean() })}>
            Dọn worktree
          </button>
        )}
        {mode === 'edit' && (
          <div role="tablist" aria-label="Nội dung so sánh" className="flex shrink-0 rounded-lg border p-0.5 text-xs" style={{ backgroundColor: 'var(--bg)' }}>
            {([['answer', 'Trả lời'], ['changes', `Thay đổi${allFiles.length ? ` (${allFiles.length})` : ''}`]] as const).map(([id, label]) => (
              <button key={id} type="button" role="tab" aria-selected={view === id} onClick={() => setView(id)} className="rounded-md px-2.5 py-1 font-medium cursor-pointer"
                style={view === id ? { backgroundColor: 'var(--accent-soft)', color: 'var(--accent)' } : { color: 'var(--muted)' }}>
                {label}
              </button>
            ))}
          </div>
        )}
      </header>

      {view === 'changes' && allFiles.length > 0 && (
        <div className="border-b px-4 py-2">
          <CustomSelect<string>
            value={shownFile}
            onChange={setFile}
            ariaLabel="File đang so sánh"
            className="max-w-full"
            menuMinWidth={420}
            searchable={allFiles.length > 8}
            options={allFiles.map((p) => ({ value: p, label: p, badge: `${entries.filter((e) => e.files.some((f) => f.path === p)).length}/${entries.length} AI` }))}
          />
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-x-auto">
        {entries.map((e) => {
          const turns = e.detail?.turns ?? []
          const session = e.detail?.session
          const last = turns[turns.length - 1]
          const meta = session ? PROVIDERS[session.provider] : null
          const model = last?.model || session?.model || (session && getDefaultModelForProvider(cliStatuses, session.provider).model)
          const error = startErrors[e.id] ?? last?.events.map((ev) => (ev.event.type === 'error' ? ev.event.message : '')).filter(Boolean).pop()
          const steps = last?.events.flatMap((ev) => (ev.event.type === 'tool.start' ? [ev.event.summary || ev.event.name] : [])) ?? []
          const text = turns.map(turnPlainText).filter(Boolean).join('\n\n---\n\n')
          const won = comparison.winnerId === e.id
          const touched = e.files.some((f) => f.path === shownFile)
          return (
            <section key={e.id} aria-label={meta?.name ?? 'Phiên đã xóa'} className="flex min-w-[330px] flex-1 flex-col border-r last:border-r-0">
              <div className="space-y-2.5 border-b px-4 py-3" style={won ? { backgroundColor: 'color-mix(in srgb, var(--ok) 10%, transparent)' } : undefined}>
                <div className="flex items-center gap-2 text-xs">
                  <span className={`h-2.5 w-2.5 shrink-0 rounded-full ${e.running ? 'animate-pulse' : ''}`} style={{ backgroundColor: meta?.color ?? 'var(--muted)' }} />
                  <h2 className="shrink-0 text-[13px] font-semibold">{meta?.name ?? 'Phiên đã xóa'}</h2>
                  <span className="min-w-0 flex-1 truncate font-mono text-[11px]" style={{ color: 'var(--muted)' }} title={model || undefined}>{model}</span>
                  {won && <span className="flex shrink-0 items-center gap-1 font-semibold" style={{ color: 'var(--ok)' }}><Trophy className="w-3.5 h-3.5" />Đã chọn</span>}
                  {e.running && <span className="shrink-0" style={{ color: 'var(--info)' }}>Đang làm</span>}
                  {e.stopped && <span className="shrink-0" style={{ color: 'var(--muted)' }}>Đã dừng</span>}
                  {e.failed && <span className="shrink-0" style={{ color: 'var(--err)' }}>Lỗi</span>}
                </div>
                <dl className="grid grid-cols-4 gap-2">
                  <Metric label="Thời gian" value={seconds(e.ms)} best={fastest === e.id} />
                  <Metric label="Token ra" value={e.running ? '…' : e.tokens.toLocaleString('vi-VN')} />
                  <Metric label="Chi phí" value={e.running ? '…' : e.cost === null ? '–' : `$${e.cost.toFixed(3)}`} best={cheapest === e.id} />
                  {mode === 'edit' && <Metric label={e.running ? 'Code' : `${e.files.length} file`} value={e.running ? '…' : `+${lines(e.files, 'additions')} −${lines(e.files, 'deletions')}`} />}
                </dl>
              </div>

              <div className="min-h-0 flex-1">
                {view === 'changes' ? (
                  touched ? (
                    <FileDiff dir={workspacePath} range={treeRange(turns)} path={shownFile} isDark={isDark} />
                  ) : (
                    <p className="p-4 text-xs" style={{ color: 'var(--muted)' }}>{e.running ? 'Đang làm…' : shownFile ? 'AI này không sửa file đang chọn.' : 'AI này không sửa file nào.'}</p>
                  )
                ) : (
                  <div className="h-full overflow-y-auto px-4 py-3">
                    {text && <MessageMarkdown content={text} workspacePath={session?.worktreePath && !comparison.cleaned ? session.worktreePath : workspacePath} />}
                    {e.running && (
                      <ol className="mt-2 space-y-1 font-mono text-[11.5px]" style={{ color: 'var(--muted)' }}>
                        {steps.slice(-8).map((step, i) => <li key={`${steps.length}-${i}`} className="truncate" title={step}>{step}</li>)}
                        <li className="animate-pulse font-sans" style={{ color: 'var(--info)' }}>Đang làm…</li>
                      </ol>
                    )}
                    {!e.running && error && <p className="mt-2 whitespace-pre-wrap text-xs" style={{ color: 'var(--err)' }}>{error}</p>}
                  </div>
                )}
              </div>

              {session && (
                <footer className="flex items-center gap-2 border-t px-4 py-2.5">
                  {mode === 'edit' && !comparison.winnerId && !comparison.cleaned && (
                    <button type="button" disabled={busy || anyRunning || e.files.length === 0} onClick={() => void pickWinner(e.id)}
                      title={anyRunning ? 'Chờ các AI làm xong' : e.files.length === 0 ? 'AI này không sửa file nào' : 'Gộp code của AI này vào nhánh hiện tại'}
                      className="flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold text-white glass-primary cursor-pointer disabled:cursor-not-allowed disabled:opacity-40" style={{ backgroundColor: 'var(--ok-fill)' }}>
                      <Check className="w-3.5 h-3.5" />
                      Chọn bản này
                    </button>
                  )}
                  <button type="button" onClick={() => openSession(e.id)} className="btn-ghost ml-auto flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs cursor-pointer">
                    <ExternalLink className="w-3.5 h-3.5" />
                    Mở phiên
                  </button>
                </footer>
              )}
            </section>
          )
        })}
      </div>

      {merge && (
        <MergeConflictModal
          result={merge.result}
          worktreePath={details[merge.sessionId]?.session.worktreePath ?? null}
          themeName={theme}
          onClose={() => {
            if (merge.result.status === 'merged') patch(comparison.id, { winnerId: merge.sessionId })
            setMerge(null)
          }}
          onMinimizeToBanner={() => setMerge(null)}
          onUpdateResult={(result) => setMerge({ ...merge, result })}
          onRetryAutoCommitMain={() => pickWinner(merge.sessionId, true)}
          cleanupLabel="Dọn worktree của mọi AI trong lần so sánh này"
          onMergedDone={async ({ removeWorktree }) => {
            patch(comparison.id, { winnerId: merge.sessionId })
            setMerge(null)
            if (removeWorktree) await clean()
            showToast(`Đã gộp code của ${PROVIDERS[details[merge.sessionId].session.provider].name}`, 'ok')
          }}
        />
      )}
    </div>
  )
}
