export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '—'
  if (bytes < 1024) return `${bytes} B`
  const units = ['KiB', 'MiB', 'GiB', 'TiB', 'PiB']
  let v = bytes / 1024
  let idx = 0
  while (v >= 1024 && idx < units.length - 1) {
    v /= 1024
    idx++
  }
  return `${v.toFixed(v >= 100 ? 1 : 2)} ${units[idx]}`
}

export function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return '0 B/s'
  return `${formatBytes(bps)}/s`
}

export function formatEta(seconds: number): string {
  if (seconds === 0) return 'Done'
  if (seconds < 0 || seconds >= 8640000) return '∞'
  const h = Math.floor(seconds / 3600)
  const m = Math.floor((seconds % 3600) / 60)
  const s = seconds % 60
  if (h > 24) return `${Math.floor(h / 24)}d ${h % 24}h`
  if (h > 0) return `${h}h ${m}m`
  if (m > 0) return `${m}m ${s}s`
  return `${s}s`
}

export function formatTime(unix: number): string {
  if (!unix || unix <= 0) return '—'
  return new Date(unix * 1000).toLocaleString()
}

export function stateBadgeColor(state: string): string {
  switch (state) {
    case 'downloading':
      return 'bg-sky-500/15 text-sky-300 border-sky-500/30'
    case 'seeding':
      return 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30'
    case 'stalled_up':
      return 'bg-emerald-950/60 text-emerald-400/80 border-emerald-700/40'
    case 'stalled_dl':
      return 'bg-amber-500/15 text-amber-300 border-amber-500/30'
    case 'checking':
    case 'metadata':
    case 'moving':
      return 'bg-violet-500/15 text-violet-300 border-violet-500/30'
    case 'error':
      return 'bg-rose-500/15 text-rose-300 border-rose-500/30'
    default:
      return 'bg-zinc-800 text-zinc-400 border-zinc-700'
  }
}

export function normalizePriorityCode(p: number | string): number {
  if (typeof p === 'number') return p
  switch (p.toLowerCase()) {
    case 'skip':
      return 0
    case 'high':
      return 6
    case 'max':
      return 7
    default:
      return 1
  }
}
