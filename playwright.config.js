module.exports = {
  testDir: 'tools/e2e-browser',
  timeout: 60000,
  retries: 0,
  reporter: 'list',
  use: { headless: true, actionTimeout: 10000 },
}
