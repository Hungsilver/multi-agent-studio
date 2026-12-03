export interface DiffLine {
  type: 'context' | 'add' | 'del' | 'meta'
  content: string
  oldLine: number | null
  newLine: number | null
}

export interface DiffHunk {
  index: number
  header: string
  oldStart: number
  oldLines: number
  newStart: number
  newLines: number
  lines: DiffLine[]
  rawLines: string[]
}

export interface ParsedUnifiedDiff {
  headerLines: string[]
  hunks: DiffHunk[]
  eol: '\r\n' | '\n'
}

const HUNK_HEADER_RE = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/

export function parseUnifiedDiff(unifiedDiff: string): ParsedUnifiedDiff {
  if (!unifiedDiff || !unifiedDiff.trim()) {
    return { headerLines: [], hunks: [], eol: '\n' }
  }

  const eol: '\r\n' | '\n' = unifiedDiff.includes('\r\n') ? '\r\n' : '\n'
  const rawSplit = unifiedDiff.split('\n')
  // Drop trailing empty element caused by final LF newline
  if (rawSplit.length > 0 && rawSplit[rawSplit.length - 1] === '') {
    rawSplit.pop()
  }

  const headerLines: string[] = []
  const hunks: DiffHunk[] = []
  let current: DiffHunk | null = null
  let oldCursor = 0
  let newCursor = 0

  for (const rawLine of rawSplit) {
    const clean = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine
    const hunkMatch = clean.match(HUNK_HEADER_RE)
    if (hunkMatch) {
      const oldStart = parseInt(hunkMatch[1], 10)
      const oldLines = hunkMatch[2] !== undefined ? parseInt(hunkMatch[2], 10) : 1
      const newStart = parseInt(hunkMatch[3], 10)
      const newLines = hunkMatch[4] !== undefined ? parseInt(hunkMatch[4], 10) : 1
      oldCursor = oldStart
      newCursor = newStart
      current = {
        index: hunks.length,
        header: clean,
        oldStart,
        oldLines,
        newStart,
        newLines,
        lines: [],
        rawLines: [rawLine]
      }
      hunks.push(current)
      continue
    }

    if (!current) {
      headerLines.push(rawLine)
      continue
    }

    current.rawLines.push(rawLine)
    if (clean.startsWith('+')) {
      current.lines.push({ type: 'add', content: clean.slice(1), oldLine: null, newLine: newCursor++ })
    } else if (clean.startsWith('-')) {
      current.lines.push({ type: 'del', content: clean.slice(1), oldLine: oldCursor++, newLine: null })
    } else if (clean.startsWith('\\')) {
      current.lines.push({ type: 'meta', content: clean, oldLine: null, newLine: null })
    } else {
      current.lines.push({
        type: 'context',
        content: clean.startsWith(' ') ? clean.slice(1) : clean,
        oldLine: oldCursor++,
        newLine: newCursor++
      })
    }
  }

  return { headerLines, hunks, eol }
}

export function buildSingleHunkPatch(parsed: ParsedUnifiedDiff, hunkIndex: number): string {
  const hunk = parsed.hunks[hunkIndex]
  if (!hunk) {
    throw new Error(`Không tìm thấy hunk #${hunkIndex}`)
  }
  const combined = [...parsed.headerLines, ...hunk.rawLines]
  return `${combined.join('\n')}\n`
}

/**
 * Tạo unified diff patch chỉ chứa các dòng được chọn (theo chỉ số trong `hunk.lines`).
 * Các dòng thay đổi (`add` / `del`) không được chọn sẽ được giữ làm context hoặc loại bỏ
 * tùy theo hướng apply (`stage` = forward patch, `unstage` / `discard` = reverse patch).
 */
export function buildSelectedLinesPatch(
  parsed: ParsedUnifiedDiff,
  hunkIndex: number,
  selectedLineIndices: number[],
  action: 'stage' | 'unstage' | 'discard'
): string {
  const hunk = parsed.hunks[hunkIndex]
  if (!hunk) {
    throw new Error(`Không tìm thấy hunk #${hunkIndex}`)
  }
  const selected = new Set(selectedLineIndices)
  const hasSelectedChange = hunk.lines.some(
    (line, idx) => selected.has(idx) && (line.type === 'add' || line.type === 'del')
  )
  if (!hasSelectedChange) {
    throw new Error('Chưa chọn dòng thêm hoặc xóa nào trong hunk.')
  }

  const isReverse = action === 'unstage' || action === 'discard'
  const suffix = parsed.eol === '\r\n' ? '\r' : ''
  const bodyLines: string[] = []
  let oldCount = 0
  let newCount = 0

  for (let i = 0; i < hunk.lines.length; i++) {
    const line = hunk.lines[i]
    const rawLine = hunk.rawLines[i + 1] ?? ''
    if (line.type === 'meta') {
      if (bodyLines.length > 0) {
        bodyLines.push(rawLine)
      }
      continue
    }
    if (line.type === 'context') {
      oldCount++
      newCount++
      bodyLines.push(rawLine || ` ${line.content}${suffix}`)
      continue
    }

    const picked = selected.has(i)
    if (line.type === 'add') {
      if (picked) {
        newCount++
        bodyLines.push(rawLine || `+${line.content}${suffix}`)
      } else if (isReverse) {
        // Khi reverse (unstage/discard): dòng + không được chọn vẫn đang tồn tại ở bản đích nên trở thành context
        oldCount++
        newCount++
        bodyLines.push(` ${line.content}${suffix}`)
      }
    } else if (line.type === 'del') {
      if (picked) {
        oldCount++
        bodyLines.push(rawLine || `-${line.content}${suffix}`)
      } else if (!isReverse) {
        // Khi forward (stage): dòng - không được chọn vẫn giữ nguyên ở working/index nên trở thành context
        oldCount++
        newCount++
        bodyLines.push(` ${line.content}${suffix}`)
      }
    }
  }

  const oldStart = oldCount === 0 ? 0 : hunk.oldStart
  const newStart = newCount === 0 ? 0 : hunk.newStart
  const headerSuffixMatch = hunk.header.match(/^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@(.*)$/)
  const tail = headerSuffixMatch?.[1] ?? ''
  const newHeader = `@@ -${oldStart},${oldCount} +${newStart},${newCount} @@${tail}`

  return `${[...parsed.headerLines, newHeader, ...bodyLines].join('\n')}\n`
}
