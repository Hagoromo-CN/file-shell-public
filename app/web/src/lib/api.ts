// api.ts — 后端 API 封装（带 PIN 门禁）

/** 从 sessionStorage 读 PIN */
export function currentPin(): string {
  try { return sessionStorage.getItem('fs_pin') || '' } catch { return '' }
}

/** 带 PIN 的 fetch 封装 */
export async function fsFetch(url: string, options?: RequestInit): Promise<Response> {
  const pin = currentPin()
  const headers = new Headers(options?.headers)
  if (pin) headers.set('x-pin', pin)
  return fetch(url, { ...options, headers })
}

// ---- 类型 ----

export interface InfoResp {
  hostname: string
  port: number
  ips: string[]
  urls: string[]
  download_dir: string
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

// ---- API 调用 ----

export async function fetchInfo(): Promise<InfoResp> {
  const res = await fsFetch('/api/info')
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.json()
}

export async function fetchPin(): Promise<string> {
  const res = await fetch('/api/pin')
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const data = await res.json()
  return data.pin || ''
}

export async function fetchFiles(): Promise<{ count: number; files: FileItem[] }> {
  const res = await fsFetch('/api/files')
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

/** 从错误响应提取 detail 字段 */
async function extractDetail(res: Response): Promise<string> {
  try {
    const data = await res.json()
    return data.detail || ''
  } catch { return '' }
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
  const res = await fetch('/api/logs')
  if (!res.ok) return { lines: [], total: 0 }
  return res.json()
}

export async function fetchHotspot(): Promise<{ ssid: string; password: string; configured: boolean }> {
  const res = await fetch('/api/hotspot')
  if (!res.ok) return { ssid: '', password: '', configured: false }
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
