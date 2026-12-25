import { useCallback, useEffect, useState } from 'react'
import { ArrowDown, Trash2, X } from 'lucide-react'
import type { HealthProcess, JunkGroup, JunkId, StartupApp } from '@shared/types/health'
import { formatBytes } from '@shared/utils/health'
import { askConfirm } from '../../lib/confirm'
import { useSettingsStore } from '../../stores/useSettingsStore'

export const cardClass = 'rounded-xl border p-4 glass-card'
export const cardStyle = { backgroundColor: 'var(--glass)', borderColor: 'var(--border)' }
const muted = { color: 'var(--muted)' }
const message = (err: unknown): string => (err instanceof Error ? err.message : String(err))

const JUNK: Record<JunkId, { label: string; title: string }> = {
  temp: { label: 'File tạm', title: 'File trong thư mục Temp không đổi từ 7 ngày trước' },
  dumps: { label: 'Báo cáo lỗi cũ', title: 'File Windows ghi lại khi có ứng dụng bị treo' },
  packages: { label: 'Bộ đệm npm và pip', title: 'Lần cài gói sau sẽ tải lại từ mạng' },
  recycle: { label: 'Thùng rác', title: 'Xóa hẳn mọi thứ trong Thùng rác' }
}

export function CleanupSection({ onCleaned }: { onCleaned: () => void }): React.JSX.Element {
  const showToast = useSettingsStore((s) => s.showToast)
  const [groups, setGroups] = useState<JunkGroup[] | null>(null)
  // Thùng rác và bộ đệm có thể còn cần: để người dùng tự chọn
  const [picked, setPicked] = useState<Set<JunkId>>(() => new Set<JunkId>(['temp', 'dumps']))
  const [cleaning, setCleaning] = useState(false)

  const scan = useCallback(() => window.workspaceApi.scanJunk().then(setGroups).catch((e) => showToast(message(e), 'err')), [showToast])
  useEffect(() => void scan(), [scan])

  const chosen = (groups ?? []).filter((g) => picked.has(g.id) && g.files > 0)
  const total = chosen.reduce((n, g) => n + g.bytes, 0)

  const clean = async (): Promise<void> => {
    const names = chosen.map((g) => JUNK[g.id].label.toLowerCase()).join(', ')
    if (!(await askConfirm(`Xóa hẳn ${formatBytes(total)}: ${names}? Không khôi phục được.`, { danger: true, confirmLabel: 'Xóa' }))) return
    setCleaning(true)
    try {
      const r = await window.workspaceApi.cleanJunk(chosen.map((g) => g.id))
      showToast(`Đã giải phóng ${formatBytes(r.bytes)}${r.skipped ? `, bỏ qua ${r.skipped.toLocaleString('vi-VN')} file đang dùng` : ''}`, 'ok')
      await scan()
      onCleaned()
    } catch (err) {
      showToast(message(err), 'err')
    } finally {
      setCleaning(false)
    }
  }

  return (
    <section className={cardClass} style={cardStyle}>
      <div className="mb-2 flex items-center justify-between gap-2">
        <h2 className="text-sm font-semibold">Dọn dẹp</h2>
        <button type="button" disabled={cleaning || chosen.length === 0} onClick={() => void clean()}
          className="flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold text-white glass-primary cursor-pointer disabled:cursor-not-allowed disabled:opacity-40" style={{ backgroundColor: 'var(--accent-fill)' }}>
          <Trash2 className="h-3.5 w-3.5" />
          {cleaning ? 'Đang dọn…' : chosen.length ? `Dọn ${formatBytes(total)}` : 'Dọn'}
        </button>
      </div>
      {!groups && <p className="py-2 text-xs" style={muted}>Đang tính dung lượng…</p>}
      {groups?.map((g) => (
        <label key={g.id} title={JUNK[g.id].title} className="flex items-center gap-2.5 py-1.5 text-xs cursor-pointer">
          <input
            type="checkbox"
            checked={picked.has(g.id) && g.files > 0}
            disabled={g.files === 0 || cleaning}
            onChange={() => setPicked((p) => {
              const next = new Set(p)
              if (!next.delete(g.id)) next.add(g.id)
              return next
            })}
          />
          <span className="flex-1">{JUNK[g.id].label}</span>
          <span className="tabular-nums" style={muted}>{g.files ? formatBytes(g.bytes) : 'trống'}</span>
        </label>
      ))}
    </section>
  )
}

type Sort = 'memory' | 'cpu'

export function ProcessSection({ processes, sort, onSort, onEnded }: { processes: HealthProcess[]; sort: Sort; onSort: (s: Sort) => void; onEnded: () => void }): React.JSX.Element {
  const showToast = useSettingsStore((s) => s.showToast)
  // Đang trỏ chuột thì giữ nguyên thứ tự dòng, để không bấm nhầm ứng dụng vừa nhảy vào chỗ đó
  const [held, setHeld] = useState<HealthProcess[] | null>(null)
  const ranked = [...processes].sort((a, b) => b[sort] - a[sort]).slice(0, 10)
  const shown = held ? held.map((h) => processes.find((p) => p.name === h.name) ?? h) : ranked

  const end = async (p: HealthProcess): Promise<void> => {
    if (!(await askConfirm(`Kết thúc ${p.name}? Việc chưa lưu trong ứng dụng này sẽ mất.`, { danger: true, confirmLabel: 'Kết thúc' }))) return
    try {
      await window.workspaceApi.endProcesses(p.name, p.pids)
      showToast(`Đã kết thúc ${p.name}`, 'ok')
    } catch (err) {
      showToast(message(err), 'err')
    }
    setHeld(null)
    onEnded()
  }

  const header = (key: Sort, label: string): React.JSX.Element => (
    <th scope="col" aria-sort={sort === key ? 'descending' : undefined} className="w-24 py-1 text-right font-normal">
      <button type="button" onClick={() => { setHeld(null); onSort(key) }} className="inline-flex items-center gap-1 cursor-pointer" style={sort === key ? { color: 'var(--accent)' } : undefined}>
        {sort === key && <ArrowDown className="h-3 w-3" />}{label}
      </button>
    </th>
  )

  return (
    <section className={cardClass} style={cardStyle}>
      <h2 className="mb-2 text-sm font-semibold">Ứng dụng tốn tài nguyên nhất</h2>
      <table className="w-full table-fixed text-xs tabular-nums">
        <thead style={muted}>
          <tr>
            <th scope="col" className="py-1 text-left font-normal">Tên</th>
            {header('cpu', 'CPU')}
            {header('memory', 'RAM')}
            <th className="w-12" aria-label="Kết thúc" />
          </tr>
        </thead>
        <tbody onMouseEnter={() => setHeld(ranked)} onMouseLeave={() => setHeld(null)}>
          {shown.map((p) => (
            <tr key={p.name} className="group border-t" style={{ borderColor: 'var(--border)' }}>
              <td className="truncate py-1" title={`${p.name}, ${p.pids.length} tiến trình`}>
                {p.name}{p.pids.length > 1 && <span style={muted}> × {p.pids.length}</span>}
              </td>
              <td className="py-1 text-right">{p.cpu.toLocaleString('vi-VN', { maximumFractionDigits: 1 })}%</td>
              <td className="py-1 text-right">{formatBytes(p.memory)}</td>
              <td className="h-8 py-1 text-right">
                {!p.protected && (
                  <button type="button" title="Kết thúc" aria-label={`Kết thúc ${p.name}`} onClick={() => void end(p)} className="btn-ghost rounded p-1 opacity-50 cursor-pointer focus-visible:opacity-100 group-hover:opacity-100">
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  )
}

/** `electron.app.Notion` → `Notion`, `MicrosoftEdgeAutoLaunch_98769996E2…` → `MicrosoftEdgeAutoLaunch` */
const startupName = (name: string): string => name.replace(/^electron\.app\.|_[0-9A-F]{16,}$|\.lnk$/gi, '')

export function StartupSection(): React.JSX.Element {
  const showToast = useSettingsStore((s) => s.showToast)
  const [apps, setApps] = useState<StartupApp[] | null>(null)
  const load = useCallback(() => window.workspaceApi.listStartupApps().then(setApps).catch((e) => showToast(message(e), 'err')), [showToast])
  useEffect(() => void load(), [load])

  const toggle = async (a: StartupApp): Promise<void> => {
    try {
      await window.workspaceApi.setStartupApp(a.source, a.name, !a.enabled)
    } catch (err) {
      showToast(message(err), 'err')
    }
    await load()
  }

  return (
    <section className={cardClass} style={cardStyle}>
      <h2 className="mb-2 text-sm font-semibold">Khởi động cùng Windows</h2>
      {apps?.length === 0 && <p className="py-2 text-xs" style={muted}>Không có ứng dụng nào.</p>}
      <ul className="grid gap-x-8 md:grid-cols-2">
        {apps?.map((a) => (
          <li key={`${a.source}:${a.name}`} className="flex items-center gap-3 border-t py-2 text-xs" style={{ borderColor: 'var(--border)' }}>
            <span className="min-w-0 flex-1 truncate" title={a.command} style={a.enabled ? undefined : muted}>{startupName(a.name)}</span>
            <button type="button" role="switch" aria-checked={a.enabled} aria-label={startupName(a.name)} onClick={() => void toggle(a)}
              className="relative h-5 w-9 shrink-0 rounded-full border cursor-pointer transition-colors" style={{ backgroundColor: a.enabled ? 'var(--accent-fill)' : 'var(--bg)', borderColor: a.enabled ? 'var(--accent-fill)' : 'var(--border)' }}>
              <span className="absolute top-0.5 h-3.5 w-3.5 rounded-full transition-[left]" style={{ left: a.enabled ? 18 : 2, backgroundColor: a.enabled ? '#fff' : 'var(--muted)' }} />
            </button>
          </li>
        ))}
      </ul>
    </section>
  )
}
