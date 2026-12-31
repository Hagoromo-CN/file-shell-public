// hash.worker.ts -- N4: incremental SHA-256 in Web Worker (no full-file buffering)
// Uses hash-wasm for true incremental hashing (peak memory = chunk size, not file size)

import { createSHA256 } from 'hash-wasm'

self.onmessage = async (e: MessageEvent<{ file: File }>) => {
  const { file } = e.data
  const hasher = await createSHA256()
  const chunkSize = 4 * 1024 * 1024 // 4MB chunks
  let offset = 0
  while (offset < file.size) {
    const blob = file.slice(offset, Math.min(offset + chunkSize, file.size))
    const buf = new Uint8Array(await blob.arrayBuffer())
    hasher.update(buf)
    // Report progress
    ;(self as any).postMessage({ progress: Math.min(100, (offset / file.size) * 100) })
    offset += chunkSize
  }
  const hex = hasher.digest('hex')
  ;(self as any).postMessage({ done: true, hash: hex })
}
