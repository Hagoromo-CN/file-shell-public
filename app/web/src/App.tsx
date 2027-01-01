import React, { useState, useEffect, useRef, useCallback } from 'react'
import { Button } from './components/ui/Button'
import { Input } from './components/ui/Input'
import { Toast, showToast } from './components/ui/Toast'
import { SpeedGauge } from './components/SpeedGauge'
import {
  fetchInfo, fetchPin, fetchFiles, fetchPending, confirmRequest,
  requestUpload, setPin, setDir, fetchLogs, sendClipboard, fetchClipboard,
  currentPin, fsFetch, setBaseUrl, fetchDownloadToken, fetchDirList, getClientId, isExternalMode,
  authCheck,
  type InfoResp, type FileItem, type PendingRequest,
} from './lib/api'
import { t, type Lang } from './lib/i18n'

// ---- Hotspot Info ----
function HotspotInfo() {
  const [info, setInfo] = useState<{ ssid: string; password: string; source: string }>({ ssid: '', password: '', source: '' })
  useEffect(() => {
    // Tauri 命令：自动读取系统热点配置（Android JNI / Windows API）
    const load = async () => {
      try {
        if (typeof window.__TAURI_INTERNALS__ !== 'undefined') {
          const data = await window.__TAURI_INTERNALS__.invoke('get_hotspot_info')
          if (data && data.ssid) { setInfo({ ssid: data.ssid, password: data.password || '', source: 'system' }); return }
        }
      } catch { /* Tauri 不可用，回退 HTTP */ }
      // 回退：HTTP /api/hotspot（从 hotspot.json 读取）
      try {
        const res = await fetch('/api/hotspot')
        if (res.ok) {
          const data = await res.json()
          if (data.ssid) { setInfo({ ssid: data.ssid, password: data.password || '', source: 'config' }); return }
        }
      } catch { /* 忽略 */ }
      setInfo({ ssid: '', password: '', source: '' })
    }
    load()
    const timer = setInterval(load, 10000)
    return () => clearInterval(timer)
  }, [])
  if (!info.ssid) {
    return (
      <div>
        <p className="text-xs text-muted">📶 热点模式 · 请在系统设置中查看本机热点 SSID 与密码</p>
        <p className="text-xs text-muted mt-1">（Android 需手动开启热点；桌面端请在系统设置中查看）</p>
      </div>
    )
  }
  return (
    <div>
      <p className="text-xs text-muted">📶 热点模式 · SSID: <strong className="text-accent">{info.ssid}</strong> <span className="text-xs text-muted">({info.source === 'system' ? '系统读取' : '配置文件'})</span></p>
      <p className="text-xs text-muted">密码: <strong className="text-accent">{info.password}</strong></p>
    </div>
  )
}

// ---- 常量 ----
const CHUNK_SIZE = 2 * 1024 * 1024
const CHUNK_THRESHOLD = 8 * 1024 * 1024

// ---- 工具函数 ----
function humanSize(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let size = bytes, i = 0
  while (size >= 1024 && i < units.length - 1) { size /= 1024; i++ }
  return i === 0 ? `${size} ${units[i]}` : `${size.toFixed(1)} ${units[i]}`
}

function iconOf(name: string): string {
  const ext = (name.split('.').pop() || '').toLowerCase()
  if (['jpg','jpeg','png','gif','webp','bmp','heic','svg'].includes(ext)) return '🖼️'
  if (['mp4','mov','avi','mkv','webm','flv'].includes(ext)) return '🎬'
  if (['mp3','wav','flac','aac','m4a','ogg'].includes(ext)) return '🎵'
  if (['zip','rar','7z','tar','gz','bz2'].includes(ext)) return '🗜️'
  if (['pdf'].includes(ext)) return '📕'
  if (['doc','docx','txt','md','rtf','pages'].includes(ext)) return '📄'
  if (['xls','xlsx','csv','numbers'].includes(ext)) return '📊'
  if (['ppt','pptx','key'].includes(ext)) return '📽️'
  if (['apk'].includes(ext)) return '🤖'
  if (['exe','msi','dmg','pkg','appimage','deb'].includes(ext)) return '⚙️'
  return '📦'
}

function timeAgo(ts: number): string {
  const diff = Date.now() / 1000 - ts
  if (diff < 60) return '刚刚'
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`
  const d = new Date(ts * 1000)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${pad(d.getMonth()+1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

// ---- App ----
export default function App() {
  // 语言
  const [lang, setLang] = useState<Lang>(() => (localStorage.getItem('fs_lang') as Lang) || 'zh')
  const T = t[lang]
  const switchLang = () => {
    const next = lang === 'zh' ? 'en' : 'zh'
    setLang(next)
    localStorage.setItem('fs_lang', next)
  }

  // 角色状态
  const [role, setRole] = useState<'role' | 'server' | 'receiver'>('role')
  const [pin, setPinState] = useState('')
  const [pinInput, setPinInput] = useState('')
  const [pinError, setPinError] = useState('')
  const [displayPin, setDisplayPin] = useState('')

  // 信息
  const [info, setInfo] = useState<InfoResp | null>(null)
  // T01b: 外部页面（mode === 'external'）—— 接收侧 UI 用它遮蔽（T01c）
  const [extPage, setExtPage] = useState(false)
  const [files, setFiles] = useState<FileItem[]>([])
  const [pending, setPending] = useState<PendingRequest | null>(null)
  const [clipText, setClipText] = useState('')
  const [clipIncoming, setClipIncoming] = useState('')

  // 发送队列
  const [queue, setQueue] = useState<{ file: File; path: string }[]>([])
  const [sending, setSending] = useState(false)
  const [progress, setProgress] = useState(0)
  const [speed, setSpeed] = useState('')
  const [statusText, setStatusText] = useState('')
  // 速度统计
  const [speedStats, setSpeedStats] = useState({ current: 0, average: 0, totalBytes: 0 })
  const speedRef = useRef({ lastBytes: 0, lastTime: 0, startedAt: 0 })

  // 控制台
  const [consoleOpen, setConsoleOpen] = useState(false)
  const [logLines, setLogLines] = useState<string[]>([])
  const [logTime, setLogTime] = useState('')
  // C11: connection state -- netDown = 2+ consecutive poll failures
  const [netDown, setNetDown] = useState(false)

  // 目录编辑器
  const [dirEditor, setDirEditor] = useState(false)
  const [dirInput, setDirInput] = useState('')
  // T3.1: server-side directory browser
  const [dirBrowserPath, setDirBrowserPath] = useState('')
  const [dirBrowserDirs, setDirBrowserDirs] = useState<string[]>([])
  const [dirBrowserParent, setDirBrowserParent] = useState('')

  // PIN 编辑器
  const [pinEditor, setPinEditor] = useState(false)

  // 网络环境
  const [networkMode, setNetworkMode] = useState<'hotspot' | 'wifi'>('hotspot')

  // 接收端：服务器地址
  const [serverUrl, setServerUrl] = useState('')
  const [serverUrlInput, setServerUrlInput] = useState('')
  const [serverConnected, setServerConnected] = useState(false)

  // 自建 request_id（过滤自己的报备）
  const selfRequestIds = useRef<Set<string>>(new Set())

  // ---- 启动 ----
  useEffect(() => {
    // 启动时重置文件/文本列表（每次启动清空，不残留上次数据）
    setFiles([]); setClipIncoming(''); setPending(null); setQueue([])
    fetchPin().then(p => { setDisplayPin(p); setPinState(p) }).catch(() => {})
  }, [])

  // ---- 轮询（C13: merged single heartbeat; C11: failure counting）----
  // W3: infoError —— /api/info 失败时按 external 保守（不得露出服务器端入口）
  const [infoError, setInfoError] = useState(false)
  const retryInfo = () => {
    setInfo(null); setInfoError(false)
    fetchInfo().then(i => { setInfo(i); setInfoError(false) }).catch(() => setInfoError(true))
  }
  useEffect(() => {
    if (role === 'role') {
      // U7/W3: 角色选择屏也需要 info（external 门禁依赖 info.mode）——预取，失败标 infoError
      fetchInfo().then(i => { setInfo(i); setInfoError(false) }).catch(() => setInfoError(true))
      return
    }
    if (role !== 'server' && role !== 'receiver') return
    const timers: ReturnType<typeof setInterval>[] = []
    let consecutiveFailures = 0
    const load = async () => {
      try {
        // T01: 先判 mode 再取数 —— external 页面没有 /api/files，
        //     并发 Promise.all 会让 fetchFiles 的 404（或兜底前的 throw）打断整轮
        const info = await fetchInfo()
        setInfo(info)
        const external = info.mode === 'external'
        setExtPage(external)
        const filesData = external ? { count: 0, files: [] as FileItem[] } : await fetchFiles()
        // A6: external 页面没有 /api/upload/requests 与 /api/clipboard —— 跳过（否则每秒 2 个 404 噪音）
        const pendingData = external ? { requests: [] as PendingRequest[] } : await fetchPending()
        const clip = external ? { text: '', mtime: 0 } : await fetchClipboard()
        setFiles(filesData.files)
        const filtered = pendingData.requests.filter(r => !selfRequestIds.current.has(r.id))
        setPending(filtered.length ? filtered[filtered.length - 1] : null)
        if (clip.text && clip.mtime !== 0) setClipIncoming(clip.text)
        // C11: recovered -- clear netDown + toast once
        if (consecutiveFailures >= 2) {
          setNetDown(false)
          showToast('已恢复连接', 'ok')
        }
        consecutiveFailures = 0
      } catch (e) {
        // C11: count failures, warn (no silent catch)
        console.warn('[fs] poll failed', e)
        consecutiveFailures += 1
        if (consecutiveFailures >= 2) setNetDown(true)
      }
    }
    load()
    timers.push(setInterval(load, 5000))
    return () => timers.forEach(clearInterval)
  }, [role])

  // 控制台轮询
  useEffect(() => {
    if (!consoleOpen) return
    const timer = setInterval(async () => {
      try {
        const data = await fetchLogs()
        setLogLines(data.lines || [])
        setLogTime(new Date().toLocaleTimeString())
      } catch {}
    }, 1000)
    return () => clearInterval(timer)
  }, [consoleOpen])

  // ---- 角色选择 ----
  const selectServer = async () => {
    sessionStorage.removeItem('fs_pin')   // 清掉接收端的 PIN
    setFiles([]); setQueue([]); setPending(null); setProgress(0); setSpeedStats({ current: 0, average: 0, totalBytes: 0 })
    let pin = displayPin
    if (!pin) { try { pin = await fetchPin(); setDisplayPin(pin) } catch {} }
    // U6: 仅非空才写 —— 空串会让渲染门误判"已输 PIN"（A2 实测存成 ""）
    if (pin) sessionStorage.setItem('fs_pin', pin)
    setRole('server')
  }
  const selectReceiver = () => {
    sessionStorage.removeItem('fs_pin')   // 清掉服务器端的 PIN，强制重新输入远程服务器的 PIN
    setFiles([]); setQueue([]); setPending(null); setProgress(0); setSpeedStats({ current: 0, average: 0, totalBytes: 0 })
    setServerUrl('')   // 重置服务器地址
    setRole('receiver')
    // Android WebView 不支持 intent:// URL，提示手动打开 Wi-Fi 设置
    if (/Android/i.test(navigator.userAgent)) {
      showToast('请手动打开系统 Wi-Fi 设置，连接同一热点', 'warn')
    }
  }

  // ---- PIN 提交 ----
  const submitPin = async () => {
    if (!/^\d{6}$/.test(pinInput)) { setPinError('PIN 是 6 位数字'); return }
    try {
      const ok = await authCheck(pinInput)
      if (!ok) {
        // U6: 校验失败绝不能把 PIN 写进 storage —— 渲染门读 storage，写早了会让 PIN 页直接卸载（白屏）
        sessionStorage.removeItem('fs_pin')
        setPinError('PIN 不正确')
        return
      }
      sessionStorage.setItem('fs_pin', pinInput)      // 只有通过才落地
      setDisplayPin(pinInput)
      setRole('receiver')
      // T02: 本页由 external 服务器提供（同源）时，地址就是 location.origin，不再让用户手抄
      //     兜底：轮询的 info 可能还没到（首屏 1s 内），先补一次 fetchInfo
      const i = info ?? (await fetchInfo())
      if (i.mode === 'external') {
        setServerUrl(window.location.origin)
        // A5: isExternalMode() 与 info.mode 同源（单一真源），外部页发送路径不再依赖 404 兜底
        setBaseUrl(window.location.origin)
      }
    } catch { setPinError('网络错误') }
  }

  // ---- 发送文件 ----
  const addFiles = (fileList: FileList | File[], path?: string) => {
    const arr = Array.from(fileList) as File[]
    const entries = path ? arr.map(f => ({ file: f, path })) : arr.map(f => ({ file: f, path: '' }))
    setQueue(q => [...q, ...entries])
  }

  // ---- Send functions (function declarations, hoisted) ----

  // C2/R1: send as single chunk via /api/upload/chunk.
  // Used for external mode (port 8766) where /api/upload is not available.
  // R1: NO commit call -- server assembles on receiver accept.
  async function sendAsOneChunk(file: File, path: string, requestId: string): Promise<void> {
    const total = 1
    const sessionId = (crypto.randomUUID?.() || Date.now().toString(16)).replace(/-/g, '')
    const sha256 = await computeSHA256(file)
    const blob = file.slice(0, file.size)
    const form = new FormData()
    form.append('session', sessionId)
    form.append('request', requestId)
    form.append('filename', file.name)
    form.append('path', path || '')
    form.append('size', String(file.size))
    form.append('index', '0')
    form.append('total', String(total))
    form.append('sha256', sha256)
    form.append('chunk', blob, `${file.name}.part0`)
    await new Promise<void>((resolve, reject) => {
      const xhr = new XMLHttpRequest()
      xhr.open('POST', '/api/upload/chunk')
      xhr.setRequestHeader('x-pin', currentPin())
      xhr.setRequestHeader('x-fs-client', getClientId())
      xhr.addEventListener('load', () => {
        // R1: all chunks 2xx = done -- server assembles on receiver accept
          if (xhr.status >= 200 && xhr.status < 300) resolve()
          else reject(new Error(`HTTP ${xhr.status}`))
        })
      xhr.addEventListener('error', () => reject(new Error('网络错误')))
      xhr.send(form)
    })
  }

  function sendSingle(file: File, path: string, requestId: string): Promise<void> {
    return new Promise<void>((resolve, reject) => {
      const form = new FormData()
      form.append('request', requestId)
      const stagedName = path ? path.split('/').join('__') : file.name
      form.append('files', file, stagedName)
      const xhr = new XMLHttpRequest()
      xhr.open('POST', '/api/upload')
      xhr.setRequestHeader('x-pin', currentPin())
      xhr.upload.addEventListener('progress', e => {
        if (e.lengthComputable) {
          const now = Date.now()
          const delta = (e.loaded - speedRef.current.lastBytes) / 1048576
          const dt = (now - speedRef.current.lastTime) / 1000
          if (dt > 0.3 && delta > 0) {
            setSpeedStats(s => ({
              current: delta / dt,
              average: (s.totalBytes + e.loaded) / 1048576 / ((now - speedRef.current.startedAt) / 1000),
              totalBytes: s.totalBytes + delta * 1048576,
            }))
            speedRef.current.lastBytes = e.loaded
            speedRef.current.lastTime = now
          }
          setProgress((e.loaded / e.total) * 100)
        }
      })
      xhr.addEventListener('load', () => {
        if (xhr.status >= 200 && xhr.status < 300) resolve()
        else if (xhr.status === 404) {
          // T01b: 兜底不再依赖模式判断（isExternalMode 在直接开 http://IP:8766 时永远为 false）
          console.warn('[fs] /api/upload 404, falling back to sendChunked')
          sendChunked(file, path, requestId).then(resolve).catch(reject)
        }
        else reject(new Error(`HTTP ${xhr.status}`))
      })
      xhr.addEventListener('error', () => reject(new Error('网络错误')))
      xhr.send(form)
    })
  }

  // N4: compute SHA-256 via Web Worker + hash-wasm (incremental, no full-file buffering)
  // Peak memory = chunk size (4MB), not 2x file size
  function computeSHA256(file: File): Promise<string> {
    return new Promise((resolve, reject) => {
      const worker = new Worker(new URL('./hash.worker.ts', import.meta.url), { type: 'module' })
      worker.onmessage = (e: MessageEvent) => {
          const data = e.data
          if (data.done) {
            worker.terminate()
            resolve(data.hash)
          } else if (data.progress !== undefined) {
            setStatusText(`校验中 ${Math.round(data.progress)}%`)
          }
        }
      worker.onerror = (e) => { worker.terminate(); reject(new Error('哈希计算失败')) }
      worker.postMessage({ file })
    })
  }

  // R1: chunked upload -- chunks only; server assembles on receiver accept (no commit call)
  async function sendChunked(file: File, path: string, requestId: string) {
    const total = Math.ceil(file.size / CHUNK_SIZE)
    // Generate ONE session ID for all chunks (hex-only, matches server whitelist)
    const sessionId = (crypto.randomUUID?.() || Date.now().toString(16)).replace(/-/g, '')
    // T2.1: compute SHA-256 before uploading
    const sha256 = await computeSHA256(file)
    for (let i = 0; i < total; i++) {
      const blob = file.slice(i * CHUNK_SIZE, Math.min((i + 1) * CHUNK_SIZE, file.size))
      const form = new FormData()
      form.append('session', sessionId)
      form.append('request', requestId)
      form.append('filename', file.name)
      form.append('path', path || '')
      form.append('size', String(file.size))
      form.append('index', String(i))
      form.append('total', String(total))
      // R1: sha256 written into meta at session creation (first chunk)
      if (i === 0) form.append('sha256', sha256)
      form.append('chunk', blob, `${file.name}.part${i}`)
      await new Promise<void>((resolve, reject) => {
        const chunkStart = Date.now()
        const xhr = new XMLHttpRequest()
        xhr.open('POST', '/api/upload/chunk')
        xhr.setRequestHeader('x-pin', currentPin())
        xhr.setRequestHeader('x-fs-client', getClientId())
        xhr.upload.addEventListener('progress', e => {
          if (e.lengthComputable) {
            const now = Date.now()
            const delta = (e.loaded - speedRef.current.lastBytes) / 1048576
            const dt = (now - speedRef.current.lastTime) / 1000
            if (dt > 0.3 && delta > 0) {
              setSpeedStats(s => ({
                current: delta / dt,
                average: (s.totalBytes + e.loaded) / 1048576 / ((now - speedRef.current.startedAt) / 1000),
                totalBytes: s.totalBytes + delta * 1048576,
              }))
              speedRef.current.lastBytes = e.loaded
              speedRef.current.lastTime = now
            }
            setProgress(((i * CHUNK_SIZE + e.loaded) / file.size) * 100)
          }
        })
        xhr.addEventListener('load', () => {
          if (xhr.status >= 200 && xhr.status < 300) {
            const elapsed = (Date.now() - chunkStart) / 1000
            if (elapsed > 0 && CHUNK_SIZE / 1048576 / elapsed > 0) {
              setSpeedStats(s => ({ ...s, current: CHUNK_SIZE / 1048576 / elapsed }))
            }
            resolve()
          } else reject(new Error(`HTTP ${xhr.status}`))
        })
        xhr.addEventListener('error', () => reject(new Error('网络错误')))
        xhr.send(form)
      })
    }
    // R1: NO commit call -- all chunks 2xx = done; server assembles on receiver accept
  }

  const sendFiles = async () => {
    if (!queue.length || sending) return
    // 确保 PIN 已设到 sessionStorage（selectServer 可能还没完成 fetchPin）
    if (!sessionStorage.getItem('fs_pin') && displayPin) {
      sessionStorage.setItem('fs_pin', displayPin)
    }
    try {
      const ok = await authCheck()
      if (!ok) { showToast(T.pinInvalid, 'err'); return }
    } catch { showToast(T.netErr, 'err'); return }

    setSending(true)
    setProgress(0)
    setStatusText(`正在报备 ${queue.length} 个文件…`)

    speedRef.current = { lastBytes: 0, lastTime: Date.now(), startedAt: Date.now() }
    setSpeedStats({ current: 0, average: 0, totalBytes: 0 })

    try {
      // C4: manifest includes sha256 for every file (server verifies on confirm)
      const manifest = await Promise.all(
        queue.map(async e => ({
          name: e.file.name,
          size: e.file.size,
          path: e.path || undefined,
          sha256: await computeSHA256(e.file),
        }))
      )
      const requestId = await requestUpload(manifest)
      selfRequestIds.current.add(requestId)

      for (const entry of queue) {
        // S1: 外部模式下 >2MB 必须真分片（服务端要求每片恰为 min(2MB, 剩余)）
        //     本机分支保持原样，不得改动
        if (isExternalMode() && entry.file.size > CHUNK_SIZE) {
          await sendChunked(entry.file, entry.path, requestId)
        } else if (isExternalMode()) {
          await sendAsOneChunk(entry.file, entry.path, requestId)
        } else if (entry.file.size >= CHUNK_THRESHOLD) {
          await sendChunked(entry.file, entry.path, requestId)
        } else {
          await sendSingle(entry.file, entry.path, requestId)
        }
      }
      // C12: clear queue ONLY on success (failure keeps queue for retry)
      setQueue([])
      setStatusText(`✅ 已发送 ${queue.length} 个文件，等待对方确认`)
      showToast(T.filesSent(queue.length), 'ok')
    } catch (e: any) {
      // C12: failure -- keep queue, show retry button
      setStatusText(`❌ 发送失败：${e.message}（队列已保留，可重试）`)
      showToast(T.sendingFail(e.message), 'err')
    } finally {
      setSending(false)
    }
  }

  // ---- 接收确认 ----
  const answerPending = async (accept: boolean) => {
    if (!pending) return
    try {
      const data = await confirmRequest(pending.id, accept)
      // U8: 失败必须可见 —— 原来只判 data.ok，失败时界面毫无反应
      if (data.ok !== true) {
        showToast(data.detail || '确认失败', 'err')
        return
      }
      setPending(null)
      // U8: ?? 而非 ||：落地 0 个时不能回退成 manifest 数量
      const landedCount = data.landed?.length ?? pending.files.length
      if (!accept) {
        showToast('已拒绝', 'warn')
      } else if (data.accepted === false) {
        // 分片会话未聚齐：文件尚未落地，不能报"已接收"
        const n = data.pending_sessions?.length ?? 0
        showToast(`部分文件待重传（${n} 个会话未完成）`, 'warn')
      } else {
        showToast(`已接收 ${landedCount} 个文件`, 'ok')
      }
    } catch (e: any) {
      showToast(`确认失败：${e.message ?? '未知错误'}`, 'err')
    }
  }

  // 连接状态
  const [connected, setConnected] = useState(false)
  useEffect(() => {
    if (role === 'role') return
    // 接收端：输入了 PIN = 已配对
    if (role === 'receiver') {
      setConnected(!!sessionStorage.getItem('fs_pin'))
      return
    }
    // 服务器端：有 pending 请求 = 对端已连上
    const check = async () => {
      try {
        const data = await fetchPending()
        const filtered = (data.requests || []).filter(r => !selfRequestIds.current.has(r.id))
        setConnected(filtered.length > 0)
      } catch { setConnected(false) }
    }
    check()
    const timer = setInterval(check, 5000)
    return () => clearInterval(timer)
  }, [role])

  // ---- 渲染 ----
  if (role === 'role') {
    // W3: info 未定 → 门禁 fail-closed，先不渲染角色选择（external 判定 undefined 等于放行）
    if (!info) return (
      <div className="fixed inset-0 bg-bg flex flex-col items-center justify-center gap-3" data-testid="role-loading">
        <p className="text-sm text-muted">加载中…</p>
        <button data-testid="role-retry" onClick={retryInfo}>重试</button>
      </div>
    )
    // W3: infoError 按 external 保守处理（外部页拿不到 info 时不得露出服务器端入口）
    return <RoleOverlay onServer={selectServer} onReceiver={selectReceiver} pin={displayPin} T={T} external={infoError ? true : info.mode === 'external'} />
  }
  if (role === 'receiver' && !sessionStorage.getItem('fs_pin')) return <PinOverlay pin={pinInput} setPin={setPinInput} error={pinError} onSubmit={submitPin} onBack={() => setRole('role')} T={T} />
  // T03-A: 跨源接收已被浏览器预检挡住（cors_external 无 ACAO），本机只做发送。
  // 接收请在手机浏览器直接打开下面这个地址，同源访问即可。
  if (role === 'receiver' && !serverUrl) {
    if (info?.mode === 'external') return null            // 同源外部页：由 T02 设好地址，不渲染任何输入
    // U7: 地址优先取 info.urls[0]（external 页面 urls 为空则回退 ips[0]；语义=发给本机的地址）
    return <BrowserOnlyNotice url={info?.urls?.[0] ?? `http://${info?.ips?.[0] ?? '<本机IP>'}:${(info?.port ?? 8765) + 1}`} hint={T.browserOnlyHint} T={T} />
  }

  return (
    <div className="min-h-screen bg-bg text-text">
      {/* 顶栏 */}
      <header className={`border-b px-5 py-4 flex items-center justify-between ${role === 'server' ? 'border-ok/30 bg-ok/5' : 'border-warn/30 bg-warn/5'}`}>
        <div className="flex items-center gap-3">
          <span className="text-2xl">{role === 'server' ? '🖥️' : '📱'}</span>
          <div>
            <div className="flex items-center gap-2">
              <h1 className="text-lg font-semibold">{T.appName}</h1>
              <span className={`text-xs px-2 py-0.5 rounded-full font-medium ${role === 'server' ? 'bg-ok/20 text-ok' : 'bg-warn/20 text-warn'}`}>
                {role === 'server' ? T.modeServer : T.modeReceiver}
              </span>
            </div>
            <div className="flex items-center gap-2 mt-0.5">
              <span className={`inline-block w-2 h-2 rounded-full ${netDown ? 'bg-err' : 'bg-ok'}`} />
              <p className="text-xs text-muted">{info ? `${info.hostname ?? '外部设备'} · ${info.port}` : '...'}</p>
              {netDown && <p className="text-xs text-err" data-testid="net-error">{T.netErr}</p>}
            </div>
          </div>
        </div>
        <div className="flex gap-2">
          <Button variant="ghost" small onClick={switchLang}>{lang === 'zh' ? 'EN' : '中'}</Button>
          <Button variant="ghost" small onClick={() => setRole('role')}>{T.switchRole}</Button>
        </div>
      </header>

      <main className="max-w-3xl mx-auto px-5 py-4 space-y-3 sm:space-y-4">
        {/* 地址卡 */}
        {info && (
          <section className="card p-4 animate-fade-in-up">
            <h2 className="text-sm font-semibold mb-2">{role === 'server' ? T.addressTitle : T.addrTitleReceiver}</h2>
            {/* 网络环境选择（仅服务器端） */}
            {role === 'server' && (
              <>
                <div className="flex gap-2 mb-3">
                  <button
                    onClick={() => setNetworkMode('hotspot')}
                    className={`flex-1 rounded-lg px-3 py-2 text-left transition-all ${networkMode === 'hotspot' ? 'bg-accent text-bg' : 'border border-line text-text hover:bg-card-2'}`}
                  >
                    <p className="text-sm font-semibold">📶 {T.networkHotspot}</p>
                    <p className="text-xs opacity-80">{T.networkHotspotDesc}</p>
                  </button>
                  <button
                    onClick={() => setNetworkMode('wifi')}
                    className={`flex-1 rounded-lg px-3 py-2 text-left transition-all ${networkMode === 'wifi' ? 'bg-accent text-bg' : 'border border-line text-text hover:bg-card-2'}`}
                  >
                    <p className="text-sm font-semibold">📡 {T.networkWifi}</p>
                    <p className="text-xs opacity-80">{T.networkWifiDesc}</p>
                  </button>
                </div>
                <p className="text-xs text-muted mb-3">{T.networkHelp}</p>
                {/* 热点信息（服务器端 + 热点模式时显示） */}
                {networkMode === 'hotspot' && (
                  <div className="rounded-lg border border-accent bg-card-2 p-3 mb-3">
                    <HotspotInfo />
                  </div>
                )}
              </>
            )}
            {/* 接收端：显示连接的服务器地址 */}
            {role === 'receiver' && (
              <div className="rounded-lg border border-warn/30 bg-warn/5 p-3 mb-3">
                <p className="text-xs text-muted">已连接服务器：{serverUrl}</p>
              </div>
            )}
            {/* 连接状态 */}
            <div className="flex items-center gap-2 mb-3">
              <span className={`inline-block w-2 h-2 rounded-full ${netDown ? 'bg-err' : 'bg-ok'}`} />
              <span className="text-xs text-muted">{netDown ? T.netErr : (role === 'server' ? '服务器已就绪，等待对端连接' : '已连接到服务器')}</span>
            </div>
            <p className="text-xs text-muted mb-3">{role === 'server' ? T.addressHint : T.addrHintReceiver}</p>
            {(info?.urls ?? []).length === 0 ? (
              <p className="text-xs text-muted">{T.noAddress}</p>
            ) : (
              <div className="space-y-2">
                {(info?.urls ?? []).map((url, i) => (
                  <div key={i} className="flex items-center gap-2 bg-card-2 rounded-lg px-3 py-2">
                    <span className="text-xs text-muted w-10">{i === 0 ? T.priority : T.alt(i)}</span>
                    <span className="text-sm flex-1 truncate">{url}</span>
                    <Button variant="ghost" small onClick={() => { navigator.clipboard?.writeText(url); showToast(T.copied, 'ok') }}>{T.copy}</Button>
                  </div>
                ))}
              </div>
            )}
            <p className="text-xs text-muted mt-3">{role === 'server' ? T.pinLabelServer : T.pinLabelReceiver}：<strong className="text-accent">{displayPin}</strong></p>
            {role === 'server' && (
              <>
                <div className="flex gap-2 mt-2">
                  <Button variant="ghost" small onClick={() => { setDirEditor(true); openDirBrowser(); }}>📁 {T.changeDir}</Button>
                  <Button variant="ghost" small onClick={() => setPinEditor(true)}>🔑 {T.changePin}</Button>
                </div>
                <p className="text-xs text-muted mt-2">{T.dirLabel}{info.download_dir}</p>
              </>
            )}
          </section>
        )}

        {/* 接收确认横幅 */}
        {pending && (
          <section className="card border-accent p-4 animate-fade-in-up">
            <div className="flex items-center gap-3">
              <span className="text-2xl">📥</span>
              <div className="flex-1">
                <strong>{pending.files.length} · {humanSize(pending.total_size)}</strong>
                <p className="text-xs text-muted">{pending.files.map(f => f.name).join('、')}</p>
              </div>
            </div>
            <div className="flex gap-2 mt-3">
              <Button onClick={() => answerPending(true)}>{T.accept}</Button>
              <Button variant="ghost" onClick={() => answerPending(false)}>{T.reject}</Button>
            </div>
          </section>
        )}

        {/* 发送区 */}
        <section className="card p-4 animate-fade-in-up" style={{ animationDelay: '50ms' }}>
          <h2 className="text-sm font-semibold mb-3">{T.sendTitle}</h2>
          <label className="block border-2 border-dashed border-line rounded-xl p-6 text-center cursor-pointer hover:border-accent transition-colors">
            <input type="file" multiple className="hidden" onChange={e => addFiles(e.target.files || [])} />
            <span className="text-2xl">⬆️</span>
            <p className="text-sm mt-1">{T.dropHint}</p>
            <p className="text-xs text-muted">{T.dropHint2}</p>
          </label>
          {queue.length > 0 && (
            <div className="mt-3 space-y-1">
              {queue.map((e, i) => (
                <div key={i} className="flex items-center gap-2 bg-card-2 rounded-lg px-3 py-2 animate-fade-in-up" style={{ animationDelay: `${i * 50}ms` }}>
                  <span>{iconOf(e.file.name)}</span>
                  <span className="text-sm flex-1 truncate">{e.file.name}</span>
                  <span className="text-xs text-muted">{humanSize(e.file.size)}</span>
                </div>
              ))}
            </div>
          )}
          {queue.length > 0 && (
            <div className="flex gap-2 mt-3">
              <Button data-testid="send-btn" onClick={sendFiles} disabled={sending}>{sending ? T.sending : T.send}</Button>
              <Button variant="ghost" onClick={() => setQueue([])} disabled={sending}>{T.clear}</Button>
            </div>
          )}
          {sending && (
            <div className="mt-3">
              <div className="h-2 bg-card-2 rounded-full overflow-hidden">
                <div className={`h-full rounded-full transition-all duration-300 ${progress > 0 && progress < 100 ? 'progress-shimmer' : 'bg-accent'}`} style={{ width: `${progress}%` }} />
              </div>
              <p className="text-xs text-muted mt-1">{progress.toFixed(0)}%</p>
            </div>
          )}
          {speedStats.totalBytes > 0 && (
            <div className="mt-3">
              <SpeedGauge
                current={speedStats.current}
                average={speedStats.average}
                totalBytes={speedStats.totalBytes}
                active={sending}
              />
            </div>
          )}
          {statusText && <p className="text-sm mt-2">{statusText}</p>}
        </section>

        {/* 剪贴板（T01c: 外部页面只做发送，不显示接收侧） */}
        {!extPage && (
        <section className="card p-4 animate-fade-in-up" style={{ animationDelay: '100ms' }}>
          <h2 className="text-sm font-semibold mb-2">📋 {T.clipboard}</h2>
          <textarea className="w-full bg-card-2 border border-line rounded-lg px-3 py-2 text-sm text-text placeholder:text-muted focus:border-accent focus:outline-none" rows={2} placeholder={T.clipPlaceholder}
            defaultValue={clipText} onChange={e => setClipText(e.target.value)} />
          <Button small className="mt-2" onClick={async () => { await sendClipboard(clipText); showToast(T.textSent, 'ok') }}>{T.sendText}</Button>
          {clipIncoming && (
            <div className="mt-2 bg-card-2 border border-accent rounded-lg p-3">
              <div className="flex justify-between items-center mb-1">
                <strong className="text-sm">{T.clipIncoming}</strong>
                <Button variant="ghost" small onClick={() => { navigator.clipboard?.writeText(clipIncoming) }}>{T.copy}</Button>
              </div>
              <p className="text-xs text-muted whitespace-pre-wrap">{clipIncoming}</p>
            </div>
          )}
        </section>
        )}

        {/* 已收到文件（T01c: 外部页面不做接收） */}
        {!extPage && (
        <section className="card p-4 animate-fade-in-up" style={{ animationDelay: '150ms' }}>
          <div className="flex items-center justify-between mb-3">
            <h2 className="text-sm font-semibold">{T.receivedFiles} <span className="text-xs text-muted">({files.length})</span></h2>
          </div>
          {files.length === 0 ? (
            <p className="text-xs text-muted">{T.noFiles}</p>
          ) : (
            <div className="space-y-2">
              {files.map((f, i) => (
                <div key={i} className="flex items-center gap-3 bg-card-2 rounded-lg px-3 py-2 animate-fade-in-up" style={{ animationDelay: `${i * 50}ms` }}>
                  <span>{iconOf(f.name)}</span>
                  <div className="flex-1 min-w-0">
                    <p className="text-sm truncate">{f.name}</p>
                    <p className="text-xs text-muted">{f.size_text} · {timeAgo(f.mtime)}</p>
                  </div>
                  <Button variant="ghost" small onClick={async () => {
                    try {
                      // T2.2: use <a href> with ?dt=<token> for native browser download (streaming, no blob in memory)
                      const { token } = await fetchDownloadToken(f.name)
                      const a = document.createElement('a')
                      a.href = `/download/${encodeURIComponent(f.name)}?dt=${token}`
                      a.download = f.name
                      a.click()
                      showToast('下载已触发', 'ok')
                    } catch { showToast('下载失败', 'err') }
                  }} data-testid="download-btn">{T.download}</Button>
                </div>
              ))}
            </div>
          )}
        </section>
        )}
      </main>

      {/* 控制台 */}
      <footer className="border-t border-line bg-card px-5 py-2 flex items-center justify-between">
        <span className="text-xs text-muted">{T.dataNote}</span>
        {/* T01c: 外部页面不显示控制台 */}
        {!extPage && <Button variant="ghost" small data-testid="console-entry" onClick={() => setConsoleOpen(!consoleOpen)}>📋 {T.console}</Button>}
      </footer>
      {/* T01c: 外部页面不显示控制台面板 */}
      {!extPage && consoleOpen && (
        <div className="fixed bottom-0 left-0 right-0 h-64 bg-card border-t-2 border-line flex flex-col z-90 animate-slide-in-bottom shadow-2xl">
          <div className="flex items-center justify-between px-4 py-2 border-b border-line">
            <div className="flex items-center gap-2">
              <strong className="text-sm">📋 {T.consoleTitle}</strong>
              {logTime && <span className="text-xs text-muted">{logTime}</span>}
            </div>
            <div className="flex gap-2">
              <Button variant="ghost" small onClick={() => setLogLines([])}>{T.clearScreen}</Button>
              <Button variant="ghost" small onClick={() => setConsoleOpen(false)}>{T.collapse}</Button>
            </div>
          </div>
          <div className="flex-1 overflow-y-auto p-3 font-mono text-xs space-y-0.5">
            {logLines.map((line, i) => (
              <div key={i} className={line.includes('[ERROR]') ? 'text-err' : line.includes('[DEBUG]') ? 'text-muted' : 'text-text'}>
                {line}
              </div>
            ))}
            {logLines.length === 0 && <p className="text-muted text-xs">{T.waitingLogs}</p>}
          </div>
        </div>
      )}

      {/* 目录编辑器 - 底部 sheet（T3.1: 服务端目录浏览器） */}
      {dirEditor && (
        <div className="sheet-overlay" onClick={() => setDirEditor(false)}>
          <div className="sheet-panel" onClick={e => e.stopPropagation()}>
            <div className="sheet-handle" />
            <div className="px-5 pb-6 pt-2">
              <h3 className="text-base font-semibold mb-3">{T.saveDir}</h3>
              <p className="text-xs text-muted mb-2">{dirBrowserPath || info?.download_dir || ''}</p>
              {/* T3.1: server-side directory browser */}
              <div className="rounded-lg border border-line max-h-48 overflow-y-auto mb-3">
                {dirBrowserDirs.length === 0 ? (
                  <p className="text-xs text-muted p-3">无子目录</p>
                ) : (
                  dirBrowserDirs.map(d => (
                    <button
                      key={d}
                      className="w-full text-left px-3 py-2 text-sm hover:bg-card-2 border-b border-line last:border-0"
                      onClick={() => navigateDir(`${dirBrowserPath}/${d}`)}
                    >
                      📁 {d}
                    </button>
                  ))
                )}
              </div>
              <div className="flex gap-2 mb-3">
                <Button variant="ghost" small disabled={!dirBrowserParent} onClick={() => dirBrowserParent && navigateDir(dirBrowserParent)}>← 上一级</Button>
                <Button variant="ghost" small onClick={() => openDirBrowser()}>刷新</Button>
              </div>
              <Button onClick={() => { setDirInput(dirBrowserPath); }}>选择此目录</Button>
              <div className="flex gap-2 mt-3">
                <Button onClick={saveDir}>{T.save}</Button>
                <Button variant="ghost" onClick={() => setDirEditor(false)}>{T.cancel}</Button>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* PIN 编辑器 - 底部 sheet */}
      {pinEditor && (
        <div className="sheet-overlay" onClick={() => setPinEditor(false)}>
          <div className="sheet-panel" onClick={e => e.stopPropagation()}>
            <div className="sheet-handle" />
            <div className="px-5 pb-6 pt-2">
              <h3 className="text-base font-semibold mb-2">{T.savePin}</h3>
              <p className="text-xs text-muted mb-3">{T.currentPin}：{displayPin}</p>
              <Input type="password" inputMode="numeric" maxLength={6} placeholder={T.newPin} onKeyDown={e => { if (e.key === 'Enter') saveNewPin() }} />
              <div className="flex gap-2 mt-3">
                <Button onClick={saveNewPin}>{T.save}</Button>
                <Button variant="ghost" onClick={() => setPinEditor(false)}>{T.cancel}</Button>
              </div>
            </div>
          </div>
        </div>
      )}

      <Toast />
    </div>
  )

  // T3.1: server-side directory browser (navigate within allow_root)
  async function openDirBrowser(path?: string) {
    const startPath = path || info?.download_dir || ''
    try {
      const data = await fetchDirList(startPath)
      setDirBrowserPath(data.path)
      setDirBrowserDirs(data.dirs)
      setDirBrowserParent(data.parent)
    } catch { showToast('无法打开目录浏览器', 'err') }
  }

  async function navigateDir(newPath: string) {
    try {
      const data = await fetchDirList(newPath)
      setDirBrowserPath(data.path)
      setDirBrowserDirs(data.dirs)
      setDirBrowserParent(data.parent)
    } catch { showToast('无法导航', 'err') }
  }

  async function saveDir() {
    if (!dirInput && !info) return
    const dir = dirInput || info?.download_dir || ''
    if (!dir) return
    try {
      const data = await setDir(dir)
      if (data.ok) { showToast(T.dirSaved, 'ok'); setDirEditor(false); setInfo(await fetchInfo()) }
      else showToast(data.detail || T.dirErr, 'err')
    } catch { showToast('网络错误', 'err') }
  }

  async function saveNewPin() {
    const input = document.querySelector('input[type="password"]') as HTMLInputElement
    const pin = input?.value.trim() || ''
    if (!/^\d{6}$/.test(pin)) { showToast(T.pinErr, 'err'); return }
    try {
      const data = await setPin(pin)
      if (data.ok) { setDisplayPin(data.pin!); sessionStorage.setItem('fs_pin', data.pin!); showToast(`PIN 已修改为 ${data.pin}`, 'ok'); setPinEditor(false) }
      else showToast(data.detail || T.confirmFail, 'err')
    } catch { showToast('网络错误', 'err') }
  }
}

// ---- 角色选择弹层 ----
function RoleOverlay({ onServer, onReceiver, pin, T, external }: { onServer: () => void; onReceiver: () => void; pin: string; T: typeof t.zh | typeof t.en; external?: boolean }) {
  return (
    <div className="fixed inset-0 bg-bg flex items-center justify-center z-[100] animate-fade-in">
      <div className="card p-8 w-96 max-w-[90vw] animate-slide-up">
        <h2 className="text-xl font-bold mb-2">📁 File Shell</h2>
        <p className="text-sm text-muted mb-6">{T.selectRole}</p>
        <div className="space-y-3">
          {/* U7: external 页面只做发送 —— 不暴露"服务器端"入口，也不显示本机 PIN */}
          {!external && (
          <button data-testid="role-server" onClick={onServer} className="w-full bg-accent text-bg rounded-xl px-4 py-4 text-left hover:bg-accent-2 transition-all hover:scale-[1.02] active:scale-[0.97]">
            <div className="flex items-center gap-3">
              <span className="text-2xl">🖥️</span>
              <div>
                <p className="font-semibold">{T.server}</p>
                <p className="text-xs opacity-80">{T.serverDesc}</p>
              </div>
            </div>
          </button>
          )}
          <button data-testid="role-receiver" onClick={onReceiver} className="w-full border border-line text-text rounded-xl px-4 py-4 text-left hover:bg-card-2 transition-all hover:scale-[1.02] active:scale-[0.97]">
            <div className="flex items-center gap-3">
              <span className="text-2xl">📱</span>
              <div>
                <p className="font-semibold">{T.receiver}</p>
                <p className="text-xs text-muted">{T.receiverDesc}</p>
              </div>
            </div>
          </button>
        </div>
        {!external && <p className="text-xs text-muted mt-4">{T.serverPin}：{pin || '—'}</p>}
      </div>
    </div>
  )
}

// ---- PIN 输入弹层 ----
function PinOverlay({ pin, setPin, error, onSubmit, onBack, T }: {
  pin: string; setPin: (v: string) => void; error: string; onSubmit: () => void; onBack: () => void; T: typeof t.zh | typeof t.en
}) {
  return (
    <div className="fixed inset-0 bg-bg/90 flex items-center justify-center z-[100] animate-fade-in">
      <div className="card p-8 w-80 max-w-[90vw] animate-slide-up">
        <h2 className="text-lg font-bold mb-2">🔒 {T.enterPin}</h2>
        <p className="text-xs text-muted mb-4">{T.pinHint}</p>
        <Input type="password" inputMode="numeric" maxLength={6} placeholder="••••••" value={pin}
          data-testid="pin-input"
          onChange={e => setPin(e.target.value)} onKeyDown={e => { if (e.key === 'Enter') onSubmit() }} autoFocus />
        {error && <p className="text-xs text-err mt-2">{error}</p>}
        <div className="flex gap-2 mt-4">
          <Button variant="ghost" onClick={onBack}>{T.back}</Button>
          <Button data-testid="pin-submit" onClick={onSubmit}>{T.enter}</Button>
        </div>
      </div>
    </div>
  )
}

// ---- T03-A/U7: Tauri 接收端提示（跨源不可达，只给地址 + 复制，不发请求） ----
function BrowserOnlyNotice({ url, hint, T }: { url: string; hint: string; T: typeof t.zh | typeof t.en }) {
  return (
    <div className="fixed inset-0 bg-bg flex items-center justify-center z-[100] animate-fade-in">
      <div className="card p-8 w-96 max-w-[90vw] animate-slide-up" style={{ borderColor: '#f0a829' }}>
        <h2 className="text-lg font-bold mb-2">📱 {T.receiver}</h2>
        <p className="text-sm text-muted mb-4">{hint}</p>
        <p className="text-xs text-muted break-all bg-card-2 border border-line rounded-lg px-3 py-2" data-testid="browser-only-notice">{url}</p>
        <div className="flex gap-2 mt-4">
          <Button
            variant="ghost"
            onClick={() => { navigator.clipboard?.writeText(url); showToast('已复制', 'ok') }}
          >
            {T.copy}
          </Button>
        </div>
      </div>
    </div>
  )
}

