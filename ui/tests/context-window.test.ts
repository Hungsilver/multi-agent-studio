import { describe, expect, it } from 'vitest'
import type { AiTurn, SessionMemory } from '../src/shared/types/ai'
import { estimateSessionContextUsage } from '../src/shared/utils/context-window'

const memory: SessionMemory = {
  sessionId: 's', goal: '', summary: '', decisions: [], pinnedNotes: [], keyFiles: [], activeSkillIds: [], compactedUpToTurnIndex: 0, updatedAt: ''
}

function turn(inputTokens: number, contextTokens?: number): AiTurn {
  return {
    id: 't', sessionId: 's', turnIndex: 1, provider: 'claude', model: 'haiku', userPrompt: 'x', attachments: [],
    preTreeHash: null, postTreeHash: null, untrackedBackupId: null, status: 'completed', durationMs: 1,
    inputTokens, outputTokens: 100, costUsd: 0, createdAt: '',
    events: [{ id: 1, turnId: 't', seq: 1, event: { type: 'turn.complete', durationMs: 1, isError: false, inputTokens, contextTokens } }]
  } as AiTurn
}

describe('context usage', () => {
  it('uses the last model call size, not the summed turn input', () => {
    const u = estimateSessionContextUsage({ provider: 'claude', model: 'haiku', turns: [turn(120_000, 32_000)], memory })
    expect(u.usedTokens).toBe(32_000)
    expect(u.percent).toBe(3.2)
  })

  it('takes the size the CLI lists over the built-in one', () => {
    const args = { provider: 'codex' as const, model: 'gpt-6.2-sol', turns: [turn(120_000, 50_000)], memory }
    expect(estimateSessionContextUsage({ ...args, contextWindow: 500_000 }).percent).toBe(10)
    expect(estimateSessionContextUsage(args).limitTokens).toBe(272_000)
  })

  it('falls back to input + output for turns recorded before contextTokens existed', () => {
    const u = estimateSessionContextUsage({ provider: 'claude', model: 'haiku', turns: [turn(20_000)], memory })
    expect(u.usedTokens).toBe(20_100)
  })
})
