import { loader } from '@monaco-editor/react'
import * as monaco from 'monaco-editor'
import editorWorker from 'monaco-editor/esm/vs/editor/editor.worker?worker'
import cssWorker from 'monaco-editor/esm/vs/language/css/css.worker?worker'
import htmlWorker from 'monaco-editor/esm/vs/language/html/html.worker?worker'
import jsonWorker from 'monaco-editor/esm/vs/language/json/json.worker?worker'
import tsWorker from 'monaco-editor/esm/vs/language/typescript/ts.worker?worker'
import { THEMES } from '@shared/constants/themes'
import { useSettingsStore } from '../stores/useSettingsStore'

let initialized = false

/** Editors share one theme per scheme, so redefining the built-in one recolours every open editor. */
function matchAppTheme(): void {
  const palette = THEMES[useSettingsStore.getState().settings.theme] ?? THEMES.dark
  const base = palette.isDark ? 'vs-dark' : 'vs'
  monaco.editor.defineTheme(base, {
    base,
    inherit: true,
    rules: [],
    colors: {
      'editor.background': palette.bg,
      'editorGutter.background': palette.bg,
      'diffEditor.insertedLineBackground': '#10A37F24',
      'diffEditor.insertedTextBackground': '#10A37F30',
      'diffEditor.removedLineBackground': '#EF444424',
      'diffEditor.removedTextBackground': '#EF444430'
    }
  })
}

export function ensureMonacoSetup(): void {
  if (initialized) return
  initialized = true

  ;(self as unknown as { MonacoEnvironment: monaco.Environment }).MonacoEnvironment = {
    getWorker(_moduleId: string, label: string) {
      if (label === 'json') return new jsonWorker()
      if (label === 'css' || label === 'scss' || label === 'less') return new cssWorker()
      if (label === 'html' || label === 'handlebars' || label === 'razor') return new htmlWorker()
      if (label === 'typescript' || label === 'javascript') return new tsWorker()
      return new editorWorker()
    }
  }

  loader.config({ monaco })
  matchAppTheme()
  useSettingsStore.subscribe((s, prev) => {
    if (s.settings.theme !== prev.settings.theme) matchAppTheme()
  })

  if (typeof window !== 'undefined') {
    window.addEventListener('unhandledrejection', (event) => {
      const reason = event.reason as { name?: string; message?: string } | undefined
      if (reason && reason.name === 'Canceled' && reason.message === 'Canceled') {
        event.preventDefault()
      }
    })
  }
}

export { detectMonacoLanguage } from './monaco-language'
