import { useState } from 'react'
import { ChevronDown, ChevronRight, FileEdit, FolderSearch, Terminal, Wrench, CheckCircle2, XCircle, Bot } from 'lucide-react'
import type { ToolCategory } from '@shared/types/ai'
import { openLinkInInspector } from './MessageMarkdown'

export interface ToolActivityItem {
  callId: string
  name: string
  category: ToolCategory
  summary: string
  ok?: boolean
  output?: string
}

function extractClickableFile(cat: ToolCategory, summary: string): string | null {
  if (cat !== 'read' && cat !== 'edit') return null
  const trimmed = summary.trim().replace(/^["'`]|["'`]$/g, '')
  if (!trimmed || /\s{2,}/.test(trimmed)) return null
  if (/[\\/.]/.test(trimmed) && !trimmed.includes('*')) {
    return trimmed
  }
  return null
}

/** Codex wraps every command in the full PowerShell path, which hides the command itself. */
const SHELL_PREFIX = /^"?[^"\s]*(?:powershell|pwsh)(?:\.exe)?"?\s+(?:-NoProfile\s+)?-Command\s+/i

/** Tool summaries carry absolute paths; inside the workspace show them relative so the file name is visible. */
export function relativeToWorkspace(raw: string, workspacePath?: string): string {
  const summary = raw.replace(SHELL_PREFIX, '')
  if (!workspacePath) return summary
  const norm = (p: string): string => p.replace(/\//g, '\\').toLowerCase()
  const root = norm(workspacePath).replace(/\\+$/, '') + '\\'
  const i = norm(summary).indexOf(root)
  return i < 0 ? summary : summary.slice(0, i) + summary.slice(i + root.length).replace(/\\/g, '/')
}

function CategoryIcon({ cat }: { cat: ToolCategory }): React.JSX.Element {
  switch (cat) {
    case 'edit':
      return <FileEdit className="w-3.5 h-3.5" style={{ color: 'var(--warn)' }} />
    case 'bash':
      return <Terminal className="w-3.5 h-3.5" style={{ color: 'var(--info)' }} />
    case 'read':
    case 'search':
      return <FolderSearch className="w-3.5 h-3.5" style={{ color: 'var(--muted)' }} />
    case 'agent':
      return <Bot className="w-3.5 h-3.5" style={{ color: 'var(--accent)' }} />
    default:
      return <Wrench className="w-3.5 h-3.5" style={{ color: 'var(--muted)' }} />
  }
}

export function ToolActivityGroup({
  items,
  workspacePath
}: {
  items: ToolActivityItem[]
  workspacePath?: string
}): React.JSX.Element {
  const [open, setOpen] = useState(false)

  const counts = items.reduce(
    (acc, it) => {
      acc[it.category] = (acc[it.category] ?? 0) + 1
      return acc
    },
    {} as Record<string, number>
  )

  // Reads/edits are counted per distinct file: three edits to one file is "sửa 1 file".
  const files = (cat: ToolCategory): number => new Set(items.filter((it) => it.category === cat).map((it) => it.summary.toLowerCase())).size
  const parts: string[] = []
  if (counts.read) parts.push(`đọc ${files('read')} file`)
  if (counts.search) parts.push(`tìm ${counts.search} lần`)
  if (counts.edit) parts.push(`sửa ${files('edit')} file`)
  if (counts.bash) parts.push(`chạy ${counts.bash} lệnh`)
  if (counts.agent) parts.push(`${counts.agent} subagent`)
  if (counts.mcp) parts.push(`${counts.mcp} MCP`)
  if (counts.other) parts.push(`${counts.other} thao tác`)

  const summaryTitle =
    items.length === 1 && items[0].summary
      ? `${items[0].name}: ${relativeToWorkspace(items[0].summary, workspacePath)}`
      : parts.join(', ') || `${items.length} thao tác`

  return (
    <div
      className="my-1.5 rounded-lg border text-xs overflow-hidden"
      style={{ borderColor: 'var(--border)', backgroundColor: 'var(--surface)' }}
    >
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="w-full flex items-center gap-2 px-3 py-1.5 text-left btn-ghost transition-colors cursor-pointer"
        style={{ color: 'var(--muted)' }}
      >
        {open ? <ChevronDown className="w-3.5 h-3.5 shrink-0" /> : <ChevronRight className="w-3.5 h-3.5 shrink-0" />}
        <span className="truncate font-medium" style={{ color: 'var(--text)' }}>
          {summaryTitle}
        </span>
        <span className="ml-auto text-[11px] shrink-0">{items.length} bước</span>
      </button>

      {open && (
        <div className="border-t divide-y" style={{ borderColor: 'var(--border)' }}>
          {items.map((it, idx) => {
            const clickableFile = extractClickableFile(it.category, it.summary)
            return (
              <div key={`${it.callId}-${idx}`} className="px-3 py-2 space-y-1" style={{ borderColor: 'var(--border)' }}>
                <div className="flex items-center gap-2">
                  <CategoryIcon cat={it.category} />
                  <span className="shrink-0 whitespace-nowrap font-mono text-[11.5px] font-semibold" style={{ color: 'var(--text)' }}>
                    {it.name}
                  </span>
                  {clickableFile ? (
                    <button
                      type="button"
                      onClick={() => openLinkInInspector(clickableFile, workspacePath)}
                      className="font-mono text-[11px] truncate underline decoration-dotted hover:opacity-80 cursor-pointer text-left"
                      style={{ color: 'var(--accent)' }}
                      title={`Mở ${clickableFile} trong Side Panel`}
                    >
                      {relativeToWorkspace(it.summary, workspacePath)}
                    </button>
                  ) : (
                    it.summary && (
                      <span className="font-mono text-[11px] truncate" style={{ color: 'var(--muted)' }} title={it.summary}>
                        {relativeToWorkspace(it.summary, workspacePath)}
                      </span>
                    )
                  )}
                  {it.ok === true && <CheckCircle2 className="w-3.5 h-3.5 ml-auto shrink-0" style={{ color: 'var(--ok)' }} />}
                  {it.ok === false && <XCircle className="w-3.5 h-3.5 ml-auto shrink-0" style={{ color: 'var(--err)' }} />}
                </div>
                {it.output && (
                  <pre
                    className="text-[11px] font-mono whitespace-pre-wrap break-all p-2 rounded max-h-40 overflow-y-auto"
                    style={{ backgroundColor: 'var(--bg)', color: 'var(--muted)' }}
                  >
                    {it.output}
                  </pre>
                )}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
