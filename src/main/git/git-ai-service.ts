import { spawn } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import readline from 'node:readline'
import type { ProviderId } from '@shared/types/ai'
import type {
  AiConflictResolveResult,
  CommitMessageStyle,
  FileChange,
  GenerateCommitMessageResult
} from '@shared/types/git'
import type { AppSettings } from '@shared/types/workspace'
import { createAdapterStreamState } from '../ai/adapters/base'
import { getProviderAdapter } from '../ai/adapters/registry'
import { resolveCliCommand, resolveEffectiveCodexModel } from '../ai/cli-locator'
import { getEnrichedEnv } from '../system/env-resolver'
import { getWorkingChanges } from './diff-service'
import { getRepoRoot, resolveSafeRepoPath, runGit } from './git-runner'
import { hasConflictMarkers } from './worktree-service'

interface OneShotAiResult {
  text: string
  provider: ProviderId
  model?: string
}

function buildProviderOrder(preferred: ProviderId | undefined, settings: AppSettings): ProviderId[] {
  const raw: ProviderId[] = []
  if (preferred) raw.push(preferred)
  if (settings.defaultProvider) raw.push(settings.defaultProvider)
  raw.push('claude', 'codex', 'agy')
  return Array.from(new Set(raw))
}

function killProcessTree(pid: number | undefined): void {
  if (!pid) return
  if (process.platform === 'win32') {
    spawn('taskkill.exe', ['/PID', String(pid), '/T', '/F'], { windowsHide: true })
  } else {
    try {
      process.kill(-pid, 'SIGTERM')
    } catch {
      try {
        process.kill(pid, 'SIGTERM')
      } catch {
        // ignore
      }
    }
  }
}

/** Chạy một prompt đọc-chỉ (mode plan) tới AI CLI đã cài sẵn và thu thập kết quả text. */
export async function runOneShotAiPrompt(params: {
  cwd: string
  prompt: string
  preferredProvider?: ProviderId
  settings: AppSettings
  timeoutMs?: number
}): Promise<OneShotAiResult> {
  const order = buildProviderOrder(params.preferredProvider, params.settings)
  let chosen: { provider: ProviderId; resolved: NonNullable<ReturnType<typeof resolveCliCommand>> } | null = null
  for (const p of order) {
    const res = resolveCliCommand(p, params.settings.cliOverrides[p])
    if (res) {
      chosen = { provider: p, resolved: res }
      break
    }
  }
  if (!chosen) {
    throw new Error('Chưa phát hiện AI CLI nào khả dụng (Claude, Codex hoặc Antigravity).')
  }

  const { provider, resolved } = chosen
  const model = provider === 'codex' ? resolveEffectiveCodexModel('').model : ''
  const adapter = getProviderAdapter(provider)
  const spec = adapter.buildHeadlessCommand({
    mode: 'plan',
    model,
    effort: 'low',
    providerSessionId: null,
    prompt: params.prompt,
    imagePaths: [],
    extraDirs: [],
    claudeAuthMode: params.settings.claudeAuthMode,
    workDir: params.cwd
  })

  const env = getEnrichedEnv(spec.unsetEnv)
  const child = spawn(resolved.file, [...resolved.argsPrefix, ...spec.args], {
    cwd: params.cwd,
    env,
    shell: false,
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'pipe']
  })

  if (spec.stdinData) {
    child.stdin?.write(spec.stdinData)
  }
  child.stdin?.end()

  const streamState = createAdapterStreamState()
  let textBuf = ''
  let lastErrorMsg = ''
  let stderrBuf = ''
  let detectedModel: string | undefined = model || undefined
  let settled = false

  return new Promise<OneShotAiResult>((resolve, reject) => {
    const timeout = setTimeout(() => {
      if (settled) return
      settled = true
      killProcessTree(child.pid)
      reject(new Error(`AI phản hồi quá thời gian (${Math.round((params.timeoutMs ?? 45_000) / 1000)}s).`))
    }, params.timeoutMs ?? 45_000)

    const rl = child.stdout ? readline.createInterface({ input: child.stdout, crlfDelay: Infinity }) : null
    rl?.on('line', (line) => {
      for (const ev of adapter.parseLine(line, streamState)) {
        if (ev.type === 'session.init' && ev.model) {
          detectedModel = ev.model
        } else if (ev.type === 'text.delta') {
          textBuf += ev.text
        } else if (ev.type === 'error' && ev.message) {
          lastErrorMsg = ev.message
        }
      }
    })

    child.stderr?.on('data', (chunk: Buffer) => {
      stderrBuf += chunk.toString('utf8')
      if (stderrBuf.length > 4000) stderrBuf = stderrBuf.slice(-4000)
    })

    child.on('error', (err) => {
      if (settled) return
      settled = true
      clearTimeout(timeout)
      rl?.close()
      reject(err)
    })

    child.on('close', (code) => {
      if (settled) return
      settled = true
      clearTimeout(timeout)
      rl?.close()
      const finalText = textBuf.trim()
      if ((code ?? 0) !== 0 && !finalText) {
        const formatted = adapter.formatProcessError(code ?? 1, stderrBuf || lastErrorMsg)
        reject(new Error(formatted.message))
        return
      }
      if (!finalText) {
        reject(new Error(lastErrorMsg || 'AI không trả về nội dung hợp lệ.'))
        return
      }
      resolve({ text: finalText, provider, model: detectedModel })
    })
  })
}

function summarizeAreas(files: FileChange[]): string[] {
  const dirs = new Set<string>()
  for (const f of files) {
    const clean = f.path.replace(/\\/g, '/')
    const parts = clean.split('/').filter(Boolean)
    if (parts.length >= 2) {
      dirs.add(parts.length >= 3 ? `${parts[0]}/${parts[1]}` : parts[0])
    } else if (parts.length === 1) {
      dirs.add(parts[0])
    }
  }
  return Array.from(dirs).slice(0, 3)
}

function inferConventionalPrefix(files: FileChange[], diffText: string): string {
  if (files.length === 0) return 'chore'
  const paths = files.map((f) => f.path.toLowerCase())
  if (paths.every((p) => p.endsWith('.md') || p.includes('/docs/'))) return 'docs'
  if (paths.every((p) => p.includes('test') || p.includes('spec'))) return 'test'
  if (paths.every((p) => p.endsWith('.css') || p.endsWith('.scss'))) return 'style'
  if (paths.some((p) => p.includes('fix') || p.includes('bug')) || /\bfix(?:ed|es|ing)?\b/i.test(diffText)) {
    return 'fix'
  }
  const allNew = files.every((f) => f.code === 'A' || f.code === '?')
  if (allNew) return 'feat'
  const anyAdded = files.some((f) => f.code === 'A' || f.code === '?')
  return anyAdded ? 'feat' : 'chore'
}

/** Tạo commit message tự động theo rule/diff khi không dùng hoặc fallback AI CLI. */
export function generateCommitMessageHeuristic(
  files: FileChange[],
  diffText: string,
  style: CommitMessageStyle
): { message: string; subject: string; body: string } {
  const names = files.slice(0, 3).map((f) => path.posix.basename(f.path.replace(/\\/g, '/')))
  const extra = files.length > 3 ? ` (+${files.length - 3} files)` : ''
  const areas = summarizeAreas(files)
  const areaSuffix = areas.length > 0 && files.length > 1 ? ` in ${areas.join(', ')}` : ''

  const allAdded = files.every((f) => f.code === 'A' || f.code === '?')
  const allDeleted = files.every((f) => f.code === 'D')
  const verb = allAdded ? 'add' : allDeleted ? 'remove' : 'update'
  const verbVi = allAdded ? 'thêm mới' : allDeleted ? 'xóa' : 'cập nhật'

  const rawTarget = names.join(', ')
  let subject = ''
  if (style === 'vietnamese') {
    subject = `${verbVi} ${rawTarget}${extra}`
  } else {
    const prefix = inferConventionalPrefix(files, diffText)
    subject =
      files.length === 1
        ? `${prefix}: ${verb} ${rawTarget}`
        : `${prefix}: ${verb} ${files.length} files${areaSuffix}`
  }

  if (subject.length > 72) {
    subject = `${subject.slice(0, 69)}...`
  }

  if (style !== 'detailed' && files.length <= 2) {
    return { message: subject, subject, body: '' }
  }

  const bulletLines = files.slice(0, 8).map((f) => {
    const action = f.code === 'A' || f.code === '?' ? 'Add' : f.code === 'D' ? 'Delete' : f.code === 'R' ? 'Rename' : 'Update'
    return `- ${action} ${f.path}`
  })
  if (files.length > 8) {
    bulletLines.push(`- ... and ${files.length - 8} more files`)
  }
  const body = bulletLines.join('\n')
  const message = style === 'detailed' ? `${subject}\n\n${body}` : subject
  return { message, subject, body: style === 'detailed' ? body : '' }
}

function sanitizeCommitMessageText(raw: string): { message: string; subject: string; body: string } {
  let cleaned = raw.trim()
  cleaned = cleaned.replace(/^```(?:[a-z]+)?\r?\n([\s\S]*?)```$/i, '$1').trim()
  cleaned = cleaned.replace(/^["'`]|["'`]$/g, '').trim()

  const lines = cleaned.split(/\r?\n/)
  const firstNonEmpty = lines.findIndex((l) => l.trim().length > 0)
  if (firstNonEmpty > 0) cleaned = lines.slice(firstNonEmpty).join('\n').trim()

  // Loại bỏ tiền tố thừa kiểu "Commit message:" nếu AI thêm vào
  cleaned = cleaned.replace(/^(?:commit\s*message|tiêu\s*đề)\s*:\s*/i, '').trim()
  const parts = cleaned.split(/\r?\n/)
  let subject = (parts[0] || '').trim()
  if (subject.length > 72) subject = `${subject.slice(0, 69)}...`
  const body = parts.slice(1).join('\n').trim()
  const message = body ? `${subject}\n\n${body}` : subject
  return { message, subject, body }
}

/** Sinh commit message tự động từ thay đổi staged (hoặc unstaged nếu chưa stage). */
export async function generateCommitMessage(
  dir: string,
  options: { provider?: ProviderId; style?: CommitMessageStyle; stagedOnly?: boolean } = {},
  settings: AppSettings
): Promise<GenerateCommitMessageResult> {
  const root = await getRepoRoot(dir)
  if (!root) throw new Error('Thư mục hiện tại không phải Git repository.')

  const style: CommitMessageStyle = options.style ?? 'conventional'
  const allChanges = await getWorkingChanges(root)
  const stagedChanges = allChanges.filter((c) => c.staged)
  const targetChanges = stagedChanges.length > 0 || options.stagedOnly ? stagedChanges : allChanges
  const usedUnstaged = stagedChanges.length === 0 && !options.stagedOnly

  if (targetChanges.length === 0) {
    throw new Error(
      options.stagedOnly ? 'Chưa có file nào được Stage để tạo commit message.' : 'Working tree sạch — chưa có thay đổi nào.'
    )
  }

  const diffArgs = stagedChanges.length > 0 ? ['diff', '--cached'] : ['diff']
  const [statRes, diffRes] = await Promise.all([
    runGit(root, [...diffArgs, '--stat']),
    runGit(root, [...diffArgs, '-U2'])
  ])

  const untracked = targetChanges.filter((c) => c.code === '?').map((c) => c.path)
  const diffSnippet = diffRes.stdout.slice(0, 12_000)

  const styleInstruction =
    style === 'vietnamese'
      ? 'Viết tiêu đề bằng tiếng Việt ngắn gọn, rõ ràng (<= 72 ký tự), chỉ 1 dòng.'
      : style === 'detailed'
        ? 'Viết theo chuẩn Conventional Commits (`feat:`, `fix:`, `chore:`, `refactor:`, `docs:`, `test:`), dòng 1 <= 72 ký tự, cách 1 dòng trống rồi gạch đầu dòng ngắn gọn các ý chính.'
        : 'Viết đúng 1 dòng theo chuẩn Conventional Commits (`feat:`, `fix:`, `chore:`, `refactor:`, `docs:`, `test:`), tối đa 72 ký tự, không giải thích thêm.'

  const prompt = [
    'Bạn là trợ lý tạo Git Commit Message chính xác từ diff.',
    styleInstruction,
    'CHỈ trả về nội dung commit message thuần (không markdown, không ```, không lời mở đầu).',
    '',
    'Danh sách file thay đổi:',
    targetChanges
      .slice(0, 40)
      .map((c) => `${c.code} ${c.path}`)
      .join('\n'),
    statRes.stdout.trim() ? `\nDiff stat:\n${statRes.stdout.trim()}` : '',
    untracked.length > 0 ? `\nFile mới (untracked): ${untracked.slice(0, 20).join(', ')}` : '',
    diffSnippet.trim() ? `\nDiff:\n${diffSnippet}` : ''
  ]
    .filter(Boolean)
    .join('\n')

  try {
    const ai = await runOneShotAiPrompt({
      cwd: root,
      prompt,
      preferredProvider: options.provider,
      settings,
      timeoutMs: 20_000
    })
    const parsed = sanitizeCommitMessageText(ai.text)
    if (parsed.subject) {
      return {
        ...parsed,
        source: 'ai',
        provider: ai.provider,
        model: ai.model,
        stagedCount: stagedChanges.length,
        usedUnstaged
      }
    }
  } catch {
    // Fallback an toàn về heuristic nếu CLI chưa đăng nhập / timeout
  }

  const fallback = generateCommitMessageHeuristic(targetChanges, diffSnippet, style)
  return {
    ...fallback,
    source: 'heuristic',
    stagedCount: stagedChanges.length,
    usedUnstaged
  }
}

/** Tách kết quả AI đề xuất merge & kiểm tra các cảnh báo an toàn trước khi cho người dùng áp dụng. */
export function parseAiConflictOutput(
  rawText: string,
  oursContent: string,
  theirsContent: string
): { resolvedContent: string; explanation: string; hasRemainingMarkers: boolean; warnings: string[] } {
  const expMatch = rawText.match(/<explanation>([\s\S]*?)<\/explanation>/i)
  const fileMatch = rawText.match(/<resolved_file>([\s\S]*?)<\/resolved_file>/i)

  let explanation = expMatch ? expMatch[1].trim() : ''
  let resolvedContent = fileMatch ? fileMatch[1] : ''

  // Bỏ newline mở đầu/kết thúc sát thẻ XML nếu có
  if (fileMatch) {
    resolvedContent = resolvedContent.replace(/^\r?\n/, '').replace(/\r?\n$/, '')
    if (oursContent.endsWith('\n') || theirsContent.endsWith('\n')) {
      if (resolvedContent && !resolvedContent.endsWith('\n')) resolvedContent += '\n'
    }
  } else {
    const fence = rawText.match(/```(?:[a-zA-Z0-9_+-]+)?\r?\n([\s\S]*?)```/)
    if (fence) {
      resolvedContent = fence[1]
      if (!explanation) {
        explanation = rawText.replace(fence[0], '').trim().slice(0, 500)
      }
    } else {
      resolvedContent = rawText
    }
  }

  if (!explanation) {
    explanation = 'AI đã hợp nhất thay đổi của cả hai nhánh và loại bỏ các vùng đánh dấu xung đột.'
  }

  const hasRemainingMarkers = hasConflictMarkers(resolvedContent)
  const warnings: string[] = []
  if (hasRemainingMarkers) {
    warnings.push('Nội dung đề xuất vẫn còn ký hiệu xung đột (<<<<<<< / ======= / >>>>>>>). Cần chỉnh tay thêm.')
  }
  if (!resolvedContent.trim() && (oursContent.trim() || theirsContent.trim())) {
    warnings.push('Nội dung đề xuất bị trống — tuyệt đối kiểm tra trước khi áp dụng.')
  }
  const minNonEmptyLen = Math.min(oursContent.length, theirsContent.length)
  if (minNonEmptyLen > 200 && resolvedContent.length < minNonEmptyLen * 0.4) {
    warnings.push('Nội dung đề xuất ngắn hơn bất thường so với 2 nhánh gốc (>60% độ dài bị giảm). Hãy đối chiếu kỹ Diff!')
  }

  return { resolvedContent, explanation, hasRemainingMarkers, warnings }
}

/** Yêu cầu AI đọc 3-way conflict (:1 base, :2 ours, :3 theirs) và trả về bản đề xuất an toàn (chưa ghi đè ổ đĩa). */
export async function aiResolveConflictFile(
  repoRoot: string,
  filePath: string,
  options: { provider?: ProviderId; extraInstruction?: string } = {},
  settings: AppSettings
): Promise<AiConflictResolveResult> {
  const root = await getRepoRoot(repoRoot)
  if (!root) throw new Error('Không tìm thấy repository gốc.')

  const abs = resolveSafeRepoPath(root, filePath)
  const [baseRes, oursRes, theirsRes] = await Promise.all([
    runGit(root, ['show', `:1:${filePath}`]),
    runGit(root, ['show', `:2:${filePath}`]),
    runGit(root, ['show', `:3:${filePath}`])
  ])

  const oursContent = oursRes.code === 0 ? oursRes.stdout : ''
  const theirsContent = theirsRes.code === 0 ? theirsRes.stdout : ''
  const baseContent = baseRes.code === 0 ? baseRes.stdout : ''
  const diskContent = fs.existsSync(abs) ? fs.readFileSync(abs, 'utf8') : ''

  const maxSize = 240_000
  if (
    oursContent.includes('\0') ||
    theirsContent.includes('\0') ||
    diskContent.includes('\0')
  ) {
    throw new Error('File nhị phân không hỗ trợ giải quyết xung đột bằng AI.')
  }
  if (oursContent.length > maxSize || theirsContent.length > maxSize || diskContent.length > maxSize) {
    throw new Error('File quá lớn (>240 KB) — hãy xử lý trực tiếp hoặc nhờ AI Agent trong phiên chat.')
  }

  const prompt = [
    `Hãy giải quyết xung đột Git (3-way merge) cho file: ${filePath}`,
    'MỤC TIÊU BẮT BUỘC:',
    '1. Giữ nguyên toàn bộ phần code không xung đột, format & thụt lề đúng của file.',
    '2. Hợp nhất logic hợp lý nhất của cả OURS và THEIRS dựa trên BASE chung, không làm mất tính năng của bên nào.',
    '3. Loại bỏ 100% các marker <<<<<<<, =======, >>>>>>>.',
    '4. KHÔNG sửa file trực tiếp trên đĩa — chỉ xuất kết quả theo đúng định dạng sau:',
    '<explanation>Tóm tắt ngắn bằng tiếng Việt bạn đã hợp nhất thế nào và vì sao an toàn.</explanation>',
    '<resolved_file>',
    '(toàn bộ nội dung file hoàn chỉnh sau khi merge)',
    '</resolved_file>',
    options.extraInstruction?.trim() ? `\nYêu cầu bổ sung từ người dùng: ${options.extraInstruction.trim()}` : '',
    baseContent ? `\n--- BASE (:1:${filePath}) ---\n${baseContent}` : '',
    `\n--- OURS / Nhánh hiện tại (:2:${filePath}) ---\n${oursContent}`,
    `\n--- THEIRS / Nhánh đang merge vào (:3:${filePath}) ---\n${theirsContent}`,
    `\n--- FILE ĐANG XUNG ĐỘT TRÊN ĐĨA ---\n${diskContent}`
  ]
    .filter(Boolean)
    .join('\n')

  const ai = await runOneShotAiPrompt({
    cwd: root,
    prompt,
    preferredProvider: options.provider,
    settings,
    timeoutMs: 60_000
  })

  const parsed = parseAiConflictOutput(ai.text, oursContent, theirsContent)
  return {
    filePath,
    resolvedContent: parsed.resolvedContent,
    explanation: parsed.explanation,
    hasRemainingMarkers: parsed.hasRemainingMarkers,
    source: 'ai',
    provider: ai.provider,
    model: ai.model,
    warnings: parsed.warnings
  }
}
