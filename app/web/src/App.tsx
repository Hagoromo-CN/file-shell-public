import React, { useState, useEffect, useRef, useCallback } from 'react'
import { Button } from './components/ui/Button'
import { Input } from './components/ui/Input'
import { Toast, showToast } from './components/ui/Toast'
import { SpeedGauge } from './components/SpeedGauge'
import {
  fetchInfo, fetchPin, fetchFiles, fetchPending, confirmRequest,
  requestUpload, setPin, setDir, fetchLogs, sendClipboard, fetchClipboard,
  currentPin, fsFetch,
  type InfoResp, type FileItem, type PendingRequest,
} from './lib/api'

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
  // 角色状态
  const [role, setRole] = useState<'role' | 'server' | 'receiver'>('role')
  const [pin, setPinState] = useState('')
  const [pinInput, setPinInput] = useState('')
  const [pinError, setPinError] = useState('')
  const [currentPin, setCurrentPin] = useState('')

  // 信息
  const [info, setInfo] = useState<InfoResp | null>(null)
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

  // 目录编辑器
  const [dirEditor, setDirEditor] = useState(false)
  const [dirInput, setDirInput] = useState('')

  // PIN 编辑器
  const [pinEditor, setPinEditor] = useState(false)

  // 自建 request_id（过滤自己的报备）
  const selfRequestIds = useRef<Set<string>>(new Set())

  // ---- 启动 ----
  useEffect(() => {
    fetchPin().then(p => { setCurrentPin(p); setPinState(p) }).catch(() => {})
  }, [])

  // ---- 轮询 ----
  useEffect(() => {
    if (role !== 'server' && role !== 'receiver') return
    const timers: ReturnType<typeof setInterval>[] = []
    const load = async () => {
      try { setInfo(await fetchInfo()) } catch {}
      try { setFiles((await fetchFiles()).files) } catch {}
      try {
        const data = await fetchPending()
        const filtered = data.requests.filter(r => !selfRequestIds.current.has(r.id))
        setPending(filtered.length ? filtered[filtered.length - 1] : null)
      } catch {}
      try {
        const clip = await fetchClipboard()
        if (clip.text && clip.mtime !== 0) setClipIncoming(clip.text)
      } catch {}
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
      } catch {}
    }, 2000)
    return () => clearInterval(timer)
  }, [consoleOpen])

  // ---- 角色选择 ----
  const selectServer = () => {
    sessionStorage.setItem('fs_pin', currentPin)
    setRole('server')
  }
  const selectReceiver = () => {
    setRole('receiver')
    // Android：跳转 Wi-Fi 设置
    if (/Android/i.test(navigator.userAgent) && (window as any).__TAURI_INTERNALS__) {
      window.location.href = 'intent://#Intent;action=android.settings.WIFI_SETTINGS;end'
    }
  }

  // ---- PIN 提交 ----
  const submitPin = async () => {
    if (!/^\d{6}$/.test(pinInput)) { setPinError('PIN 是 6 位数字'); return }
    sessionStorage.setItem('fs_pin', pinInput)
    try {
      const res = await fsFetch('/api/files')
      if (res.ok) { setCurrentPin(pinInput); setRole('receiver') }
      else { setPinError('PIN 不正确') }
    } catch { setPinError('网络错误') }
  }

  // ---- 发送文件 ----
  const addFiles = (fileList: FileList | File[], path?: string) => {
    const arr = Array.from(fileList) as File[]
    const entries = path ? arr.map(f => ({ file: f, path })) : arr.map(f => ({ file: f, path: '' }))
    setQueue(q => [...q, ...entries])
  }

  const sendFiles = async () => {
    if (!queue.length || sending) return
    // 先验证 PIN
    try {
      const check = await fsFetch('/api/files')
      if (!check.ok) { showToast('PIN 无效', 'err'); return }
    } catch { showToast('网络错误', 'err'); return }

    setSending(true)
    setProgress(0)
    setStatusText(`正在报备 ${queue.length} 个文件…`)

    // 速度统计
    const totalBytes = queue.reduce((sum, e) => sum + e.file.size, 0)
    speedRef.current = { lastBytes: 0, lastTime: Date.now(), startedAt: Date.now() }
    setSpeedStats({ current: 0, average: 0, totalBytes: 0 })

    // 简化：直接报备 + 单发（小文件快路径）
    try {
      const manifest = queue.map(e => ({ name: e.file.name, size: e.file.size, path: e.path || undefined }))
      const requestId = await requestUpload(manifest)
      selfRequestIds.current.add(requestId)

      // 单发上传（简化版：大文件走分块）
      for (const entry of queue) {
        if (entry.file.size >= CHUNK_THRESHOLD) {
          await sendChunked(entry.file, entry.path, requestId)
        } else {
          await sendSingle(entry.file, entry.path, requestId)
        }
      }
      setStatusText(`✅ 已发送 ${queue.length} 个文件，等待对方确认`)
      showToast(`${queue.length} 个文件已发送`, 'ok')
    } catch (e: any) {
      setStatusText(`❌ 发送失败：${e.message}`)
      showToast(`发送失败：${e.message}`, 'err')
    }
    setSending(false)
    setQueue([])
  }

  const sendSingle = (file: File, path: string, requestId: string) => new Promise<void>((resolve, reject) => {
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
    xhr.addEventListener('load', () => { if (xhr.status >= 200 && xhr.status < 300) resolve(); else reject(new Error(`HTTP ${xhr.status}`)) })
    xhr.addEventListener('error', () => reject(new Error('网络错误')))
    xhr.send(form)
  })

  const sendChunked = async (file: File, path: string, requestId: string) => {
    const total = Math.ceil(file.size / CHUNK_SIZE)
    for (let i = 0; i < total; i++) {
      const blob = file.slice(i * CHUNK_SIZE, Math.min((i + 1) * CHUNK_SIZE, file.size))
      const form = new FormData()
      form.append('session', `chunk_${Date.now()}`)
      form.append('request', requestId)
      form.append('filename', file.name)
      form.append('path', path || '')
      form.append('size', String(file.size))
      form.append('index', String(i))
      form.append('total', String(total))
      form.append('chunk', blob, `${file.name}.part${i}`)
      await new Promise<void>((resolve, reject) => {
        const chunkStart = Date.now()
        const xhr = new XMLHttpRequest()
        xhr.open('POST', '/api/upload/chunk')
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
      setProgress(((i + 1) / total) * 100)
    }
    // commit
    const form = new FormData()
    form.append('session', `chunk_${Date.now()}`)
    form.append('filename', file.name)
    form.append('size', String(file.size))
    form.append('total', String(total))
    await fsFetch('/api/upload/commit', { method: 'POST', body: form })
  }

  // ---- 接收确认 ----
  const answerPending = async (accept: boolean) => {
    if (!pending) return
    try {
      const data = await confirmRequest(pending.id, accept)
      if (data.ok) {
        setPending(null)
        if (accept) showToast(`已接收 ${data.landed?.length || 0} 个文件`, 'ok')
        else showToast('已拒绝', 'warn')
      }
    } catch { showToast('确认失败', 'err') }
  }

  // ---- 渲染 ----
  if (role === 'role') return <RoleOverlay onServer={selectServer} onReceiver={selectReceiver} pin={currentPin} />
  if (role === 'receiver' && !sessionStorage.getItem('fs_pin')) return <PinOverlay pin={pinInput} setPin={setPinInput} error={pinError} onSubmit={submitPin} onBack={() => setRole('role')} />

  return (
    <div className="min-h-screen bg-bg text-text">
      {/* 顶栏 */}
      <header className="border-b border-line bg-card px-5 py-4 flex items-center justify-between">
        <div className="flex items-center gap-3">
          <span className="text-2xl">📁</span>
          <div>
            <h1 className="text-lg font-semibold">File Shell</h1>
            <p className="text-xs text-muted">{info ? `本机：${info.hostname} · 端口 ${info.port}` : '正在获取…'}</p>
          </div>
        </div>
        <Button variant="ghost" small onClick={() => setRole('role')}>切换角色</Button>
      </header>

      <main className="max-w-2xl mx-auto px-5 py-4 space-y-4">
        {/* 地址卡 */}
        {info && (
          <section className="bg-card border border-line rounded-xl p-4 animate-fade-in-up">
            <h2 className="text-sm font-semibold mb-2">让对方访问这些地址</h2>
            <p className="text-xs text-muted mb-3">两台设备连同一个 Wi-Fi/热点，对方用浏览器打开下面任一地址</p>
            {info.urls.length === 0 ? (
              <p className="text-xs text-muted">没检测到局域网地址，请确认热点已开启</p>
            ) : (
              <div className="space-y-2">
                {info.urls.map((url, i) => (
                  <div key={i} className="flex items-center gap-2 bg-card-2 rounded-lg px-3 py-2">
                    <span className="text-xs text-muted w-10">{i === 0 ? '优先' : `备选${i}`}</span>
                    <span className="text-sm flex-1 truncate">{url}</span>
                    <Button variant="ghost" small onClick={() => { navigator.clipboard?.writeText(url) }}>复制</Button>
                  </div>
                ))}
              </div>
            )}
            <p className="text-xs text-muted mt-3">服务器 PIN：<strong className="text-accent">{currentPin}</strong></p>
            <div className="flex gap-2 mt-2">
              <Button variant="ghost" small onClick={() => setDirEditor(true)}>📁 更改保存目录</Button>
              <Button variant="ghost" small onClick={() => setPinEditor(true)}>🔑 修改 PIN</Button>
            </div>
            <p className="text-xs text-muted mt-2">收到的文件保存在：{info.download_dir}</p>
          </section>
        )}

        {/* 接收确认横幅 */}
        {pending && (
          <section className="bg-card border border-accent rounded-xl p-4 animate-fade-in-up">
            <div className="flex items-center gap-3">
              <span className="text-2xl">📥</span>
              <div className="flex-1">
                <strong>{pending.files.length} 个文件 · {humanSize(pending.total_size)}</strong>
                <p className="text-xs text-muted">{pending.files.map(f => f.name).join('、')}</p>
              </div>
            </div>
            <div className="flex gap-2 mt-3">
              <Button onClick={() => answerPending(true)}>接受</Button>
              <Button variant="ghost" onClick={() => answerPending(false)}>拒绝</Button>
            </div>
          </section>
        )}

        {/* 发送区 */}
        <section className="bg-card border border-line rounded-xl p-4 animate-fade-in-up" style={{ animationDelay: '50ms' }}>
          <h2 className="text-sm font-semibold mb-3">发送文件</h2>
          <label className="block border-2 border-dashed border-line rounded-xl p-6 text-center cursor-pointer hover:border-accent transition-colors">
            <input type="file" multiple className="hidden" onChange={e => addFiles(e.target.files || [])} />
            <span className="text-2xl">⬆️</span>
            <p className="text-sm mt-1">点击选择文件</p>
            <p className="text-xs text-muted">或拖拽到此处 · 可多选</p>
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
              <Button onClick={sendFiles} disabled={sending}>{sending ? '发送中…' : '发送'}</Button>
              <Button variant="ghost" onClick={() => setQueue([])} disabled={sending}>清空</Button>
            </div>
          )}
          {sending && (
            <div className="mt-3">
              <div className="h-2 bg-card-2 rounded-full overflow-hidden">
                <div className={`h-full rounded-full transition-all duration-300 ${progress > 0 && progress < 100 ? 'progress-shimmer' : 'bg-accent'}`} style={{ width: `${progress}%` }} />
              </div>
              <SpeedGauge
                current={speedStats.current}
                average={speedStats.average}
                totalBytes={speedStats.totalBytes}
                active={sending}
              />
              <p className="text-xs text-muted mt-1">{progress.toFixed(0)}%</p>
            </div>
          )}
          {statusText && <p className="text-sm mt-2">{statusText}</p>}
        </section>

        {/* 剪贴板 */}
        <section className="bg-card border border-line rounded-xl p-4 animate-fade-in-up" style={{ animationDelay: '100ms' }}>
          <h2 className="text-sm font-semibold mb-2">📋 剪贴板文本</h2>
          <textarea className="w-full bg-card-2 border border-line rounded-lg px-3 py-2 text-sm text-text placeholder:text-muted focus:border-accent focus:outline-none" rows={2} placeholder="粘贴要发给对方的文本…"
            defaultValue={clipText} onChange={e => setClipText(e.target.value)} />
          <Button small className="mt-2" onClick={async () => { await sendClipboard(clipText); showToast('文本已发送', 'ok') }}>发送文本</Button>
          {clipIncoming && (
            <div className="mt-2 bg-card-2 border border-accent rounded-lg p-3">
              <div className="flex justify-between items-center mb-1">
                <strong className="text-sm">收到文本</strong>
                <Button variant="ghost" small onClick={() => { navigator.clipboard?.writeText(clipIncoming) }}>复制</Button>
              </div>
              <p className="text-xs text-muted whitespace-pre-wrap">{clipIncoming}</p>
            </div>
          )}
        </section>

        {/* 已收到文件 */}
        <section className="bg-card border border-line rounded-xl p-4 animate-fade-in-up" style={{ animationDelay: '150ms' }}>
          <div className="flex items-center justify-between mb-3">
            <h2 className="text-sm font-semibold">已收到的文件 <span className="text-xs text-muted">({files.length})</span></h2>
          </div>
          {files.length === 0 ? (
            <p className="text-xs text-muted">还没有文件</p>
          ) : (
            <div className="space-y-2">
              {files.map((f, i) => (
                <div key={i} className="flex items-center gap-3 bg-card-2 rounded-lg px-3 py-2 animate-fade-in-up" style={{ animationDelay: `${i * 50}ms` }}>
                  <span>{iconOf(f.name)}</span>
                  <div className="flex-1 min-w-0">
                    <p className="text-sm truncate">{f.name}</p>
                    <p className="text-xs text-muted">{f.size_text} · {timeAgo(f.mtime)}</p>
                  </div>
                  <a href={`/download/${encodeURIComponent(f.name)}`} download={f.name} className="text-xs px-2 py-1 border border-line rounded hover:bg-card-3">下载</a>
                </div>
              ))}
            </div>
          )}
        </section>
      </main>

      {/* 控制台 */}
      <footer className="border-t border-line bg-card px-5 py-2 flex items-center justify-between">
        <span className="text-xs text-muted">数据只在你自己的设备之间流动</span>
        <Button variant="ghost" small onClick={() => setConsoleOpen(!consoleOpen)}>📋 控制台</Button>
      </footer>
      {consoleOpen && (
        <div className="fixed bottom-0 left-0 right-0 h-60 bg-card border-t-2 border-line flex flex-col z-90 animate-slide-in-bottom shadow-2xl">
          <div className="flex items-center justify-between px-4 py-2 border-b border-line">
            <strong className="text-sm">📋 日志控制台</strong>
            <div className="flex gap-2">
              <Button variant="ghost" small onClick={() => setLogLines([])}>清屏</Button>
              <Button variant="ghost" small onClick={() => setConsoleOpen(false)}>收起</Button>
            </div>
          </div>
          <div className="flex-1 overflow-y-auto p-3 font-mono text-xs space-y-0.5">
            {logLines.map((line, i) => (
              <div key={i} className={line.includes('[ERROR]') ? 'text-err' : line.includes('[DEBUG]') ? 'text-muted' : 'text-text'}>
                {line}
              </div>
            ))}
            {logLines.length === 0 && <p className="text-muted text-xs">等待日志…</p>}
          </div>
        </div>
      )}

      {/* 目录编辑器 */}
      {dirEditor && (
        <div className="fixed inset-0 bg-bg/80 flex items-center justify-center z-[150] animate-fade-in" onClick={() => setDirEditor(false)}>
          <div className="bg-card border border-line rounded-xl p-5 w-96 max-w-[90vw]" onClick={e => e.stopPropagation()}>
            <h3 className="text-sm font-semibold mb-3">更改保存目录</h3>
            <Input placeholder="输入目录绝对路径" defaultValue={info?.download_dir} onKeyDown={e => { if (e.key === 'Enter') saveDir()} } />
            <div className="flex gap-2 mt-3">
              <Button onClick={saveDir}>保存</Button>
              <Button variant="ghost" onClick={() => setDirEditor(false)}>取消</Button>
            </div>
          </div>
        </div>
      )}

      {/* PIN 编辑器 */}
      {pinEditor && (
        <div className="fixed inset-0 bg-bg/80 flex items-center justify-center z-[150] animate-fade-in" onClick={() => setPinEditor(false)}>
          <div className="bg-card border border-line rounded-xl p-5 w-80 max-w-[90vw]" onClick={e => e.stopPropagation()}>
            <h3 className="text-sm font-semibold mb-2">修改 PIN</h3>
            <p className="text-xs text-muted mb-3">当前：{currentPin}</p>
            <Input type="password" inputMode="numeric" maxLength={6} placeholder="输入新的 6 位数字" onKeyDown={e => { if (e.key === 'Enter') saveNewPin() }} />
            <div className="flex gap-2 mt-3">
              <Button onClick={saveNewPin}>保存</Button>
              <Button variant="ghost" onClick={() => setPinEditor(false)}>取消</Button>
            </div>
          </div>
        </div>
      )}

      <Toast />
    </div>
  )

  async function saveDir() {
    if (!dirInput && !info) return
    const dir = dirInput || info?.download_dir || ''
    if (!dir) return
    try {
      const data = await setDir(dir)
      if (data.ok) { showToast('目录已保存', 'ok'); setDirEditor(false); setInfo(await fetchInfo()) }
      else showToast(data.detail || '保存失败', 'err')
    } catch { showToast('网络错误', 'err') }
  }

  async function saveNewPin() {
    const input = document.querySelector('input[type="password"]') as HTMLInputElement
    const pin = input?.value.trim() || ''
    if (!/^\d{6}$/.test(pin)) { showToast('PIN 必须是 6 位数字', 'err'); return }
    try {
      const data = await setPin(pin)
      if (data.ok) { setCurrentPin(data.pin!); sessionStorage.setItem('fs_pin', data.pin!); showToast(`PIN 已修改为 ${data.pin}`, 'ok'); setPinEditor(false) }
      else showToast(data.detail || '修改失败', 'err')
    } catch { showToast('网络错误', 'err') }
  }
}

// ---- 角色选择弹层 ----
function RoleOverlay({ onServer, onReceiver, pin }: { onServer: () => void; onReceiver: () => void; pin: string }) {
  return (
    <div className="fixed inset-0 bg-bg flex items-center justify-center z-[100] animate-fade-in">
      <div className="bg-card border border-line rounded-2xl p-8 w-96 max-w-[90vw] animate-slide-up">
        <h2 className="text-xl font-bold mb-2">📁 File Shell</h2>
        <p className="text-sm text-muted mb-6">选择你的角色</p>
        <div className="space-y-3">
          <button onClick={onServer} className="w-full bg-accent text-bg rounded-xl px-4 py-4 text-left hover:bg-accent-2 transition-all hover:scale-[1.02] active:scale-[0.97]">
            <div className="flex items-center gap-3">
              <span className="text-2xl">🖥️</span>
              <div>
                <p className="font-semibold">服务器端</p>
                <p className="text-xs opacity-80">开热点，提供文件共享</p>
              </div>
            </div>
          </button>
          <button onClick={onReceiver} className="w-full border border-line text-text rounded-xl px-4 py-4 text-left hover:bg-card-2 transition-all hover:scale-[1.02] active:scale-[0.97]">
            <div className="flex items-center gap-3">
              <span className="text-2xl">📱</span>
              <div>
                <p className="font-semibold">接收端</p>
                <p className="text-xs text-muted">连热点，接收文件</p>
              </div>
            </div>
          </button>
        </div>
        <p className="text-xs text-muted mt-4">服务器 PIN：{pin || '—'}</p>
      </div>
    </div>
  )
}

// ---- PIN 输入弹层 ----
function PinOverlay({ pin, setPin, error, onSubmit, onBack }: {
  pin: string; setPin: (v: string) => void; error: string; onSubmit: () => void; onBack: () => void
}) {
  return (
    <div className="fixed inset-0 bg-bg/90 flex items-center justify-center z-[100] animate-fade-in">
      <div className="bg-card border border-line rounded-2xl p-8 w-80 max-w-[90vw] animate-slide-up">
        <h2 className="text-lg font-bold mb-2">🔒 输入服务器 PIN</h2>
        <p className="text-xs text-muted mb-4">向提供此地址的设备要 6 位 PIN</p>
        <Input type="password" inputMode="numeric" maxLength={6} placeholder="••••••" value={pin}
          onChange={e => setPin(e.target.value)} onKeyDown={e => { if (e.key === 'Enter') onSubmit() }} autoFocus />
        {error && <p className="text-xs text-err mt-2">{error}</p>}
        <div className="flex gap-2 mt-4">
          <Button variant="ghost" onClick={onBack}>返回</Button>
          <Button onClick={onSubmit}>进入</Button>
        </div>
      </div>
    </div>
  )
}
