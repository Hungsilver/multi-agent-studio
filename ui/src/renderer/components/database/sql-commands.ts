/** Statements that report a row count; anything else (BEGIN, CREATE, SET…) just completes. */
export const ROW_COMMANDS = new Set(['SELECT', 'WITH', 'TABLE', 'VALUES', 'INSERT', 'UPDATE', 'DELETE', 'MERGE', 'COPY', 'FETCH', 'MOVE'])

/** Leading keyword of each statement, for labels only. The core's simple protocol
 * does not return command tags; a naive split is fine because a mismatch in
 * count simply falls back to generic labels. */
export function statementCommands(sql: string): string[] {
  return sql.split(';').map((s) => s.replace(/--[^\n]*/g, '').trim()).filter(Boolean).map((s) => s.split(/\s+/)[0].toUpperCase())
}
