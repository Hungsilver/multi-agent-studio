import { useEffect } from 'react'
import { X } from 'lucide-react'
import { useSettingsStore } from '../../stores/useSettingsStore'

const GROUPS: Array<{ title: string; keys: Array<[keys: string, what: string]> }> = [
  {
    title: 'Chung',
    keys: [
      ['Ctrl K', 'Tìm lệnh, phiên, nội dung chat và file'],
      ['Ctrl /', 'Bảng phím tắt'],
      ['Ctrl B', 'Ẩn hoặc hiện danh sách phiên'],
      ['Ctrl Alt B', 'Ẩn hoặc hiện thanh điều hướng'],
      ['Ctrl \\', 'Ẩn hoặc hiện Inspector']
    ]
  },
  {
    title: 'Phiên',
    keys: [
      ['Ctrl T', 'Phiên mới trong dự án hiện tại'],
      ['Ctrl Shift T', 'Mở lại tab vừa đóng'],
      ['Ctrl W', 'Đóng tab hoặc khung chia'],
      ['Ctrl Tab', 'Sang khung kế tiếp'],
      ['Ctrl 1…3', 'Tới khung theo số']
    ]
  },
  {
    title: 'Ô chat',
    keys: [
      ['Enter', 'Gửi, hoặc xếp hàng khi AI đang chạy'],
      ['Shift Enter', 'Xuống dòng'],
      ['@', 'Đính kèm file hoặc diff'],
      ['/', 'Skill và câu lệnh mẫu'],
      ['Ctrl V', 'Dán ảnh']
    ]
  },
  {
    title: 'Soạn thảo',
    keys: [
      ['Ctrl S', 'Lưu file đang mở'],
      ['Ctrl Enter', 'Chạy SQL']
    ]
  }
]

export function ShortcutHelp(): React.JSX.Element | null {
  const open = useSettingsStore((s) => s.shortcutsOpen)

  useEffect(() => {
    const setOpen = (shortcutsOpen: boolean): void => useSettingsStore.setState({ shortcutsOpen })
    const onKey = (e: KeyboardEvent): void => {
      if ((e.ctrlKey || e.metaKey) && e.key === '/') {
        e.preventDefault()
        setOpen(!useSettingsStore.getState().shortcutsOpen)
      } else if (e.key === 'Escape') setOpen(false)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  if (!open) return null
  const close = (): void => useSettingsStore.setState({ shortcutsOpen: false })

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center glass-scrim p-6" onClick={close}>
      <div role="dialog" aria-modal="true" aria-label="Phím tắt" className="w-[720px] max-w-full max-h-full overflow-y-auto rounded-2xl glass-panel p-5" onClick={(e) => e.stopPropagation()}>
        <div className="mb-4 flex items-center justify-between">
          <h2 className="text-sm font-semibold">Phím tắt</h2>
          <button autoFocus type="button" className="btn-ghost rounded p-1 cursor-pointer" aria-label="Đóng" onClick={close}>
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="grid gap-x-8 gap-y-5 sm:grid-cols-2">
          {GROUPS.map((g) => (
            <section key={g.title}>
              <h3 className="mb-1.5 text-xs font-semibold" style={{ color: 'var(--accent)' }}>{g.title}</h3>
              <dl className="space-y-1.5 text-xs">
                {g.keys.map(([keys, what]) => (
                  <div key={keys} className="flex items-center justify-between gap-4">
                    <dt style={{ color: 'var(--muted)' }}>{what}</dt>
                    <dd className="flex shrink-0 gap-1">
                      {keys.split(' ').map((k) => (
                        <kbd key={k} className="rounded border bg-subtle px-1.5 py-0.5 font-mono text-[10.5px]">{k}</kbd>
                      ))}
                    </dd>
                  </div>
                ))}
              </dl>
            </section>
          ))}
        </div>
      </div>
    </div>
  )
}
