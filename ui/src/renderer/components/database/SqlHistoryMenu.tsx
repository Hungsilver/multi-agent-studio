import { useEffect, useRef, useState } from 'react'
import { History, Trash2 } from 'lucide-react'
import { matchesWords } from '@shared/utils/fold'
import { clearSqlHistory, readSqlHistory, type SqlHistoryEntry } from './sql-history'

export function SqlHistoryMenu({ className, onPick }: { className: string; onPick: (sql: string) => void }): React.JSX.Element {
  const [entries, setEntries] = useState<SqlHistoryEntry[] | null>(null)
  const [query, setQuery] = useState('')
  const box = useRef<HTMLDivElement | null>(null)
  const open = entries !== null
  const close = (): void => setEntries(null)

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent): void => { if (!box.current?.contains(e.target as Node)) close() }
    const onKey = (e: KeyboardEvent): void => { if (e.key === 'Escape') close() }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  const shown = (entries ?? []).filter((e) => !query.trim() || matchesWords(`${e.sql} ${e.target}`, query.trim()))

  return (
    <div ref={box} className="relative">
      <button type="button" className={className} aria-expanded={open} title="SQL đã chạy"
        onClick={() => { setQuery(''); setEntries(open ? null : readSqlHistory()) }}>
        <History className="h-3.5 w-3.5" aria-hidden="true" />Lịch sử
      </button>
      {open && (
        <div role="dialog" aria-label="Lịch sử SQL" className="glass-panel absolute right-0 top-full z-40 mt-1 flex max-h-96 w-[460px] max-w-[70vw] flex-col rounded-xl p-1.5 text-xs">
          <div className="flex items-center gap-1 pb-1">
            <input autoFocus value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Tìm trong lịch sử…" aria-label="Tìm trong lịch sử"
              className="min-w-0 flex-1 rounded border border-[var(--border)] bg-[var(--bg)] px-2 py-1.5 outline-none focus:border-[var(--accent)]" />
            {(entries?.length ?? 0) > 0 && (
              <button type="button" className="btn-ghost rounded p-1.5 text-[var(--muted)]" aria-label="Xóa lịch sử" title="Xóa lịch sử" onClick={() => { clearSqlHistory(); setEntries([]) }}>
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            )}
          </div>
          <div className="min-h-0 overflow-y-auto">
            {shown.length === 0 && <p className="px-2 py-4 text-center text-[var(--muted)]">{query ? 'Không có câu lệnh khớp.' : 'Chưa chạy câu lệnh nào.'}</p>}
            {shown.map((e) => (
              <button key={`${e.at}${e.target}`} type="button" className="btn-ghost block w-full rounded-lg px-2 py-1.5 text-left" title={e.sql} onClick={() => { onPick(e.sql); close() }}>
                <span className="line-clamp-2 whitespace-pre-wrap break-words font-mono text-[11.5px]">{e.sql}</span>
                <span className="mt-0.5 flex justify-between gap-3 text-[10.5px] text-[var(--muted)]">
                  <span className="truncate">{e.target}</span>
                  <span className="shrink-0">{new Date(e.at).toLocaleString('vi-VN', { dateStyle: 'short', timeStyle: 'short' })}</span>
                </span>
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  )
}
