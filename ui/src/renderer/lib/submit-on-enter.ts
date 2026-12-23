import type { KeyboardEvent } from 'react'

/** Enter in a dialog's text field presses that dialog's primary button (a disabled one ignores it). */
export function submitOnEnter(e: KeyboardEvent<HTMLElement>): void {
  const el = e.target
  if (e.key !== 'Enter' || e.nativeEvent.isComposing) return
  if (!(el instanceof HTMLInputElement) || el.type === 'checkbox' || el.readOnly || !e.currentTarget.contains(el)) return
  e.preventDefault()
  e.currentTarget.querySelector<HTMLButtonElement>('.glass-primary')?.click()
}
