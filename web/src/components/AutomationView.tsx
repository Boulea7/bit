import { useEffect, useState } from 'react'
import {
  Clock,
  FolderSearch,
  Play,
  Plus,
  RefreshCw,
  Scale,
  ShieldBan,
  Trash2,
  Webhook,
} from 'lucide-react'
import { api } from '../api'
import { formatSpeed } from '../format'
import { Badge } from './Views'
import type {
  BandwidthSchedule,
  BitConfig,
  BlocklistStatus,
  ProfileHealth,
  RatioGroupReport,
  WatchScanReport,
} from '../types'

interface ToastFn {
  (msg: string, isErr?: boolean): void
}

const DAY_LABELS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']

export function AutomationView({
  profiles,
  onToast,
}: {
  profiles: ProfileHealth[]
  onToast: ToastFn
}) {
  const [tab, setTab] = useState<'watch' | 'schedule' | 'ratio' | 'hooks' | 'blocklist'>('watch')
  const [cfg, setCfg] = useState<BitConfig | null>(null)
  const [blStatus, setBlStatus] = useState<BlocklistStatus | null>(null)

  // Watch folder form
  const [wfName, setWfName] = useState('')
  const [wfDir, setWfDir] = useState('')
  const [wfProfile, setWfProfile] = useState('')
  const [wfCat, setWfCat] = useState('')
  const [wfTags, setWfTags] = useState('')
  const [wfPaused, setWfPaused] = useState(false)
  const [wfDelete, setWfDelete] = useState(false)
  const [scanReport, setScanReport] = useState<WatchScanReport | null>(null)

  // Schedule form
  const [sched, setSched] = useState<BandwidthSchedule>({
    enabled: false,
    start_hour: 9,
    start_minute: 0,
    end_hour: 23,
    end_minute: 0,
    days: [1, 2, 3, 4, 5],
    alt_download_limit: 524288,
    alt_upload_limit: 262144,
  })

  // Ratio group form
  const [rgName, setRgName] = useState('')
  const [rgMinRatio, setRgMinRatio] = useState('0')
  const [rgMaxRatio, setRgMaxRatio] = useState('2.0')
  const [rgMinMins, setRgMinMins] = useState('0')
  const [rgMaxMins, setRgMaxMins] = useState('0')
  const [rgCats, setRgCats] = useState('')
  const [rgDomains, setRgDomains] = useState('')
  const [rgAction, setRgAction] = useState('pause')
  const [rgReport, setRgReport] = useState<RatioGroupReport | null>(null)

  // Hook form
  const [hkName, setHkName] = useState('')
  const [hkEvent, setHkEvent] = useState('on_completed')
  const [hkUrl, setHkUrl] = useState('')
  const [hkCmd, setHkCmd] = useState('')

  // Blocklist form
  const [blEnabled, setBlEnabled] = useState(false)
  const [blFile, setBlFile] = useState('')
  const [blUrl, setBlUrl] = useState('')
  const [testIp, setTestIp] = useState('')
  const [testIpRes, setTestIpRes] = useState<{ ip: string; blocked: boolean } | null>(null)

  const load = () => {
    api
      .getConfig()
      .then((c) => {
        setCfg(c)
        if (c.bandwidth_schedule) setSched(c.bandwidth_schedule)
        if (c.blocklist) {
          setBlEnabled(c.blocklist.enabled)
          setBlFile(c.blocklist.file_path || '')
          setBlUrl(c.blocklist.url || '')
        }
      })
      .catch((e) => onToast((e as Error).message, true))
    api.getBlocklist().then(setBlStatus).catch(() => {})
  }

  useEffect(load, [])

  const toggleDay = (d: number) => {
    setSched((prev) => {
      const has = prev.days.includes(d)
      return {
        ...prev,
        days: has ? prev.days.filter((x) => x !== d) : [...prev.days, d].sort(),
      }
    })
  }

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-sm font-semibold text-zinc-100">Multi-Client Automation Center</h2>
          <p className="text-[11px] text-zinc-500">
            Watch Folders (qB/Transmission/rTorrent), Turtle Schedule, ruTorrent Ratio Groups, Deluge/Agent Hooks &amp; Peer IP Blocklist
          </p>
        </div>
        <div className="flex flex-wrap rounded-lg border border-zinc-800 bg-zinc-900 p-0.5">
          {(
            [
              ['watch', 'Watch Folders', FolderSearch],
              ['schedule', 'Schedule', Clock],
              ['ratio', 'Ratio Groups', Scale],
              ['hooks', 'Hooks', Webhook],
              ['blocklist', 'IP Blocklist', ShieldBan],
            ] as const
          ).map(([id, label, Icon]) => (
            <button
              key={id}
              onClick={() => setTab(id)}
              className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-md transition ${
                tab === id ? 'bg-emerald-500/20 text-emerald-300 font-medium' : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <Icon className="w-3.5 h-3.5" />
              {label}
            </button>
          ))}
        </div>
      </div>

      {tab === 'watch' && (
        <div className="space-y-4">
          <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-zinc-200">Add Watch Folder (Auto-Ingest .torrent Files)</span>
              <button
                onClick={async () => {
                  try {
                    const rep = await api.scanWatchFolders()
                    setScanReport(rep)
                    onToast(`Scanned ${rep.scanned_folders} folder(s): ${rep.added.length} added`)
                  } catch (e) {
                    onToast((e as Error).message, true)
                  }
                }}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-500 text-white font-medium"
              >
                <RefreshCw className="w-3.5 h-3.5" /> Scan Now
              </button>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
              <input value={wfName} onChange={(e) => setWfName(e.target.value)} placeholder="Name (e.g. inbox)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
              <input value={wfDir} onChange={(e) => setWfDir(e.target.value)} placeholder="/path/to/watch/folder" className="sm:col-span-2 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
              <select value={wfProfile} onChange={(e) => setWfProfile(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
                <option value="">Auto PT/BD Smart Routing</option>
                {profiles.map((p) => (
                  <option key={p.name} value={p.name}>
                    {p.name} ({p.kind})
                  </option>
                ))}
              </select>
              <input value={wfCat} onChange={(e) => setWfCat(e.target.value)} placeholder="Category (optional)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
              <input value={wfTags} onChange={(e) => setWfTags(e.target.value)} placeholder="Tags CSV (optional)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
              <label className="flex items-center gap-1.5 text-zinc-300 cursor-pointer">
                <input type="checkbox" checked={wfPaused} onChange={(e) => setWfPaused(e.target.checked)} className="accent-emerald-500" /> Add Paused
              </label>
              <label className="flex items-center gap-1.5 text-zinc-300 cursor-pointer">
                <input type="checkbox" checked={wfDelete} onChange={(e) => setWfDelete(e.target.checked)} className="accent-emerald-500" /> Delete .torrent (else archive to .added/)
              </label>
            </div>
            <button
              onClick={async () => {
                if (!wfName.trim() || !wfDir.trim()) return
                try {
                  await api.upsertWatchFolder({
                    name: wfName.trim(),
                    dir: wfDir.trim(),
                    target_profile: wfProfile,
                    category: wfCat.trim(),
                    tags: wfTags.split(',').map((s) => s.trim()).filter(Boolean),
                    paused: wfPaused,
                    delete_after_add: wfDelete,
                    enabled: true,
                  })
                  onToast(`Saved watch folder "${wfName.trim()}"`)
                  setWfName('')
                  setWfDir('')
                  load()
                } catch (e) {
                  onToast((e as Error).message, true)
                }
              }}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
            >
              <Plus className="w-3.5 h-3.5" /> Save Watch Folder
            </button>

            <div className="space-y-1.5">
              {(cfg?.watch_folders || []).map((w) => (
                <div key={w.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-center justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="font-semibold text-zinc-100">{w.name}</span>
                      <Badge text={w.target_profile || 'smart-route'} tone="sky" />
                      {w.category && <Badge text={w.category} tone="zinc" />}
                      <Badge text={w.delete_after_add ? 'delete' : 'archive'} tone="zinc" />
                    </div>
                    <div className="font-mono text-[11px] text-zinc-500 truncate">{w.dir}</div>
                  </div>
                  <button
                    onClick={async () => {
                      await api.deleteWatchFolder(w.name)
                      onToast(`Deleted watch folder "${w.name}"`)
                      load()
                    }}
                    className="p-1 text-zinc-500 hover:text-rose-400"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              ))}
              {(cfg?.watch_folders || []).length === 0 && (
                <div className="text-zinc-500">No watch folders configured yet.</div>
              )}
            </div>

            {scanReport && (
              <div className="p-3 rounded bg-zinc-950 border border-zinc-800 space-y-1 font-mono text-[11px]">
                <div className="text-emerald-400">
                  Last Scan: {scanReport.scanned_folders} folder(s), {scanReport.added.length} added, {scanReport.skipped} skipped, {scanReport.errors.length} error(s)
                </div>
                {scanReport.added.map((a, i) => (
                  <div key={i} className="text-zinc-300">
                    + [{a.folder}] {a.file} → {a.profile} ({a.action})
                  </div>
                ))}
                {scanReport.errors.map((err, i) => (
                  <div key={i} className="text-rose-400">
                    ! {err}
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      )}

      {tab === 'schedule' && (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-4">
          <div className="flex items-center justify-between">
            <label className="flex items-center gap-2 font-semibold text-zinc-100 cursor-pointer">
              <input
                type="checkbox"
                checked={sched.enabled}
                onChange={(e) => setSched((s) => ({ ...s, enabled: e.target.checked }))}
                className="accent-emerald-500"
              />
              Enable Scheduled Alternative Speed Limits (Turtle Mode)
            </label>
            <button
              onClick={async () => {
                try {
                  const res = await api.syncSchedule()
                  onToast(
                    `Schedule synced: active=${res.active_window}, alt_speed=${res.alt_speed_enabled ? 'ON' : 'OFF'}`,
                  )
                } catch (e) {
                  onToast((e as Error).message, true)
                }
              }}
              className="px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-500 text-white font-medium"
            >
              Sync Now
            </button>
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
            <div>
              <label className="block text-zinc-400 mb-1">Start Time (HH:MM)</label>
              <div className="flex gap-1">
                <input
                  type="number"
                  min={0}
                  max={23}
                  value={sched.start_hour}
                  onChange={(e) => setSched((s) => ({ ...s, start_hour: Number(e.target.value) || 0 }))}
                  className="w-16 bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5 font-mono"
                />
                <span className="self-center text-zinc-500">:</span>
                <input
                  type="number"
                  min={0}
                  max={59}
                  value={sched.start_minute}
                  onChange={(e) => setSched((s) => ({ ...s, start_minute: Number(e.target.value) || 0 }))}
                  className="w-16 bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5 font-mono"
                />
              </div>
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">End Time (HH:MM, supports overnight)</label>
              <div className="flex gap-1">
                <input
                  type="number"
                  min={0}
                  max={23}
                  value={sched.end_hour}
                  onChange={(e) => setSched((s) => ({ ...s, end_hour: Number(e.target.value) || 0 }))}
                  className="w-16 bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5 font-mono"
                />
                <span className="self-center text-zinc-500">:</span>
                <input
                  type="number"
                  min={0}
                  max={59}
                  value={sched.end_minute}
                  onChange={(e) => setSched((s) => ({ ...s, end_minute: Number(e.target.value) || 0 }))}
                  className="w-16 bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5 font-mono"
                />
              </div>
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">
                Alt DL Limit (B/s · {formatSpeed(sched.alt_download_limit)})
              </label>
              <input
                type="number"
                value={sched.alt_download_limit}
                onChange={(e) => setSched((s) => ({ ...s, alt_download_limit: Number(e.target.value) || 0 }))}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">
                Alt UP Limit (B/s · {formatSpeed(sched.alt_upload_limit)})
              </label>
              <input
                type="number"
                value={sched.alt_upload_limit}
                onChange={(e) => setSched((s) => ({ ...s, alt_upload_limit: Number(e.target.value) || 0 }))}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
          </div>
          <div>
            <div className="text-zinc-400 mb-1.5">Active Days (empty = every day)</div>
            <div className="flex flex-wrap gap-1.5">
              {DAY_LABELS.map((label, idx) => {
                const active = sched.days.includes(idx)
                return (
                  <button
                    key={label}
                    onClick={() => toggleDay(idx)}
                    className={`px-3 py-1 rounded-lg border ${
                      active
                        ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300 font-medium'
                        : 'bg-zinc-950 border-zinc-800 text-zinc-400'
                    }`}
                  >
                    {label}
                  </button>
                )
              })}
            </div>
          </div>
          <button
            onClick={async () => {
              try {
                await api.setSchedule(sched)
                onToast('Saved bandwidth schedule')
                load()
              } catch (e) {
                onToast((e as Error).message, true)
              }
            }}
            className="px-4 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            Save Schedule
          </button>
        </div>
      )}

      {tab === 'ratio' && (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="font-semibold text-zinc-200">
              ruTorrent / Deluge Ratio Groups (Protected H&amp;R Tags Always Guarded)
            </span>
            <div className="flex gap-2">
              <button
                onClick={async () => {
                  const rep = await api.runRatioGroups(true)
                  setRgReport(rep)
                  onToast(`Dry-run evaluated ${rep.evaluated_torrents} torrents: ${rep.actions.length} match(es)`)
                }}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200"
              >
                <Play className="w-3.5 h-3.5" /> Dry-Run Preview
              </button>
              <button
                onClick={async () => {
                  const rep = await api.runRatioGroups(false)
                  setRgReport(rep)
                  onToast(`Applied ratio groups: ${rep.actions.filter((a) => a.applied).length} action(s)`)
                }}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-amber-600 hover:bg-amber-500 text-white font-medium"
              >
                Apply Now
              </button>
            </div>
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
            <input value={rgName} onChange={(e) => setRgName(e.target.value)} placeholder="Group name (e.g. public-2x)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
            <input value={rgMinRatio} onChange={(e) => setRgMinRatio(e.target.value)} placeholder="Min Ratio Floor" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={rgMaxRatio} onChange={(e) => setRgMaxRatio(e.target.value)} placeholder="Max Ratio Trigger" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={rgMaxMins} onChange={(e) => setRgMaxMins(e.target.value)} placeholder="Max Seed Mins (0=off)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={rgMinMins} onChange={(e) => setRgMinMins(e.target.value)} placeholder="Min Seed Mins Floor" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={rgCats} onChange={(e) => setRgCats(e.target.value)} placeholder="Categories CSV" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
            <input value={rgDomains} onChange={(e) => setRgDomains(e.target.value)} placeholder="Tracker Domains CSV" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <select value={rgAction} onChange={(e) => setRgAction(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
              <option value="pause">Action: Pause / Stop Seeding</option>
              <option value="remove">Action: Remove Torrent (Keep Files)</option>
              <option value="tag:ratio-met">Action: Add Tag #ratio-met</option>
            </select>
          </div>
          <button
            onClick={async () => {
              if (!rgName.trim()) return
              await api.upsertRatioGroup({
                name: rgName.trim(),
                enabled: true,
                min_ratio: Number(rgMinRatio) || 0,
                max_ratio: Number(rgMaxRatio) || 0,
                min_seeding_minutes: Number(rgMinMins) || 0,
                max_seeding_minutes: Number(rgMaxMins) || 0,
                categories: rgCats.split(',').map((s) => s.trim()).filter(Boolean),
                tracker_domains: rgDomains.split(',').map((s) => s.trim()).filter(Boolean),
                action: rgAction,
              })
              onToast(`Saved ratio group "${rgName.trim()}"`)
              setRgName('')
              load()
            }}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            <Plus className="w-3.5 h-3.5" /> Save Ratio Group
          </button>

          <div className="space-y-1.5">
            {(cfg?.ratio_groups || []).map((g) => (
              <div key={g.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-center justify-between">
                <div className="font-mono text-[11px] text-zinc-300">
                  <span className="font-semibold text-zinc-100">{g.name}</span> · maxRatio={g.max_ratio} · maxMins={g.max_seeding_minutes} · action=<span className="text-amber-300">{g.action}</span>
                </div>
                <button
                  onClick={async () => {
                    await api.deleteRatioGroup(g.name)
                    onToast(`Deleted ratio group "${g.name}"`)
                    load()
                  }}
                  className="p-1 text-zinc-500 hover:text-rose-400"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))}
          </div>

          {rgReport && (
            <div className="p-3 rounded bg-zinc-950 border border-zinc-800 font-mono text-[11px] space-y-1">
              <div className="text-sky-400">
                Ratio Group Run (dry_run={String(rgReport.dry_run)}): {rgReport.actions.length} match(es) across {rgReport.evaluated_torrents} torrents
              </div>
              {rgReport.actions.map((a, i) => (
                <div key={i} className="text-zinc-300">
                  [{a.group}] {a.name} (ratio={a.ratio.toFixed(2)}) → {a.action}{' '}
                  {a.skipped_reason ? <span className="text-rose-400">({a.skipped_reason})</span> : a.applied ? <span className="text-emerald-400">[applied]</span> : <span className="text-amber-400">[preview]</span>}
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {tab === 'hooks' && (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
          <div className="font-semibold text-zinc-200">
            Lifecycle Webhooks &amp; External Commands (Passkeys Auto-Redacted)
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
            <input value={hkName} onChange={(e) => setHkName(e.target.value)} placeholder="Hook name (e.g. agent-notify)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
            <select value={hkEvent} onChange={(e) => setHkEvent(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
              <option value="on_added">Event: on_added</option>
              <option value="on_completed">Event: on_completed</option>
              <option value="on_error">Event: on_error</option>
            </select>
            <input value={hkUrl} onChange={(e) => setHkUrl(e.target.value)} placeholder="Webhook URL (https://...)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={hkCmd} onChange={(e) => setHkCmd(e.target.value)} placeholder="Shell command (uses $BIT_TORRENT_NAME)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
          </div>
          <button
            onClick={async () => {
              if (!hkName.trim() || (!hkUrl.trim() && !hkCmd.trim())) return
              await api.upsertHook({
                name: hkName.trim(),
                enabled: true,
                event: hkEvent,
                webhook_url: hkUrl.trim(),
                command: hkCmd.trim(),
              })
              onToast(`Saved hook "${hkName.trim()}"`)
              setHkName('')
              setHkUrl('')
              setHkCmd('')
              load()
            }}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            <Plus className="w-3.5 h-3.5" /> Save Hook
          </button>
          <div className="space-y-1.5">
            {(cfg?.hooks || []).map((h) => (
              <div key={h.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-center justify-between gap-2">
                <div className="font-mono text-[11px] text-zinc-300 truncate">
                  <span className="font-semibold text-zinc-100">{h.name}</span> <Badge text={h.event} tone="sky" />{' '}
                  {h.webhook_url || h.command}
                </div>
                <button
                  onClick={async () => {
                    await api.deleteHook(h.name)
                    onToast(`Deleted hook "${h.name}"`)
                    load()
                  }}
                  className="p-1 text-zinc-500 hover:text-rose-400"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {tab === 'blocklist' && (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <label className="flex items-center gap-2 font-semibold text-zinc-100 cursor-pointer">
              <input
                type="checkbox"
                checked={blEnabled}
                onChange={(e) => setBlEnabled(e.target.checked)}
                className="accent-emerald-500"
              />
              Enable Peer IP Filter Blocklist (.p2p / eMule .dat / CIDR)
            </label>
            <div className="flex items-center gap-2">
              <Badge text={`${blStatus?.entries ?? 0} IP ranges loaded`} tone={blStatus && blStatus.entries > 0 ? 'emerald' : 'zinc'} />
              <button
                onClick={async () => {
                  try {
                    const st = await api.reloadBlocklist()
                    setBlStatus(st)
                    onToast(`Reloaded blocklist: ${st.entries} ranges`)
                  } catch (e) {
                    onToast((e as Error).message, true)
                  }
                }}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-500 text-white"
              >
                <RefreshCw className="w-3.5 h-3.5" /> Reload Now
              </button>
            </div>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div>
              <label className="block text-zinc-400 mb-1">Local File Path (.p2p / .dat / CIDR)</label>
              <input
                value={blFile}
                onChange={(e) => setBlFile(e.target.value)}
                placeholder="/path/to/ipfilter.p2p"
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Remote Blocklist URL (optional)</label>
              <input
                value={blUrl}
                onChange={(e) => setBlUrl(e.target.value)}
                placeholder="https://example.org/blocklist.p2p"
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-3">
            <button
              onClick={async () => {
                try {
                  const st = await api.setBlocklist({
                    enabled: blEnabled,
                    file_path: blFile.trim(),
                    url: blUrl.trim(),
                    auto_update_hours: 24,
                  })
                  setBlStatus(st)
                  onToast(`Saved blocklist (${st.entries} ranges loaded)`)
                } catch (e) {
                  onToast((e as Error).message, true)
                }
              }}
              className="px-4 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
            >
              Save &amp; Load Blocklist
            </button>

            <div className="flex items-center gap-1.5 ml-auto">
              <input
                value={testIp}
                onChange={(e) => setTestIp(e.target.value)}
                placeholder="Test IPv4 (e.g. 198.51.100.10)"
                className="w-48 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
              <button
                onClick={async () => {
                  if (!testIp.trim()) return
                  try {
                    setTestIpRes(await api.checkBlocklist(testIp.trim()))
                  } catch (e) {
                    onToast((e as Error).message, true)
                  }
                }}
                className="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200"
              >
                Check IP
              </button>
              {testIpRes && (
                <Badge
                  text={`${testIpRes.ip}: ${testIpRes.blocked ? 'BLOCKED' : 'ALLOWED'}`}
                  tone={testIpRes.blocked ? 'rose' : 'emerald'}
                />
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
