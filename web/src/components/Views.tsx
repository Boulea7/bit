import { useEffect, useState } from 'react'
import {
  CheckCircle2,
  Download,
  FileSearch,
  Hammer,
  Link2,
  Play,
  RefreshCw,
  Rss,
  Save,
  Search,
  ShieldCheck,
  ShieldX,
  Terminal,
} from 'lucide-react'
import { api } from '../api'
import { formatBytes, formatTime } from '../format'
import type {
  AuditReport,
  CrossSeedCandidate,
  LogEntry,
  PeerLogEntry,
  ProfileHealth,
  SearchResult,
  WhitelistEntry,
} from '../types'

interface ToastFn {
  (msg: string, isErr?: boolean): void
}

export function SearchView({ onToast, onEnqueued }: { onToast: ToastFn; onEnqueued: () => void }) {
  const [query, setQuery] = useState('')
  const [preferRes, setPreferRes] = useState('')
  const [preferSource, setPreferSource] = useState('')
  const [freeOnly, setFreeOnly] = useState(false)
  const [includeQb, setIncludeQb] = useState(false)
  const [minSeeders, setMinSeeders] = useState('1')
  const [results, setResults] = useState<SearchResult[]>([])
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [loading, setLoading] = useState(false)

  const runSearch = async () => {
    if (!query.trim()) return
    setLoading(true)
    try {
      const resp = await api.search({
        query: query.trim(),
        prefer_resolution: preferRes || undefined,
        prefer_source: preferSource || undefined,
        freeleech_only: freeOnly,
        min_seeders: Number(minSeeders) || 0,
        include_qb_search: includeQb,
        limit: 40,
      })
      setResults(resp.results)
      setErrors(resp.errors || {})
    } catch (e) {
      onToast((e as Error).message, true)
    } finally {
      setLoading(false)
    }
  }

  const enqueue = async (hit: SearchResult) => {
    try {
      const res = await api.addTorrent({
        search_result_id: hit.search_result_id,
        source: hit.search_result_id ? undefined : hit.magnet_uri || hit.download_url,
      })
      onToast(`Enqueued to ${res.profile} (${res.routed_by}): ${hit.title.slice(0, 50)}`)
      onEnqueued()
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1">
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
        <div className="flex flex-wrap gap-2">
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && runSearch()}
            placeholder="Search across Prowlarr, Torznab/Jackett, TorrentCSV, Nyaa, and qB plugins..."
            className="flex-1 min-w-64 bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-emerald-500"
          />
          <button
            onClick={runSearch}
            disabled={loading}
            className="flex items-center gap-1.5 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white text-xs font-medium"
          >
            <Search className="w-4 h-4" /> {loading ? 'Searching...' : 'Search'}
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-3 text-xs text-zinc-300">
          <select
            value={preferRes}
            onChange={(e) => setPreferRes(e.target.value)}
            className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1"
          >
            <option value="">Any Resolution</option>
            <option value="2160p">Prefer 2160p / 4K</option>
            <option value="1080p">Prefer 1080p</option>
            <option value="720p">Prefer 720p</option>
          </select>
          <select
            value={preferSource}
            onChange={(e) => setPreferSource(e.target.value)}
            className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1"
          >
            <option value="">Any Source</option>
            <option value="BDMV">Prefer BDMV Full Disc</option>
            <option value="REMUX">Prefer REMUX</option>
            <option value="BluRay">Prefer BluRay Encode</option>
            <option value="WEB-DL">Prefer WEB-DL</option>
          </select>
          <label className="flex items-center gap-1.5">
            Min Seeders:
            <input
              value={minSeeders}
              onChange={(e) => setMinSeeders(e.target.value)}
              className="w-14 bg-zinc-950 border border-zinc-800 rounded px-2 py-1 font-mono"
            />
          </label>
          <label className="flex items-center gap-1.5 cursor-pointer">
            <input type="checkbox" checked={freeOnly} onChange={(e) => setFreeOnly(e.target.checked)} className="accent-emerald-500" />
            Freeleech Only
          </label>
          <label className="flex items-center gap-1.5 cursor-pointer">
            <input type="checkbox" checked={includeQb} onChange={(e) => setIncludeQb(e.target.checked)} className="accent-emerald-500" />
            Include qBittorrent Plugins
          </label>
        </div>
        {Object.keys(errors).length > 0 && (
          <div className="text-xs text-amber-300">
            Indexer warnings: {Object.entries(errors).map(([k, v]) => `${k}: ${v}`).join(' | ')}
          </div>
        )}
      </div>

      <div className="bg-zinc-900 border border-zinc-800 rounded-xl overflow-hidden">
        <table className="w-full text-left text-xs border-collapse">
          <thead>
            <tr className="bg-zinc-950/70 text-zinc-400 border-b border-zinc-800">
              <th className="py-2.5 px-3">Score</th>
              <th className="py-2.5 px-3">Title &amp; Parsed Quality</th>
              <th className="py-2.5 px-3">Indexer</th>
              <th className="py-2.5 px-3">Size</th>
              <th className="py-2.5 px-3">S / L</th>
              <th className="py-2.5 px-3 text-right">Action</th>
            </tr>
          </thead>
          <tbody>
            {results.map((r, i) => (
              <tr key={i} className="border-b border-zinc-800/50 hover:bg-zinc-800/40">
                <td className="py-2.5 px-3 font-mono text-emerald-400 font-semibold">{r.score.toFixed(0)}</td>
                <td className="py-2.5 px-3">
                  <div className="text-zinc-100 font-medium">{r.title}</div>
                  <div className="flex flex-wrap gap-1 mt-1">
                    {r.release?.resolution && <Badge text={r.release.resolution} tone="sky" />}
                    {r.release?.source && <Badge text={r.release.source} tone="violet" />}
                    {r.release?.video_codec && <Badge text={r.release.video_codec} tone="zinc" />}
                    {r.release?.hdr?.map((h) => <Badge key={h} text={h} tone="amber" />)}
                    {r.release?.audio && <Badge text={r.release.audio} tone="zinc" />}
                    {r.freeleech && <Badge text="FREELEECH" tone="emerald" />}
                    {r.private && <Badge text="PT" tone="rose" />}
                  </div>
                </td>
                <td className="py-2.5 px-3 text-zinc-400">{r.indexer}</td>
                <td className="py-2.5 px-3 font-mono whitespace-nowrap">{formatBytes(r.size)}</td>
                <td className="py-2.5 px-3 font-mono whitespace-nowrap">
                  <span className="text-emerald-400">{r.seeders}</span> / <span className="text-zinc-500">{r.leechers}</span>
                </td>
                <td className="py-2.5 px-3 text-right">
                  <button
                    onClick={() => enqueue(r)}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-emerald-600/90 hover:bg-emerald-500 text-white"
                  >
                    <Download className="w-3.5 h-3.5" /> Add
                  </button>
                </td>
              </tr>
            ))}
            {results.length === 0 && (
              <tr>
                <td colSpan={6} className="py-10 text-center text-zinc-500">
                  Run a query above to search configured Torznab/Prowlarr and public indexers.
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </div>
  )
}

export function RssView({ onToast }: { onToast: ToastFn }) {
  const [data, setData] = useState<{ feeds: Array<Record<string, unknown>>; rules: Array<Record<string, unknown>> }>({
    feeds: [],
    rules: [],
  })
  const [matches, setMatches] = useState<Array<Record<string, unknown>>>([])
  const [busy, setBusy] = useState(false)

  const load = () => {
    api
      .listRss()
      .then(setData)
      .catch((e) => onToast((e as Error).message, true))
  }
  useEffect(load, [])

  const run = async (dry: boolean) => {
    setBusy(true)
    try {
      const m = await api.runRss(dry)
      setMatches(m)
      onToast(`${dry ? 'Dry-run' : 'Live run'} matched ${m.length} RSS item(s)`)
    } catch (e) {
      onToast((e as Error).message, true)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1 text-xs">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold flex items-center gap-2">
          <Rss className="w-4 h-4 text-emerald-400" /> RSS Feeds &amp; qBittorrent-Compatible Auto-Download Rules
        </h2>
        <div className="flex gap-2">
          <button
            disabled={busy}
            onClick={() => run(true)}
            className="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-100"
          >
            Dry-Run Preview
          </button>
          <button
            disabled={busy}
            onClick={() => run(false)}
            className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white"
          >
            <Play className="w-3.5 h-3.5" /> Execute Rules
          </button>
        </div>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2">
          <div className="font-semibold text-zinc-200">Configured Feeds ({data.feeds.length})</div>
          {data.feeds.length === 0 ? (
            <div className="text-zinc-500">No RSS feeds configured in config.yaml yet.</div>
          ) : (
            data.feeds.map((f, i) => (
              <div key={i} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex justify-between">
                <div>
                  <div className="font-medium text-zinc-200">{String(f.name)}</div>
                  <div className="font-mono text-[11px] text-zinc-500">{String(f.url)}</div>
                </div>
                <Badge text={f.enabled ? 'ENABLED' : 'DISABLED'} tone={f.enabled ? 'emerald' : 'zinc'} />
              </div>
            ))
          )}
        </div>

        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2">
          <div className="font-semibold text-zinc-200">Auto-Download Rules ({data.rules.length})</div>
          {data.rules.length === 0 ? (
            <div className="text-zinc-500">No RSS rules configured in config.yaml yet.</div>
          ) : (
            data.rules.map((r, i) => (
              <div key={i} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 space-y-1">
                <div className="flex justify-between">
                  <span className="font-medium text-zinc-200">{String(r.name)}</span>
                  <Badge text={r.freeleech_only ? 'FREE ONLY' : 'ALL'} tone="emerald" />
                </div>
                <div className="text-zinc-400 font-mono text-[11px]">
                  must: {String(r.must_contain || '*')} | not: {String(r.must_not_contain || '—')} | ep: {String(r.episode_filter || '—')}
                </div>
              </div>
            ))
          )}
        </div>
      </div>

      {matches.length > 0 && (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2">
          <div className="font-semibold text-zinc-200">Matched Articles ({matches.length})</div>
          <pre className="bg-zinc-950 p-3 rounded border border-zinc-800 overflow-auto max-h-64 font-mono text-[11px]">
            {JSON.stringify(matches, null, 2)}
          </pre>
        </div>
      )}
    </div>
  )
}

export function ToolsView({ onToast }: { onToast: ToastFn }) {
  const [auditTarget, setAuditTarget] = useState('')
  const [auditReport, setAuditReport] = useState<AuditReport | null>(null)
  const [createIn, setCreateIn] = useState('')
  const [createOut, setCreateOut] = useState('')
  const [createTracker, setCreateTracker] = useState('')
  const [createSource, setCreateSource] = useState('')
  const [createPriv, setCreatePriv] = useState(true)
  const [crossSeed, setCrossSeed] = useState<CrossSeedCandidate[]>([])
  const [whitelist, setWhitelist] = useState<WhitelistEntry[]>([])
  const [wlQuery, setWlQuery] = useState('')

  useEffect(() => {
    api.whitelist('').then(setWhitelist).catch(() => {})
    api.crossSeedPlan('all').then(setCrossSeed).catch(() => {})
  }, [])

  const runAudit = async () => {
    if (!auditTarget.trim()) return
    try {
      setAuditReport(await api.metaAudit(auditTarget.trim()))
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  const runCreate = async () => {
    if (!createIn.trim() || !createOut.trim()) return
    try {
      const res = await api.metaCreate({
        input_path: createIn.trim(),
        output_path: createOut.trim(),
        trackers: createTracker.trim() ? [createTracker.trim()] : [],
        private: createPriv,
        source: createSource.trim() || undefined,
      })
      onToast(`Created ${res.output_path}`)
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  return (
    <div className="p-5 space-y-5 overflow-auto flex-1 text-xs">
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        {/* PT/BD Auditor */}
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
          <div className="font-semibold text-sm flex items-center gap-2">
            <FileSearch className="w-4 h-4 text-emerald-400" /> PT &amp; Blu-ray (BDMV/BD ISO) Compliance Auditor
          </div>
          <div className="flex gap-2">
            <input
              value={auditTarget}
              onChange={(e) => setAuditTarget(e.target.value)}
              placeholder="/path/to/release.torrent or /path/to/BDMV_Folder"
              className="flex-1 bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5 font-mono"
            />
            <button onClick={runAudit} className="px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white">
              Audit
            </button>
          </div>
          {auditReport && (
            <div className="space-y-2 p-3 rounded bg-zinc-950 border border-zinc-800">
              <div className="flex flex-wrap gap-2">
                <Badge text={auditReport.passed ? 'PASSED' : 'FAILED'} tone={auditReport.passed ? 'emerald' : 'rose'} />
                <Badge text={auditReport.pt_ready ? 'PT READY' : 'NOT PT READY'} tone={auditReport.pt_ready ? 'emerald' : 'amber'} />
                <Badge text={auditReport.bd_compliant ? 'BD COMPLIANT' : 'BD ISSUE'} tone={auditReport.bd_compliant ? 'emerald' : 'rose'} />
                <span className="text-zinc-400">Rec Piece: {formatBytes(auditReport.recommended_piece_bytes)}</span>
              </div>
              {auditReport.issues.map((iss, i) => (
                <div key={i} className="border-l-2 border-amber-500/60 pl-2">
                  <div className="font-medium text-zinc-200">
                    [{iss.severity.toUpperCase()}] {iss.code}: {iss.message}
                  </div>
                  {iss.hint && <div className="text-zinc-400">{iss.hint}</div>}
                </div>
              ))}
            </div>
          )}
        </div>

        {/* mktorrent Creator */}
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
          <div className="font-semibold text-sm flex items-center gap-2">
            <Hammer className="w-4 h-4 text-sky-400" /> PT/BD Torrent Creator (Auto Piece Ladder + Junk Stripping)
          </div>
          <div className="grid grid-cols-2 gap-2">
            <input
              value={createIn}
              onChange={(e) => setCreateIn(e.target.value)}
              placeholder="Input file or BDMV folder"
              className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
            />
            <input
              value={createOut}
              onChange={(e) => setCreateOut(e.target.value)}
              placeholder="Output .torrent path"
              className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
            />
            <input
              value={createTracker}
              onChange={(e) => setCreateTracker(e.target.value)}
              placeholder="Tracker announce URL"
              className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
            />
            <input
              value={createSource}
              onChange={(e) => setCreateSource(e.target.value)}
              placeholder="Source tag (e.g. MTEAM)"
              className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
            />
          </div>
          <div className="flex items-center justify-between">
            <label className="flex items-center gap-2 text-zinc-300 cursor-pointer">
              <input type="checkbox" checked={createPriv} onChange={(e) => setCreatePriv(e.target.checked)} className="accent-emerald-500" />
              Set BEP 27 Private Flag (private=1)
            </label>
            <button onClick={runCreate} className="px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-500 text-white">
              Create .torrent
            </button>
          </div>
        </div>
      </div>

      {/* Cross-Seed Planner */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2">
        <div className="flex items-center justify-between">
          <div className="font-semibold text-sm flex items-center gap-2">
            <Link2 className="w-4 h-4 text-violet-400" /> Safe Hardlink Cross-Seed Planner ({crossSeed.length})
          </div>
          <button
            onClick={() => api.crossSeedPlan('all').then(setCrossSeed)}
            className="text-zinc-400 hover:text-zinc-100 flex items-center gap-1"
          >
            <RefreshCw className="w-3.5 h-3.5" /> Refresh
          </button>
        </div>
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse">
            <thead>
              <tr className="text-zinc-400 border-b border-zinc-800">
                <th className="py-1.5 pr-3">Profile</th>
                <th className="py-1.5 pr-3">Name</th>
                <th className="py-1.5 pr-3">Ready</th>
                <th className="py-1.5">Guidance / Blockers</th>
              </tr>
            </thead>
            <tbody>
              {crossSeed.map((c) => (
                <tr key={`${c.source_profile}-${c.source_hash}`} className="border-b border-zinc-800/50">
                  <td className="py-1.5 pr-3 font-mono">{c.source_profile}</td>
                  <td className="py-1.5 pr-3 text-zinc-200">{c.name}</td>
                  <td className="py-1.5 pr-3">
                    <Badge text={c.ready ? 'READY' : 'BLOCKED'} tone={c.ready ? 'emerald' : 'rose'} />
                  </td>
                  <td className="py-1.5 text-zinc-400">{c.ready ? c.recommended_step : c.blockers?.join('; ')}</td>
                </tr>
              ))}
              {crossSeed.length === 0 && (
                <tr>
                  <td colSpan={4} className="py-4 text-center text-zinc-500">
                    No active torrents across profiles.
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>

      {/* PT Client Whitelist DB */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
        <div className="flex items-center justify-between gap-3">
          <div className="font-semibold text-sm flex items-center gap-2">
            <ShieldCheck className="w-4 h-4 text-emerald-400" /> PT / BD Client Whitelist Reference Database
          </div>
          <input
            value={wlQuery}
            onChange={(e) => {
              setWlQuery(e.target.value)
              api.whitelist(e.target.value).then(setWhitelist).catch(() => {})
            }}
            placeholder="Filter client or tier (whitelisted, banned)..."
            className="w-64 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1 text-xs"
          />
        </div>
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse">
            <thead>
              <tr className="text-zinc-400 border-b border-zinc-800">
                <th className="py-1.5 pr-3">Tier</th>
                <th className="py-1.5 pr-3">Client</th>
                <th className="py-1.5 pr-3">PeerID Prefix</th>
                <th className="py-1.5 pr-3">Notes</th>
              </tr>
            </thead>
            <tbody>
              {whitelist.map((e, i) => (
                <tr key={i} className="border-b border-zinc-800/50">
                  <td className="py-2 pr-3">
                    <Badge
                      text={e.tier.toUpperCase()}
                      tone={e.tier === 'whitelisted' ? 'emerald' : e.tier === 'banned' ? 'rose' : 'amber'}
                    />
                  </td>
                  <td className="py-2 pr-3 font-medium text-zinc-200 whitespace-nowrap">{e.client}</td>
                  <td className="py-2 pr-3 font-mono text-zinc-400 whitespace-nowrap">{e.peer_id_prefix}</td>
                  <td className="py-2 text-zinc-400">{e.notes}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  )
}

export function ProfilesView({
  profiles,
  routingRules,
  onRefresh,
}: {
  profiles: ProfileHealth[]
  routingRules: Array<Record<string, unknown>>
  onRefresh: () => void
}) {
  return (
    <div className="p-5 space-y-5 overflow-auto flex-1 text-xs">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold">Multi-Backend Profiles, Doctor &amp; 1:1 Capability Matrix</h2>
        <button onClick={onRefresh} className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700">
          <RefreshCw className="w-3.5 h-3.5" /> Run Doctor
        </button>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        {profiles.map((p) => (
          <div key={p.name} className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                {p.reachable ? (
                  <CheckCircle2 className="w-4 h-4 text-emerald-400" />
                ) : (
                  <ShieldX className="w-4 h-4 text-rose-400" />
                )}
                <span className="text-sm font-semibold text-zinc-100">{p.name}</span>
                <Badge text={p.kind} tone="zinc" />
                {p.default && <Badge text="DEFAULT" tone="sky" />}
              </div>
              <Badge text={p.pt_whitelisted ? 'PT WHITELISTED' : 'PUBLIC ONLY'} tone={p.pt_whitelisted ? 'emerald' : 'amber'} />
            </div>
            <div className="text-zinc-400 font-mono text-[11px]">
              {p.reachable ? p.version || 'Connected' : `Unreachable: ${p.error}`}
            </div>
            <div className="flex flex-wrap gap-1">
              {Object.entries(p.capabilities || {})
                .filter(([, v]) => v)
                .map(([k]) => (
                  <span key={k} className="px-1.5 py-0.5 rounded bg-zinc-950 border border-zinc-800 text-[10px] text-zinc-400 font-mono">
                    {k}
                  </span>
                ))}
            </div>
          </div>
        ))}
      </div>

      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2">
        <div className="font-semibold text-zinc-200">Active Smart Routing Rules ({routingRules.length})</div>
        {routingRules.length === 0 ? (
          <div className="text-zinc-500">
            Default automatic routing active: public torrents → default profile; private (BEP 27) torrents → first PT-whitelisted profile.
          </div>
        ) : (
          <pre className="bg-zinc-950 p-3 rounded border border-zinc-800 font-mono text-[11px] overflow-auto">
            {JSON.stringify(routingRules, null, 2)}
          </pre>
        )}
      </div>
    </div>
  )
}

export function SettingsView({
  profiles,
  activeProfile,
  onToast,
}: {
  profiles: ProfileHealth[]
  activeProfile: string
  onToast: ToastFn
}) {
  const [target, setTarget] = useState(activeProfile === 'all' ? profiles[0]?.name || 'native' : activeProfile)
  const [rawJson, setRawJson] = useState('{}')
  const [dlLim, setDlLim] = useState('')
  const [upLim, setUpLim] = useState('')

  const load = (p: string) => {
    api
      .getPreferences(p)
      .then((prefs) => setRawJson(JSON.stringify(prefs, null, 2)))
      .catch((e) => onToast((e as Error).message, true))
  }

  useEffect(() => {
    if (target) load(target)
  }, [target])

  const savePrefs = async () => {
    try {
      const parsed = JSON.parse(rawJson)
      await api.setPreferences(target, parsed)
      onToast(`Saved preferences on ${target}`)
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1 text-xs">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold">Preferences &amp; Global Speed Limits (1:1 Backend Settings)</h2>
        <select
          value={target}
          onChange={(e) => setTarget(e.target.value)}
          className="bg-zinc-900 border border-zinc-700 rounded-lg px-2.5 py-1.5"
        >
          {profiles.map((p) => (
            <option key={p.name} value={p.name}>
              {p.name} ({p.kind})
            </option>
          ))}
        </select>
      </div>

      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 flex flex-wrap items-end gap-3">
        <div>
          <label className="block text-zinc-400 mb-1">Global Download Limit (B/s, 0=unlimited)</label>
          <input
            value={dlLim}
            onChange={(e) => setDlLim(e.target.value)}
            placeholder="0"
            className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono w-44"
          />
        </div>
        <div>
          <label className="block text-zinc-400 mb-1">Global Upload Limit (B/s, 0=unlimited)</label>
          <input
            value={upLim}
            onChange={(e) => setUpLim(e.target.value)}
            placeholder="0"
            className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono w-44"
          />
        </div>
        <button
          onClick={async () => {
            try {
              await api.setGlobalLimits(
                target,
                dlLim !== '' ? Number(dlLim) : undefined,
                upLim !== '' ? Number(upLim) : undefined,
              )
              onToast(`Updated global speed limits on ${target}`)
            } catch (e) {
              onToast((e as Error).message, true)
            }
          }}
          className="px-3.5 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white"
        >
          Apply Global Limits
        </button>
      </div>

      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2">
        <div className="flex items-center justify-between">
          <span className="font-medium text-zinc-200">Raw Backend Preferences JSON ({target})</span>
          <button
            onClick={savePrefs}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white"
          >
            <Save className="w-3.5 h-3.5" /> Save Preferences
          </button>
        </div>
        <textarea
          rows={18}
          value={rawJson}
          onChange={(e) => setRawJson(e.target.value)}
          className="w-full bg-zinc-950 border border-zinc-800 rounded-lg p-3 font-mono text-[11px] focus:outline-none focus:border-emerald-500"
        />
      </div>
    </div>
  )
}

export function LogsView({
  profiles,
  activeProfile,
  onToast,
}: {
  profiles: ProfileHealth[]
  activeProfile: string
  onToast: ToastFn
}) {
  const [target, setTarget] = useState(activeProfile === 'all' ? profiles[0]?.name || 'native' : activeProfile)
  const [mainLogs, setMainLogs] = useState<LogEntry[]>([])
  const [peerLogs, setPeerLogs] = useState<PeerLogEntry[]>([])

  const load = (p: string) => {
    api
      .getLogs(p, 150)
      .then((res) => {
        setMainLogs(res.main || [])
        setPeerLogs(res.peers || [])
      })
      .catch((e) => onToast((e as Error).message, true))
  }
  useEffect(() => {
    if (target) load(target)
  }, [target])

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1 text-xs">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold flex items-center gap-2">
          <Terminal className="w-4 h-4 text-emerald-400" /> Execution &amp; Peer Logs (Passkeys Redacted)
        </h2>
        <div className="flex gap-2">
          <select
            value={target}
            onChange={(e) => setTarget(e.target.value)}
            className="bg-zinc-900 border border-zinc-700 rounded-lg px-2.5 py-1.5"
          >
            {profiles.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name}
              </option>
            ))}
          </select>
          <button onClick={() => load(target)} className="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700">
            Refresh
          </button>
        </div>
      </div>

      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-3 font-mono text-[11px] space-y-1 max-h-96 overflow-auto">
        {mainLogs.map((l) => (
          <div key={l.id} className="flex gap-2">
            <span className="text-zinc-500 shrink-0">{formatTime(l.timestamp)}</span>
            <span
              className={`uppercase w-16 shrink-0 ${
                l.level === 'critical' ? 'text-rose-400' : l.level === 'warning' ? 'text-amber-400' : 'text-emerald-400'
              }`}
            >
              [{l.level}]
            </span>
            <span className="text-zinc-200">{l.message}</span>
          </div>
        ))}
        {mainLogs.length === 0 && <div className="text-zinc-500">No log entries recorded yet.</div>}
      </div>

      {peerLogs.length > 0 && (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-3 font-mono text-[11px] space-y-1">
          <div className="text-zinc-300 font-sans font-semibold mb-2">Peer Security Log</div>
          {peerLogs.map((l) => (
            <div key={l.id} className="flex gap-2">
              <span className="text-zinc-500">{formatTime(l.timestamp)}</span>
              <span className="text-rose-400">{l.ip}</span>
              <span className="text-zinc-300">{l.reason}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

function Badge({ text, tone }: { text: string; tone: 'emerald' | 'sky' | 'violet' | 'amber' | 'rose' | 'zinc' }) {
  const styles: Record<string, string> = {
    emerald: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30',
    sky: 'bg-sky-500/15 text-sky-300 border-sky-500/30',
    violet: 'bg-violet-500/15 text-violet-300 border-violet-500/30',
    amber: 'bg-amber-500/15 text-amber-300 border-amber-500/30',
    rose: 'bg-rose-500/15 text-rose-300 border-rose-500/30',
    zinc: 'bg-zinc-800 text-zinc-300 border-zinc-700',
  }
  return <span className={`px-1.5 py-0.5 rounded border text-[10px] font-medium ${styles[tone]}`}>{text}</span>
}
