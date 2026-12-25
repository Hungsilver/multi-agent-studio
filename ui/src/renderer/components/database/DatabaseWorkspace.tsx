import Editor from '@monaco-editor/react'
import { ArrowLeft, Check, ChevronDown, Copy, Database, Download, Eye, EyeOff, KeyRound, Play, Plug, Plus, RefreshCw, Square, Table2, Trash2, Unplug } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import type { FormEvent } from 'react'
import type { editor } from 'monaco-editor'
import type {
  PostgresConnectionInfo,
  PostgresConnectionInput,
  PostgresProfile,
  PostgresQueryResponse,
  PostgresRelation
} from '@shared/types/database'
import postgresLogo from '../../assets/postgresql.png'
import { ensureMonacoSetup } from '../../lib/monaco-setup'
import { THEMES } from '@shared/constants/themes'
import { formatIpcError } from '../../lib/os-actions'
import { useSettingsStore } from '../../stores/useSettingsStore'
import { parsePostgresUrl } from './postgres-url'
import { ROW_COMMANDS, statementCommands } from './sql-commands'
import { registerSqlCompletion, setSqlCompletionRelations } from './sql-completion'
import { askConfirm } from '../../lib/confirm'
import { saveTextWithToast } from '../../lib/export-session'
import { toCsv } from '@shared/utils/csv'
import { toFileName } from '@shared/utils/session-export'
import { rememberSql } from './sql-history'
import { SqlHistoryMenu } from './SqlHistoryMenu'

const initialConnection: PostgresConnectionInput = {
  host: 'localhost', port: 5432, database: 'postgres', user: 'postgres', password: '', ssl: false
}
const starterSql = 'SELECT current_database(), current_user;'
const fieldClass = 'mt-1 w-full rounded border border-[var(--border)] bg-[var(--bg)] px-2.5 py-2 text-sm outline-none focus:border-[var(--accent)]'
const buttonClass = 'btn-ghost inline-flex items-center justify-center gap-1.5 rounded border border-[var(--border)] px-2.5 py-1.5 text-xs disabled:opacity-50'
const primaryClass = 'inline-flex items-center justify-center gap-1.5 rounded glass-primary bg-[var(--accent-fill)] px-3 py-2 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-50'

const profilesKey = 'multi-agent-studio.postgres-profiles'
const savedPasswordMask = '••••••••'

function readProfiles(): PostgresProfile[] {
  try {
    const profiles: unknown = JSON.parse(localStorage.getItem(profilesKey) ?? '[]')
    return Array.isArray(profiles) ? profiles.filter((item): item is PostgresProfile =>
      item && typeof item.id === 'string' && typeof item.host === 'string' &&
      Number.isInteger(item.port) && typeof item.database === 'string' && typeof item.user === 'string' &&
      typeof item.ssl === 'boolean' && typeof item.allDatabases === 'boolean' &&
      (item.credential === undefined || typeof item.credential === 'string')
    ) : []
  } catch {
    return []
  }
}

interface ConnectionRequest {
  input: PostgresConnectionInput
  allDatabases: boolean
  save: boolean
  savePassword: boolean
}

function ConnectionForm({ busy, profile, template, onSubmit }: {
  busy: boolean
  profile: PostgresProfile | null
  /** Server of the connection already open: a new connection usually goes to the same one. */
  template?: Omit<PostgresConnectionInput, 'password' | 'database'>
  onSubmit: (request: () => ConnectionRequest, test: boolean) => void
}): React.JSX.Element {
  const initial = profile ?? { ...initialConnection, ...template }
  const [host, setHost] = useState(initial.host)
  const [ssl, setSsl] = useState(initial.ssl)
  const [method, setMethod] = useState<'host' | 'url'>('host')
  const [save, setSave] = useState(Boolean(profile))
  const [password, setPassword] = useState('')
  const [showPassword, setShowPassword] = useState(false)
  const [revealedPassword, setRevealedPassword] = useState('')
  const [revealing, setRevealing] = useState(false)
  const [passwordError, setPasswordError] = useState('')

  async function togglePassword(): Promise<void> {
    setPasswordError('')
    if (showPassword) {
      setShowPassword(false)
      setRevealedPassword('')
      return
    }
    if (password || !profile?.credential) {
      setShowPassword(true)
      return
    }
    setRevealing(true)
    try {
      if (typeof window.workspaceApi.revealPostgresPassword !== 'function') {
        throw new Error('Hãy khởi động lại Multi-Agent Studio để hiện mật khẩu đã lưu.')
      }
      setRevealedPassword(await window.workspaceApi.revealPostgresPassword({ ...profile, password: '' }, profile.credential))
      setShowPassword(true)
    } catch (error) {
      const message = formatIpcError(error)
      setPasswordError(/no handler registered for ['"]postgres:reveal/i.test(message)
        ? 'Hãy khởi động lại Multi-Agent Studio để hiện mật khẩu đã lưu.'
        : message)
    } finally {
      setRevealing(false)
    }
  }

  function submit(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    const submitter = (event.nativeEvent as SubmitEvent).submitter
    onSubmit(() => {
      const fields = {
        host: host.trim(),
        port: Number(form.get('port') || 5432),
        database: String(form.get('database') || 'postgres'),
        user: String(form.get('user') ?? ''),
        password,
        ssl
      }
      return {
        input: method === 'url' ? parsePostgresUrl(String(form.get('url')), fields) : fields,
        allDatabases: false, save, savePassword: form.get('savePassword') === 'on'
      }
    }, submitter?.getAttribute('data-test-connection') === 'true')
  }

  return (
    <form onSubmit={submit} className="w-full max-w-xl rounded-xl border glass-card border-[var(--border)] bg-[var(--glass)] p-5" autoComplete="off">
      <div className="mb-5 flex items-center gap-3">
        <div className="rounded-lg bg-[var(--accent-soft)] p-2.5"><img src={postgresLogo} alt="" className="size-5 object-contain" /></div>
        <h2 className="text-base font-semibold">Kết nối PostgreSQL</h2>
      </div>
      <fieldset disabled={busy} className="space-y-3">
        <label className="block text-xs">Kiểu kết nối
          <select value={method} className={fieldClass} onChange={(event) => {
            const value = event.target.value === 'url' ? 'url' : 'host'
            setMethod(value)
            if (value === 'url') setSsl(true)
          }}>
            <option value="host">Host và port</option>
            <option value="url">URL PostgreSQL</option>
          </select>
        </label>
        {method === 'url' ? (
          <label className="block text-xs">URL
            <input name="url" type="password" required className={fieldClass} placeholder="postgresql://host:5432/database" />
          </label>
        ) : <>
        <div className="grid grid-cols-[minmax(0,1fr)_6rem] gap-3">
          <label className="text-xs">Host
            <input name="host" required value={host} className={fieldClass} onChange={(event) => {
              const value = event.target.value
              setHost(value)
              setSsl(!['localhost', '127.0.0.1', '::1', ''].includes(value.trim().toLowerCase()))
            }} />
          </label>
          <label className="text-xs">Port
            <input name="port" type="number" min="1" max="65535" required defaultValue={initial.port} className={fieldClass} />
          </label>
        </div>
        <label className="block text-xs">Database
          <input name="database" defaultValue={initial.database} className={fieldClass} placeholder="postgres" />
          <span className="mt-1 block text-[10px] text-[var(--muted)]">Sau khi kết nối có thể đổi sang database khác cùng máy chủ.</span>
        </label>
        </>}
        <div className="grid grid-cols-2 gap-3">
          <label className="text-xs">Người dùng
            <input name="user" autoComplete="username" required={method === 'host'} defaultValue={initial.user} className={fieldClass} />
          </label>
          <div className="text-xs">
            <label htmlFor="postgres-password">Mật khẩu</label>
            <div className="relative">
              <input
                id="postgres-password"
                name="password"
                type={showPassword ? 'text' : 'password'}
                autoComplete="off"
                className={`${fieldClass} pr-9 placeholder:text-[var(--muted)] placeholder:opacity-100`}
                placeholder={profile?.credential ? savedPasswordMask : undefined}
                aria-describedby={profile?.credential ? 'postgres-saved-password' : undefined}
                value={password || (showPassword ? revealedPassword : '')}
                onChange={(event) => {
                  setPassword(event.target.value)
                  setRevealedPassword('')
                }}
              />
              <button type="button" className="btn-ghost absolute inset-y-1 right-1 mt-1 grid w-7 place-items-center rounded text-[var(--muted)]"
                title={showPassword ? 'Ẩn mật khẩu' : 'Hiện mật khẩu'}
                aria-label={showPassword ? 'Ẩn mật khẩu' : 'Hiện mật khẩu'}
                disabled={revealing} onClick={() => void togglePassword()}>
                {showPassword ? <EyeOff className="size-4" aria-hidden="true" /> : <Eye className="size-4" aria-hidden="true" />}
              </button>
            </div>
            {profile?.credential && <span id="postgres-saved-password" className="mt-1 block text-[10px] text-[var(--muted)]">Đã lưu · nhập để thay thế</span>}
            {passwordError && <p role="alert" className="mt-1 text-[var(--err)]">{passwordError}</p>}
          </div>
        </div>
        <label className="block text-xs">SSL
          <select name="ssl" value={ssl ? 'verify' : 'disable'} onChange={(event) => setSsl(event.target.value === 'verify')} className={fieldClass}>
            <option value="verify">Xác minh chứng chỉ máy chủ</option>
            <option value="disable">Tắt SSL</option>
          </select>
        </label>
        <div className="flex flex-wrap gap-x-4 gap-y-2 text-xs">
          <label className="flex items-center gap-2"><input type="checkbox" checked={save} onChange={(event) => setSave(event.target.checked)} />Lưu kết nối</label>
          <label className="flex items-center gap-2"><input type="checkbox" key={String(save)} name="savePassword" disabled={!save} defaultChecked={Boolean(profile?.credential) && save} />Lưu mật khẩu</label>
        </div>
        <div className="flex flex-wrap justify-between gap-2 border-t border-[var(--border)] pt-3">
          <button type="submit" className={`${primaryClass} order-2`}><Plug className="h-3.5 w-3.5" aria-hidden="true" />{busy ? 'Đang xử lý…' : 'Kết nối'}</button>
          <button type="submit" data-test-connection="true" className={`${buttonClass} order-1`}>Test Connection</button>
        </div>
      </fieldset>
    </form>
  )
}

function ResultGrid({ response, statement, name }: { response: PostgresQueryResponse; statement?: string; name: string }): React.JSX.Element {
  // Last statement first: in `BEGIN; UPDATE …` or `SET …; SELECT …` that is the one the user wants.
  const [index, setIndex] = useState(() => Math.max(0, response.results.length - 1))
  const item = response.results[index]
  const cmds = statement ? statementCommands(statement) : []
  const commandAt = (i: number): string => (cmds.length === response.results.length ? cmds[i] : response.results[i].columns.length ? 'SELECT' : 'OK')
  const command = item ? commandAt(index) : ''
  const countsRows = ROW_COMMANDS.has(command)
  const [copied, setCopied] = useState(false)
  const copyTsv = (): void => {
    if (!item) return
    // Tab-separated so it pastes straight into Excel/Sheets; tabs/newlines inside cells would break the grid.
    const cell = (v: string | null): string => (v ?? '').replace(/[\t\r\n]+/g, ' ')
    const text = [item.columns.map(cell).join('\t'), ...item.rows.map((r) => r.map(cell).join('\t'))].join('\n')
    void navigator.clipboard.writeText(text).then(() => {
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1500)
    })
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-[var(--border)] px-3 py-2 text-xs">
        {response.results.length > 1 && (
          <select aria-label="Tập kết quả" className="rounded border border-[var(--border)] bg-[var(--surface)] px-2 py-1" value={index} onChange={(event) => setIndex(Number(event.target.value))}>
            {response.results.map((_result, i) => <option key={i} value={i}>{i + 1}. {commandAt(i)}</option>)}
          </select>
        )}
        <span className="font-medium text-[var(--ok)]">{command || 'Đã thực thi'}</span>
        {item && (
          <span>
            {item.columns.length
              ? item.truncated && item.rowCount !== null && item.rowCount > item.rows.length
                ? `${item.rows.length.toLocaleString('vi-VN')} / ${item.rowCount.toLocaleString('vi-VN')} dòng hiển thị`
                : `${item.rows.length.toLocaleString('vi-VN')} dòng hiển thị`
              : item.rowCount !== null && countsRows
                ? `${item.rowCount.toLocaleString('vi-VN')} dòng ảnh hưởng`
                : 'Đã hoàn tất'}
          </span>
        )}
        <span className="text-[var(--muted)]">{response.elapsedMs.toLocaleString('vi-VN')} ms</span>
        {item?.truncated && <span className="text-[var(--warn)]">Kết quả đã rút gọn</span>}
        {response.omittedResults > 0 && <span className="text-[var(--warn)]">Còn {response.omittedResults} tập kết quả</span>}
        {item && item.columns.length > 0 && item.rows.length > 0 && <div className="ml-auto flex gap-1">
          <button type="button" className="btn-ghost inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[var(--muted)]"
            title="Lưu các dòng đang hiển thị ra file CSV"
            onClick={() => void saveTextWithToast('Lưu kết quả ra CSV', toFileName(name, 'csv'), toCsv(item.columns, item.rows))}>
            <Download className="h-3.5 w-3.5" aria-hidden="true" />CSV
          </button>
          <button type="button" className="btn-ghost inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[var(--muted)]"
            title="Chép các dòng đang hiển thị (dạng TSV, dán được vào Excel)" onClick={copyTsv}>
            {copied ? <Check className="h-3.5 w-3.5 text-[var(--ok)]" aria-hidden="true" /> : <Copy className="h-3.5 w-3.5" aria-hidden="true" />}
            {copied ? 'Đã chép' : 'Chép'}
          </button>
        </div>}
      </div>
      {item && item.columns.length > 0 && (
        <div className="min-h-0 flex-1 overflow-auto">
          <table className="w-max min-w-full whitespace-nowrap text-left text-xs">
            <thead className="sticky top-0 bg-[var(--surface-elevated)]">
              <tr>
                <th scope="col" className="border-b border-[var(--border)] px-3 py-2 text-[var(--muted)]">#</th>
                {item.columns.map((name, i) => <th scope="col" key={i} className="border-b border-l border-[var(--border)] px-3 py-2 font-medium">{name}</th>)}
              </tr>
            </thead>
            <tbody>
              {item.rows.map((row, i) => (
                <tr key={i} className="hover:bg-[var(--hover)]">
                  <th scope="row" className="border-b border-[var(--border)] px-3 py-1.5 text-right font-normal text-[var(--muted)]">{i + 1}</th>
                  {row.map((value, j) => (
                    <td key={j} title={value ?? 'NULL'} className="max-w-96 truncate border-b border-l border-[var(--border)] px-3 py-1.5 font-mono">
                      {value ?? <span className="italic text-[var(--muted)]">NULL</span>}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          {item.rows.length === 0 && <p className="p-3 text-xs text-[var(--muted)]">Kết quả trống.</p>}
        </div>
      )}
    </div>
  )
}

/** Per-connection workspace state, kept while the user switches between connections. */
interface ConnView {
  databases: string[]
  catalog: PostgresRelation[]
  catalogLoaded: boolean
  search: string
  selected: PostgresRelation | null
  sql: string
  response: PostgresQueryResponse | null
  source: string
  /** Last known transaction state, from the most recent SQL run. */
  tx?: 'idle' | 'open' | 'failed'
  /** SQL behind `response` (for result labels); unset for table previews. */
  statement?: string
}

const emptyView = (): ConnView => ({
  databases: [], catalog: [], catalogLoaded: false, search: '', selected: null, sql: starterSql, response: null, source: 'Kết quả'
})

type MainView = 'pick' | 'setup' | 'workspace'

const sameTarget = (a: Omit<PostgresConnectionInput, 'password'>, b: Omit<PostgresConnectionInput, 'password'>): boolean =>
  a.host.toLowerCase() === b.host.toLowerCase() && a.port === b.port && a.user === b.user && a.database === b.database

export function DatabaseWorkspace({ visible }: { visible: boolean }): React.JSX.Element | null {
  const [conns, setConns] = useState<PostgresConnectionInfo[]>([])
  const [activeId, setActiveId] = useState<string | null>(null)
  const [views, setViews] = useState<Record<string, ConnView>>({})
  const [main, setMain] = useState<MainView>('pick')
  const [profiles, setProfiles] = useState(readProfiles)
  const [profile, setProfile] = useState<PostgresProfile | null>(null)
  // Messages belong to a connection ('form' for the connection form) so one
  // connection's error never shows while looking at another.
  const [messages, setMessages] = useState<Record<string, { kind: 'error' | 'notice'; text: string }>>({})
  const say = (key: string, kind: 'error' | 'notice', text: string): void => setMessages((all) => ({ ...all, [key]: { kind, text } }))
  const clearMessage = (key: string): void => setMessages(({ [key]: _gone, ...rest }) => rest)
  // Busy per connection ('form' for the connection form): a slow query on one
  // connection never blocks working on another.
  const [busyIds, setBusyIds] = useState<ReadonlySet<string>>(new Set())
  const busyRef = useRef(new Set<string>())
  const sqlEditor = useRef<editor.IStandaloneCodeEditor | null>(null)
  const theme = useSettingsStore((s) => s.settings.theme)

  const active = conns.find((c) => c.id === activeId) ?? null
  const view = (activeId && views[activeId]) || emptyView()
  const activeBusy = activeId ? busyIds.has(activeId) : false
  const formBusy = busyIds.has('form')

  const patchView = (id: string, patch: Partial<ConnView> | ((v: ConnView) => Partial<ConnView>)): void =>
    setViews((all) => {
      const cur = all[id] ?? emptyView()
      return { ...all, [id]: { ...cur, ...(typeof patch === 'function' ? patch(cur) : patch) } }
    })

  async function run(key: string, action: () => Promise<void>): Promise<void> {
    if (busyRef.current.has(key)) return
    busyRef.current.add(key)
    setBusyIds(new Set(busyRef.current))
    clearMessage(key)
    try {
      await action()
    } catch (err) {
      const code = (err as { code?: string })?.code
      // The core lost this connection (app restarted, server dropped it): forget it here too.
      if (code === 'CLOSED' && key !== 'form') {
        setConns((all) => all.filter((c) => c.id !== key))
        setActiveId((cur) => (cur === key ? null : cur))
        say('form', 'error', formatIpcError(err))
        return
      }
      say(key, code === 'CANCELLED' ? 'notice' : 'error', formatIpcError(err))
    } finally {
      busyRef.current.delete(key)
      setBusyIds(new Set(busyRef.current))
    }
  }

  useEffect(() => {
    if (visible) ensureMonacoSetup()
    else sqlEditor.current = null
  }, [visible])

  // Adopt connections the core still holds, e.g. after "Tải lại giao diện".
  useEffect(() => {
    let alive = true
    void window.workspaceApi.listPostgresConnections().then((open) => {
      if (!alive || open.length === 0) return
      setConns(open)
      setActiveId((cur) => cur ?? open[0].id)
      setMain('workspace')
    }).catch(() => {})
    return () => { alive = false }
  }, [])

  // Load schema + database list the first time a connection is shown.
  useEffect(() => {
    if (!activeId || views[activeId]?.catalogLoaded || busyRef.current.has(activeId)) return
    const id = activeId
    void run(id, async () => {
      const catalog = await window.workspaceApi.listPostgresRelations(id)
      const databases = await window.workspaceApi.listPostgresDatabases(id).catch(() => [] as string[])
      patchView(id, { catalog, databases, catalogLoaded: true })
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeId, views])

  function storeProfiles(next: PostgresProfile[]): void {
    localStorage.setItem(profilesKey, JSON.stringify(next))
    setProfiles(next)
  }

  function openSetup(next: PostgresProfile | null): void {
    setProfile(next)
    setMain('setup')
    clearMessage('form')
  }

  function activate(id: string): void {
    setActiveId(id)
    setMain('workspace')
  }

  function submitConnection(request: () => ConnectionRequest, test: boolean): void {
    void run('form', async () => {
      const { input, allDatabases, save, savePassword } = request()
      const credential = profile?.credential
      if (test) {
        await window.workspaceApi.testPostgres(input, credential)
        say('form', 'notice', 'Kết nối PostgreSQL thành công.')
        return
      }
      // Seal only a newly typed password; an unchanged saved one keeps its existing entry.
      const sealed = save && savePassword && (input.password || !credential) ? await window.workspaceApi.sealPostgresPassword(input, credential) : undefined
      const opened = await window.workspaceApi.connectPostgres(input, credential)
      setConns((all) => [...all, opened])
      setViews((all) => ({ ...all, [opened.id]: emptyView() }))
      setActiveId(opened.id)
      setMain('workspace')
      if (save) {
        const { password: _password, ...settings } = input
        const credentialKept = sealed ?? (savePassword ? profile?.credential : undefined)
        const saved = { ...settings, id: profile?.id ?? crypto.randomUUID(), allDatabases, credential: credentialKept }
        storeProfiles([...profiles.filter(({ id }) => id !== saved.id), saved])
        setProfile(saved)
        // A replaced or no-longer-saved password is removed from the credential store.
        if (profile?.credential && profile.credential !== credentialKept) void window.workspaceApi.forgetPostgresPassword(profile.credential).catch(() => {})
      }
    })
  }

  function disconnect(id: string): void {
    void run(id, async () => {
      try {
        await window.workspaceApi.disconnectPostgres(id)
      } catch (err) {
        if ((err as { code?: string })?.code !== 'TX_OPEN') throw err
        const name = conns.find((c) => c.id === id)?.database ?? ''
        if (!(await askConfirm(`Kết nối "${name}" còn transaction chưa COMMIT. Ngắt kết nối sẽ ROLLBACK toàn bộ thay đổi chưa lưu. Tiếp tục?`, { danger: true, confirmLabel: 'Ngắt kết nối' }))) return
        await window.workspaceApi.disconnectPostgres(id, true)
      }
      const rest = conns.filter((c) => c.id !== id)
      setConns(rest)
      setViews(({ [id]: _gone, ...others }) => others)
      if (activeId === id) {
        setActiveId(rest[0]?.id ?? null)
        if (rest.length === 0) setMain('pick')
      }
    })
  }

  function switchDatabase(id: string, database: string): void {
    void run(id, async () => {
      const info = await window.workspaceApi.switchPostgresDatabase(id, database)
      setConns((all) => all.map((c) => (c.id === id ? info : c)))
      // Keep the SQL the user typed; everything tied to the old database resets.
      patchView(id, (v) => ({ ...emptyView(), sql: v.sql, databases: v.databases }))
      const catalog = await window.workspaceApi.listPostgresRelations(id)
      patchView(id, { catalog, catalogLoaded: true })
    })
  }

  function inspect(relation: PostgresRelation, mode: 'data' | 'columns'): void {
    if (!active) return
    const id = active.id
    void run(id, async () => {
      patchView(id, { selected: relation, source: `${relation.schema}.${relation.name} · ${mode === 'data' ? 'Dữ liệu' : 'Cột'}`, response: null, statement: undefined })
      const response = await window.workspaceApi.inspectPostgresRelation(id, relation.schema, relation.name, mode)
      patchView(id, { response })
    })
  }

  function execute(id: string, statement: string): void {
    void run(id, async () => {
      patchView(id, { source: 'Kết quả SQL', response: null, statement })
      try {
        const response = await window.workspaceApi.queryPostgres(id, statement)
        patchView(id, { response, tx: response.transaction })
      } catch (err) {
        // A failing statement inside BEGIN leaves the transaction aborted.
        if (/Transaction hiện đang lỗi/.test(formatIpcError(err))) patchView(id, { tx: 'failed' })
        throw err
      }
    })
  }

  function runSql(): void {
    if (!active) return
    const instance = sqlEditor.current
    const selection = instance?.getSelection()
    // A real selection (even whitespace-only) never falls back to running the whole buffer.
    const statement = selection && !selection.isEmpty()
      ? (instance?.getModel()?.getValueInRange(selection) ?? '').trim()
      : view.sql.trim()
    if (!statement) return
    rememberSql(statement, `${active.host}:${active.port}/${active.database}`)
    execute(active.id, statement)
  }

  function stopQuery(): void {
    if (!active) return
    const id = active.id
    window.workspaceApi.cancelPostgresQuery(id).catch((err) => say(id, 'error', formatIpcError(err)))
  }

  // Autocomplete offers the tables of the connection on screen.
  useEffect(() => { setSqlCompletionRelations(view.catalog) }, [view.catalog])

  if (!visible) return null

  const groups = new Map<string, PostgresRelation[]>()
  const filter = view.search.trim().toLowerCase()
  for (const relation of view.catalog) {
    if (!`${relation.schema}.${relation.name}`.toLowerCase().includes(filter)) continue
    const group = groups.get(relation.schema)
    if (group) group.push(relation)
    else groups.set(relation.schema, [relation])
  }
  const showWorkspace = main === 'workspace' && active
  const message = messages[showWorkspace ? active.id : 'form']

  return (
    <section aria-label="Database" className="flex min-h-0 min-w-0 flex-1 flex-col" data-database-workspace>
      <header className="flex shrink-0 flex-wrap items-center gap-2 border-b border-[var(--border)] bg-[var(--header)] px-4 py-2.5">
        {showWorkspace
          ? <img src={postgresLogo} alt="PostgreSQL" className="size-4 object-contain" />
          : <Database className="glass-icon h-4 w-4 text-[var(--accent)]" aria-hidden="true" />}
        <h1 className="text-sm font-semibold">Database</h1>
        {showWorkspace && <>
          <span className="max-w-full truncate text-xs text-[var(--ok)]" title={`${active.user}@${active.host}:${active.port}/${active.database}`}>
            {active.database} · {active.user}@{active.host}:{active.port}
          </span>
          <button type="button" disabled={activeBusy} className={`${buttonClass} ml-auto`} onClick={() => disconnect(active.id)}>
            <Unplug className="h-3.5 w-3.5" aria-hidden="true" />Ngắt kết nối
          </button>
        </>}
      </header>
      {message && (
        <div role={message.kind === 'error' ? 'alert' : 'status'}
          className={`flex shrink-0 items-start gap-2 break-words border-b border-[var(--border)] px-4 py-2 text-xs ${message.kind === 'error' ? 'bg-[var(--err-bg)] text-[var(--err)]' : 'text-[var(--ok)]'}`}>
          <span className="min-w-0 flex-1 whitespace-pre-wrap">{message.text}</span>
          <button type="button" className="btn-ghost -my-0.5 rounded px-1.5 text-[var(--muted)]" aria-label="Đóng thông báo"
            onClick={() => clearMessage(showWorkspace ? active.id : 'form')}>×</button>
        </div>
      )}
      <div className="flex min-h-0 flex-1">
        <aside aria-label="Kết nối" className="flex w-56 shrink-0 flex-col overflow-auto border-r border-[var(--border)] bg-[var(--surface)] p-2 max-lg:w-48">
          <div className="mb-1 flex items-center justify-between px-1">
            <h2 className="text-xs font-semibold">Kết nối</h2>
            <button type="button" title="Thêm kết nối" aria-label="Thêm kết nối" className="btn-ghost rounded p-1.5"
              onClick={() => { setProfile(null); setMain('pick'); clearMessage('form') }}>
              <Plus className="h-4 w-4" aria-hidden="true" />
            </button>
          </div>
          {conns.length > 0 && (
            <div className="mb-2" data-open-connections>
              <p className="px-1 py-1 text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Đang mở</p>
              {conns.map((c) => {
                const isActive = c.id === activeId && main === 'workspace'
                return (
                  <div key={c.id} className="group flex items-center gap-0.5">
                    <button type="button" aria-pressed={isActive} onClick={() => activate(c.id)}
                      className="btn-ghost flex min-w-0 flex-1 items-center gap-2 rounded px-2 py-1.5 text-left text-xs aria-pressed:bg-[var(--sel)]"
                      title={`${c.user}@${c.host}:${c.port}/${c.database}`}>
                      <span className={`size-1.5 shrink-0 rounded-full ${busyIds.has(c.id) ? 'animate-pulse bg-[var(--warn)]' : views[c.id]?.tx === 'open' || views[c.id]?.tx === 'failed' ? 'bg-[var(--warn)]' : 'bg-[var(--ok)]'}`}
                        title={views[c.id]?.tx === 'open' ? 'Có transaction chưa COMMIT' : undefined} aria-hidden="true" />
                      <span className="min-w-0">
                        <span className="block truncate font-medium">{c.database}</span>
                        <span className="block truncate text-[10px] text-[var(--muted)]">{c.user}@{c.host}:{c.port}</span>
                      </span>
                    </button>
                    <button type="button" disabled={busyIds.has(c.id)} className="btn-ghost rounded p-1.5 opacity-60 group-hover:opacity-100"
                      title="Ngắt kết nối" aria-label={`Ngắt kết nối ${c.database}`} onClick={() => disconnect(c.id)}>
                      <Unplug className="h-3.5 w-3.5 text-[var(--muted)]" aria-hidden="true" />
                    </button>
                  </div>
                )
              })}
            </div>
          )}
          <p className="px-1 py-1 text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Đã lưu</p>
          {profiles.length === 0 && <p className="px-1 py-1 text-[11px] text-[var(--muted)]">Chưa có. Tích "Lưu kết nối" khi kết nối để dùng lại.</p>}
          {profiles.map((saved) => {
            const open = conns.find((c) => sameTarget(c, saved))
            return (
              <div key={saved.id} className="group flex items-center gap-0.5">
                <button type="button" aria-pressed={main === 'setup' && saved.id === profile?.id}
                  className="btn-ghost flex min-w-0 flex-1 items-center gap-2 rounded px-2 py-1.5 text-left text-xs aria-pressed:bg-[var(--sel)]"
                  title={open ? 'Đang mở: bấm để chuyển tới' : `${saved.user}@${saved.host}:${saved.port}/${saved.database}`}
                  onClick={() => (open ? activate(open.id) : openSetup(saved))}>
                  <img src={postgresLogo} alt="" className="size-4 shrink-0 object-contain" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium">{saved.database}</span>
                    <span className="block truncate text-[10px] text-[var(--muted)]">{saved.user}@{saved.host}:{saved.port}</span>
                  </span>
                  {saved.credential && <KeyRound className="h-3 w-3 shrink-0 text-[var(--muted)]" aria-label="Đã lưu mật khẩu" />}
                  {open && <span className="size-1.5 shrink-0 rounded-full bg-[var(--ok)]" title="Đang mở" />}
                </button>
                <button type="button" className="btn-ghost rounded p-1.5 opacity-60 group-hover:opacity-100" title="Xóa kết nối đã lưu" aria-label={`Xóa kết nối đã lưu ${saved.database}`}
                  onClick={async () => {
                    if (!(await askConfirm(`Xóa kết nối đã lưu "${saved.database} · ${saved.user}@${saved.host}:${saved.port}"${saved.credential ? ' và mật khẩu đã lưu' : ''}?`, { danger: true, confirmLabel: 'Xóa' }))) return
                    storeProfiles(profiles.filter(({ id }) => id !== saved.id))
                    if (saved.credential) void window.workspaceApi.forgetPostgresPassword(saved.credential).catch(() => {})
                    if (profile?.id === saved.id) setProfile(null)
                  }}><Trash2 className="h-3.5 w-3.5 text-[var(--muted)]" aria-hidden="true" /></button>
              </div>
            )
          })}
        </aside>

        {!showWorkspace ? (
          <div className="flex min-w-0 flex-1 flex-col items-start overflow-auto px-5 py-6">
            {main === 'setup' ? (
              <>
                <button type="button" disabled={formBusy} className="btn-ghost mb-2 inline-flex items-center gap-1 rounded px-2 py-1 text-xs"
                  onClick={() => { setMain(conns.length && activeId ? 'workspace' : 'pick'); setProfile(null); clearMessage('form') }}>
                  <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />{conns.length && activeId ? 'Quay lại kết nối đang mở' : 'Chọn loại database'}
                </button>
                <ConnectionForm key={profile?.id ?? `new:${active?.id ?? ''}`} busy={formBusy} profile={profile} onSubmit={submitConnection}
                  template={active ? { host: active.host, port: active.port, user: active.user, ssl: active.ssl } : undefined} />
              </>
            ) : (
              <>
                <h2 className="mb-1 text-sm font-semibold">Thêm kết nối</h2>
                <p className="mb-3 text-xs text-[var(--muted)]">Có thể mở nhiều kết nối cùng lúc và chuyển qua lại ở cột bên trái.</p>
                <button type="button" className="btn-ghost inline-flex min-w-44 items-center gap-3 rounded-lg border border-[var(--border)] bg-[var(--surface)] px-4 py-3 text-sm"
                  onClick={() => openSetup(null)}>
                  <img src={postgresLogo} alt="" className="size-6 object-contain" />PostgreSQL
                </button>
              </>
            )}
          </div>
        ) : (
          <>
            <aside aria-label="Schema và bảng" className="flex w-60 shrink-0 flex-col border-r border-[var(--border)] bg-[var(--surface)] max-lg:w-48">
              <div className="flex items-center justify-between px-3 pt-2">
                <h2 className="text-xs font-semibold">Schema và bảng</h2>
                <button type="button" className="btn-ghost rounded p-1.5 disabled:opacity-50" aria-label="Làm mới danh sách bảng" title="Làm mới danh sách bảng" disabled={activeBusy}
                  onClick={() => patchView(active.id, { catalogLoaded: false })}><RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /></button>
              </div>
              <div className="space-y-2 px-3 pb-2">
                {view.databases.length > 1 && (
                  <select aria-label="Database đang dùng" className={fieldClass} disabled={activeBusy} value={active.database}
                    onChange={(event) => { if (event.target.value !== active.database) switchDatabase(active.id, event.target.value) }}>
                    {!view.databases.includes(active.database) && <option>{active.database}</option>}
                    {view.databases.map((name) => <option key={name}>{name}</option>)}
                  </select>
                )}
                <input aria-label="Tìm bảng" placeholder="Tìm bảng…" className={`${fieldClass} !mt-0 !py-1.5 !text-xs`} value={view.search}
                  onChange={(event) => patchView(active.id, { search: event.target.value })} />
              </div>
              <div className="min-h-0 flex-1 overflow-auto px-2 pb-2">
                {groups.size === 0 && <p className="px-1 py-2 text-xs text-[var(--muted)]">{!view.catalogLoaded ? 'Đang đọc danh sách…' : filter ? 'Không có bảng khớp.' : 'Database này chưa có bảng hoặc view.'}</p>}
                {[...groups].map(([schema, relations]) => (
                  <details key={schema} open>
                    <summary className="flex cursor-pointer list-none items-center gap-1 py-1 text-xs font-medium">
                      <ChevronDown className="h-3.5 w-3.5 text-[var(--muted)]" aria-hidden="true" />{schema}
                      <span className="ml-auto text-[10px] text-[var(--muted)]">{relations.length}</span>
                    </summary>
                    {relations.map((relation) => {
                      const isSel = view.selected?.schema === relation.schema && view.selected.name === relation.name
                      const Icon = relation.kind === 'table' ? Table2 : Eye
                      return (
                        <button key={relation.name} type="button" title={`${relation.name} · ${relation.kind}`} aria-pressed={isSel} disabled={activeBusy}
                          onClick={() => inspect(relation, 'data')} className="btn-ghost flex w-full items-center gap-2 rounded py-1.5 pl-5 pr-1 text-left text-xs aria-pressed:bg-[var(--sel)] disabled:opacity-70">
                          <Icon className="h-3.5 w-3.5 shrink-0 text-[var(--muted)]" aria-hidden="true" />
                          <span className="truncate">{relation.name}</span>
                        </button>
                      )
                    })}
                  </details>
                ))}
              </div>
            </aside>
            <div className="flex min-w-0 flex-1 flex-col">
              <section aria-label="Trình soạn SQL" className="flex h-1/3 min-h-28 shrink-0 flex-col border-b border-[var(--border)]"
                onKeyDownCapture={(event) => {
                  if (event.key !== 'Enter' || (!event.ctrlKey && !event.metaKey)) return
                  event.preventDefault()
                  event.stopPropagation()
                  runSql()
                }}>
                <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border)] px-3 py-1.5">
                  <h2 className="text-xs font-semibold">SQL</h2>
                  {(view.tx === 'open' || view.tx === 'failed') && (
                    <div role="status" className="ml-auto flex min-w-0 items-center gap-1.5 text-[11px]" data-tx-state={view.tx}>
                      <span className={`truncate font-medium ${view.tx === 'failed' ? 'text-[var(--err)]' : 'text-[var(--warn)]'}`}>
                        {view.tx === 'failed' ? 'Transaction lỗi' : 'Transaction đang mở'}
                      </span>
                      {view.tx === 'open' && (
                        <button type="button" disabled={activeBusy} className={`${buttonClass} !py-1`} title="Lưu các thay đổi trong transaction"
                          onClick={() => execute(active.id, 'COMMIT')}>COMMIT</button>
                      )}
                      <button type="button" disabled={activeBusy} className={`${buttonClass} !py-1`} title="Huỷ các thay đổi trong transaction"
                        onClick={() => execute(active.id, 'ROLLBACK')}>ROLLBACK</button>
                    </div>
                  )}
                  <div className={view.tx === 'open' || view.tx === 'failed' ? '' : 'ml-auto'}>
                    <SqlHistoryMenu className={buttonClass} onPick={(sql) => {
                      const before = !view.sql.trim() || view.sql === starterSql ? '' : `${view.sql.trimEnd()}\n\n`
                      patchView(active.id, () => ({ sql: before + sql }))
                      // Chọn sẵn câu vừa chèn: Chạy SQL chỉ chạy câu này, không chạy lại phần đang viết
                      requestAnimationFrame(() => {
                        const instance = sqlEditor.current
                        const model = instance?.getModel()
                        if (!instance || !model) return
                        const last = model.getLineCount()
                        const first = last - sql.split('\n').length + 1
                        instance.setSelection({ startLineNumber: first, startColumn: 1, endLineNumber: last, endColumn: model.getLineMaxColumn(last) })
                        instance.revealLineInCenterIfOutsideViewport(first)
                        instance.focus()
                      })
                    }} />
                  </div>
                  {activeBusy ? (
                    <button type="button" title="Huỷ câu lệnh đang chạy trên máy chủ" className={`${buttonClass} !border-[var(--err)] !text-[var(--err)]`} onClick={stopQuery}>
                      <Square className="h-3.5 w-3.5" aria-hidden="true" />Dừng
                    </button>
                  ) : (
                    <button type="button" title="Chạy vùng chọn hoặc toàn bộ SQL (Ctrl+Enter)" className={primaryClass} disabled={!view.sql.trim()} onClick={runSql}>
                      <Play className="h-3.5 w-3.5" aria-hidden="true" />Chạy SQL
                    </button>
                  )}
                </div>
                <div className="min-h-0 flex-1">
                  <Editor height="100%" language="sql" theme={THEMES[theme]?.isDark === false ? 'light' : 'vs-dark'} value={view.sql}
                    onMount={(instance, monaco) => { sqlEditor.current = instance; registerSqlCompletion(monaco) }}
                    onChange={(value) => patchView(active.id, { sql: value ?? '' })}
                    options={{ ariaLabel: 'Câu lệnh SQL', minimap: { enabled: false }, scrollBeyondLastLine: false, fontSize: 13, wordWrap: 'on' }} />
                </div>
              </section>
              <section aria-label="Kết quả PostgreSQL" className="flex min-h-0 flex-1 flex-col">
                <div className="flex shrink-0 flex-wrap items-center gap-1.5 border-b border-[var(--border)] px-3 py-1.5">
                  <h2 className="mr-auto truncate text-xs font-semibold">{view.source}</h2>
                  {view.selected && <>
                    <button type="button" disabled={activeBusy} className={buttonClass} onClick={() => inspect(view.selected!, 'data')}>Dữ liệu</button>
                    <button type="button" disabled={activeBusy} className={buttonClass} onClick={() => inspect(view.selected!, 'columns')}>Cấu trúc cột</button>
                  </>}
                </div>
                {activeBusy && !view.response && <p role="status" className="p-3 text-xs text-[var(--muted)]">Đang xử lý…</p>}
                {!activeBusy && !view.response && <p className="p-3 text-xs text-[var(--muted)]">Chọn bảng để xem dữ liệu hoặc chạy câu lệnh SQL.</p>}
                {view.response && <ResultGrid key={`${active.id}:${view.source}`} response={view.response} statement={view.statement} name={view.statement ? active.database : view.source} />}
              </section>
            </div>
          </>
        )}
      </div>
    </section>
  )
}
