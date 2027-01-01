// tools/e2e-browser/role-gate.spec.js
// W3: /api/info 慢时，外部页首帧也不得露出服务器端入口与本机 PIN
const { test, expect } = require('@playwright/test')
const { spawn } = require('node:child_process')
const fs = require('node:fs'); const os = require('node:os'); const path = require('node:path')

async function boot() {
  const rt = fs.mkdtempSync(path.join(os.tmpdir(), 'fs-e2e-'))
  fs.mkdirSync(path.join(rt, 'downloads'))
  const port = 18900 + Math.floor(Math.random() * 60)
  const child = spawn(process.env.FS_BIN || './server/target/debug/file-shell', [], {
    env: { ...process.env, FILE_SHELL_RUNTIME_DIR: rt, FILE_SHELL_DIR: path.join(rt, 'downloads'), FILE_SHELL_PORT: String(port) },
    stdio: 'ignore',
  })
  for (let i = 0; i < 120; i++) {
    try { const r = await fetch(`http://127.0.0.1:${port}/api/info`); if (r.ok) break } catch {}
    await new Promise(r => setTimeout(r, 250))
  }
  return { child, external: `http://127.0.0.1:${port + 1}`, rt }
}

test('外部页 /api/info 慢时亦不得露出服务器端入口与本机 PIN', async ({ page }) => {
  const { child, external } = await boot()
  try {
    await page.route('**/api/info', async route => { await new Promise(r => setTimeout(r, 2000)); await route.continue() })
    await page.goto(external)
    await expect(page.getByTestId('role-server')).toHaveCount(0)          // HEAD: 1 → 红
    await expect(page.getByText(/服务器 PIN|Server PIN/)).toHaveCount(0)  // HEAD: 1 → 红
    await page.waitForTimeout(3000)
    await expect(page.getByTestId('role-receiver')).toBeVisible()
    await expect(page.getByTestId('role-server')).toHaveCount(0)
    await expect(page.getByText(/服务器 PIN|Server PIN/)).toHaveCount(0)
  } finally { child.kill('SIGTERM') }
})
