import { describe, expect, it } from 'vitest'
import { ROW_COMMANDS, statementCommands } from '../src/renderer/components/database/sql-commands'

describe('statementCommands', () => {
  it('labels each statement by its first keyword', () => {
    expect(statementCommands("BEGIN; update t set a = 1;\n-- note\nCOMMIT")).toEqual(['BEGIN', 'UPDATE', 'COMMIT'])
    expect(statementCommands('  select 1  ')).toEqual(['SELECT'])
    expect(statementCommands(';;')).toEqual([])
  })

  it('only row-producing commands report a row count', () => {
    expect(ROW_COMMANDS.has('UPDATE')).toBe(true)
    expect(ROW_COMMANDS.has('COMMIT')).toBe(false)
  })
})
