import { Plus, Trash2, Trophy } from 'lucide-react'
import { askConfirm } from '../../lib/confirm'
import { useAiStore } from '../../stores/useAiStore'
import { useCompareStore, type Comparison } from '../../stores/useCompareStore'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { CompareForm } from './CompareForm'
import { CompareResult } from './CompareResult'

export function CompareWorkspace(): React.JSX.Element {
  const { comparisons, activeId, setActive, remove } = useCompareStore()
  const sessions = useAiStore((s) => s.sessions)
  const showToast = useSettingsStore((s) => s.showToast)
  const active = comparisons.find((c) => c.id === activeId)
  const isRunning = (c: Comparison): boolean => sessions.some((s) => c.sessionIds.includes(s.id) && s.status === 'running')

  const handleRemove = async (c: Comparison): Promise<void> => {
    if (isRunning(c)) return showToast('Hãy dừng các AI trước khi xóa', 'err')
    const losing = c.mode === 'edit' && !c.cleaned ? ' Code chưa gộp của các AI sẽ mất.' : ''
    if (!(await askConfirm(`Xóa lần so sánh này cùng ${c.sessionIds.length} phiên chat?${losing}`, { danger: true, confirmLabel: 'Xóa' }))) return
    await remove(c.id).catch((err) => showToast(err instanceof Error ? err.message : String(err), 'err'))
  }

  return (
    <div className="flex min-h-0 flex-1">
      {comparisons.length > 0 && (
        <aside aria-label="Các lần so sánh" className="flex w-60 shrink-0 flex-col border-r" style={{ backgroundColor: 'var(--glass)', borderColor: 'var(--border)' }}>
          <div className="p-2.5">
            <button
              type="button"
              onClick={() => setActive(null)}
              className="btn-ghost flex w-full items-center justify-center gap-1.5 rounded-lg border px-2 py-1.5 text-xs font-medium cursor-pointer"
              style={active ? undefined : { borderColor: 'var(--accent)', color: 'var(--accent)' }}
            >
              <Plus className="w-3.5 h-3.5" />
              So sánh mới
            </button>
          </div>
          <ul className="min-h-0 flex-1 space-y-0.5 overflow-y-auto px-2 pb-2">
            {comparisons.map((c) => (
              <li key={c.id} className="group relative">
                <button
                  type="button"
                  aria-current={c.id === activeId ? 'true' : undefined}
                  onClick={() => setActive(c.id)}
                  className="btn-ghost w-full rounded-lg py-1.5 pl-2.5 pr-7 text-left text-xs cursor-pointer"
                  style={c.id === activeId ? { backgroundColor: 'var(--sel)' } : undefined}
                >
                  <span className="block truncate" title={c.prompt}>{c.prompt.split('\n')[0]}</span>
                  <span className="mt-0.5 flex items-center gap-1.5 text-[10.5px]" style={{ color: 'var(--muted)' }}>
                    {isRunning(c) && <span className="h-2 w-2 animate-pulse rounded-full" style={{ backgroundColor: 'var(--ok)' }} />}
                    {c.winnerId && <Trophy className="w-3 h-3" style={{ color: 'var(--ok)' }} />}
                    {new Date(c.createdAt).toLocaleString('vi-VN', { dateStyle: 'short', timeStyle: 'short' })}
                  </span>
                </button>
                <button
                  type="button"
                  aria-label="Xóa lần so sánh"
                  title="Xóa"
                  onClick={() => void handleRemove(c)}
                  className="btn-ghost absolute right-1 top-1.5 rounded p-1 opacity-0 cursor-pointer focus-visible:opacity-100 group-hover:opacity-100"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </li>
            ))}
          </ul>
        </aside>
      )}
      {active ? <CompareResult key={active.id} comparison={active} /> : <CompareForm />}
    </div>
  )
}
