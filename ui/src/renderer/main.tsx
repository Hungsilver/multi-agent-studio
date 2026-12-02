import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './styles/globals.css'
import { installWorkspaceApi } from '@core/api'
import { installWindowDrag } from '@core/window-drag'
import { App } from './App'
import { QuickNote } from './components/layout/QuickNote'

const root = createRoot(document.getElementById('root')!)

function BootError({ message }: { message: string }): React.JSX.Element {
  return (
    <div className="h-screen w-screen flex items-center justify-center p-8" style={{ background: '#0f1218', color: '#e6e8ee' }}>
      <div className="max-w-lg space-y-3">
        <h1 className="text-lg font-semibold">Không khởi động được Multi-Agent Studio</h1>
        <p className="text-sm opacity-80 whitespace-pre-wrap">{message}</p>
        <button type="button" className="px-3 py-1.5 rounded border text-sm" onClick={() => window.location.reload()}>
          Thử lại
        </button>
      </div>
    </div>
  )
}

installWorkspaceApi()
  .then(async (transport) => {
    if (transport.kind === 'tauri') await installWindowDrag()
    root.render(
      <StrictMode>{window.location.hash === '#desktop-note' ? <QuickNote desktop /> : <App />}</StrictMode>
    )
  })
  .catch((err: unknown) => {
    root.render(<BootError message={err instanceof Error ? err.message : String(err)} />)
  })
