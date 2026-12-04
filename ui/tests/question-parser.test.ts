import { describe, expect, it } from 'vitest'
import { parseQuestionsFromMarkdown } from '../src/renderer/components/ai/question-parser'

describe('parseQuestionsFromMarkdown', () => {
  it('parses numbered choices after a question prompt', () => {
    const md = [
      'Bạn muốn format số theo kiểu nào?',
      '1. **Tiền tệ VND** - Ví dụ 100.000 ₫',
      '2. **Phần trăm (%)** - Ví dụ 25%'
    ].join('\n')
    const out = parseQuestionsFromMarkdown(md)
    expect(out).toHaveLength(1)
    expect(out[0].question).toBe('Bạn muốn format số theo kiểu nào?')
    expect(out[0].options).toEqual([
      { label: 'Tiền tệ VND', description: 'Ví dụ 100.000 ₫' },
      { label: 'Phần trăm (%)', description: 'Ví dụ 25%' }
    ])
  })

  it('parses inline bold choices joined by hay/hoặc', () => {
    const md =
      'Bạn đã bỏ qua lựa chọn trong hộp thoại. Vui lòng cho tôi biết bạn muốn format theo **Tiền tệ VND** hay **Phần trăm (%)** để tôi thêm hàm vào [math.js](file:///c:/demo/src/math.js) nhé.'
    const out = parseQuestionsFromMarkdown(md)
    expect(out).toHaveLength(1)
    expect(out[0].options.map((o) => o.label)).toEqual(['Tiền tệ VND', 'Phần trăm (%)'])
  })

  it('parses explicit mas:questions JSON blocks', () => {
    const md = [
      '```mas:questions',
      JSON.stringify({
        questions: [
          {
            header: 'Format',
            question: 'Chọn định dạng',
            multiSelect: true,
            options: ['VND', 'USD']
          }
        ]
      }),
      '```'
    ].join('\n')
    const out = parseQuestionsFromMarkdown(md)
    expect(out).toHaveLength(1)
    expect(out[0].multiSelect).toBe(true)
    expect(out[0].header).toBe('Format')
    expect(out[0].options.map((o) => o.label)).toEqual(['VND', 'USD'])
  })

  it('ignores non-question summary lists', () => {
    const md = [
      'Tôi đã hoàn tất các thay đổi sau:',
      '1. Thêm hàm clamp vào math.js',
      '2. Bổ sung unit test vào math.test.js'
    ].join('\n')
    expect(parseQuestionsFromMarkdown(md)).toEqual([])
  })
})
