import type { AccentName, ThemeName } from '../types/workspace'

export interface ThemePalette {
  name: string
  isDark: boolean
  bg: string
  surface: string
  surfaceElevated: string
  header: string
  border: string
  text: string
  muted: string
  sel: string
  hover: string
  err: string
  errBg: string
  warn: string
  ok: string
  info: string
}

export const THEMES: Record<ThemeName, ThemePalette> = {
  dark: {
    name: 'Dark Studio',
    isDark: true,
    bg: '#0E1117',
    surface: '#161B22',
    surfaceElevated: '#1C222B',
    header: '#12161E',
    border: '#272E3A',
    text: '#E6EDF3',
    muted: '#8B949E',
    sel: '#1F2A3A',
    hover: '#1D2430',
    err: '#F87171',
    errBg: 'rgba(248, 113, 113, 0.12)',
    warn: '#FBBF24',
    ok: '#34D399',
    info: '#60A5FA'
  },
  light: {
    name: 'Light Crisp',
    isDark: false,
    bg: '#F7F8FA',
    surface: '#FFFFFF',
    surfaceElevated: '#F1F3F6',
    header: '#FFFFFF',
    border: '#E2E6ED',
    text: '#111827',
    muted: '#646A78',
    sel: '#EEF2FF',
    hover: '#F3F4F6',
    err: '#D32424',
    errBg: 'rgba(220, 38, 38, 0.08)',
    warn: '#A55A05',
    ok: '#047C57',
    info: '#2563EB'
  },
  modern: {
    name: 'Modern Slate',
    isDark: false,
    bg: '#F3F6FB',
    surface: '#FFFFFF',
    surfaceElevated: '#EBF0F7',
    header: '#F9FBFF',
    border: '#DCE3EE',
    text: '#0F172A',
    muted: '#59677C',
    sel: '#E0E7FF',
    hover: '#EFF4FB',
    err: '#C81A40',
    errBg: 'rgba(225, 29, 72, 0.08)',
    warn: '#9A5404',
    ok: '#0A7551',
    info: '#026CA3'
  },
  atelier: {
    name: 'Atelier Warm',
    isDark: false,
    bg: '#F7F4EE',
    surface: '#FCFBF8',
    surfaceElevated: '#EFE9DD',
    header: '#F2EDE2',
    border: '#DFD6C5',
    text: '#23201B',
    muted: '#6A6256',
    sel: '#EAE1CF',
    hover: '#F0EAD9',
    err: '#B91C1C',
    errBg: 'rgba(185, 28, 28, 0.08)',
    warn: '#A04A08',
    ok: '#137236',
    info: '#1D4ED8'
  },
  aurora: {
    name: 'Aurora Deep',
    isDark: true,
    bg: '#08131A',
    surface: '#0E1D26',
    surfaceElevated: '#132834',
    header: '#0B1821',
    border: '#1D3746',
    text: '#E2F3F5',
    muted: '#7FA5B8',
    sel: '#153445',
    hover: '#122B3A',
    err: '#FB7185',
    errBg: 'rgba(251, 113, 133, 0.12)',
    warn: '#FBBF24',
    ok: '#2DD4BF',
    info: '#38BDF8'
  }
}

/** color: swatch; onDark/onLight: readable accent text per scheme, onLight also fills buttons under white text. */
export const ACCENTS: Record<AccentName, { name: string; color: string; onDark: string; onLight: string; hover: string; soft: string }> = {
  indigo: { name: 'Indigo', color: '#6366F1', onDark: '#848EF8', onLight: '#4A42D7', hover: '#3F37C0', soft: 'rgba(99, 102, 241, 0.16)' },
  ocean: { name: 'Ocean', color: '#0EA5E9', onDark: '#38BDF8', onLight: '#036093', hover: '#034F78', soft: 'rgba(14, 165, 233, 0.16)' },
  teal: { name: 'Teal', color: '#14B8A6', onDark: '#2DD4BF', onLight: '#0D655F', hover: '#0A524D', soft: 'rgba(20, 184, 166, 0.16)' },
  violet: { name: 'Violet', color: '#8B5CF6', onDark: '#A78BFA', onLight: '#6D33D1', hover: '#5B28B4', soft: 'rgba(139, 92, 246, 0.16)' },
  graphite: { name: 'Graphite', color: '#64748B', onDark: '#94A3B8', onLight: '#475569', hover: '#374151', soft: 'rgba(100, 116, 139, 0.2)' }
}
