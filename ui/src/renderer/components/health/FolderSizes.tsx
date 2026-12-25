import { useEffect, useRef, useState } from 'react'
import { ChevronRight, File, Folder, FolderOpen, Loader2, RefreshCw, X } from 'lucide-react'
import type { FolderSizes as Sizes } from '@shared/types/health'
import { folderCrumbs, formatBytes } from '@shared/utils/health'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { cardClass, cardStyle } from './HealthSections'

const POLL_MS = 400
const SHOWN = 15
const muted = { color: 'var(--muted)' }

/** Thư mục đã đo xong thì quay lại là thấy ngay, khỏi đo lại. */
const measured = new Map<string, Sizes>()

export function FolderSizes({ path, onOpen, onClose }: { path: string; onOpen: (path: string) => void; onClose: () => void }): React.JSX.Element {
  const showToast = useSettingsStore((s) => s.showToast)
  const [sizes, setSizes] = useState<Sizes | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [run, setRun] = useState(0)
  const section = useRef<HTMLElement>(null)

  // Chrome mới trả về Promise ở đây, effect không được trả lại nó
  useEffect(() => { void section.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }) }, [])

  useEffect(() => {
    const known = measured.get(path)
    setSizes(known ?? null)
    setError(null)
    if (known) return
    let live = true
    let timer = 0
    const poll = async (restart: boolean): Promise<void> => {
      try {
        const next = await window.workspaceApi.getFolderSizes(path, restart)
        if (!live) return
        setSizes(next)
        if (next.done) measured.set(path, next)
        else timer = window.setTimeout(() => void poll(false), POLL_MS)
      } catch (err) {
        if (live) setError(err instanceof Error ? err.message : String(err))
      }
    }
    void poll(true)
    return () => {
      live = false
      clearTimeout(timer)
      void window.workspaceApi.stopFolderScan()
    }
  }, [path, run])

  const crumbs = folderCrumbs(path)
  const max = Math.max(1, sizes?.entries[0]?.bytes ?? 1)
  const shown = sizes?.entries.filter((e) => e.bytes > 0).slice(0, SHOWN) ?? []

  return (
    <section ref={section} className={cardClass} style={cardStyle} aria-label={`Dung lượng trong ${path}`}>
      <div className="mb-3 flex items-center gap-2">
        <nav aria-label="Đường dẫn" className="flex min-w-0 flex-1 flex-wrap items-center gap-0.5 text-sm">
          {crumbs.map((c, i) => (
            <span key={c.path} className="flex min-w-0 items-center gap-0.5">
              {i > 0 && <ChevronRight className="h-3.5 w-3.5 shrink-0" style={muted} />}
              {i === crumbs.length - 1 ? (
                <span className="truncate px-1 font-semibold" aria-current="page">{c.name}</span>
              ) : (
                <button type="button" className="btn-ghost truncate rounded px-1 cursor-pointer" style={muted} onClick={() => onOpen(c.path)}>{c.name}</button>
              )}
            </span>
          ))}
        </nav>
        {sizes && (
          <span className="flex shrink-0 items-center gap-1.5 text-xs tabular-nums" style={muted}>
            {!sizes.done && <Loader2 className="h-3.5 w-3.5 animate-spin" aria-label="Đang đo" />}
            {formatBytes(sizes.total)}
          </span>
        )}
        <button type="button" title="Đo lại" aria-label="Đo lại" className="btn-ghost rounded p-1 cursor-pointer" onClick={() => { measured.delete(path); setRun((n) => n + 1) }}>
          <RefreshCw className="h-3.5 w-3.5" />
        </button>
        <button type="button" title="Đóng" aria-label="Đóng" className="btn-ghost rounded p-1 cursor-pointer" onClick={onClose}>
          <X className="h-4 w-4" />
        </button>
      </div>

      {error && <p role="alert" className="py-2 text-xs" style={{ color: 'var(--err)' }}>{error}</p>}
      {sizes?.done && shown.length === 0 && <p className="py-2 text-xs" style={muted}>Thư mục trống.</p>}
      <ul className="text-xs">
        {shown.map((e) => {
          const Icon = e.isDir ? Folder : File
          const row = (
            <>
              <Icon className="h-4 w-4 shrink-0" style={{ color: e.isDir ? 'var(--accent)' : 'var(--muted)' }} />
              <span className="w-2/5 min-w-0 truncate text-left">{e.name}</span>
              <span className="h-2 min-w-0 flex-1">
                <span className="block h-full rounded-r" style={{ width: `${Math.max(0.5, (e.bytes / max) * 100)}%`, backgroundColor: 'var(--accent)' }} />
              </span>
              <span className="w-16 shrink-0 text-right tabular-nums">{formatBytes(e.bytes)}</span>
            </>
          )
          return (
            <li key={e.path} className="group flex items-center gap-1" title={e.path}>
              {e.isDir ? (
                <button type="button" onClick={() => onOpen(e.path)} className="btn-ghost flex min-w-0 flex-1 items-center gap-2.5 rounded-lg px-2 py-1.5 cursor-pointer">{row}</button>
              ) : (
                <div className="flex min-w-0 flex-1 items-center gap-2.5 px-2 py-1.5">{row}</div>
              )}
              <button type="button" title="Mở trong Explorer" aria-label={`Mở ${e.name} trong Explorer`}
                onClick={() => void window.workspaceApi.openInExplorer(e.path).catch((err: Error) => showToast(err.message, 'err'))}
                className="btn-ghost rounded p-1 opacity-50 cursor-pointer focus-visible:opacity-100 group-hover:opacity-100">
                <FolderOpen className="h-3.5 w-3.5" />
              </button>
            </li>
          )
        })}
      </ul>
      {sizes?.done && sizes.denied > 0 && <p className="mt-2 text-[11px]" style={muted}>{sizes.denied.toLocaleString('vi-VN')} thư mục Windows không cho đọc nên chưa tính.</p>}
    </section>
  )
}
