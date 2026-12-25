import { useEffect, useState } from 'react'
import { Activity, BarChart3, Clock, Coins, Cpu, RefreshCw, ShieldCheck } from 'lucide-react'
import { PROVIDERS } from '@shared/constants/providers'
import type { QuotaWindow, UsageDailyPoint, UsageGroup, UsageSummary } from '@shared/types/ai'
import { getDefaultModelForProvider, useSettingsStore } from '../../stores/useSettingsStore'

function formatResetTime(iso: string | null): string {
  if (!iso) return 'Chưa có mốc reset'
  const ts = new Date(iso).getTime()
  if (Number.isNaN(ts)) return iso
  const diffMs = ts - Date.now()
  const dt = new Date(ts)
  const timeStr = dt.toLocaleTimeString('vi-VN', { hour: '2-digit', minute: '2-digit' })
  const dateStr = dt.toLocaleDateString('vi-VN', { day: '2-digit', month: '2-digit' })
  if (diffMs <= 0) return `Sắp reset · ${timeStr} ${dateStr}`
  const mins = Math.round(diffMs / 60_000)
  const hrs = Math.floor(mins / 60)
  const remMins = mins % 60
  const days = Math.floor(hrs / 24)
  const remHrs = hrs % 24
  const countdown = days > 0 ? `${days}n ${remHrs}g` : hrs > 0 ? `${hrs}g ${remMins}p` : `${remMins}p`
  return `Reset sau ${countdown} · ${timeStr} ${dateStr}`
}

function sourceBadgeLabel(source: 'live-api' | 'local-session' | 'local-db' | 'unavailable'): string {
  if (source === 'live-api') return 'Trực tiếp'
  if (source === 'local-session') return 'Phiên CLI'
  if (source === 'local-db') return 'Nội bộ'
  return 'N/A'
}

function barColorFor(win: QuotaWindow): string {
  if (win.severity === 'critical' || win.usedPercent >= 90) return 'var(--err)'
  if (win.severity === 'warning' || win.usedPercent >= 75) return 'var(--warn)'
  return 'var(--accent)'
}

const fmt = (n: number): string => n.toLocaleString('vi-VN')
const short = (n: number): string => (n >= 1e6 ? `${fmt(Math.round(n / 1e5) / 10)}M` : n >= 1000 ? `${fmt(Math.round(n / 100) / 10)}k` : fmt(n))
const money = (usd: number): string => `$${usd.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: usd < 1 ? 4 : 2 })}`

function duration(ms: number): string {
  const mins = Math.round(ms / 60_000)
  if (mins < 1) return `${Math.round(ms / 1000)} giây`
  return mins < 60 ? `${mins} phút` : `${Math.floor(mins / 60)} giờ ${mins % 60} phút`
}

/** The last 14 calendar days, including the ones without any turn. */
function lastDays(daily: UsageDailyPoint[]): UsageDailyPoint[] {
  const byDate = new Map(daily.map((d) => [d.date, d]))
  return Array.from({ length: 14 }, (_, i) => {
    const day = new Date()
    day.setDate(day.getDate() - 13 + i)
    const date = `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, '0')}-${String(day.getDate()).padStart(2, '0')}`
    return byDate.get(date) ?? { date, turns: 0, inputTokens: 0, outputTokens: 0, costUsd: 0 }
  })
}

function DailyChart({ daily }: { daily: UsageDailyPoint[] }): React.JSX.Element {
  const days = lastDays(daily)
  const max = Math.max(1, ...days.map((d) => d.inputTokens + d.outputTokens))
  return (
    <section className="p-4 rounded-xl border glass-card" style={{ backgroundColor: 'var(--glass)', borderColor: 'var(--border)' }}>
      <div className="mb-3 flex items-baseline justify-between">
        <h2 className="text-sm font-semibold">Token 14 ngày qua</h2>
        {max > 1 && <span className="text-[11px] tabular-nums" style={{ color: 'var(--muted)' }}>cao nhất {short(max)}</span>}
      </div>
      <div className="flex h-36 items-end gap-1.5 border-b" style={{ borderColor: 'var(--border)' }}>
        {days.map((d) => {
          const total = d.inputTokens + d.outputTokens
          const label = `${d.date.slice(8)}/${d.date.slice(5, 7)}: ${fmt(d.turns)} lượt, ${fmt(total)} token, ${money(d.costUsd)}`
          return (
            <div key={d.date} role="img" aria-label={label} title={label} className="group flex h-full flex-1 items-end justify-center">
              <div className="w-full max-w-9 rounded-t transition-opacity group-hover:opacity-75" style={{ height: total ? `${Math.max(2, (total / max) * 100)}%` : 0, backgroundColor: 'var(--accent)' }} />
            </div>
          )
        })}
      </div>
      <div className="mt-1 flex gap-1.5 text-[10.5px] tabular-nums" style={{ color: 'var(--muted)' }}>
        {days.map((d) => <span key={d.date} className="flex-1 text-center">{d.date.slice(8)}/{d.date.slice(5, 7)}</span>)}
      </div>
    </section>
  )
}

function UsageTable({ title, rows }: { title: string; rows: Array<UsageGroup & { name: string; hint?: string; color?: string }> }): React.JSX.Element {
  return (
    <section className="p-4 rounded-xl border glass-card" style={{ backgroundColor: 'var(--glass)', borderColor: 'var(--border)' }}>
      <h2 className="mb-2 text-sm font-semibold">{title}</h2>
      {rows.length === 0 ? (
        <p className="py-4 text-center text-xs" style={{ color: 'var(--muted)' }}>Chưa có lượt chạy nào.</p>
      ) : (
        <table className="w-full table-fixed text-xs tabular-nums">
          <thead style={{ color: 'var(--muted)' }}>
            <tr>
              <th scope="col" className="py-1 text-left font-normal">Tên</th>
              <th scope="col" className="w-14 py-1 text-right font-normal">Lượt</th>
              <th scope="col" className="w-20 py-1 text-right font-normal">Token</th>
              <th scope="col" className="w-20 py-1 text-right font-normal">Chi phí</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={`${r.provider}:${r.key}`} className="border-t" style={{ borderColor: 'var(--border)' }}>
                <td className="truncate py-1.5 pr-2" title={r.hint ?? r.name}>
                  {r.color && <span className="mr-2 inline-block h-2 w-2 rounded-full" style={{ backgroundColor: r.color }} />}
                  {r.name}
                </td>
                <td className="py-1.5 text-right">{fmt(r.turns)}</td>
                <td className="py-1.5 text-right">{short(r.inputTokens + r.outputTokens)}</td>
                <td className="py-1.5 text-right">{r.costUsd ? money(r.costUsd) : '–'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  )
}

export function UsageDashboard(): React.JSX.Element {
  const [summary, setSummary] = useState<UsageSummary | null>(null)
  const cliStatuses = useSettingsStore((s) => s.cliStatuses)
  const providerQuotas = useSettingsStore((s) => s.providerQuotas)
  const quotasLoading = useSettingsStore((s) => s.quotasLoading)
  const agyQuotaCap5h = useSettingsStore((s) => s.agyQuotaCap5h)
  const setAgyQuotaCap5h = useSettingsStore((s) => s.setAgyQuotaCap5h)
  const refreshProviderQuotas = useSettingsStore((s) => s.refreshProviderQuotas)

  const load = (forceQuotas = false): void => {
    void window.workspaceApi.getUsageSummary().then(setSummary)
    void refreshProviderQuotas(forceQuotas)
  }

  useEffect(() => {
    load(false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <div className="max-w-5xl mx-auto space-y-6">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <BarChart3 className="glass-icon w-4 h-4" style={{ color: 'var(--accent)' }} />
            <h1 className="text-base font-semibold">Thống kê</h1>
          </div>
          <button
            type="button"
            disabled={quotasLoading}
            onClick={() => load(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg border text-xs btn-ghost cursor-pointer disabled:opacity-60"
            style={{ borderColor: 'var(--border)' }}
          >
            <RefreshCw className={`w-3.5 h-3.5 ${quotasLoading ? 'animate-spin' : ''}`} />
            <span>{quotasLoading ? 'Đang cập nhật…' : 'Làm mới'}</span>
          </button>
        </div>

        {/* Live Quotas & Rate Limits */}
        <section
          className="p-4 rounded-xl border glass-card space-y-3"
          style={{ backgroundColor: 'var(--glass)', borderColor: 'var(--border)' }}
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <ShieldCheck className="w-4 h-4" style={{ color: 'var(--accent)' }} />
              <h2 className="text-sm font-semibold">Hạn mức</h2>
            </div>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
            {providerQuotas.map((q) => {
              const meta = PROVIDERS[q.provider]
              const defModel = getDefaultModelForProvider(cliStatuses, q.provider)
              return (
                <div
                  key={q.provider}
                  className="p-3.5 rounded-xl border space-y-2.5 text-xs"
                  style={{ backgroundColor: 'var(--bg)', borderColor: 'var(--border)' }}
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="w-2.5 h-2.5 rounded-full shrink-0" style={{ backgroundColor: meta.color }} />
                      <span className="font-semibold shrink-0">{meta.name}</span>
                      {q.planLabel && (
                        <span
                          className="px-2 py-0.5 rounded-full text-[10.5px] font-medium truncate max-w-[170px]"
                          style={{ backgroundColor: 'var(--accent-soft)', color: 'var(--accent)' }}
                          title={q.planLabel}
                        >
                          {q.planLabel}
                        </span>
                      )}
                    </div>
                    <span
                      className="px-1.5 py-0.5 rounded text-[10px] font-medium shrink-0 border"
                      style={{
                        borderColor: 'var(--border)',
                        color: q.source === 'live-api' ? 'var(--ok)' : 'var(--muted)'
                      }}
                    >
                      {sourceBadgeLabel(q.source)}
                    </span>
                  </div>

                  {defModel.model && (
                    <div className="text-[11px] flex items-center gap-1.5" style={{ color: 'var(--muted)' }}>
                      <span>Model mặc định CLI:</span>
                      <code className="font-mono px-1.5 py-0.2 rounded bg-subtle" style={{ color: 'var(--text)' }}>
                        {defModel.model}
                      </code>
                    </div>
                  )}

                  {q.windows.length > 0 ? (
                    <div className="space-y-2">
                      {q.windows.map((w) => {
                        const pct = Math.max(0, Math.min(100, w.usedPercent))
                        const remaining = Math.max(0, Math.round((100 - pct) * 10) / 10)
                        return (
                          <div key={w.label} className="space-y-1">
                            <div className="flex items-center justify-between text-[11px]">
                              <span className="font-medium">{w.label}</span>
                              <span className="font-mono">
                                <strong>{pct}%</strong> đã dùng · <span style={{ color: 'var(--muted)' }}>còn {remaining}%</span>
                              </span>
                            </div>
                            <div className="w-full h-2 rounded-full overflow-hidden" style={{ backgroundColor: 'var(--surface)' }}>
                              <div
                                className="h-full rounded-full transition-all"
                                style={{ width: `${Math.max(2, pct)}%`, backgroundColor: barColorFor(w) }}
                              />
                            </div>
                            {w.resetsAt && (
                              <div className="text-[10.5px]" style={{ color: 'var(--muted)' }}>
                                {formatResetTime(w.resetsAt)}
                              </div>
                            )}
                          </div>
                        )
                      })}
                    </div>
                  ) : (
                    <div className="text-[11px] py-1" style={{ color: 'var(--muted)' }}>
                      Chưa có thanh % hạn mức từ CLI.
                    </div>
                  )}

                  <div
                    className="pt-2 border-t flex items-center justify-between gap-2 text-[11px]"
                    style={{ borderColor: 'var(--border)', color: 'var(--muted)' }}
                  >
                    <span className="inline-flex items-center gap-1">
                      <Activity className="w-3 h-3" />
                      Hôm nay: <strong style={{ color: 'var(--text)' }}>{q.localStats.todayTurns}</strong> lượt ·{' '}
                      {(q.localStats.todayTokens / 1000).toFixed(1)}k tok
                    </span>
                    <span>
                      7 ngày: <strong style={{ color: 'var(--text)' }}>{q.localStats.weekTurns}</strong> lượt ·{' '}
                      {(q.localStats.weekTokens / 1000).toFixed(1)}k tok
                    </span>
                  </div>

                  {q.provider === 'agy' && (
                    <div className="flex items-center justify-between gap-2 text-[10.5px]">
                      <span style={{ color: 'var(--muted)' }}>Ngưỡng 5 giờ:</span>
                      <div className="flex items-center gap-1">
                        {[
                          { value: 500_000, label: '500K' },
                          { value: 1_000_000, label: '1M' },
                          { value: 2_000_000, label: '2M' },
                          { value: 5_000_000, label: '5M' }
                        ].map((opt) => (
                          <button
                            key={opt.value}
                            type="button"
                            onClick={() => setAgyQuotaCap5h(opt.value)}
                            className="px-1.5 py-0.5 rounded border text-[10px] font-mono cursor-pointer"
                            style={{
                              borderColor: agyQuotaCap5h === opt.value ? 'var(--accent)' : 'var(--border)',
                              backgroundColor: agyQuotaCap5h === opt.value ? 'var(--accent-soft)' : 'transparent',
                              color: agyQuotaCap5h === opt.value ? 'var(--accent)' : 'var(--muted)'
                            }}
                          >
                            {opt.label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {q.note && (
                    <div className="text-[10.5px] leading-relaxed" style={{ color: 'var(--muted)' }}>
                      {q.note}
                    </div>
                  )}
                </div>
              )
            })}

            {providerQuotas.length === 0 && (
              <div className="text-xs col-span-2 py-4 text-center" style={{ color: 'var(--muted)' }}>
                {quotasLoading ? 'Đang tải hạn mức AI…' : 'Chưa có dữ liệu hạn mức. Bấm "Làm mới" để kiểm tra.'}
              </div>
            )}
          </div>
        </section>

        <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
          {[
            { label: 'Lượt chạy', value: fmt(summary?.totalTurns ?? 0), icon: Cpu },
            { label: 'Token vào / ra', value: `${short(summary?.totalInputTokens ?? 0)} / ${short(summary?.totalOutputTokens ?? 0)}`, icon: BarChart3 },
            { label: 'Chi phí ước tính', value: money(summary?.totalCostUsd ?? 0), icon: Coins },
            { label: 'Thời gian AI chạy', value: duration(summary?.totalDurationMs ?? 0), icon: Clock }
          ].map((c) => {
            const Icon = c.icon
            return (
              <div key={c.label} className="p-4 rounded-xl border glass-card space-y-2" style={{ backgroundColor: 'var(--glass)', borderColor: 'var(--border)' }}>
                <div className="flex items-center justify-between text-xs" style={{ color: 'var(--muted)' }}>
                  <span>{c.label}</span>
                  <Icon className="w-4 h-4" style={{ color: 'var(--accent)' }} />
                </div>
                <div className="text-xl font-bold tabular-nums">{c.value}</div>
              </div>
            )
          })}
        </div>

        <DailyChart daily={summary?.daily ?? []} />

        <div className="grid gap-4 lg:grid-cols-2">
          <UsageTable title="Theo model" rows={(summary?.byModel ?? []).map((g) => ({ ...g, name: g.key || `${PROVIDERS[g.provider].shortName} (mặc định)`, color: PROVIDERS[g.provider].color }))} />
          <UsageTable title="Theo dự án" rows={(summary?.byWorkspace ?? []).map((g) => ({ ...g, name: g.key.split(/[\\/]/).filter(Boolean).pop() || g.key, hint: g.key }))} />
        </div>
      </div>
    </div>
  )
}
