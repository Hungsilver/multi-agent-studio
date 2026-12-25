const KEY = 'multi-agent-studio.sql-history'
const MAX = 100

export interface SqlHistoryEntry {
  sql: string
  /** host:port/database the statement ran on */
  target: string
  at: string
}

export function readSqlHistory(): SqlHistoryEntry[] {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]')
    return Array.isArray(raw) ? raw.filter((e): e is SqlHistoryEntry => typeof e?.sql === 'string' && typeof e.target === 'string' && typeof e.at === 'string') : []
  } catch {
    return []
  }
}

/** Newest first, one entry per statement and target. Statements that carry a password are never stored. */
export function rememberSql(sql: string, target: string): void {
  if (/\bpassword\b/i.test(sql) || sql.length > 20_000) return
  const rest = readSqlHistory().filter((e) => e.sql !== sql || e.target !== target)
  try {
    localStorage.setItem(KEY, JSON.stringify([{ sql, target, at: new Date().toISOString() }, ...rest].slice(0, MAX)))
  } catch {
    // storage full: running SQL matters more than remembering it
  }
}

export function clearSqlHistory(): void {
  localStorage.removeItem(KEY)
}
