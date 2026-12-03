import { describe, expect, it } from 'vitest'
import { DEFAULT_GIT_LAYOUT, clampGitLayout } from '../src/renderer/stores/useGitLayoutStore'

describe('clampGitLayout', () => {
  it('falls back to defaults for missing or invalid values', () => {
    expect(clampGitLayout({})).toEqual(DEFAULT_GIT_LAYOUT)
    expect(clampGitLayout({ sidebarWidth: NaN, stagedRatio: 'x' as unknown as number })).toEqual(DEFAULT_GIT_LAYOUT)
  })

  it('keeps every panel inside its bounds', () => {
    const tiny = clampGitLayout({ sidebarWidth: 0, stagedRatio: 0, composerHeight: 0, historyFilesWidth: 0 })
    expect(tiny).toMatchObject({ sidebarWidth: 170, stagedRatio: 0.2, composerHeight: 108, historyFilesWidth: 210 })
    const huge = clampGitLayout({ workingListWidth: 9999, stagedRatio: 5, historyDetailHeight: 9999 })
    expect(huge).toMatchObject({ workingListWidth: 560, stagedRatio: 0.8, historyDetailHeight: 560 })
  })
})
