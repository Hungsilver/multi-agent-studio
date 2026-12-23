import { useState, type MouseEvent as ReactMouseEvent } from 'react'

interface ResizeHandleProps {
  direction: 'horizontal' | 'vertical'
  onDragDelta: (deltaPx: number) => void
  onReset?: () => void
  title?: string
  dataResizeHandle?: string
  className?: string
}

/** Thanh kéo thay đổi kích thước linh hoạt cho các panel/thẻ (double-click để đặt lại). */
export function ResizeHandle({
  direction,
  onDragDelta,
  onReset,
  title,
  dataResizeHandle,
  className = ''
}: ResizeHandleProps): React.JSX.Element {
  const [dragging, setDragging] = useState(false)

  const handleMouseDown = (e: ReactMouseEvent<HTMLDivElement>): void => {
    if (e.button !== 0) return
    e.preventDefault()
    e.stopPropagation()

    let lastCoord = direction === 'horizontal' ? e.clientX : e.clientY
    setDragging(true)

    const prevUserSelect = document.body.style.userSelect
    const prevCursor = document.body.style.cursor
    document.body.style.userSelect = 'none'
    document.body.style.cursor = direction === 'horizontal' ? 'col-resize' : 'row-resize'

    const onMove = (mv: MouseEvent): void => {
      const current = direction === 'horizontal' ? mv.clientX : mv.clientY
      const delta = current - lastCoord
      if (delta !== 0) {
        lastCoord = current
        onDragDelta(delta)
      }
    }

    const onUp = (): void => {
      setDragging(false)
      document.body.style.userSelect = prevUserSelect
      document.body.style.cursor = prevCursor
      window.removeEventListener('mousemove', onMove)
      window.removeEventListener('mouseup', onUp)
    }

    window.addEventListener('mousemove', onMove)
    window.addEventListener('mouseup', onUp)
  }

  const isHoriz = direction === 'horizontal'

  return (
    <div
      role="separator"
      aria-orientation={isHoriz ? 'vertical' : 'horizontal'}
      data-resize-handle={dataResizeHandle}
      onMouseDown={handleMouseDown}
      onDoubleClick={onReset}
      title={title ?? (isHoriz ? 'Kéo để chỉnh chiều rộng (Double-click đặt lại)' : 'Kéo để chỉnh chiều cao (Double-click đặt lại)')}
      className={`shrink-0 relative flex items-center justify-center transition-colors select-none ${
        isHoriz ? 'w-1.5 cursor-col-resize' : 'h-1.5 cursor-row-resize'
      } ${className}`}
      style={{
        backgroundColor: dragging ? 'var(--accent)' : 'var(--glass-line)'
      }}
    >
      <div
        className={`rounded-full transition-opacity ${isHoriz ? 'w-0.5 h-7' : 'h-0.5 w-7'} ${
          dragging ? 'opacity-100' : 'opacity-0 hover:opacity-80'
        }`}
        style={{ backgroundColor: 'var(--accent)' }}
      />
    </div>
  )
}
