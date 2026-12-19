import React, { useRef, useEffect } from 'react'

type SpeedGaugeProps = {
  /** 当前速度 MB/s */
  current: number
  /** 平均速度 MB/s */
  average: number
  /** 总传输字节数 */
  totalBytes: number
  /** 当前传输中？ */
  active: boolean
}

/**
 * 速度仪表盘：类似系统资源监控的垂直占用率条 + 圆形速度表。
 * 垂直条表示当前速度占最大速度的百分比，圆形表显示精确速度。
 */
export const SpeedGauge: React.FC<SpeedGaugeProps> = ({ current, average, totalBytes, active }) => {
  const MAX_SPEED = 50 // MB/s 参考最大值（热点百兆网卡约 12MB/s，留余量）
  const pct = Math.min(100, (current / MAX_SPEED) * 100)

  // 速度颜色分级
  const color = current === 0 ? '#2a2f3a' : current < 5 ? '#43c98a' : current < 15 ? '#f0b429' : current < 30 ? '#f0a829' : '#f0616d'

  // 垂直条高度（类似 CPU 占用率条）
  const barHeight = active ? `${pct}%` : '0%'

  return (
    <div className="flex items-center gap-4 mt-3">
      {/* 垂直占用率条 */}
      <div className="flex flex-col items-center gap-1">
        <div className="text-xs text-muted">{current.toFixed(1)} MB/s</div>
        <div className="relative w-3 h-20 bg-card-2 rounded-full overflow-hidden border border-line">
          {/* 填充条从底部往上 */}
          <div
            className="absolute bottom-0 left-0 right-0 rounded-full transition-all duration-300"
            style={{
              height: barHeight,
              background: color,
              opacity: active ? 0.9 : 0.3,
            }}
          />
        </div>
        <div className="text-xs text-muted">{(pct).toFixed(0)}%</div>
      </div>

      {/* 圆形速度表 */}
      <div className="relative w-16 h-16">
        <svg viewBox="0 0 36 36" className="w-full h-full -rotate-90">
          {/* 背景圆 */}
          <circle cx="18" cy="18" r="15.5" fill="none" stroke="#2a2f3a" strokeWidth="3" />
          {/* 进度弧 */}
          <circle
            cx="18" cy="18" r="15.5" fill="none"
            stroke={color} strokeWidth="3"
            strokeDasharray={`${(pct / 100) * 97} 100`}
            strokeLinecap="round"
            className="transition-all duration-300"
            style={{ opacity: active ? 1 : 0.4 }}
          />
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center">
          <span className="text-sm font-bold" style={{ color }}>
            {current.toFixed(1)}
          </span>
          <span className="text-xs text-muted">MB/s</span>
        </div>
      </div>

      {/* 统计信息 */}
      <div className="flex-1 space-y-1">
        <div className="flex justify-between text-xs">
          <span className="text-muted">平均速度</span>
          <span className="text-text">{average.toFixed(1)} MB/s</span>
        </div>
        <div className="flex justify-between text-xs">
          <span className="text-muted">已传输</span>
          <span className="text-text">
            {(totalBytes / 1048576).toFixed(1)} MB
          </span>
        </div>
        <div className="flex justify-between text-xs">
          <span className="text-muted">状态</span>
          <span style={{ color }}>{active ? '传输中' : '空闲'}</span>
        </div>
      </div>
    </div>
  )
}
