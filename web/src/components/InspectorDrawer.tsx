import { useState } from 'react'
import {
  Ban,
  Download,
  ExternalLink,
  FolderInput,
  Globe,
  HardDrive,
  Info,
  Layers,
  Play,
  Plus,
  RefreshCw,
  Trash2,
  Users,
  X,
} from 'lucide-react'
import { api } from '../api'
import { formatBytes, formatSpeed, formatTime, normalizePriorityCode } from '../format'
import type { TorrentDetail } from '../types'

interface Props {
  detail: TorrentDetail | null
  loading: boolean
  onClose: () => void
  onRefresh: () => void
  onToast: (msg: string, isErr?: boolean) => void
}

type Tab = 'general' | 'trackers' | 'peers' | 'files' | 'webseeds' | 'actions'

export function InspectorDrawer({ detail, loading, onClose, onRefresh, onToast }: Props) {
  const [tab, setTab] = useState<Tab>('general')
  const [newTracker, setNewTracker] = useState('')
  const [newPeer, setNewPeer] = useState('')
  const [moveDir, setMoveDir] = useState('')
  const [renameVal, setRenameVal] = useState('')
  const [dlLim, setDlLim] = useState('')
  const [upLim, setUpLim] = useState('')
  const [ratioLim, setRatioLim] = useState('')

  if (!detail && !loading) return null
  const t = detail?.torrent

  const runAction = async (payload: Record<string, unknown>, okMsg: string) => {
    if (!t) return
    try {
      await api.action(t.profile, payload)
      onToast(okMsg)
      onRefresh()
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  return (
    <div className="border-t border-zinc-800 bg-zinc-900/95 backdrop-blur flex flex-col h-80 shrink-0">
      <div className="flex items-center justify-between px-4 py-2 border-b border-zinc-800 bg-zinc-950/60">
        <div className="flex items-center gap-2 min-w-0">
          <div className="flex gap-1">
            {(
              [
                ['general', 'General', Info],
                ['trackers', `Trackers (${detail?.trackers.length ?? 0})`, Globe],
                ['peers', `Peers (${detail?.peers.length ?? 0})`, Users],
                ['files', `Content (${detail?.files.length ?? 0})`, HardDrive],
                ['webseeds', `WebSeeds (${detail?.webseeds.length ?? 0})`, Layers],
                ['actions', 'Limits & Paths', FolderInput],
              ] as const
            ).map(([id, label, Icon]) => (
              <button
                key={id}
                onClick={() => setTab(id)}
                className={`flex items-center gap-1.5 px-2.5 py-1 rounded text-xs font-medium transition ${
                  tab === id
                    ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
                    : 'text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800/70'
                }`}
              >
                <Icon className="w-3.5 h-3.5" />
                {label}
              </button>
            ))}
          </div>
          {t && (
            <span className="ml-3 text-xs text-zinc-400 truncate font-mono hidden lg:inline">
              {t.name} ({t.hash.slice(0, 12)})
            </span>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          <button onClick={onRefresh} className="p-1 text-zinc-400 hover:text-zinc-100 rounded hover:bg-zinc-800" title="Refresh">
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>
          <button onClick={onClose} className="p-1 text-zinc-400 hover:text-zinc-100 rounded hover:bg-zinc-800" title="Close">
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      <div className="flex-1 overflow-auto p-4 text-xs">
        {!detail || !t ? (
          <div className="text-zinc-500">Loading torrent inspector...</div>
        ) : tab === 'general' ? (
          <div className="space-y-4">
            {/* Visual Piece Map */}
            <div>
              <div className="flex items-center justify-between mb-1.5 text-zinc-400">
                <span className="font-medium text-zinc-200">
                  Piece Map ({detail.piece_states.filter((p) => p === 2).length} / {detail.piece_states.length || detail.properties?.pieces_num || 0} pieces)
                </span>
                <span className="font-mono text-[11px]">
                  Piece Size: {formatBytes(detail.properties?.piece_size || 0)}
                </span>
              </div>
              {detail.piece_states.length > 0 ? (
                <div className="flex flex-wrap gap-[2px] p-2 bg-zinc-950 rounded border border-zinc-800 max-h-16 overflow-hidden">
                  {detail.piece_states.slice(0, 320).map((st, i) => (
                    <span
                      key={i}
                      className={`w-2 h-2 rounded-[1px] ${
                        st === 2 ? 'bg-emerald-500' : st === 1 ? 'bg-sky-400' : 'bg-zinc-800'
                      }`}
                    />
                  ))}
                  {detail.piece_states.length > 320 && (
                    <span className="text-[10px] text-zinc-500 ml-1">+{detail.piece_states.length - 320} more</span>
                  )}
                </div>
              ) : (
                <div className="h-2.5 w-full bg-zinc-800 rounded overflow-hidden">
                  <div className="h-full bg-emerald-500" style={{ width: `${Math.round(t.progress * 100)}%` }} />
                </div>
              )}
            </div>

            <div className="grid grid-cols-2 md:grid-cols-4 gap-3 bg-zinc-950/60 p-3 rounded border border-zinc-800/80">
              <KV label="InfoHash v1" value={t.hash} mono />
              <KV label="Profile / Kind" value={`${t.profile} (${t.backend_kind})`} />
              <KV label="Downloaded / Size" value={`${formatBytes(t.downloaded)} / ${formatBytes(t.size)}`} />
              <KV label="Uploaded / Ratio" value={`${formatBytes(t.uploaded)} (${t.ratio.toFixed(3)})`} />
              <KV label="Save Path" value={t.save_path || '—'} mono />
              <KV label="Private (BEP 27)" value={t.private ? 'Yes (Private Tracker)' : 'No (Public BT)'} />
              <KV label="Added On" value={formatTime(t.added_at)} />
              <KV label="Completed On" value={formatTime(t.completed_at)} />
            </div>

            {/* Quick Flag Toggles */}
            <div className="flex flex-wrap items-center gap-2">
              {(
                [
                  ['sequential', 'Sequential', t.sequential],
                  ['first_last_prio', 'First/Last Piece', t.first_last_prio],
                  ['force_start', 'Force Start', t.force_start],
                  ['super_seeding', 'Super Seeding', t.super_seeding],
                  ['auto_tmm', 'Auto-TMM', t.auto_tmm],
                ] as const
              ).map(([key, label, active]) => (
                <button
                  key={key}
                  onClick={() =>
                    runAction({ op: 'flags', hashes: [t.hash], flags: { [key]: !active } }, `Toggled ${label}`)
                  }
                  className={`px-2.5 py-1 rounded border text-xs transition ${
                    active
                      ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300'
                      : 'bg-zinc-900 border-zinc-700 text-zinc-400 hover:text-zinc-200'
                  }`}
                >
                  {label}: {active ? 'ON' : 'OFF'}
                </button>
              ))}
              <a
                href={`/api/v1/export/${encodeURIComponent(t.profile)}/${encodeURIComponent(t.hash)}`}
                className="ml-auto flex items-center gap-1 px-2.5 py-1 rounded border border-zinc-700 bg-zinc-900 hover:bg-zinc-800 text-zinc-200"
              >
                <Download className="w-3.5 h-3.5" /> Export .torrent
              </a>
            </div>
          </div>
        ) : tab === 'trackers' ? (
          <div className="space-y-3">
            <div className="flex gap-2">
              <input
                value={newTracker}
                onChange={(e) => setNewTracker(e.target.value)}
                placeholder="https://tracker.example.org/announce"
                className="flex-1 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 text-xs focus:outline-none focus:border-emerald-500"
              />
              <button
                onClick={() => {
                  if (!newTracker.trim()) return
                  runAction({ op: 'add_trackers', hash: t.hash, urls: [newTracker.trim()] }, 'Tracker added')
                  setNewTracker('')
                }}
                className="flex items-center gap-1 px-3 py-1.5 rounded bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
              >
                <Plus className="w-3.5 h-3.5" /> Add Tracker
              </button>
            </div>
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="text-zinc-400 border-b border-zinc-800">
                  <th className="py-1.5 pr-3">Tier</th>
                  <th className="py-1.5 pr-3">Status</th>
                  <th className="py-1.5 pr-3">Seeds / Leeches</th>
                  <th className="py-1.5 pr-3">URL (Passkeys Redacted)</th>
                  <th className="py-1.5">Message</th>
                  <th className="py-1.5 text-right">Remove</th>
                </tr>
              </thead>
              <tbody>
                {detail.trackers.map((tr, i) => (
                  <tr key={i} className="border-b border-zinc-800/50 hover:bg-zinc-800/30">
                    <td className="py-1.5 pr-3 font-mono">{tr.tier}</td>
                    <td className="py-1.5 pr-3">{tr.status}</td>
                    <td className="py-1.5 pr-3 font-mono">
                      {tr.num_seeds} / {tr.num_leeches}
                    </td>
                    <td className="py-1.5 pr-3 font-mono text-zinc-300 truncate max-w-md">{tr.url}</td>
                    <td className="py-1.5 text-zinc-400">{tr.message || '—'}</td>
                    <td className="py-1.5 text-right">
                      <button
                        onClick={() => runAction({ op: 'remove_trackers', hash: t.hash, urls: [tr.url] }, 'Tracker removed')}
                        className="p-1 text-zinc-500 hover:text-rose-400"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : tab === 'peers' ? (
          <div className="space-y-3">
            <div className="flex gap-2">
              <input
                value={newPeer}
                onChange={(e) => setNewPeer(e.target.value)}
                placeholder="ip:port (e.g. 203.0.113.10:51413)"
                className="flex-1 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 text-xs focus:outline-none focus:border-emerald-500"
              />
              <button
                onClick={() => {
                  if (!newPeer.trim()) return
                  runAction({ op: 'add_peers', hashes: [t.hash], peers: [newPeer.trim()] }, 'Peer added')
                  setNewPeer('')
                }}
                className="px-3 py-1.5 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-200"
              >
                Add Peer
              </button>
            </div>
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="text-zinc-400 border-b border-zinc-800">
                  <th className="py-1.5 pr-3">Address</th>
                  <th className="py-1.5 pr-3">Client</th>
                  <th className="py-1.5 pr-3">Flags</th>
                  <th className="py-1.5 pr-3">Progress</th>
                  <th className="py-1.5 pr-3">DL / UP</th>
                  <th className="py-1.5 text-right">Action</th>
                </tr>
              </thead>
              <tbody>
                {detail.peers.map((p, i) => (
                  <tr key={i} className="border-b border-zinc-800/50">
                    <td className="py-1.5 pr-3 font-mono">{p.port ? `${p.address}:${p.port}` : p.address}</td>
                    <td className="py-1.5 pr-3">{p.client || '—'}</td>
                    <td className="py-1.5 pr-3 font-mono text-zinc-400">{p.flags || '—'}</td>
                    <td className="py-1.5 pr-3">{(p.progress * 100).toFixed(1)}%</td>
                    <td className="py-1.5 pr-3 font-mono">
                      {formatSpeed(p.download_speed)} / {formatSpeed(p.upload_speed)}
                    </td>
                    <td className="py-1.5 text-right">
                      <button
                        onClick={() =>
                          runAction(
                            { op: 'ban_peers', peers: [p.port ? `${p.address}:${p.port}` : p.address] },
                            `Banned ${p.address}`,
                          )
                        }
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-rose-500/15 text-rose-300 hover:bg-rose-500/25"
                      >
                        <Ban className="w-3 h-3" /> Ban
                      </button>
                    </td>
                  </tr>
                ))}
                {detail.peers.length === 0 && (
                  <tr>
                    <td colSpan={6} className="py-4 text-center text-zinc-500">
                      No active peers connected
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        ) : tab === 'files' ? (
          <table className="w-full text-left border-collapse">
            <thead>
              <tr className="text-zinc-400 border-b border-zinc-800">
                <th className="py-1.5 pr-2">#</th>
                <th className="py-1.5 pr-3">Path</th>
                <th className="py-1.5 pr-3">Size</th>
                <th className="py-1.5 pr-3 w-36">Progress</th>
                <th className="py-1.5 pr-3">Priority</th>
                <th className="py-1.5 text-right">Stream</th>
              </tr>
            </thead>
            <tbody>
              {detail.files.map((f) => {
                const pcode = normalizePriorityCode(f.priority)
                return (
                  <tr key={f.index} className="border-b border-zinc-800/50 hover:bg-zinc-800/30">
                    <td className="py-1.5 pr-2 font-mono text-zinc-500">{f.index}</td>
                    <td className="py-1.5 pr-3 font-mono text-zinc-200">{f.path}</td>
                    <td className="py-1.5 pr-3 whitespace-nowrap">{formatBytes(f.size)}</td>
                    <td className="py-1.5 pr-3">
                      <div className="flex items-center gap-2">
                        <div className="flex-1 h-1.5 bg-zinc-800 rounded overflow-hidden">
                          <div className="h-full bg-emerald-500" style={{ width: `${Math.round(f.progress * 100)}%` }} />
                        </div>
                        <span className="font-mono w-10 text-right">{(f.progress * 100).toFixed(0)}%</span>
                      </div>
                    </td>
                    <td className="py-1.5 pr-3">
                      <select
                        value={pcode}
                        onChange={(e) =>
                          runAction(
                            { op: 'file_prio', hash: t.hash, file_indices: [f.index], priority: Number(e.target.value) },
                            `Updated priority for file #${f.index}`,
                          )
                        }
                        className="bg-zinc-950 border border-zinc-700 rounded px-1.5 py-0.5 text-xs"
                      >
                        <option value={0}>Skip</option>
                        <option value={1}>Normal</option>
                        <option value={6}>High</option>
                        <option value={7}>Max</option>
                      </select>
                    </td>
                    <td className="py-1.5 text-right">
                      {t.backend_kind === 'native' && (
                        <a
                          href={`/api/v1/stream/${encodeURIComponent(t.profile)}/${encodeURIComponent(t.hash)}/${f.index}`}
                          target="_blank"
                          rel="noreferrer"
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-sky-500/15 text-sky-300 hover:bg-sky-500/25"
                        >
                          <Play className="w-3 h-3" /> Stream
                        </a>
                      )}
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        ) : tab === 'webseeds' ? (
          <div className="space-y-1.5">
            {detail.webseeds.length === 0 ? (
              <div className="text-zinc-500">No HTTP WebSeeds attached.</div>
            ) : (
              detail.webseeds.map((ws, i) => (
                <div key={i} className="flex items-center justify-between p-2 rounded bg-zinc-950 border border-zinc-800">
                  <span className="font-mono text-zinc-300">{ws.url}</span>
                  <ExternalLink className="w-3.5 h-3.5 text-zinc-500" />
                </div>
              ))
            )}
          </div>
        ) : (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
            <div className="space-y-2 p-3 rounded bg-zinc-950/60 border border-zinc-800">
              <div className="font-medium text-zinc-200">Per-Torrent Bandwidth & Share Limits</div>
              <div className="grid grid-cols-3 gap-2">
                <input
                  value={dlLim}
                  onChange={(e) => setDlLim(e.target.value)}
                  placeholder={`DL B/s (${t.download_limit})`}
                  className="bg-zinc-900 border border-zinc-700 rounded px-2 py-1"
                />
                <input
                  value={upLim}
                  onChange={(e) => setUpLim(e.target.value)}
                  placeholder={`UP B/s (${t.upload_limit})`}
                  className="bg-zinc-900 border border-zinc-700 rounded px-2 py-1"
                />
                <input
                  value={ratioLim}
                  onChange={(e) => setRatioLim(e.target.value)}
                  placeholder={`Ratio (${t.ratio_limit})`}
                  className="bg-zinc-900 border border-zinc-700 rounded px-2 py-1"
                />
              </div>
              <button
                onClick={() => {
                  const limits: Record<string, number> = {}
                  if (dlLim !== '') limits.download_limit = Number(dlLim)
                  if (upLim !== '') limits.upload_limit = Number(upLim)
                  if (ratioLim !== '') limits.ratio_limit = Number(ratioLim)
                  runAction({ op: 'limits', hashes: [t.hash], limits }, 'Updated per-torrent limits')
                }}
                className="px-3 py-1 rounded bg-emerald-600 hover:bg-emerald-500 text-white"
              >
                Apply Limits
              </button>
            </div>

            <div className="space-y-2 p-3 rounded bg-zinc-950/60 border border-zinc-800">
              <div className="font-medium text-zinc-200">Move Storage / Rename</div>
              <div className="flex gap-2">
                <input
                  value={moveDir}
                  onChange={(e) => setMoveDir(e.target.value)}
                  placeholder={t.save_path || '/new/save/path'}
                  className="flex-1 bg-zinc-900 border border-zinc-700 rounded px-2 py-1"
                />
                <button
                  onClick={() => moveDir && runAction({ op: 'location', hashes: [t.hash], location: moveDir }, 'Location updated')}
                  className="px-2.5 py-1 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-200"
                >
                  Move
                </button>
              </div>
              <div className="flex gap-2">
                <input
                  value={renameVal}
                  onChange={(e) => setRenameVal(e.target.value)}
                  placeholder={t.name}
                  className="flex-1 bg-zinc-900 border border-zinc-700 rounded px-2 py-1"
                />
                <button
                  onClick={() => renameVal && runAction({ op: 'rename', hash: t.hash, name: renameVal }, 'Torrent renamed')}
                  className="px-2.5 py-1 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-200"
                >
                  Rename
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  )
}

function KV({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="min-w-0">
      <div className="text-[11px] text-zinc-500">{label}</div>
      <div className={`text-zinc-200 truncate ${mono ? 'font-mono text-[11px]' : ''}`} title={value}>
        {value}
      </div>
    </div>
  )
}
