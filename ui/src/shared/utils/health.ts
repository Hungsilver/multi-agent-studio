import type { HealthChecks, HealthSnapshot, WindowsSettingsPage } from '../types/health'

export type HealthLevel = 'ok' | 'warn' | 'err'

/** Nơi xử lý: trang cài đặt của Windows, thứ chiếm chỗ trên ổ đĩa, hoặc danh sách ứng dụng nặng. */
export type HealthFix = { page: WindowsSettingsPage } | { drive: string } | { sort: 'cpu' | 'memory' }

export interface HealthRow {
  id: string
  label: string
  value: string
  level: HealthLevel
  fix?: HealthFix
}

const DAY = 86_400
/** Số lần đo (2 giây một lần) CPU phải cao liên tục thì mới coi là quá tải. */
export const CPU_SUSTAINED = 15

export function formatBytes(n: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const i = n < 1 ? 0 : Math.min(units.length - 1, Math.floor(Math.log2(n) / 10))
  const v = n / 1024 ** i
  return `${v.toLocaleString('vi-VN', { maximumFractionDigits: v < 10 && i > 0 ? 1 : 0 })} ${units[i]}`
}

export function formatUptime(secs: number): string {
  const d = Math.floor(secs / DAY)
  const h = Math.floor((secs % DAY) / 3600)
  if (d > 0) return `${d} ngày ${h} giờ`
  return h > 0 ? `${h} giờ ${Math.floor((secs % 3600) / 60)} phút` : `${Math.floor(secs / 60)} phút`
}

/** Tách `C:\Users\a` thành C:, Users, a; mỗi phần kèm đường dẫn đầy đủ. */
export function folderCrumbs(path: string): Array<{ name: string; path: string }> {
  const parts = path.split('\\').filter(Boolean)
  return parts.map((name, i) => ({ name, path: i === 0 ? `${name}\\` : parts.slice(0, i + 1).join('\\') }))
}

export function driveLevel(d: { total: number; free: number }): HealthLevel {
  const ratio = d.free / d.total
  if (ratio < 0.05) return 'err'
  return ratio < 0.1 ? 'warn' : 'ok'
}

/** Mọi mục đã đo được, việc nặng nhất lên đầu. Mục Windows không trả lời thì không có, không đoán. */
export function healthRows(snap: HealthSnapshot | null, checks: HealthChecks | null, cpuHistory: number[]): HealthRow[] {
  const rows: HealthRow[] = []
  const add = (id: string, label: string, value: string, level: HealthLevel, fix?: HealthFix): void => void rows.push({ id, label, value, level, fix: level === 'ok' ? undefined : fix })

  if (snap) {
    for (const d of snap.drives) {
      const level = driveLevel(d)
      if (level !== 'ok') add(`drive-${d.mount}`, `Ổ ${d.mount} sắp đầy`, `còn ${formatBytes(d.free)}`, level, { drive: d.mount })
    }
    const mem = snap.memUsed / snap.memTotal
    add('memory', mem >= 0.9 ? 'RAM gần hết' : 'RAM', `còn ${formatBytes(snap.memTotal - snap.memUsed)}`, mem >= 0.9 ? 'warn' : 'ok', { sort: 'memory' })
    const recent = cpuHistory.slice(-CPU_SUSTAINED)
    if (recent.length === CPU_SUSTAINED && recent.every((c) => c >= 90)) add('cpu', 'CPU quá tải', `trên 90% suốt ${CPU_SUSTAINED * 2} giây`, 'warn', { sort: 'cpu' })
    const longRun = snap.uptimeSecs >= 14 * DAY
    add('uptime', longRun ? 'Lâu chưa khởi động lại' : 'Thời gian chạy', formatUptime(snap.uptimeSecs), longRun ? 'warn' : 'ok')
  }
  if (checks) {
    const { defender, antivirus, firewallOff, disks, battery, temperatureC } = checks
    const other = antivirus?.find((a) => a.on && !/defender/i.test(a.name))
    if (other) add('antivirus', 'Chống virus', other.name, 'ok')
    else if (defender) {
      if (!defender.realtime) add('antivirus', 'Chống virus đang tắt', 'Windows Defender', 'err', { page: 'security' })
      else if (defender.signatureAgeDays > 7) add('antivirus', 'Dữ liệu chống virus đã cũ', `${defender.signatureAgeDays} ngày`, 'warn', { page: 'security' })
      else add('antivirus', 'Chống virus', 'Windows Defender', 'ok')
    }
    if (firewallOff) add('firewall', firewallOff.length ? 'Tường lửa đang tắt' : 'Tường lửa', firewallOff.length ? firewallOff.join(', ') : 'đang bật', firewallOff.length ? 'err' : 'ok', { page: 'security' })
    for (const [i, d] of (disks ?? []).entries()) {
      if (d.health === 2 || d.health === 1) add(`disk-${i}`, d.health === 2 ? 'Ổ cứng hỏng, hãy sao lưu ngay' : 'Ổ cứng có dấu hiệu lỗi, nên sao lưu', d.name, 'err')
      else if (d.health === 0) add(`disk-${i}`, 'Ổ cứng', `${d.name}, tốt`, 'ok')
    }
    if (temperatureC !== undefined) add('temperature', temperatureC >= 90 ? 'Máy quá nóng' : 'Nhiệt độ', `${temperatureC}°C`, temperatureC >= 95 ? 'err' : temperatureC >= 90 ? 'warn' : 'ok', { sort: 'cpu' })
    if (battery) {
      const worn = battery.healthPercent !== null && battery.healthPercent < 60
      const charge = `${battery.percent}%${battery.charging ? ', đang cắm sạc' : ''}`
      add('battery', worn ? 'Pin đã chai' : 'Pin', battery.healthPercent === null ? charge : `${charge}, dung lượng còn ${battery.healthPercent}% so với lúc mới`, worn ? 'warn' : 'ok', { page: 'battery' })
    }
    if (checks.rebootPending) add('reboot', 'Windows chờ khởi động lại', 'để cài xong bản cập nhật', 'warn', { page: 'update' })
  }
  const rank = { err: 0, warn: 1, ok: 2 }
  return rows.sort((a, b) => rank[a.level] - rank[b.level])
}
