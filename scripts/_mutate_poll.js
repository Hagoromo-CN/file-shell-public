// _mutate_poll.js -- self-test-guards 变异器：把轮询还原成 Promise.all 并发形态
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
'        const pendingData = await fetchPending()',
'        const clip = await fetchClipboard()',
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
