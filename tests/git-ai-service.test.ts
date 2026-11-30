import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import { generateCommitMessage, generateCommitMessageHeuristic, parseAiConflictOutput } from '../src/main/git/git-ai-service'
import { runGit, runGitChecked } from '../src/main/git/git-runner'
import {
  collectUnmergedConflicts,
  countConflictBlocks,
  hasConflictMarkers,
  reopenConflictFile,
  resolveMergeConflictFile
} from '../src/main/git/worktree-service'
import type { AppSettings } from '../src/shared/types/workspace'

const tempRepos: string[] = []

async function createTempRepo(): Promise<string> {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'git-ai-test-'))
  tempRepos.push(dir)
  await runGitChecked(dir, ['init', '-b', 'main'])
  await runGitChecked(dir, ['config', 'user.email', 'test@example.com'])
  await runGitChecked(dir, ['config', 'user.name', 'Test User'])
  fs.writeFileSync(path.join(dir, 'shared.ts'), 'export const header = "base";\nexport const footer = "end";\n', 'utf8')
  await runGitChecked(dir, ['add', '-A'])
  await runGitChecked(dir, ['commit', '-m', 'init commit'])
  return dir
}

const TEST_SETTINGS: AppSettings = {
  theme: 'dark',
  accent: 'indigo',
  defaultProvider: 'claude',
  defaultMode: 'edit',
  claudeAuthMode: 'env',
  notifications: false,
  autoCompactEnabled: true,
  autoCompactThreshold: 80,
  cliOverrides: {
    claude: '__nonexistent_claude_cli__',
    codex: '__nonexistent_codex_cli__',
    agy: '__nonexistent_agy_cli__'
  }
}

afterEach(() => {
  while (tempRepos.length > 0) {
    try {
      fs.rmSync(tempRepos.pop()!, { recursive: true, force: true, maxRetries: 3, retryDelay: 150 })
    } catch {
      // ignore Windows temp cleanup lock
    }
  }
})

describe('Git AI & Safe Conflict Service', () => {
  it('detects conflict markers and counts conflict blocks accurately', () => {
    const clean = 'export const x = 1;\n'
    const dirty = [
      '<<<<<<< HEAD',
      'export const x = 1;',
      '=======',
      'export const x = 2;',
      '>>>>>>> feature',
      '<<<<<<< HEAD',
      'const y = 3;',
      '=======',
      'const y = 4;',
      '>>>>>>> feature'
    ].join('\n')

    expect(hasConflictMarkers(clean)).toBe(false)
    expect(countConflictBlocks(clean)).toBe(0)
    expect(hasConflictMarkers(dirty)).toBe(true)
    expect(countConflictBlocks(dirty)).toBe(2)
  })

  it('collects 3-way baseContent, rejects saving leftover markers, and supports reopenConflictFile undo', async () => {
    const repo = await createTempRepo()
    await runGitChecked(repo, ['checkout', '-b', 'feature/conflict'])
    fs.writeFileSync(path.join(repo, 'shared.ts'), 'export const header = "theirs";\nexport const footer = "end";\n', 'utf8')
    await runGitChecked(repo, ['add', 'shared.ts'])
    await runGitChecked(repo, ['commit', '-m', 'theirs change'])

    await runGitChecked(repo, ['checkout', 'main'])
    fs.writeFileSync(path.join(repo, 'shared.ts'), 'export const header = "ours";\nexport const footer = "end";\n', 'utf8')
    await runGitChecked(repo, ['add', 'shared.ts'])
    await runGitChecked(repo, ['commit', '-m', 'ours change'])

    const mergeRes = await runGit(repo, ['merge', 'feature/conflict'])
    expect(mergeRes.code).not.toBe(0)

    const conflicts = await collectUnmergedConflicts(repo)
    expect(conflicts).toHaveLength(1)
    expect(conflicts[0].baseContent).toContain('export const header = "base";')
    expect(conflicts[0].oursContent).toContain('ours')
    expect(conflicts[0].theirsContent).toContain('theirs')
    expect(conflicts[0].conflictBlocksCount).toBe(1)

    // Safety guard: refuse saving custom content that still contains conflict markers
    await expect(
      resolveMergeConflictFile(repo, 'shared.ts', 'custom', conflicts[0].mergedContent)
    ).rejects.toThrow(/ký hiệu xung đột/i)

    // Resolve cleanly
    const resolvedText = 'export const header = "ours+theirs";\nexport const footer = "end";\n'
    const afterResolve = await resolveMergeConflictFile(repo, 'shared.ts', 'custom', resolvedText)
    expect(afterResolve.remaining).toHaveLength(0)

    // Undo / reopen back into 3-way conflict state
    const reopened = await reopenConflictFile(repo, 'shared.ts')
    expect(reopened.remaining).toHaveLength(1)
    expect(hasConflictMarkers(reopened.remaining[0].mergedContent)).toBe(true)
  })

  it('generates heuristic commit messages in conventional, vietnamese, and detailed styles', () => {
    const files = [
      { path: 'src/auth/login.ts', code: 'M', staged: true },
      { path: 'src/auth/session.ts', code: 'A', staged: true },
      { path: 'src/auth/token.ts', code: 'M', staged: true }
    ]

    const conv = generateCommitMessageHeuristic(files, 'fix bug', 'conventional')
    expect(conv.subject).toMatch(/^fix: update 3 files in src\/auth/)
    expect(conv.subject.length).toBeLessThanOrEqual(72)

    const vi = generateCommitMessageHeuristic(files, '', 'vietnamese')
    expect(vi.subject).toMatch(/^cập nhật /i)
    expect(vi.subject.length).toBeLessThanOrEqual(72)

    const det = generateCommitMessageHeuristic(files, '', 'detailed')
    expect(det.body).toContain('- Update src/auth/login.ts')
    expect(det.message).toContain('\n\n- ')
  })

  it('generates commit message cleanly when repo has changes and throws on clean repo', async () => {
    const repo = await createTempRepo()
    await expect(generateCommitMessage(repo, { style: 'conventional' }, TEST_SETTINGS)).rejects.toThrow(/Working tree sạch/)

    fs.writeFileSync(path.join(repo, 'feature.ts'), 'export const feat = true;\n', 'utf8')
    const unstagedRes = await generateCommitMessage(repo, { style: 'conventional' }, TEST_SETTINGS)
    expect(unstagedRes.usedUnstaged).toBe(true)
    expect(unstagedRes.subject.length).toBeGreaterThan(3)
    expect(unstagedRes.subject.length).toBeLessThanOrEqual(72)
    expect(['ai', 'heuristic']).toContain(unstagedRes.source)

    await runGitChecked(repo, ['add', 'feature.ts'])
    const stagedRes = await generateCommitMessage(repo, { style: 'vietnamese', stagedOnly: true }, TEST_SETTINGS)
    expect(stagedRes.usedUnstaged).toBe(false)
    expect(stagedRes.stagedCount).toBe(1)
    expect(stagedRes.subject.length).toBeGreaterThan(3)
    expect(['ai', 'heuristic']).toContain(stagedRes.source)
  }, 45_000)

  it('parses AI conflict output and flags leftover markers and severe shrinkage warnings', () => {
    const rawOk = [
      '<explanation>Đã gộp cả hai biến cấu hình.</explanation>',
      '<resolved_file>',
      'export const a = 1;',
      'export const b = 2;',
      '</resolved_file>'
    ].join('\n')

    const parsedOk = parseAiConflictOutput(rawOk, 'export const a = 1;\n', 'export const b = 2;\n')
    expect(parsedOk.hasRemainingMarkers).toBe(false)
    expect(parsedOk.warnings).toHaveLength(0)
    expect(parsedOk.explanation).toContain('Đã gộp')
    expect(parsedOk.resolvedContent).toContain('export const b = 2;')

    const longContent = 'const line = "hello world";\n'.repeat(20)
    const rawShrink = '<explanation>Shortened</explanation>\n<resolved_file>\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> b\n</resolved_file>'
    const parsedWarn = parseAiConflictOutput(rawShrink, longContent, longContent)
    expect(parsedWarn.hasRemainingMarkers).toBe(true)
    expect(parsedWarn.warnings.length).toBeGreaterThanOrEqual(2)
  })
})
