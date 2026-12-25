import { PROVIDERS } from '../constants/providers'
import type { AiSession, AiTurn } from '../types/ai'
import { turnPlainText } from './turn-state'

/** A chat as Markdown: prompts, replies, and the tools each turn used. */
export function sessionToMarkdown(session: AiSession, turns: AiTurn[]): string {
  const out = [`# ${session.title}`, '', `Thư mục: \`${session.worktreePath || session.workspacePath}\``]
  for (const t of turns) {
    const who = [PROVIDERS[t.provider].name, t.model].filter(Boolean).join(' · ')
    const tools = t.events.flatMap((e) => (e.event.type === 'tool.start' ? [`- ${e.event.name}: ${e.event.summary}`] : []))
    out.push('', `## ${t.turnIndex}. Yêu cầu`, '', t.userPrompt.trim())
    if (t.attachments.length > 0) out.push('', ...t.attachments.map((a) => `- Đính kèm: ${a.label}`))
    out.push('', `### ${who}`, '', turnPlainText(t) || '_(không có nội dung trả lời)_')
    if (tools.length > 0) out.push('', '<details><summary>Công cụ đã dùng</summary>', '', ...tools, '', '</details>')
  }
  return `${out.join('\n')}\n`
}

/** Safe Windows file name built from free text. */
export function toFileName(text: string, ext: string): string {
  // eslint-disable-next-line no-control-regex
  const base = text.replace(/[<>:"/\\|?*\x00-\x1f]+/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 60).replace(/[. ]+$/, '')
  return `${base || 'studio'}.${ext}`
}
