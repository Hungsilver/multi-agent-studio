import { describe, expect, it } from 'vitest'
import {
  countConflictMarkers,
  parseConflictBlocks,
  resolveSingleConflictBlock
} from '../src/shared/utils/conflict-parser'

describe('conflict-parser utilities', () => {
  it('parses standard 2-way conflict blocks and counts markers accurately', () => {
    const sample = [
      'const header = true',
      '<<<<<<< HEAD',
      'const value = 1',
      '=======',
      'const value = 2',
      '>>>>>>> feature/x',
      'const footer = true',
      ''
    ].join('\n')

    expect(countConflictMarkers(sample)).toBe(3)
    const blocks = parseConflictBlocks(sample)
    expect(blocks).toHaveLength(1)
    expect(blocks[0]).toMatchObject({
      index: 0,
      startLine: 1,
      endLine: 5,
      oursLabel: 'HEAD',
      theirsLabel: 'feature/x',
      oursText: 'const value = 1',
      baseText: null,
      theirsText: 'const value = 2'
    })
  })

  it('parses diff3 (base section) blocks and preserves CRLF line endings', () => {
    const crlf = [
      'line0',
      '<<<<<<< ours-branch',
      'ours-line',
      '||||||| base-rev',
      'base-line',
      '=======',
      'theirs-line',
      '>>>>>>> theirs-branch',
      'lineEnd'
    ].join('\r\n')

    expect(countConflictMarkers(crlf)).toBe(4)
    const blocks = parseConflictBlocks(crlf)
    expect(blocks).toHaveLength(1)
    expect(blocks[0].baseText).toBe('base-line')
    expect(blocks[0].oursText).toBe('ours-line')
    expect(blocks[0].theirsText).toBe('theirs-line')

    const merged = resolveSingleConflictBlock(crlf, 0, 'both-ours-first')
    expect(merged).toBe(['line0', 'ours-line', 'theirs-line', 'lineEnd'].join('\r\n'))
    expect(countConflictMarkers(merged)).toBe(0)
  })

  it('resolves multiple blocks independently across all 4 strategies including blank lines', () => {
    const doc = [
      'start',
      '<<<<<<< HEAD',
      'alpha',
      '=======',
      '',
      '>>>>>>> other',
      'mid',
      '<<<<<<< HEAD',
      'one',
      '=======',
      'two',
      '>>>>>>> other',
      'end',
      ''
    ].join('\n')

    expect(parseConflictBlocks(doc)).toHaveLength(2)

    // Choose empty theirs in block 0 (must preserve the blank line)
    const step1 = resolveSingleConflictBlock(doc, 0, 'theirs')
    expect(step1).toContain('start\n\nmid')
    expect(parseConflictBlocks(step1)).toHaveLength(1)

    // Resolve remaining block with both-theirs-first
    const step2 = resolveSingleConflictBlock(step1, 0, 'both-theirs-first')
    expect(step2).toBe('start\n\nmid\ntwo\none\nend\n')
    expect(countConflictMarkers(step2)).toBe(0)

    // Choose ours cleanly
    const onlyOurs = resolveSingleConflictBlock(step1, 0, 'ours')
    expect(onlyOurs).toBe('start\n\nmid\none\nend\n')
  })

  it('throws when resolving an invalid block index and handles empty content', () => {
    expect(parseConflictBlocks('')).toEqual([])
    expect(countConflictMarkers('')).toBe(0)
    expect(() => resolveSingleConflictBlock('clean file\n', 0, 'ours')).toThrow(/#0/)
  })
})
