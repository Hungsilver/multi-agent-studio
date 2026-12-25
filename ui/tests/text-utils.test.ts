import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AiSession, AiTurn } from '../src/shared/types/ai'
import { toCsv } from '../src/shared/utils/csv'
import { isFileReference } from '../src/shared/utils/file-reference'
import { fold, matchesWords } from '../src/shared/utils/fold'
import { sessionToMarkdown, toFileName } from '../src/shared/utils/session-export'
import { clearSqlHistory, readSqlHistory, rememberSql } from '../src/renderer/components/database/sql-history'

describe('fold', () => {
  it('drops diacritics and keeps positions', () => {
    const s = 'Sửa lỗi ĐĂNG nhập ở Màn hình'
    expect(fold(s)).toBe('sua loi dang nhap o man hinh')
    expect(fold(s)).toHaveLength(s.length)
  })
  it('matches words in any order', () => {
    expect(matchesWords('Phiên AI mới tại studio', 'studio phien')).toBe(true)
    expect(matchesWords('Phiên AI mới', 'phien xoa')).toBe(false)
  })
})

describe('isFileReference', () => {
  it('accepts paths and line numbers, not code', () => {
    for (const ok of ['src/a.ts', 'a.ts:12', 'src/a.ts:6-8', 'C:\\w\\a.cs:3', './b/c.test.tsx']) expect(isFileReference(ok), ok).toBe(true)
    for (const no of ['Math.min', 'a / b', 'min > max', 'npm run build', 'https://a.vn/x.html', '10:30', 'and/or']) expect(isFileReference(no), no).toBe(false)
  })
})

describe('toCsv', () => {
  it('quotes separators and tells NULL from empty text', () => {
    expect(toCsv(['a', 'b'], [['x,1', null], ['nói "ok"', '']])).toBe('\uFEFFa,b\r\n"x,1",\r\n"nói ""ok""",""\r\n')
  })
})

describe('session export', () => {
  it('writes prompts, replies and tools', () => {
    const session = { title: 'Sửa lỗi', workspacePath: 'C:/w', worktreePath: null } as AiSession
    const turn = {
      turnIndex: 1, provider: 'claude', model: 'opus', userPrompt: 'Sửa đi', attachments: [],
      events: [
        { event: { type: 'tool.start', callId: '1', name: 'Edit', category: 'edit', summary: 'a.ts' } },
        { event: { type: 'text.delta', text: 'Xong ' } },
        { event: { type: 'text.delta', text: 'rồi.' } },
        { event: { type: 'tool.start', callId: '2', name: 'Bash', category: 'shell', summary: 'npm test' } },
        { event: { type: 'text.delta', text: 'Test đạt.' } }
      ]
    } as unknown as AiTurn
    const md = sessionToMarkdown(session, [turn])
    for (const part of ['# Sửa lỗi', '`C:/w`', 'Sửa đi', '### Claude Code · opus', 'Xong rồi.\n\nTest đạt.', '- Edit: a.ts']) expect(md).toContain(part)
  })
  it('builds valid Windows file names', () => {
    expect(toFileName('a/b: "c"?.', 'md')).toBe('a b c.md')
    expect(toFileName('???', 'csv')).toBe('studio.csv')
  })
})

describe('sql history', () => {
  beforeEach(() => {
    const data = new Map<string, string>()
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
      removeItem: (k: string) => void data.delete(k)
    })
  })
  it('keeps the newest first without duplicates or passwords', () => {
    rememberSql('select 1', 'h:5432/a')
    rememberSql('select 2', 'h:5432/a')
    rememberSql('select 1', 'h:5432/a')
    rememberSql("alter role x password 'y'", 'h:5432/a')
    expect(readSqlHistory().map((e) => e.sql)).toEqual(['select 1', 'select 2'])
    clearSqlHistory()
    expect(readSqlHistory()).toEqual([])
  })
})
