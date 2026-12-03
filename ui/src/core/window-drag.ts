/**
 * Frameless window dragging for Tauri. Keeps the existing `.app-drag` /
 * `.app-no-drag` classes from the Electron build working: press on a drag
 * area moves the window, double-click toggles maximize.
 */
const INTERACTIVE = '.app-no-drag, button, input, textarea, select, a, [role="button"], [contenteditable="true"]'

export async function installWindowDrag(): Promise<void> {
  const { getCurrentWindow } = await import('@tauri-apps/api/window')
  const win = getCurrentWindow()
  document.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return
    const target = e.target as HTMLElement | null
    if (!target?.closest('.app-drag') || target.closest(INTERACTIVE)) return
    e.preventDefault()
    if (e.detail === 2) void win.toggleMaximize()
    else void win.startDragging()
  })
}
