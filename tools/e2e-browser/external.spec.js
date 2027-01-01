// external.spec.js -- T01: 同源外部页必须能用（不请求 /api/files、不报网络错误、隐藏下载/控制台）
const { test, expect } = require('@playwright/test')
const { spawn } = require('node:child_process')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

async function boot() {
  const rt = fs.mkdtempSync(path.join(os.tmpdir(), 'fs-e2e-'))
  fs.mkdirSync(path.join(rt, 'downloads'))
  const port = 18900 + Math.floor(Math.random() * 60)
  const child = spawn(process.env.FS_BIN || './server/target/debug/file-shell', [], {
    env: {
      ...process.env,
      FILE_SHELL_RUNTIME_DIR: rt,
      FILE_SHELL_DIR: path.join(rt, 'downloads'),
      FILE_SHELL_PORT: String(port),
    },
    stdio: 'ignore',
  })
  for (let i = 0; i < 120; i++) {
    try { const r = await fetch(`http://127.0.0.1:${port}/api/info`); if (r.ok) break } catch {}
    await new Promise(r => setTimeout(r, 250))
  }
  const pin = (await (await fetch(`http://127.0.0.1:${port}/api/pin`)).json()).pin
  return { child, port, pin, external: `http://127.0.0.1:${port + 1}`, rt }
}

test('external 页面：extPage 生效、零 /api/files 请求、无网络错误、隐藏下载/控制台', async ({ page }) => {
  const { child, pin, external } = await boot()
  const filesCalls = []
  page.on('request', r => { if (r.url().includes('/api/files')) filesCalls.push(r.url()) })
  try {
    await page.goto(external)
    await page.getByTestId('role-receiver').click()
    await page.getByTestId('pin-input').fill(pin)
    await page.getByTestId('pin-submit').click()
    await page.waitForTimeout(2000)

    expect(filesCalls, 'external 页面不得请求 /api/files').toHaveLength(0)
    await expect(page.getByTestId('net-error')).toHaveCount(0)
    await expect(page.getByText('undefined ·')).toHaveCount(0)
    await expect(page.getByTestId('download-btn')).toHaveCount(0)
    await expect(page.getByTestId('console-entry')).toHaveCount(0)
  } finally { child.kill('SIGTERM') }
})

test('外部页角色页只有"接收端"，不暴露服务器端与本机 PIN', async ({ page }) => {
  const { child, external } = await boot()
  try {
    await page.goto(external)
    // info 异步加载 —— 角色门禁依赖 info.mode，须等 /api/info 落定
    await page.waitForLoadState('networkidle')
    await expect(page.getByTestId('role-receiver')).toBeVisible()
    await expect(page.getByTestId('role-server')).toHaveCount(0)     // HEAD: 1 → 红
    await expect(page.getByText(/服务器 PIN|Server PIN/)).toHaveCount(0)
  } finally { child.kill('SIGTERM') }
})

test('外部页 12MB 文件走真分片（多段 chunk，非单发）', async ({ page }) => {
  const { child, pin, external } = await boot()
  const chunkCalls = []
  const singleCalls = []
  page.on('request', r => {
    const u = r.url()
    if (u.includes('/api/upload/chunk')) chunkCalls.push(u)
    if (u.includes('/api/upload?') || u.includes('/api/upload"')) singleCalls.push(u)
  })
  try {
    await page.goto(external)
    await page.getByTestId('role-receiver').click()
    await page.getByTestId('pin-input').fill(pin)
    await page.getByTestId('pin-submit').click()
    await page.setInputFiles('input[type="file"]', {
      name: 'big.bin', mimeType: 'application/octet-stream',
      buffer: Buffer.alloc(12 * 1024 * 1024, 7),
    })
    await page.getByTestId('send-btn').click()
    await page.waitForTimeout(8000)
    // 12MB > 2MB 阈值 → 必须真分片（多段 chunk）；不得单发
    expect(chunkCalls.length, '12MB 必须走真分片（多段 chunk）').toBeGreaterThanOrEqual(2)
    expect(singleCalls, '不得走单发 /api/upload').toHaveLength(0)
  } finally { child.kill('SIGTERM') }
})

test('外部页输错 PIN 必须留在 PIN 页并显示错误，不得白屏', async ({ page }) => {
  const { child, pin, external } = await boot()
  const wrong = pin === '000000' ? '111111' : '000000'
  try {
    await page.goto(external)
    await page.getByTestId('role-receiver').click()
    await page.getByTestId('pin-input').fill(wrong)
    await page.getByTestId('pin-submit').click()

    await expect(page.getByTestId('pin-input')).toBeVisible({ timeout: 5000 })   // HEAD: count=0 → 红
    await expect(page.getByText('PIN 不正确')).toBeVisible()
    const stored = await page.evaluate(() => sessionStorage.getItem('fs_pin'))
    expect(stored, '错误 PIN 不得写入 sessionStorage').not.toBe(wrong)
  } finally { child.kill('SIGTERM') }
})

test('external 页面输完 PIN 直接进主界面（无地址输入框）', async ({ page }) => {
  const { child, pin, external } = await boot()
  try {
    await page.goto(external)
    await page.getByTestId('role-receiver').click()
    await page.getByTestId('pin-input').fill(pin)
    await page.getByTestId('pin-submit').click()
    await expect(page.getByTestId('connect-server-url')).toHaveCount(0)
    // send-btn 仅在队列非空时渲染（UI 设计：先选文件再显示发送按钮）
    await page.setInputFiles('input[type="file"]', {
      name: 't.txt', mimeType: 'text/plain', buffer: Buffer.from('x'),
    })
    await expect(page.getByTestId('send-btn')).toBeVisible()
  } finally { child.kill('SIGTERM') }
})
