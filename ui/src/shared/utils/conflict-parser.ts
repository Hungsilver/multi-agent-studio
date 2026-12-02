export interface ConflictBlock {
  index: number
  startLine: number
  endLine: number
  oursLabel: string
  theirsLabel: string
  oursText: string
  baseText: string | null
  theirsText: string
}

export type ConflictBlockChoice = 'ours' | 'theirs' | 'both-ours-first' | 'both-theirs-first'

interface InternalBlock extends ConflictBlock {
  eol: '\r\n' | '\n'
  oursLines: string[]
  theirsLines: string[]
}

function splitLinesPreservingEol(content: string): { lines: string[]; eol: '\r\n' | '\n'; trailingNewline: boolean } {
  const eol: '\r\n' | '\n' = content.includes('\r\n') ? '\r\n' : '\n'
  const trailingNewline = content.endsWith('\n')
  const normalized = content.replace(/\r\n/g, '\n')
  const raw = normalized.split('\n')
  if (trailingNewline && raw.length > 0 && raw[raw.length - 1] === '') {
    raw.pop()
  }
  return { lines: raw, eol, trailingNewline }
}

function parseInternalBlocks(content: string): {
  lines: string[]
  eol: '\r\n' | '\n'
  trailingNewline: boolean
  blocks: InternalBlock[]
} {
  const { lines, eol, trailingNewline } = splitLinesPreservingEol(content)
  const blocks: InternalBlock[] = []

  let i = 0
  while (i < lines.length) {
    const line = lines[i]
    if (!line.startsWith('<<<<<<<')) {
      i++
      continue
    }

    const startLine = i
    const oursLabel = line.slice(7).trim() || 'Ours'
    const oursLines: string[] = []
    const baseLines: string[] = []
    const theirsLines: string[] = []
    let section: 'ours' | 'base' | 'theirs' = 'ours'
    let hasBase = false
    let closed = false
    let theirsLabel = 'Theirs'
    let endLine = i

    i++
    while (i < lines.length) {
      const cur = lines[i]
      if (section === 'ours' && cur.startsWith('|||||||')) {
        hasBase = true
        section = 'base'
        i++
        continue
      }
      if ((section === 'ours' || section === 'base') && cur.startsWith('=======')) {
        section = 'theirs'
        i++
        continue
      }
      if (section === 'theirs' && cur.startsWith('>>>>>>>')) {
        theirsLabel = cur.slice(7).trim() || 'Theirs'
        endLine = i
        closed = true
        i++
        break
      }

      if (section === 'ours') oursLines.push(cur)
      else if (section === 'base') baseLines.push(cur)
      else theirsLines.push(cur)
      i++
    }

    if (closed) {
      blocks.push({
        index: blocks.length,
        startLine,
        endLine,
        oursLabel,
        theirsLabel,
        oursText: oursLines.join(eol),
        baseText: hasBase ? baseLines.join(eol) : null,
        theirsText: theirsLines.join(eol),
        eol,
        oursLines,
        theirsLines
      })
    }
  }

  return { lines, eol, trailingNewline, blocks }
}

export function parseConflictBlocks(content: string): ConflictBlock[] {
  if (!content) return []
  return parseInternalBlocks(content).blocks.map(({ eol: _eol, oursLines: _ol, theirsLines: _tl, ...rest }) => rest)
}

export function countConflictMarkers(content: string): number {
  if (!content) return 0
  const { lines } = splitLinesPreservingEol(content)
  let count = 0
  let inConflict = false

  for (const line of lines) {
    if (line.startsWith('<<<<<<<')) {
      count++
      inConflict = true
    } else if (inConflict && line.startsWith('|||||||')) {
      count++
    } else if (line.startsWith('=======') && inConflict) {
      count++
    } else if (line.startsWith('>>>>>>>')) {
      count++
      inConflict = false
    }
  }
  return count
}

export function resolveSingleConflictBlock(
  content: string,
  blockIndex: number,
  choice: ConflictBlockChoice
): string {
  const { lines, eol, trailingNewline, blocks } = parseInternalBlocks(content)
  const target = blocks[blockIndex]
  if (!target) {
    throw new Error(`Không tìm thấy khối xung đột #${blockIndex}`)
  }

  let replacementParts: string[] = []
  const oursLines = target.oursLines
  const theirsLines = target.theirsLines

  if (choice === 'ours') {
    replacementParts = oursLines
  } else if (choice === 'theirs') {
    replacementParts = theirsLines
  } else if (choice === 'both-ours-first') {
    replacementParts = [...oursLines, ...theirsLines]
  } else {
    replacementParts = [...theirsLines, ...oursLines]
  }

  const nextLines = [
    ...lines.slice(0, target.startLine),
    ...replacementParts,
    ...lines.slice(target.endLine + 1)
  ]

  const joined = nextLines.join(eol)
  if (trailingNewline && nextLines.length > 0) {
    return `${joined}${eol}`
  }
  return joined
}
