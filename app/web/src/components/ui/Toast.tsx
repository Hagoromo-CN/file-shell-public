import React, { useEffect, useState } from 'react'

type ToastState = { message: string; kind: string; visible: boolean }

let _show: ((msg: string, kind?: string) => void) | null = null

export function showToast(message: string, kind: string = '') {
  _show?.(message, kind)
}

export const Toast: React.FC = () => {
  const [state, setState] = useState<ToastState>({ message: '', kind: '', visible: false })
  const [timer, setTimer] = useState<ReturnType<typeof setTimeout> | null>(null)

  useEffect(() => {
    _show = (msg, kind = '') => {
      setState({ message: msg, kind, visible: true })
      if (timer) clearTimeout(timer)
      const t = setTimeout(() => setState(s => ({ ...s, visible: false })), 3000)
      setTimer(t)
    }
    return () => { if (timer) clearTimeout(timer) }
  }, [])

  if (!state.visible) return null

  const color = state.kind === 'err' ? 'text-err' : state.kind === 'ok' ? 'text-ok' : state.kind === 'warn' ? 'text-warn' : 'text-text'

  return (
    <div className="fixed bottom-20 left-1/2 -translate-x-1/2 z-[200] animate-toast-in">
      <div className={`bg-card border border-line rounded-xl px-5 py-3 shadow-lg ${color}`}>
        {state.message}
      </div>
    </div>
  )
}
