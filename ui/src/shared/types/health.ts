export interface HealthDrive {
  mount: string
  name: string
  total: number
  free: number
}

export interface HealthProcess {
  name: string
  pids: number[]
  /** Percent of the whole machine. */
  cpu: number
  memory: number
  protected: boolean
}

export interface HealthSnapshot {
  cpu: number
  cpuName: string
  cores: number
  memUsed: number
  memTotal: number
  uptimeSecs: number
  /** Bytes per second; null on the first reading. */
  netDown: number | null
  netUp: number | null
  drives: HealthDrive[]
  processes: HealthProcess[]
}

/** A missing field means Windows did not answer that question. */
export interface HealthChecks {
  defender?: { realtime: boolean; signatureAgeDays: number }
  antivirus?: Array<{ name: string; on: boolean }>
  firewallOff?: string[]
  /** 0 healthy, 1 warning, 2 unhealthy, 5 unknown */
  disks?: Array<{ name: string; health: number }>
  battery?: { percent: number; charging: boolean; healthPercent: number | null }
  temperatureC?: number
  rebootPending: boolean
}

export interface FolderSizes {
  path: string
  total: number
  entries: Array<{ name: string; path: string; isDir: boolean; bytes: number }>
  /** Số thư mục Windows không cho đọc. */
  denied: number
  done: boolean
}

export type JunkId = 'temp' | 'dumps' | 'packages' | 'recycle'

export interface JunkGroup {
  id: JunkId
  bytes: number
  files: number
}

export interface CleanResult {
  bytes: number
  files: number
  skipped: number
}

export type StartupSource = 'userRun' | 'machineRun' | 'machineRun32' | 'userFolder' | 'machineFolder'

export interface StartupApp {
  name: string
  command: string
  source: StartupSource
  enabled: boolean
}

export type WindowsSettingsPage = 'update' | 'security' | 'storage' | 'battery'
