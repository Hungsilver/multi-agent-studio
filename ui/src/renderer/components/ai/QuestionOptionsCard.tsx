import { useState } from 'react'
import { Check, HelpCircle, Send } from 'lucide-react'
import type { QuestionItem } from '@shared/types/ai'

interface QuestionOptionsCardProps {
  questions: QuestionItem[]
  disabled: boolean
  onSubmitAnswer: (answerText: string) => void
}

export function QuestionOptionsCard({
  questions,
  disabled,
  onSubmitAnswer
}: QuestionOptionsCardProps): React.JSX.Element {
  const [selectedByIdx, setSelectedByIdx] = useState<Record<number, string[]>>({})
  const [customByIdx, setCustomByIdx] = useState<Record<number, string>>({})
  const [submitted, setSubmitted] = useState(false)

  const toggleOption = (qIdx: number, label: string, multiSelect: boolean): void => {
    if (disabled || submitted) return
    setSelectedByIdx((prev) => {
      const cur = prev[qIdx] ?? []
      if (multiSelect) {
        const next = cur.includes(label) ? cur.filter((x) => x !== label) : [...cur, label]
        return { ...prev, [qIdx]: next }
      }
      const next = cur.includes(label) ? [] : [label]
      return { ...prev, [qIdx]: next }
    })
  }

  const hasAnyAnswer = questions.some((_, qIdx) => {
    const sel = selectedByIdx[qIdx] ?? []
    const custom = (customByIdx[qIdx] ?? '').trim()
    return sel.length > 0 || custom.length > 0
  })

  const handleSubmit = (): void => {
    if (disabled || submitted || !hasAnyAnswer) return
    const parts: string[] = []
    questions.forEach((q, qIdx) => {
      const sel = selectedByIdx[qIdx] ?? []
      const custom = (customByIdx[qIdx] ?? '').trim()
      const combined = [...sel, ...(custom ? [custom] : [])]
      if (combined.length === 0) return
      if (questions.length === 1) {
        parts.push(`Tôi chọn: ${combined.join(', ')}`)
      } else {
        parts.push(`${qIdx + 1}. ${q.question}\n→ ${combined.join(', ')}`)
      }
    })
    if (parts.length === 0) return
    setSubmitted(true)
    onSubmitAnswer(parts.join('\n\n'))
  }

  return (
    <div
      data-question-card="true"
      className="mt-3 rounded-xl border p-3.5 space-y-3"
      style={{
        backgroundColor: 'var(--accent-soft)',
        borderColor: 'color-mix(in srgb, var(--accent) 45%, transparent)'
      }}
    >
      <div className="flex items-center gap-2">
        <HelpCircle className="w-4 h-4 shrink-0" style={{ color: 'var(--accent)' }} />
        <div className="text-xs font-semibold" style={{ color: 'var(--text)' }}>
          AI cần bạn chọn phương án
        </div>
        <span className="ml-auto text-[11px]" style={{ color: 'var(--muted)' }}>
          {submitted ? 'Đã gửi phản hồi' : 'Chọn 1 hoặc nhiều phương án rồi gửi'}
        </span>
      </div>

      <div className="space-y-3">
        {questions.map((q, qIdx) => {
          const selected = selectedByIdx[qIdx] ?? []
          const customVal = customByIdx[qIdx] ?? ''
          return (
            <div key={qIdx} className="space-y-2">
              <div className="flex items-center gap-1.5 flex-wrap">
                {q.header && (
                  <span
                    className="px-1.5 py-0.5 rounded text-[10px] font-semibold uppercase"
                    style={{ backgroundColor: 'var(--surface)', color: 'var(--accent)' }}
                  >
                    {q.header}
                  </span>
                )}
                <span className="text-xs font-medium" style={{ color: 'var(--text)' }}>
                  {questions.length > 1 ? `${qIdx + 1}. ` : ''}
                  {q.question}
                </span>
              </div>

              <div className="flex flex-wrap gap-2">
                {q.options.map((opt, oIdx) => {
                  const isActive = selected.includes(opt.label)
                  return (
                    <button
                      key={opt.label}
                      type="button"
                      data-question-option="true"
                      data-selected={isActive ? 'true' : 'false'}
                      disabled={disabled || submitted}
                      onClick={() => toggleOption(qIdx, opt.label, Boolean(q.multiSelect))}
                      className="text-left rounded-lg border px-2.5 py-1.5 text-xs transition-colors cursor-pointer disabled:opacity-60 flex items-start gap-2"
                      style={{
                        backgroundColor: isActive ? 'var(--accent)' : 'var(--surface)',
                        borderColor: isActive ? 'var(--accent)' : 'var(--border)',
                        color: isActive ? '#ffffff' : 'var(--text)'
                      }}
                    >
                      <span
                        className="mt-0.5 inline-flex items-center justify-center w-4 h-4 rounded text-[10px] font-semibold shrink-0"
                        style={{
                          backgroundColor: isActive ? 'rgba(255,255,255,0.22)' : 'var(--bg)',
                          color: isActive ? '#ffffff' : 'var(--muted)'
                        }}
                      >
                        {isActive ? <Check className="w-3 h-3" /> : oIdx + 1}
                      </span>
                      <span className="min-w-0">
                        <span className="font-medium block">{opt.label}</span>
                        {opt.description && (
                          <span
                            className="block text-[11px] mt-0.5"
                            style={{ color: isActive ? 'rgba(255,255,255,0.85)' : 'var(--muted)' }}
                          >
                            {opt.description}
                          </span>
                        )}
                      </span>
                    </button>
                  )
                })}
              </div>

              <input
                type="text"
                disabled={disabled || submitted}
                value={customVal}
                onChange={(e) => setCustomByIdx((prev) => ({ ...prev, [qIdx]: e.target.value }))}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault()
                    handleSubmit()
                  }
                }}
                placeholder="Khác (nhập câu trả lời riêng nếu cần)…"
                className="w-full rounded-lg border px-2.5 py-1.5 text-xs outline-none"
                style={{
                  backgroundColor: 'var(--surface)',
                  borderColor: 'var(--border)',
                  color: 'var(--text)'
                }}
              />
            </div>
          )
        })}
      </div>

      <div className="flex justify-end">
        <button
          type="button"
          data-question-submit="true"
          disabled={disabled || submitted || !hasAnyAnswer}
          onClick={handleSubmit}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold text-white glass-primary transition-opacity disabled:opacity-40 cursor-pointer"
          style={{ backgroundColor: 'var(--accent-fill)' }}
        >
          <Send className="w-3.5 h-3.5" />
          <span>{submitted ? 'Đã gửi' : 'Gửi lựa chọn'}</span>
        </button>
      </div>
    </div>
  )
}
