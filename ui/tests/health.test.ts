import { describe, expect, it } from 'vitest'
import type { HealthChecks, HealthSnapshot } from '../src/shared/types/health'
import { CPU_SUSTAINED, folderCrumbs, formatBytes, formatUptime, healthRows } from '../src/shared/utils/health'

const GB = 1024 ** 3
const snap = (p: Partial<HealthSnapshot> = {}): HealthSnapshot => ({
  cpu: 5, cpuName: '', cores: 8, memUsed: 8 * GB, memTotal: 32 * GB, uptimeSecs: 3600, netDown: 0, netUp: 0, processes: [],
  drives: [{ mount: 'C:', name: '', total: 200 * GB, free: 100 * GB }], ...p
})
const good: HealthChecks = {
  defender: { realtime: true, signatureAgeDays: 0 }, firewallOff: [], disks: [{ name: 'SSD', health: 0 }],
  battery: { percent: 90, charging: true, healthPercent: 95 }, temperatureC: 60, rebootPending: false
}
const problems = (s: HealthSnapshot | null, c: HealthChecks | null, cpu: number[] = []): string[] =>
  healthRows(s, c, cpu).filter((r) => r.level !== 'ok').map((r) => `${r.id}:${r.level}`)

describe('healthRows', () => {
  it('finds nothing wrong with a healthy machine', () => {
    expect(problems(snap(), good)).toEqual([])
    expect(healthRows(null, null, [])).toEqual([])
  })
  it('puts the most serious problem first', () => {
    const drives = [{ mount: 'C:', name: '', total: 100 * GB, free: 8 * GB }, { mount: 'D:', name: '', total: 100 * GB, free: 2 * GB }]
    expect(problems(snap({ drives, memUsed: 30 * GB, uptimeSecs: 20 * 86_400 }), { ...good, rebootPending: true })).toEqual([
      'drive-D::err', 'drive-C::warn', 'memory:warn', 'uptime:warn', 'reboot:warn'
    ])
  })
  it('reports protection, disk, heat and battery problems', () => {
    expect(problems(null, {
      defender: { realtime: false, signatureAgeDays: 0 }, firewallOff: ['Public'], disks: [{ name: 'HDD', health: 2 }, { name: 'USB', health: 5 }],
      battery: { percent: 50, charging: false, healthPercent: 40 }, temperatureC: 97, rebootPending: false
    }).sort()).toEqual(['antivirus:err', 'battery:warn', 'disk-0:err', 'firewall:err', 'temperature:err'])
  })
  it('trusts another antivirus when Defender is off, and skips what Windows did not answer', () => {
    expect(problems(null, { defender: { realtime: false, signatureAgeDays: 99 }, antivirus: [{ name: 'Kaspersky', on: true }], rebootPending: false })).toEqual([])
    expect(healthRows(null, { rebootPending: false }, [])).toEqual([])
  })
  it('only calls the CPU overloaded when it stays high', () => {
    expect(problems(snap(), null, Array(CPU_SUSTAINED - 1).fill(99))).toEqual([])
    expect(problems(snap(), null, [10, ...Array(CPU_SUSTAINED).fill(99)])).toEqual(['cpu:warn'])
  })
})

it('splits a path into openable parts', () => {
  expect(folderCrumbs('C:\\Users\\a')).toEqual([{ name: 'C:', path: 'C:\\' }, { name: 'Users', path: 'C:\\Users' }, { name: 'a', path: 'C:\\Users\\a' }])
  expect(folderCrumbs('C:\\')).toEqual([{ name: 'C:', path: 'C:\\' }])
})

it('formats sizes and uptime', () => {
  expect([0, 0.4, 512, 1536, 33 * GB].map(formatBytes)).toEqual(['0 B', '0 B', '512 B', '1,5 KB', '33 GB'])
  expect([90, 3720, 90_000].map(formatUptime)).toEqual(['1 phút', '1 giờ 2 phút', '1 ngày 1 giờ'])
})
