import { describe, expect, it } from 'vitest'
import { fromEditorLine, toEditorLine } from '../src/renderer/components/layout/note-editor'

describe('note checklist round trip', () => {
  it('keeps numbered, starred and nested checklists through load and save', () => {
    const lines = ['1. [ ] first', '2. [x] second', '* [ ] star', '  - [x] nested', '- [ ] plain', '3) [ ] paren', 'text']
    expect(lines.map(toEditorLine)).toEqual(['1. ☐ first', '2. ☑ second', '* ☐ star', '  ☑ nested', '☐ plain', '3) ☐ paren', 'text'])
    expect(lines.map(toEditorLine).map(fromEditorLine)).toEqual(lines)
  })
})
