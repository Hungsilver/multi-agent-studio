import type { QuestionItem, QuestionOption } from '@shared/types/ai'

const CHOICE_CUE_RE =
  /(\?|lựa chọn|phương án|kiểu nào|loại nào|cách nào|hướng nào|bạn muốn|muốn tôi|chọn một|chọn các|cho tôi biết|please choose|which (?:one|option|approach|format|style)|would you (?:like|prefer)|do you (?:want|prefer)|select an? option)/i

const LIST_ITEM_RE = /^(?:[-*•]|(?:\d{1,2}|[A-Za-z])[.)])\s+(.+)$/

function cleanLabel(raw: string): string {
  return raw
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/[`*_~]/g, '')
    .trim()
    .replace(/^["'“”‘’]+|["'“”‘’]+$/g, '')
    .replace(/[.:;]+$/, '')
    .trim()
}

function splitOptionLabelAndDesc(rawBody: string): QuestionOption | null {
  const trimmed = rawBody.trim()
  if (!trimmed) return null

  // Match `**Label** - description` or `**Label**: description` or `Label — description`
  const boldSep = trimmed.match(/^\*\*(.+?)\*\*\s*(?:[-–—:]\s*(.+))?$/)
  if (boldSep) {
    const label = cleanLabel(boldSep[1])
    const desc = boldSep[2]?.trim()
    if (!label || label.length > 80) return null
    return desc ? { label, description: desc } : { label }
  }

  const dashSep = trimmed.match(/^([^–—]{2,70}?)\s+[–—-]\s+(.+)$/)
  if (dashSep) {
    const label = cleanLabel(dashSep[1])
    const desc = dashSep[2].trim()
    if (label && label.length <= 80) {
      return desc ? { label, description: desc } : { label }
    }
  }

  const colonSep = trimmed.match(/^([^:]{2,70}?):\s+(.+)$/)
  if (colonSep) {
    const label = cleanLabel(colonSep[1])
    const desc = colonSep[2].trim()
    if (label && label.length <= 80) {
      return desc ? { label, description: desc } : { label }
    }
  }

  const label = cleanLabel(trimmed)
  if (!label || label.length > 80) return null
  return { label }
}

function dedupeOptions(options: QuestionOption[]): QuestionOption[] {
  const seen = new Set<string>()
  const out: QuestionOption[] = []
  for (const opt of options) {
    const key = opt.label.toLowerCase()
    if (!key || seen.has(key)) continue
    seen.add(key)
    out.push(opt)
  }
  return out
}

function normalizeJsonQuestions(raw: unknown): QuestionItem[] {
  const arr = Array.isArray(raw)
    ? raw
    : raw && typeof raw === 'object' && Array.isArray((raw as { questions?: unknown[] }).questions)
      ? (raw as { questions: unknown[] }).questions
      : raw && typeof raw === 'object' && typeof (raw as { question?: unknown }).question === 'string'
        ? [raw]
        : []

  const items: QuestionItem[] = []
  for (const entry of arr) {
    if (!entry || typeof entry !== 'object') continue
    const rec = entry as Record<string, unknown>
    const q = typeof rec.question === 'string' ? rec.question.trim() : ''
    if (!q || !Array.isArray(rec.options)) continue
    const opts: QuestionOption[] = []
    for (const o of rec.options) {
      if (typeof o === 'string') {
        const label = o.trim()
        if (label) opts.push({ label })
      } else if (o && typeof o === 'object') {
        const oRec = o as Record<string, unknown>
        const labelRaw = oRec.label ?? oRec.title ?? oRec.text ?? oRec.value
        if (typeof labelRaw === 'string' && labelRaw.trim()) {
          const desc = typeof oRec.description === 'string' && oRec.description.trim() ? oRec.description.trim() : undefined
          opts.push({ label: labelRaw.trim(), ...(desc ? { description: desc } : {}) })
        }
      }
    }
    const uniqueOpts = dedupeOptions(opts)
    if (uniqueOpts.length >= 2) {
      items.push({
        question: q,
        ...(typeof rec.header === 'string' && rec.header.trim() ? { header: rec.header.trim() } : {}),
        options: uniqueOpts,
        multiSelect: Boolean(rec.multiSelect ?? rec.is_multi_select ?? rec.multi_select)
      })
    }
  }
  return items
}

function parseListQuestions(text: string): QuestionItem[] {
  const lines = text.split(/\r?\n/)
  for (let i = lines.length - 1; i >= 0; i--) {
    const match = lines[i].trim().match(LIST_ITEM_RE)
    if (!match) continue

    // Walk backwards to find start of contiguous list block
    let start = i
    while (start > 0 && LIST_ITEM_RE.test(lines[start - 1].trim())) {
      start--
    }
    const listLines = lines.slice(start, i + 1)
    i = start
    if (listLines.length < 2 || listLines.length > 6) continue

    // Check up to 2 non-empty preceding lines for a question / choice prompt
    let promptLine = ''
    for (let p = start - 1; p >= Math.max(0, start - 2); p--) {
      const candidate = lines[p].trim()
      if (candidate) {
        promptLine = candidate
        break
      }
    }
    if (!promptLine || !CHOICE_CUE_RE.test(promptLine)) continue

    const parsedOptions: QuestionOption[] = []
    let invalid = false
    for (const ln of listLines) {
      const m = ln.trim().match(LIST_ITEM_RE)
      if (!m) {
        invalid = true
        break
      }
      const opt = splitOptionLabelAndDesc(m[1])
      if (!opt) {
        invalid = true
        break
      }
      parsedOptions.push(opt)
    }
    if (invalid) continue

    const uniqueOpts = dedupeOptions(parsedOptions)
    if (uniqueOpts.length >= 2) {
      const multiSelect = /(nhiều lựa chọn|chọn nhiều|multi[- ]?select|all that apply)/i.test(promptLine)
      return [
        {
          question: cleanLabel(promptLine).replace(/[.:?]+$/, '') + (promptLine.includes('?') ? '?' : ''),
          options: uniqueOpts,
          multiSelect
        }
      ]
    }
  }
  return []
}

function parseInlineChoiceQuestion(text: string): QuestionItem[] {
  const paragraphs = text
    .split(/\r?\n\s*\r?\n/)
    .map((p) => p.replace(/\r?\n/g, ' ').trim())
    .filter(Boolean)

  for (let i = paragraphs.length - 1; i >= 0; i--) {
    const para = paragraphs[i]
    if (!CHOICE_CUE_RE.test(para)) continue

    // Extract bold options like: **Tiền tệ VND** hay **Phần trăm (%)**
    const boldMatches = Array.from(para.matchAll(/\*\*([^*\n]{1,80})\*\*/g))
    if (boldMatches.length >= 2 && boldMatches.length <= 5) {
      // Confirm at least one pair is joined by hay / hoặc / or / comma
      const betweenText = boldMatches
        .slice(0, -1)
        .map((m, idx) => para.slice((m.index ?? 0) + m[0].length, boldMatches[idx + 1].index ?? para.length))
        .join(' ')
      if (/\b(hay|hoặc|or)\b|[,/]/i.test(betweenText)) {
        const opts = dedupeOptions(
          boldMatches
            .map((m) => ({ label: cleanLabel(m[1]) }))
            .filter((o) => o.label.length >= 1 && o.label.length <= 80)
        )
        if (opts.length >= 2) {
          return [{ question: para, options: opts, multiSelect: false }]
        }
      }
    }

    // Fallback: quoted options joined by hay / hoặc / or, e.g. "Tiền tệ VND" hoặc "Phần trăm (%)"
    const quoteMatches = Array.from(para.matchAll(/["“]([^"\n”]{1,80})["”]/g))
    if (quoteMatches.length >= 2 && quoteMatches.length <= 5) {
      const betweenText = quoteMatches
        .slice(0, -1)
        .map((m, idx) => para.slice((m.index ?? 0) + m[0].length, quoteMatches[idx + 1].index ?? para.length))
        .join(' ')
      if (/\b(hay|hoặc|or)\b|[,/]/i.test(betweenText)) {
        const opts = dedupeOptions(
          quoteMatches
            .map((m) => ({ label: cleanLabel(m[1]) }))
            .filter((o) => o.label.length >= 1 && o.label.length <= 80)
        )
        if (opts.length >= 2) {
          return [{ question: para, options: opts, multiSelect: false }]
        }
      }
    }
  }
  return []
}

export function parseQuestionsFromMarkdown(markdown: string): QuestionItem[] {
  const src = markdown.trim()
  if (!src) return []

  // 1. Explicit structured ```mas:questions JSON block
  const structuredMatch = src.match(/```mas:questions\s*\r?\n([\s\S]*?)```/i)
  if (structuredMatch) {
    try {
      const parsed = JSON.parse(structuredMatch[1]) as unknown
      const items = normalizeJsonQuestions(parsed)
      if (items.length > 0) return items
    } catch {
      // fall through to heuristic parser
    }
  }

  // Strip regular fenced code blocks so code comments/snippets aren't mistaken for options
  const stripped = src.replace(/```[\s\S]*?```/g, '')

  // 2. Numbered/bulleted options preceded by a question / choice prompt
  const listQuestions = parseListQuestions(stripped)
  if (listQuestions.length > 0) return listQuestions

  // 3. Inline bold or quoted choices ("A hay B", "A hoặc B")
  return parseInlineChoiceQuestion(stripped)
}
