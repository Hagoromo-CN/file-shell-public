// _mutate_poll.js -- self-test-guards 变异器：还原 Promise.all 并发轮询
const fs = require('fs')
const p = process.argv[2]
let s = fs.readFileSync(p, 'utf8')
const nl = s.includes('\r\n') ? '\r\n' : '\n'
const old = [
'        const info = await fetchInfo()',
'        setInfo(info)',
"        const external = info.mode === 'external'",
'        setExtPage(external)',
'        const filesData = external ? { count: 0, files: [] as FileItem[] } : await fetchFiles()',
'        // A6: external 页面没有 /api/upload/requests 与 /api/clipboard —— 跳过（否则每秒 2 个 404 噪音）',
'        const pendingData = external ? { requests: [] as PendingRequest[] } : await fetchPending()',
"        const clip = external ? { text: '', mtime: 0 } : await fetchClipboard()",
].join(nl)
const neu = [
'        const [info, filesData, pendingData, clip] = await Promise.all([',
'          fetchInfo(),',
'          fetchFiles(),',
'          fetchPending(),',
'          fetchClipboard(),',
'        ])',
].join(nl)
if (!s.includes(old)) { console.error('MUTATION TARGET NOT FOUND'); process.exit(2) }
fs.writeFileSync(p, s.replace(old, neu, 1), 'utf8')
console.log('mutated')
