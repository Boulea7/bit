import { useEffect, useState, type ChangeEvent } from 'react'
import { AlertTriangle, Copy, ExternalLink, Film, KeyRound, ShieldAlert, Upload, X } from 'lucide-react'
import { api, setAuthToken } from '../api'
import { formatBytes } from '../format'
import type { DeletePreview, ProfileHealth } from '../types'

export function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const buf = new Uint8Array(reader.result as ArrayBuffer)
      let bin = ''
      for (let i = 0; i < buf.length; i++) bin += String.fromCharCode(buf[i])
      resolve(btoa(bin))
    }
    reader.onerror = () => reject(reader.error)
    reader.readAsArrayBuffer(file)
  })
}

interface AddModalProps {
  profiles: ProfileHealth[]
  initialFiles?: Array<{ name: string; base64: string }>
  onClose: () => void
  onAdded: () => void
  onToast: (msg: string, isErr?: boolean) => void
}

export function AddTorrentModal({ profiles, initialFiles, onClose, onAdded, onToast }: AddModalProps) {
  const [source, setSource] = useState('')
  const [files, setFiles] = useState<Array<{ name: string; base64: string }>>(initialFiles || [])
  const [profile, setProfile] = useState('')
  const [savePath, setSavePath] = useState('')
  const [downloadPath, setDownloadPath] = useState('')
  const [category, setCategory] = useState('')
  const [tags, setTags] = useState('')
  const [rename, setRename] = useState('')
  const [contentLayout, setContentLayout] = useState('')
  const [paused, setPaused] = useState(false)
  const [sequential, setSequential] = useState(false)
  const [firstLast, setFirstLast] = useState(false)
  const [skipChecking, setSkipChecking] = useState(false)
  const [autoTmm, setAutoTmm] = useState(false)
  const [allowPrivateNative, setAllowPrivateNative] = useState(false)
  const [dlLimit, setDlLimit] = useState('')
  const [upLimit, setUpLimit] = useState('')
  const [ratioLimit, setRatioLimit] = useState('')
  const [seedingTimeLimit, setSeedingTimeLimit] = useState('')
  const [submitting, setSubmitting] = useState(false)

  useEffect(() => {
    if (initialFiles && initialFiles.length > 0) {
      setFiles(initialFiles)
    }
  }, [initialFiles])

  const onFilePick = async (e: ChangeEvent<HTMLInputElement>) => {
    const picked = Array.from(e.target.files || [])
    if (picked.length === 0) return
    const loaded = await Promise.all(
      picked.map(async (f) => ({ name: f.name, base64: await fileToBase64(f) })),
    )
    setFiles((prev) => [...prev, ...loaded])
  }

  const lines = source
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean)
  const totalCount = lines.length + files.length

  const submit = async () => {
    if (totalCount === 0) {
      onToast('Provide one or more Magnet URIs, URLs, or .torrent files', true)
      return
    }
    setSubmitting(true)
    try {
      const common = {
        profile: profile || undefined,
        save_path: savePath.trim() || undefined,
        download_path: downloadPath.trim() || undefined,
        category: category.trim() || undefined,
        tags: tags
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        rename: totalCount === 1 ? rename.trim() || undefined : undefined,
        content_layout: contentLayout || undefined,
        paused,
        sequential,
        first_last_piece_prio: firstLast,
        skip_checking: skipChecking,
        auto_tmm: autoTmm ? true : undefined,
        download_limit: dlLimit ? Number(dlLimit) : undefined,
        upload_limit: upLimit ? Number(upLimit) : undefined,
        ratio_limit: ratioLimit ? Number(ratioLimit) : undefined,
        seeding_time_limit: seedingTimeLimit ? Number(seedingTimeLimit) : undefined,
        allow_private_native: allowPrivateNative,
      }
      const payload =
        totalCount > 1
          ? {
              ...common,
              sources: lines,
              torrents_base64: files.map((f) => ({ filename: f.name, data: f.base64 })),
            }
          : {
              ...common,
              source: lines[0] || undefined,
              torrent_base64: files[0]?.base64 || undefined,
              filename: files[0]?.name || undefined,
            }
      const res = await api.addTorrent(payload)
      if (res.batch) {
        const errCnt = res.errors?.length || 0
        onToast(
          `Batch added ${res.added || 0} torrent(s)${errCnt ? ` (${errCnt} failed)` : ''}`,
          errCnt > 0 && (res.added || 0) === 0,
        )
      } else {
        onToast(`Added to ${res.profile} (${res.routed_by}): ${res.name || (res.hash || '').slice(0, 10)}`)
      }
      onAdded()
      onClose()
    } catch (e) {
      onToast((e as Error).message, true)
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl w-full max-w-2xl shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-zinc-800">
          <h2 className="text-sm font-semibold text-zinc-100">Add Torrent (Smart PT/BD Routing)</h2>
          <button onClick={onClose} className="text-zinc-400 hover:text-zinc-100">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-5 space-y-4 text-xs max-h-[75vh] overflow-y-auto">
          <div>
            <label className="block text-zinc-400 mb-1">
              Magnet URIs, HTTP(S) .torrent URLs, or Local Paths (one per line for batch add)
            </label>
            <textarea
              rows={3}
              value={source}
              onChange={(e) => setSource(e.target.value)}
              placeholder={"magnet:?xt=urn:btih:...\nhttps://..."}
              className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 font-mono text-xs focus:outline-none focus:border-emerald-500"
            />
          </div>

          <div className="space-y-2">
            <div className="flex items-center gap-3">
              <label className="flex items-center gap-2 px-3 py-2 rounded-lg border border-dashed border-zinc-700 bg-zinc-950 hover:border-emerald-500/60 cursor-pointer text-zinc-300">
                <Upload className="w-4 h-4 text-emerald-400" />
                <span>
                  {files.length > 0 ? `${files.length} .torrent file(s) queued — add more` : 'Upload or drop .torrent file(s)'}
                </span>
                <input type="file" accept=".torrent" multiple onChange={onFilePick} className="hidden" />
              </label>
              {files.length > 0 && (
                <button onClick={() => setFiles([])} className="text-zinc-500 hover:text-zinc-200">
                  Clear all
                </button>
              )}
            </div>
            {files.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {files.map((f, idx) => (
                  <span
                    key={`${f.name}-${idx}`}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-zinc-950 border border-zinc-800 font-mono text-[11px] text-zinc-300"
                  >
                    {f.name}
                    <button
                      onClick={() => setFiles((prev) => prev.filter((_, i) => i !== idx))}
                      className="text-zinc-500 hover:text-rose-400"
                    >
                      ×
                    </button>
                  </span>
                ))}
              </div>
            )}
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="block text-zinc-400 mb-1">Target Profile</label>
              <select
                value={profile}
                onChange={(e) => setProfile(e.target.value)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-2"
              >
                <option value="">Auto Smart Routing (PT-Safe Default)</option>
                {profiles.map((p) => (
                  <option key={p.name} value={p.name}>
                    {p.name} ({p.kind} {p.pt_whitelisted ? '· PT-Safe' : '· Public Only'})
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Save Path</label>
              <input
                value={savePath}
                onChange={(e) => setSavePath(e.target.value)}
                placeholder="Profile default"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-2 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Incomplete Download Path</label>
              <input
                value={downloadPath}
                onChange={(e) => setDownloadPath(e.target.value)}
                placeholder="Optional temp dir"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-2 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Category</label>
              <input
                value={category}
                onChange={(e) => setCategory(e.target.value)}
                placeholder="movies / bdmv / iso"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-2"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Tags (comma-separated)</label>
              <input
                value={tags}
                onChange={(e) => setTags(e.target.value)}
                placeholder="4k, hr, free"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-2"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Custom Rename</label>
              <input
                value={rename}
                onChange={(e) => setRename(e.target.value)}
                placeholder="Optional display name"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-2"
              />
            </div>
            <div className="col-span-2">
              <label className="block text-zinc-400 mb-1">Content Layout</label>
              <select
                value={contentLayout}
                onChange={(e) => setContentLayout(e.target.value)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-2"
              >
                <option value="">Original (Default)</option>
                <option value="Subfolder">Create Subfolder</option>
                <option value="NoSubfolder">Do not create subfolder</option>
              </select>
            </div>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
            <div>
              <label className="block text-zinc-400 mb-1">DL Limit (B/s)</label>
              <input
                value={dlLimit}
                onChange={(e) => setDlLimit(e.target.value)}
                placeholder="0 = unlim"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">UP Limit (B/s)</label>
              <input
                value={upLimit}
                onChange={(e) => setUpLimit(e.target.value)}
                placeholder="0 = unlim"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Ratio Limit</label>
              <input
                value={ratioLimit}
                onChange={(e) => setRatioLimit(e.target.value)}
                placeholder="e.g. 2.0"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Seed Time (min)</label>
              <input
                value={seedingTimeLimit}
                onChange={(e) => setSeedingTimeLimit(e.target.value)}
                placeholder="e.g. 4320"
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5 font-mono"
              />
            </div>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-3 gap-2 pt-1">
            {[
              ['Add Paused / Stopped', paused, setPaused],
              ['Sequential Download', sequential, setSequential],
              ['First/Last Piece Prio', firstLast, setFirstLast],
              ['Skip Hash Check', skipChecking, setSkipChecking],
              ['Auto-TMM', autoTmm, setAutoTmm],
            ].map(([label, val, set]) => (
              <label key={label as string} className="flex items-center gap-2 text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={val as boolean}
                  onChange={(e) => (set as (v: boolean) => void)(e.target.checked)}
                  className="accent-emerald-500"
                />
                {label as string}
              </label>
            ))}
          </div>

          <label className="flex items-start gap-2 p-2.5 rounded-lg bg-amber-500/10 border border-amber-500/30 text-amber-200 cursor-pointer">
            <input
              type="checkbox"
              checked={allowPrivateNative}
              onChange={(e) => setAllowPrivateNative(e.target.checked)}
              className="mt-0.5 accent-amber-500"
            />
            <span>
              Override BEP 27 PT Guard on non-whitelisted engines (ONLY enable for self-hosted private trackers without
              client whitelists)
            </span>
          </label>
        </div>

        <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-zinc-800 bg-zinc-950/60">
          <button onClick={onClose} className="px-3.5 py-1.5 rounded-lg text-xs text-zinc-400 hover:text-zinc-100">
            Cancel
          </button>
          <button
            disabled={submitting}
            onClick={submit}
            className="px-4 py-1.5 rounded-lg text-xs font-medium bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-white"
          >
            {submitting ? 'Adding...' : totalCount > 1 ? `Add ${totalCount} Torrents` : 'Add Torrent'}
          </button>
        </div>
      </div>
    </div>
  )
}

interface DeleteModalProps {
  preview: DeletePreview
  onClose: () => void
  onDeleted: () => void
  onToast: (msg: string, isErr?: boolean) => void
}

export function DeleteConfirmModal({ preview, onClose, onDeleted, onToast }: DeleteModalProps) {
  const [deleteFiles, setDeleteFiles] = useState(preview.delete_files)
  const [confirmed, setConfirmed] = useState(false)
  const [busy, setBusy] = useState(false)

  const hasRisk = deleteFiles || (preview.protected?.length ?? 0) > 0 || (preview.warnings?.length ?? 0) > 0

  const execute = async () => {
    setBusy(true)
    try {
      await api.removeTorrents(
        preview.profile,
        preview.targets.map((t) => t.hash),
        deleteFiles,
        true,
      )
      onToast(`Removed ${preview.targets.length} torrent(s)`)
      onDeleted()
      onClose()
    } catch (e) {
      onToast((e as Error).message, true)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl w-full max-w-lg shadow-2xl overflow-hidden text-xs">
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-zinc-800">
          <div className="flex items-center gap-2 font-semibold text-rose-300">
            <ShieldAlert className="w-4 h-4" /> Confirm Torrent Removal ({preview.targets.length})
          </div>
          <button onClick={onClose} className="text-zinc-400 hover:text-zinc-100">
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="p-5 space-y-3">
          <div className="max-h-36 overflow-y-auto space-y-1 bg-zinc-950 p-2.5 rounded border border-zinc-800">
            {preview.targets.map((t) => (
              <div key={t.hash} className="flex justify-between gap-2">
                <span className="truncate text-zinc-200">{t.name}</span>
                <span className="font-mono text-zinc-500 shrink-0">{formatBytes(t.size)}</span>
              </div>
            ))}
          </div>

          {(preview.protected?.length ?? 0) > 0 && (
            <div className="p-2.5 rounded bg-rose-500/15 border border-rose-500/40 text-rose-200 space-y-1">
              <div className="font-semibold flex items-center gap-1.5">
                <AlertTriangle className="w-3.5 h-3.5" /> Protected Tags Detected
              </div>
              {preview.protected!.map((p, i) => (
                <div key={i} className="font-mono text-[11px]">
                  • {p}
                </div>
              ))}
            </div>
          )}

          {(preview.warnings?.length ?? 0) > 0 && (
            <div className="p-2.5 rounded bg-amber-500/15 border border-amber-500/40 text-amber-200 space-y-1">
              <div className="font-semibold">PT / H&amp;R Safety Warnings</div>
              {preview.warnings!.map((w, i) => (
                <div key={i}>• {w}</div>
              ))}
            </div>
          )}

          <label className="flex items-center gap-2 text-zinc-200 cursor-pointer">
            <input
              type="checkbox"
              checked={deleteFiles}
              onChange={(e) => setDeleteFiles(e.target.checked)}
              className="accent-rose-500"
            />
            Permanently delete downloaded files on disk
          </label>

          {hasRisk && (
            <label className="flex items-center gap-2 text-rose-300 font-medium cursor-pointer">
              <input
                type="checkbox"
                checked={confirmed}
                onChange={(e) => setConfirmed(e.target.checked)}
                className="accent-rose-500"
              />
              I have reviewed the warnings and confirm this removal
            </label>
          )}
        </div>
        <div className="flex justify-end gap-2 px-5 py-3 border-t border-zinc-800 bg-zinc-950/60">
          <button onClick={onClose} className="px-3 py-1.5 rounded text-zinc-400 hover:text-zinc-100">
            Cancel
          </button>
          <button
            disabled={busy || (hasRisk && !confirmed)}
            onClick={execute}
            className="px-4 py-1.5 rounded-lg bg-rose-600 hover:bg-rose-500 disabled:opacity-40 text-white font-medium"
          >
            {busy ? 'Removing...' : deleteFiles ? 'Delete With Files' : 'Remove Torrent(s)'}
          </button>
        </div>
      </div>
    </div>
  )
}

export function StreamPlayerModal({
  title,
  url,
  onClose,
  onToast,
}: {
  title: string
  url: string
  onClose: () => void
  onToast: (msg: string, isErr?: boolean) => void
}) {
  const fullUrl = url.startsWith('http') ? url : `${window.location.origin}${url}`
  const isAudio = /\.(mp3|flac|aac|ogg|wav|m4a|opus)$/i.test(title)

  return (
    <div className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl w-full max-w-4xl shadow-2xl overflow-hidden text-xs">
        <div className="flex items-center justify-between px-4 py-3 border-b border-zinc-800">
          <div className="flex items-center gap-2 font-semibold text-zinc-100 truncate">
            <Film className="w-4 h-4 text-sky-400 shrink-0" />
            <span className="truncate">{title}</span>
            <span className="px-1.5 py-0.5 rounded bg-sky-500/15 text-sky-300 font-mono text-[10px]">
              HTTP 206 Range
            </span>
          </div>
          <button onClick={onClose} className="text-zinc-400 hover:text-zinc-100">
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="bg-black p-4 flex items-center justify-center">
          {isAudio ? (
            <audio controls autoPlay src={url} className="w-full" />
          ) : (
            <video controls autoPlay src={url} className="w-full max-h-[65vh] rounded" />
          )}
        </div>
        <div className="px-4 py-3 border-t border-zinc-800 bg-zinc-950/70 flex flex-wrap items-center justify-between gap-2">
          <code className="text-[11px] text-zinc-400 truncate max-w-xl">{fullUrl}</code>
          <div className="flex items-center gap-2">
            <button
              onClick={() => {
                navigator.clipboard?.writeText(fullUrl)
                onToast('Copied stream URL (open in IINA / VLC / mpv)')
              }}
              className="flex items-center gap-1 px-2.5 py-1 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-200"
            >
              <Copy className="w-3.5 h-3.5" /> Copy URL
            </button>
            <a
              href={url}
              target="_blank"
              rel="noreferrer"
              className="flex items-center gap-1 px-2.5 py-1 rounded bg-sky-600 hover:bg-sky-500 text-white"
            >
              <ExternalLink className="w-3.5 h-3.5" /> Open Direct
            </a>
          </div>
        </div>
      </div>
    </div>
  )
}

export interface QuickPromptConfig {
  title: string
  fields: Array<{ key: string; label: string; placeholder?: string; initial?: string }>
  submitLabel?: string
  onSubmit: (values: Record<string, string>) => Promise<void>
}

export function QuickInputModal({
  config,
  onClose,
}: {
  config: QuickPromptConfig
  onClose: () => void
}) {
  const [vals, setVals] = useState<Record<string, string>>(() => {
    const m: Record<string, string> = {}
    config.fields.forEach((f) => (m[f.key] = f.initial ?? ''))
    return m
  })
  const [busy, setBusy] = useState(false)

  const submit = async () => {
    setBusy(true)
    try {
      await config.onSubmit(vals)
      onClose()
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl w-full max-w-md shadow-2xl overflow-hidden text-xs">
        <div className="flex items-center justify-between px-4 py-3 border-b border-zinc-800">
          <span className="font-semibold text-zinc-100">{config.title}</span>
          <button onClick={onClose} className="text-zinc-400 hover:text-zinc-100">
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="p-4 space-y-3">
          {config.fields.map((f) => (
            <div key={f.key}>
              <label className="block text-zinc-400 mb-1">{f.label}</label>
              <input
                autoFocus={config.fields[0]?.key === f.key}
                value={vals[f.key] ?? ''}
                onChange={(e) => setVals((prev) => ({ ...prev, [f.key]: e.target.value }))}
                onKeyDown={(e) => e.key === 'Enter' && submit()}
                placeholder={f.placeholder}
                className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5 font-mono focus:outline-none focus:border-emerald-500"
              />
            </div>
          ))}
        </div>
        <div className="flex justify-end gap-2 px-4 py-3 border-t border-zinc-800 bg-zinc-950/60">
          <button onClick={onClose} className="px-3 py-1.5 rounded text-zinc-400 hover:text-zinc-100">
            Cancel
          </button>
          <button
            disabled={busy}
            onClick={submit}
            className="px-4 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            {busy ? 'Saving...' : config.submitLabel || 'Apply'}
          </button>
        </div>
      </div>
    </div>
  )
}

export function AuthTokenModal({ onSaved }: { onSaved: () => void }) {
  const [tok, setTok] = useState('')
  return (
    <div className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl w-full max-w-md shadow-2xl overflow-hidden text-xs">
        <div className="px-4 py-3 border-b border-zinc-800 flex items-center gap-2 font-semibold text-zinc-100">
          <KeyRound className="w-4 h-4 text-emerald-400" /> Daemon Authentication Required
        </div>
        <div className="p-4 space-y-3">
          <p className="text-zinc-400">
            This <code className="text-zinc-200">bit serve</code> instance requires an auth token configured under{' '}
            <code>daemon.auth_token</code>.
          </p>
          <input
            type="password"
            value={tok}
            onChange={(e) => setTok(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && tok.trim()) {
                setAuthToken(tok)
                onSaved()
              }
            }}
            placeholder="Paste daemon auth_token"
            className="w-full bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 font-mono focus:outline-none focus:border-emerald-500"
          />
          <button
            onClick={() => {
              setAuthToken(tok)
              onSaved()
            }}
            className="w-full py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            Authenticate
          </button>
        </div>
      </div>
    </div>
  )
}
