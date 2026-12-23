import { createRoot } from 'react-dom/client'

let open = false

/** In-app replacement for window.confirm. One question at a time: a second call answers "no". */
export async function askConfirm(message: string, opts: { confirmLabel?: string; danger?: boolean } = {}): Promise<boolean> {
  if (open) return false
  open = true
  try {
    const { ConfirmDialog } = await import('../components/git/GitDialogs')
    const host = document.body.appendChild(document.createElement('div'))
    const root = createRoot(host)
    const before = document.activeElement
    try {
      return await new Promise<boolean>((resolve) => {
        root.render(
          <ConfirmDialog title="Xác nhận" message={message} {...opts} onConfirm={() => resolve(true)} onClose={() => resolve(false)} />
        )
      })
    } finally {
      root.unmount()
      host.remove()
      if (before instanceof HTMLElement) before.focus()
    }
  } finally {
    open = false
  }
}
