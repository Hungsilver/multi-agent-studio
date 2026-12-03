import { lazy, Suspense, type ComponentProps } from 'react'
import type { MonacoDiffView as Impl } from './MonacoDiffViewImpl'

// Monaco (~3 MB) is fetched the first time an editor is shown, not at startup.
const Lazy = lazy(() => import('./MonacoDiffViewImpl').then((m) => ({ default: m.MonacoDiffView })))

export function MonacoDiffView(props: ComponentProps<typeof Impl>): React.JSX.Element {
  return (
    <Suspense fallback={<div className="h-full w-full animate-pulse" style={{ backgroundColor: 'var(--bg)' }} />}>
      <Lazy {...props} />
    </Suspense>
  )
}
