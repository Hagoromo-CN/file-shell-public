// tauri.d.ts -- Tauri WebView bridge type declarations
// Written as a script file (no import/export), so use global interface directly
// instead of declare global (which requires module semantics).

interface Window {
  __TAURI_INTERNALS__?: {
    invoke(cmd: string, args?: unknown): Promise<any>
  }
}
