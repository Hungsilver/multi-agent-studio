import { useEffect, useRef, useState } from 'react'
import { AlertTriangle, CheckCircle2, ChevronRight, HeartPulse, RefreshCw, XCircle } from 'lucide-react'
import { driveLevel, formatBytes, healthRows, type HealthFix, type HealthLevel } from '@shared/utils/health'
import { HISTORY, SAMPLE_MS, useHealthStore } from '../../stores/useHealthStore'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { FolderSizes } from './FolderSizes'
import { cardClass, cardStyle, CleanupSection, ProcessSection, StartupSection } from './HealthSections'

const LEVEL_COLOR: Record<HealthLevel, string> = { ok: 'var(--ok)', warn: 'var(--warn)', err: 'var(--err)' }
const LEVEL_ICON = { ok: CheckCircle2, warn: AlertTriangle, err: XCircle }
const LEVEL_NAME: Record<HealthLevel, string> = { ok: 'Tốt', warn: 'Nên xem', err: 'Cần xử lý' }

function LevelIcon({ level, className }: { level: HealthLevel; className: string }): React.JSX.Element {
  const Icon = LEVEL_ICON[level]
  return <Icon className={`${className} shrink-0`} style={{ color: LEVEL_COLOR[level] }} aria-label={LEVEL_NAME[level]} />
}

/** Biểu đồ 2 phút gần nhất; rê chuột để xem từng thời điểm. */
function LiveTile({ label, value, points, max, format }: { label: string; value: string; points: number[]; max: number; format: (n: number) => string }): React.JSX.Element {
  const [hover, setHover] = useState<number | null>(null)
  const offset = HISTORY - points.length
  const x = (i: number): number => ((i + offset) / (HISTORY - 1)) * 100
  const y = (v: number): number => 38 - (Math.min(v, max) / max) * 36
  const line = points.map((v, i) => `${x(i)},${y(v)}`).join(' ')
  const at = hover !== null && hover >= offset ? hover - offset : null
  const ago = at === null ? 0 : ((points.length - 1 - at) * SAMPLE_MS) / 1000
  return (
    <section className={cardClass} style={cardStyle} aria-label={label}>
      <div className="flex items-baseline justify-between gap-2">
        <h2 className="text-xs" style={{ color: 'var(--muted)' }}>{label}</h2>
        {at !== null && <span className="text-[11px] tabular-nums" style={{ color: 'var(--muted)' }}>{ago === 0 ? 'hiện tại' : `${ago} giây trước`}</span>}
      </div>
      <p className="mt-1 truncate text-base font-semibold lg:text-xl">{at !== null ? format(points[at]) : value}</p>
      <div
        className="relative mt-2 h-12"
        onMouseMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect()
          setHover(Math.max(0, Math.min(HISTORY - 1, Math.round(((e.clientX - r.left) / r.width) * (HISTORY - 1)))))
        }}
        onMouseLeave={() => setHover(null)}
      >
        <svg viewBox="0 0 100 40" preserveAspectRatio="none" className="h-full w-full" aria-hidden="true">
          <line x1="0" x2="100" y1="39" y2="39" stroke="var(--border)" vectorEffect="non-scaling-stroke" />
          {points.length > 1 && (
            <>
              <polygon points={`${x(0)},39 ${line} 100,39`} fill="var(--accent-soft)" />
              <polyline points={line} fill="none" stroke="var(--accent)" strokeWidth="2" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
            </>
          )}
          {at !== null && <line x1={x(at)} x2={x(at)} y1="0" y2="39" stroke="var(--muted)" vectorEffect="non-scaling-stroke" />}
        </svg>
      </div>
    </section>
  )
}

export function HealthDashboard(): React.JSX.Element {
  const { snapshot, history, checks, checksError, checksLoading, sample, loadChecks } = useHealthStore()
  const showToast = useSettingsStore((s) => s.showToast)
  const [scanKey, setScanKey] = useState(0)
  const [folder, setFolder] = useState<string | null>(null)
  const [sort, setSort] = useState<'cpu' | 'memory'>('memory')
  const processes = useRef<HTMLDivElement>(null)

  useEffect(() => {
    void sample(true)
    void loadChecks()
    // Cửa sổ thu nhỏ thì ngừng đo để không tốn pin
    const t = setInterval(() => { if (!document.hidden) void sample(true) }, SAMPLE_MS)
    return () => {
      clearInterval(t)
      useHealthStore.setState({ history: [] })
    }
  }, [sample, loadChecks])

  const rows = healthRows(snapshot, checks, history.map((h) => h.cpu))
  const problems = rows.filter((r) => r.level !== 'ok')
  const worst = problems[0]?.level ?? 'ok'
  const maxNet = Math.max(100 * 1024, ...history.map((h) => h.net))
  const last = history[history.length - 1]
  const pct = (n: number): string => `${Math.round(n)}%`

  const openFix = (fix: HealthFix): void => {
    if ('drive' in fix) setFolder(`${fix.drive}\\`)
    else if ('sort' in fix) {
      setSort(fix.sort)
      processes.current?.scrollIntoView({ block: 'start', behavior: 'smooth' })
    } else void window.workspaceApi.openWindowsSettings(fix.page).catch((e: Error) => showToast(e.message, 'err'))
  }

  const refresh = (): void => {
    void sample(true)
    void loadChecks(true)
    setScanKey((k) => k + 1)
  }

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <div className="mx-auto max-w-5xl space-y-5">
        <header className="flex items-center gap-3">
          {snapshot && checks ? <LevelIcon level={worst} className="h-9 w-9" /> : <HeartPulse className="h-9 w-9 shrink-0" style={{ color: 'var(--accent)' }} />}
          <div className="min-w-0 flex-1">
            <h1 className="text-lg font-semibold" aria-live="polite">
              {problems.length > 0 ? `${problems.length} việc cần xem` : checks ? 'Máy đang khỏe' : checksLoading ? 'Đang kiểm tra máy…' : 'Sức khỏe máy tính'}
            </h1>
            {snapshot && <p className="truncate text-xs" style={{ color: 'var(--muted)' }}>{snapshot.cpuName} · {formatBytes(snapshot.memTotal)} RAM</p>}
          </div>
          <button type="button" onClick={refresh} disabled={checksLoading} className="btn-ghost flex items-center gap-2 rounded-lg border px-3 py-1.5 text-xs cursor-pointer disabled:opacity-60">
            <RefreshCw className={`h-3.5 w-3.5 ${checksLoading ? 'animate-spin' : ''}`} />
            Kiểm tra lại
          </button>
        </header>

        <div className="grid gap-4 md:grid-cols-3">
          <LiveTile label="CPU" value={last ? pct(last.cpu) : '…'} points={history.map((h) => h.cpu)} max={100} format={pct} />
          <LiveTile label="RAM" value={snapshot ? `${pct((snapshot.memUsed / snapshot.memTotal) * 100)} · ${formatBytes(snapshot.memUsed)}` : '…'} points={history.map((h) => h.mem)} max={100} format={pct} />
          <LiveTile
            label="Mạng"
            value={snapshot?.netDown != null ? `↓ ${formatBytes(snapshot.netDown)}/s  ↑ ${formatBytes(snapshot.netUp ?? 0)}/s` : '…'}
            points={history.map((h) => h.net)}
            max={maxNet}
            format={(n) => `${formatBytes(n)}/s`}
          />
        </div>

        <div className="grid items-start gap-4 lg:grid-cols-2">
          <section className={cardClass} style={cardStyle}>
            <h2 className="mb-1 text-sm font-semibold">Tình trạng</h2>
            <ul>
              {rows.map((r) => (
                <li key={r.id} className="flex min-h-9 items-center gap-2.5 border-t py-1.5 text-xs first:border-t-0" style={{ borderColor: 'var(--border)' }}>
                  <LevelIcon level={r.level} className="h-4 w-4" />
                  <span className={r.level === 'ok' ? 'shrink-0' : 'shrink-0 font-semibold'}>{r.label}</span>
                  <span className="min-w-0 flex-1 truncate text-right" style={{ color: 'var(--muted)' }} title={r.value}>{r.value}</span>
                  {r.fix && (
                    <button type="button" aria-label={`Xử lý: ${r.label}`} className="btn-ghost shrink-0 rounded-md border px-2 py-1 cursor-pointer" onClick={() => openFix(r.fix!)}>
                      {'page' in r.fix ? 'Mở cài đặt' : 'Xem'}
                    </button>
                  )}
                </li>
              ))}
            </ul>
            {checksLoading && !checks && <p className="py-2 text-xs" style={{ color: 'var(--muted)' }}>Đang hỏi Windows…</p>}
            {checksError && <p role="alert" className="py-2 text-xs" style={{ color: 'var(--err)' }}>{checksError}</p>}
          </section>

          <div className="space-y-4">
            <section className={cardClass} style={cardStyle}>
              <h2 className="mb-3 text-sm font-semibold">Ổ đĩa</h2>
              <ul className="-mx-2 space-y-1">
                {snapshot?.drives.map((d) => {
                  const used = ((d.total - d.free) / d.total) * 100
                  const level = driveLevel(d)
                  return (
                    <li key={d.mount}>
                      <button type="button" title={`Xem thứ chiếm chỗ trên ổ ${d.mount}`} onClick={() => setFolder(`${d.mount}\\`)} className="btn-ghost block w-full rounded-lg px-2 py-1.5 text-left text-xs cursor-pointer">
                        <div className="mb-1.5 flex justify-between gap-2">
                          <span className="truncate font-medium">{d.mount} {d.name}</span>
                          <span className="flex shrink-0 items-center gap-1 tabular-nums" style={{ color: 'var(--muted)' }}>còn {formatBytes(d.free)} / {formatBytes(d.total)}<ChevronRight className="h-3.5 w-3.5" /></span>
                        </div>
                        <div role="meter" aria-label={`Ổ ${d.mount} đã dùng`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(used)} title={`Đã dùng ${pct(used)}`}
                          className="h-2 overflow-hidden rounded-full" style={{ backgroundColor: 'var(--accent-soft)' }}>
                          <div className="h-full rounded-full" style={{ width: `${used}%`, backgroundColor: level === 'ok' ? 'var(--accent)' : LEVEL_COLOR[level] }} />
                        </div>
                      </button>
                    </li>
                  )
                })}
              </ul>
            </section>
            <CleanupSection key={scanKey} onCleaned={() => void sample(true)} />
          </div>
        </div>

        {folder && <FolderSizes path={folder} onOpen={setFolder} onClose={() => setFolder(null)} />}

        <div ref={processes} className="scroll-mt-4">
          <ProcessSection processes={snapshot?.processes ?? []} sort={sort} onSort={setSort} onEnded={() => void sample(true)} />
        </div>
        <StartupSection key={`s${scanKey}`} />
      </div>
    </div>
  )
}
