import type * as Monaco from 'monaco-editor'
import type { PostgresRelation } from '@shared/types/database'

const KEYWORDS = [
  'SELECT', 'FROM', 'WHERE', 'AND', 'OR', 'NOT', 'IN', 'IS', 'NULL', 'LIKE', 'ILIKE', 'BETWEEN', 'EXISTS',
  'JOIN', 'LEFT JOIN', 'RIGHT JOIN', 'INNER JOIN', 'FULL JOIN', 'ON', 'USING', 'GROUP BY', 'ORDER BY', 'HAVING',
  'LIMIT', 'OFFSET', 'DISTINCT', 'AS', 'ASC', 'DESC', 'UNION', 'UNION ALL', 'WITH', 'CASE', 'WHEN', 'THEN', 'ELSE', 'END',
  'INSERT INTO', 'VALUES', 'UPDATE', 'SET', 'DELETE FROM', 'RETURNING', 'BEGIN', 'COMMIT', 'ROLLBACK',
  'CREATE TABLE', 'ALTER TABLE', 'DROP TABLE', 'CREATE INDEX', 'EXPLAIN', 'EXPLAIN ANALYZE', 'COUNT(*)', 'NOW()'
]

/** Tables of the connection currently shown; the provider reads it at suggest time. */
let relations: PostgresRelation[] = []
let registered = false

export function setSqlCompletionRelations(next: PostgresRelation[]): void {
  relations = next
}

/** Identifier as it must be typed: lowercase plain names stay bare, anything else is quoted. */
export function sqlIdent(name: string): string {
  return /^[a-z_][a-z0-9_$]*$/.test(name) ? name : `"${name.replace(/"/g, '""')}"`
}

export function relationRef(r: Pick<PostgresRelation, 'schema' | 'name'>): string {
  return r.schema === 'public' ? sqlIdent(r.name) : `${sqlIdent(r.schema)}.${sqlIdent(r.name)}`
}

/** Register once per Monaco instance: table/view names and common SQL keywords. */
export function registerSqlCompletion(monaco: typeof Monaco): void {
  if (registered) return
  registered = true
  monaco.languages.registerCompletionItemProvider('sql', {
    provideCompletionItems(model, position) {
      const word = model.getWordUntilPosition(position)
      const range = { startLineNumber: position.lineNumber, endLineNumber: position.lineNumber, startColumn: word.startColumn, endColumn: word.endColumn }
      const K = monaco.languages.CompletionItemKind
      return {
        suggestions: [
          ...relations.map((r) => ({
            label: r.schema === 'public' ? r.name : `${r.schema}.${r.name}`,
            kind: r.kind === 'table' ? K.Struct : K.Interface,
            detail: `${r.kind} · ${r.schema}`,
            insertText: relationRef(r),
            range,
            sortText: `0${r.name}`
          })),
          ...KEYWORDS.map((k) => ({ label: k, kind: K.Keyword, insertText: k, range, sortText: `1${k}` }))
        ]
      }
    }
  })
}
