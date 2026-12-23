import { describe, expect, it } from 'vitest'
import { ACCENTS, THEMES } from '../src/shared/constants/themes'

type Rgb = number[]
const rgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16))
const mix = (a: Rgb, b: Rgb, share: number): Rgb => a.map((v, i) => v * share + b[i] * (1 - share))
const luminance = (c: Rgb): number => {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4))
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
const contrast = (a: Rgb, b: Rgb): number => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x)
  return (hi + 0.05) / (lo + 0.05)
}

describe.each(Object.values(THEMES))('theme $name', (t) => {
  const surfaces = [t.bg, t.surface, t.surfaceElevated, t.header, t.sel].map(rgb)

  it.each(['text', 'muted', 'err', 'warn', 'ok', 'info'] as const)('%s is readable on every surface', (key) => {
    for (const s of surfaces) expect(contrast(rgb(t[key]), s)).toBeGreaterThanOrEqual(4.5)
  })

  it.each(Object.values(ACCENTS))('$name accent is readable, also on glass over the ambient glow', (a) => {
    const accent = rgb(t.isDark ? a.onDark : a.onLight)
    // Same shares as --ambient and --header in globals.css
    const bar = mix(rgb(t.header), mix(accent, rgb(t.bg), t.isDark ? 0.34 : 0.2), 0.6)
    for (const s of [t.bg, t.surface, t.header].map(rgb)) expect(contrast(accent, s)).toBeGreaterThanOrEqual(4.5)
    expect(contrast(rgb(t.muted), bar)).toBeGreaterThanOrEqual(4.5)
    expect(contrast([255, 255, 255], rgb(a.onLight))).toBeGreaterThanOrEqual(4.5)
  })
})
