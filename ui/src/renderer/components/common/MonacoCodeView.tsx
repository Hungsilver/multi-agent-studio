import { lazy, Suspense, type ComponentProps } from 'react'
import type { MonacoCodeView as Impl } from './MonacoCodeViewImpl'

// Monaco (~3 MB) is fetched the first time an editor is shown, not at startup.
const Lazy = lazy(() => import('./MonacoCodeViewImpl').then((m) => ({ default: m.MonacoCodeView })))

export function MonacoCodeView(props: ComponentProps<typeof Impl>): React.JSX.Element {
  return (
    <Suspense fallback={<div className="h-full w-full animate-pulse" style={{ backgroundColor: 'var(--bg)' }} />}>
      <Lazy {...props} />
    </Suspense>
  )
}
