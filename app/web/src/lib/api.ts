// api.ts -- backend API wrapper (with PIN gate + configurable base URL)

let _baseUrl = ''  // empty = use current origin (server mode)

/** Set base URL (receiver mode: server's address) */
export function setBaseUrl(url: string) { _baseUrl = url }
export function getBaseUrl(): string { return _baseUrl }

/** Get effective base URL */
function base(): string { return _baseUrl || '' }

// C2: external mode = receiver connected to server's external port (8766)
// _baseUrl empty = local/Tauri embedded; non-empty = connecting to peer server
export function isExternalMode(): boolean {
  return !!_baseUrl && _baseUrl.length > 0
}

/** Read PIN from sessionStorage */
export function currentPin(): string {
  try { return sessionStorage.getItem('fs_pin') || '' } catch { return '' }
}

// N8: clientId for session ownership (persisted in sessionStorage for resume)
export function getClientId(): string {
  try {
    let id = sessionStorage.getItem('fs_client_id')
    if (!id) {
      id = crypto.randomUUID?.() || Date.now().toString(16)
      sessionStorage.setItem('fs_client_id', id)
    }
    return id
  } catch { return '' }
}

/** fetch with PIN + client headers */
export async function fsFetch(url: string, options?: RequestInit): Promise<Response> {
  const pin = currentPin()
  const clientId = getClientId()
  const headers = new Headers(options?.headers)
  if (pin) headers.set('x-pin', pin)
  // N8: x-fs-client for session ownership verification
  if (clientId) headers.set('x-fs-client', clientId)
  return fetch(`${base()}${url}`, { ...options, headers })
}

// ---- Types ----

export interface InfoResp {
  mode: 'local' | 'external'
  hostname?: string
  port: number
  ips?: string[]
  urls?: string[]
  download_dir?: string
}

export interface FileItem {
  name: string
  size: number
  size_text: string
  mtime: number
}

export interface PendingRequest {
  id: string
  files: { name: string; size: number; sha256?: string; path?: string }[]
  total_size: number
  created: number
}

export interface LogData {
  lines: string[]
  total: number
}

// ---- API calls ----

export async function fetchInfo(): Promise<InfoResp> {
  const res = await fsFetch('/api/info')
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function fetchPin(): Promise<string> {
  const res = await fetch(`${base()}/api/pin`)
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const data = await res.json()
  return data.pin || ''
}

// T01b/U6: PIN 校验专用端点（external 没有 /api/files）。支持显式 PIN ——
// storage 只在校验通过后才写，不能依赖它（否则校验前读不到 PIN）。
export async function authCheck(pinOverride?: string): Promise<boolean> {
  const res = await fsFetch('/api/auth/check', pinOverride ? { headers: { 'x-pin': pinOverride } } : undefined)
  return res.ok
}

export async function fetchFiles(): Promise<{ count: number; files: FileItem[] }> {
  const res = await fsFetch('/api/files')
  // T01: external Router 没有 /api/files —— 只有 404 才代表"端点不存在"。
  // 403（PIN 错）/5xx（服务端故障）必须继续抛，不许被当成空列表静默吞掉。
  if (res.status === 404) return { count: 0, files: [] }
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function fetchPending(): Promise<{ requests: PendingRequest[] }> {
  const res = await fsFetch('/api/upload/requests')
  if (!res.ok) return { requests: [] }
  return res.json()
}

export async function confirmRequest(requestId: string, accept: boolean): Promise<any> {
  const res = await fsFetch('/api/upload/confirm', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ request_id: requestId, accept }),
  })
  return res.json()
}

export async function requestUpload(files: { name: string; size: number; sha256?: string; path?: string }[]): Promise<string> {
  const res = await fsFetch('/api/upload/request', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ files }),
  })
  if (!res.ok) {
    const detail = await extractDetail(res)
    throw new Error(detail || `HTTP ${res.status}`)
  }
  const data = await res.json()
  return data.request_id
}

async function extractDetail(res: Response): Promise<string> {
  try { const data = await res.json(); return data.detail || '' } catch { return '' }
}

export async function setPin(pin: string): Promise<{ ok: boolean; pin?: string; detail?: string }> {
  const res = await fsFetch('/api/pin/set', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ pin }),
  })
  return res.json()
}

export async function setDir(dir: string): Promise<{ ok: boolean; dir?: string; detail?: string }> {
  const res = await fsFetch('/api/dir', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ dir }),
  })
  return res.json()
}

export async function fetchLogs(): Promise<LogData> {
  // U4: /api/logs 在 pin_gate 之后，必须走带 x-pin 的 fsFetch
  const res = await fsFetch('/api/logs')
  if (!res.ok) return { lines: [], total: 0 }
  return res.json()
}

export async function sendClipboard(text: string): Promise<{ ok: boolean }> {
  const res = await fsFetch('/api/clipboard/send', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text }),
  })
  return res.json()
}

export async function fetchClipboard(): Promise<{ text: string; mtime: number }> {
  const res = await fsFetch('/api/clipboard')
  if (!res.ok) return { text: '', mtime: 0 }
  return res.json()
}

// T3.1: server-side directory browser
export async function fetchDirList(path: string): Promise<{ path: string; parent: string; dirs: string[]; root: string }> {
  const res = await fsFetch(`/api/dir/list?path=${encodeURIComponent(path)}`)
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

// T3.1: download token (short-lived, bound to filename, one-time)
export async function fetchDownloadToken(filename: string): Promise<{ token: string; expires_in: number }> {
  const res = await fsFetch(`/api/download-token?filename=${encodeURIComponent(filename)}`)
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}
