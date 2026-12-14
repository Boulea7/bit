import { useEffect, useState, type ChangeEvent } from 'react'
import {
  CheckCircle2,
  Download,
  FileSearch,
  Hammer,
  Info,
  Link2,
  Play,
  Plus,
  Plug,
  RefreshCw,
  Rss,
  Search,
  ShieldCheck,
  Trash2,
  Upload,
} from 'lucide-react'
import { api } from '../api'
import { formatBytes } from '../format'
import { fileToBase64 } from './Modals'
import type {
  AuditReport,
  CrossSeedCandidate,
  ProfileHealth,
  RssFeed,
  RssRule,
  SearchPlugin,
  SearchResult,
  TorrentMeta,
  WhitelistEntry,
} from '../types'

interface ToastFn {
  (msg: string, isErr?: boolean): void
}

export function SearchView({
  profiles,
  onToast,
  onEnqueued,
}: {
  profiles: ProfileHealth[]
  onToast: ToastFn
  onEnqueued: () => void
}) {
  const [query, setQuery] = useState('')
  const [category, setCategory] = useState('')
  const [preferRes, setPreferRes] = useState('')
  const [preferSource, setPreferSource] = useState('')
  const [preferCodec, setPreferCodec] = useState('')
  const [freeOnly, setFreeOnly] = useState(false)
  const [includeQb, setIncludeQb] = useState(false)
  const [minSeeders, setMinSeeders] = useState('1')
  const [results, setResults] = useState<SearchResult[]>([])
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [loading, setLoading] = useState(false)

  // qBittorrent Search Plugins manager
  const qbProfiles = profiles.filter((p) => p.capabilities?.search_plugins)
  const [showPlugins, setShowPlugins] = useState(false)
  const [pluginProfile, setPluginProfile] = useState(qbProfiles[0]?.name || '')
  const [plugins, setPlugins] = useState<SearchPlugin[]>([])
  const [pluginUrl, setPluginUrl] = useState('')

  useEffect(() => {
    if (!pluginProfile && qbProfiles[0]) setPluginProfile(qbProfiles[0].name)
  }, [qbProfiles, pluginProfile])

  const loadPlugins = async (prof = pluginProfile) => {
    if (!prof) return
    try {
      setPlugins(await api.listSearchPlugins(prof))
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  useEffect(() => {
    if (showPlugins && pluginProfile) loadPlugins(pluginProfile)
  }, [showPlugins, pluginProfile])

  const runSearch = async () => {
    if (!query.trim()) return
    setLoading(true)
    try {
      const resp = await api.search({
        query: query.trim(),
        category: category || undefined,
        prefer_resolution: preferRes || undefined,
        prefer_source: preferSource || undefined,
        prefer_codec: preferCodec || undefined,
        freeleech_only: freeOnly,
        min_seeders: Number(minSeeders) || 0,
        include_qb_search: includeQb,
        limit: 50,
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

  const pluginOp = async (payload: Record<string, unknown>, msg: string) => {
    if (!pluginProfile) return
    try {
      await api.searchPluginAction(pluginProfile, payload)
      onToast(msg)
      loadPlugins(pluginProfile)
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
            placeholder="Search across Prowlarr, Torznab/Jackett, TorrentCSV, Bitmagnet, Nyaa, and qB plugins..."
            className="flex-1 min-w-64 bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-emerald-500"
          />
          <button
            onClick={runSearch}
            disabled={loading}
            className="flex items-center gap-1.5 px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white text-xs font-medium"
          >
            <Search className="w-4 h-4" /> {loading ? 'Searching...' : 'Search'}
          </button>
          <button
            onClick={() => setShowPlugins((v) => !v)}
            className={`flex items-center gap-1.5 px-3 py-2 rounded-lg border text-xs ${
              showPlugins
                ? 'bg-sky-500/15 border-sky-500/40 text-sky-300'
                : 'bg-zinc-950 border-zinc-800 text-zinc-300 hover:bg-zinc-800'
            }`}
          >
            <Plug className="w-3.5 h-3.5" /> qB Search Plugins
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-3 text-xs text-zinc-300">
          <select value={category} onChange={(e) => setCategory(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1">
            <option value="">All Categories</option>
            <option value="movies">Movies</option>
            <option value="tv">TV Shows</option>
            <option value="anime">Anime</option>
            <option value="music">Music</option>
            <option value="software">Software</option>
          </select>
          <select value={preferRes} onChange={(e) => setPreferRes(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1">
            <option value="">Any Resolution</option>
            <option value="2160p">Prefer 2160p / 4K</option>
            <option value="1080p">Prefer 1080p</option>
            <option value="720p">Prefer 720p</option>
          </select>
          <select value={preferSource} onChange={(e) => setPreferSource(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1">
            <option value="">Any Source</option>
            <option value="BDMV">Prefer BDMV Full Disc</option>
            <option value="REMUX">Prefer REMUX</option>
            <option value="BluRay">Prefer BluRay Encode</option>
            <option value="WEB-DL">Prefer WEB-DL</option>
          </select>
          <select value={preferCodec} onChange={(e) => setPreferCodec(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1">
            <option value="">Any Codec</option>
            <option value="HEVC">HEVC / x265</option>
            <option value="AV1">AV1</option>
            <option value="AVC">AVC / x264</option>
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
            Include qB Plugins
          </label>
        </div>

        {Object.keys(errors).length > 0 && (
          <div className="text-xs text-amber-300">
            Indexer warnings: {Object.entries(errors).map(([k, v]) => `${k}: ${v}`).join(' | ')}
          </div>
        )}
      </div>

      {showPlugins && (
        <div className="bg-zinc-900 border border-sky-500/30 rounded-xl p-4 space-y-3 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="font-semibold text-zinc-100 flex items-center gap-2">
              <Plug className="w-4 h-4 text-sky-400" /> qBittorrent Python Search Plugins (1:1)
            </div>
            {qbProfiles.length > 0 ? (
              <div className="flex items-center gap-2">
                <select
                  value={pluginProfile}
                  onChange={(e) => setPluginProfile(e.target.value)}
                  className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1"
                >
                  {qbProfiles.map((p) => (
                    <option key={p.name} value={p.name}>
                      {p.name}
                    </option>
                  ))}
                </select>
                <button
                  onClick={() => pluginOp({ op: 'update' }, 'Updated all search plugins')}
                  className="px-2.5 py-1 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-200"
                >
                  Update All
                </button>
              </div>
            ) : (
              <span className="text-zinc-500">Add a qBittorrent profile under Profiles to manage remote search plugins.</span>
            )}
          </div>
          {qbProfiles.length > 0 && (
            <>
              <div className="flex gap-2">
                <input
                  value={pluginUrl}
                  onChange={(e) => setPluginUrl(e.target.value)}
                  placeholder="https://raw.githubusercontent.com/.../plugin.py"
                  className="flex-1 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
                />
                <button
                  onClick={() => {
                    if (!pluginUrl.trim()) return
                    pluginOp({ op: 'install', sources: [pluginUrl.trim()] }, 'Plugin installed')
                    setPluginUrl('')
                  }}
                  className="px-3 py-1.5 rounded bg-sky-600 hover:bg-sky-500 text-white"
                >
                  Install Plugin
                </button>
              </div>
              <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-2">
                {plugins.map((pl) => (
                  <div key={pl.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="font-medium text-zinc-200 truncate">
                        {pl.full_name || pl.name} <span className="text-zinc-500 font-mono">v{pl.version}</span>
                      </div>
                      <div className="text-[11px] text-zinc-500 truncate">{pl.url}</div>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      <button
                        onClick={() =>
                          pluginOp(
                            { op: pl.enabled ? 'disable' : 'enable', names: [pl.name] },
                            `${pl.enabled ? 'Disabled' : 'Enabled'} ${pl.name}`,
                          )
                        }
                        className={`px-2 py-0.5 rounded border text-[10px] ${
                          pl.enabled
                            ? 'bg-emerald-500/15 border-emerald-500/30 text-emerald-300'
                            : 'bg-zinc-800 border-zinc-700 text-zinc-400'
                        }`}
                      >
                        {pl.enabled ? 'ON' : 'OFF'}
                      </button>
                      <button
                        onClick={() => pluginOp({ op: 'uninstall', names: [pl.name] }, `Uninstalled ${pl.name}`)}
                        className="p-1 text-zinc-500 hover:text-rose-400"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                ))}
                {plugins.length === 0 && <div className="text-zinc-500">No search plugins loaded on {pluginProfile}.</div>}
              </div>
            </>
          )}
        </div>
      )}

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

export function RssView({ profiles, onToast }: { profiles: ProfileHealth[]; onToast: ToastFn }) {
  const [mode, setMode] = useState<'local' | 'remote'>('local')
  const [feeds, setFeeds] = useState<RssFeed[]>([])
  const [rules, setRules] = useState<RssRule[]>([])
  const [matches, setMatches] = useState<Array<Record<string, unknown>>>([])
  const [busy, setBusy] = useState(false)

  // Add Feed form
  const [feedName, setFeedName] = useState('')
  const [feedUrl, setFeedUrl] = useState('')
  // Add Rule form
  const [ruleName, setRuleName] = useState('')
  const [mustContain, setMustContain] = useState('')
  const [mustNotContain, setMustNotContain] = useState('')
  const [epFilter, setEpFilter] = useState('')
  const [ruleFeeds, setRuleFeeds] = useState('')
  const [ruleProfile, setRuleProfile] = useState('')
  const [ruleCat, setRuleCat] = useState('')
  const [ruleTags, setRuleTags] = useState('')
  const [useRegex, setUseRegex] = useState(false)
  const [freeOnly, setFreeOnly] = useState(false)
  const [addPaused, setAddPaused] = useState(false)

  // Remote qB RSS state
  const qbProfiles = profiles.filter((p) => p.capabilities?.rss && p.kind === 'qbittorrent')
  const [remoteProf, setRemoteProf] = useState(qbProfiles[0]?.name || '')
  const [remoteData, setRemoteData] = useState<{ feeds: RssFeed[]; rules: RssRule[] }>({ feeds: [], rules: [] })
  const [remFeedUrl, setRemFeedUrl] = useState('')
  const [remFeedPath, setRemFeedPath] = useState('')

  const loadLocal = () => {
    api
      .listRss()
      .then((d) => {
        setFeeds(d.feeds || [])
        setRules(d.rules || [])
      })
      .catch((e) => onToast((e as Error).message, true))
  }
  const loadRemote = (p = remoteProf) => {
    if (!p) return
    api
      .listRemoteRss(p)
      .then(setRemoteData)
      .catch((e) => onToast((e as Error).message, true))
  }

  useEffect(loadLocal, [])
  useEffect(() => {
    if (!remoteProf && qbProfiles[0]) setRemoteProf(qbProfiles[0].name)
  }, [qbProfiles, remoteProf])
  useEffect(() => {
    if (mode === 'remote' && remoteProf) loadRemote(remoteProf)
  }, [mode, remoteProf])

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

  const addFeed = async () => {
    if (!feedName.trim() || !feedUrl.trim()) return
    try {
      await api.upsertRssFeed({ name: feedName.trim(), url: feedUrl.trim(), enabled: true })
      onToast(`Saved feed "${feedName.trim()}"`)
      setFeedName('')
      setFeedUrl('')
      loadLocal()
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  const addRule = async () => {
    if (!ruleName.trim()) return
    try {
      await api.upsertRssRule({
        name: ruleName.trim(),
        enabled: true,
        feeds: ruleFeeds.split(',').map((s) => s.trim()).filter(Boolean),
        must_contain: mustContain.trim(),
        must_not_contain: mustNotContain.trim(),
        use_regex: useRegex,
        episode_filter: epFilter.trim(),
        smart_filter: false,
        min_size_bytes: 0,
        max_size_bytes: 0,
        freeleech_only: freeOnly,
        assigned_category: ruleCat.trim(),
        tags: ruleTags.split(',').map((s) => s.trim()).filter(Boolean),
        save_path: '',
        target_profile: ruleProfile,
        add_paused: addPaused,
        ignore_days: 0,
      })
      onToast(`Saved auto-download rule "${ruleName.trim()}"`)
      setRuleName('')
      setMustContain('')
      setMustNotContain('')
      setEpFilter('')
      loadLocal()
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-3">
          <h2 className="text-sm font-semibold flex items-center gap-2">
            <Rss className="w-4 h-4 text-emerald-400" /> RSS Feeds &amp; Auto-Download Rules
          </h2>
          <div className="flex rounded-lg border border-zinc-800 bg-zinc-900 p-0.5">
            <button
              onClick={() => setMode('local')}
              className={`px-2.5 py-1 rounded-md ${mode === 'local' ? 'bg-emerald-500/20 text-emerald-300' : 'text-zinc-400'}`}
            >
              Local bit RSS
            </button>
            <button
              onClick={() => setMode('remote')}
              className={`px-2.5 py-1 rounded-md ${mode === 'remote' ? 'bg-emerald-500/20 text-emerald-300' : 'text-zinc-400'}`}
            >
              Remote qBittorrent RSS ({qbProfiles.length})
            </button>
          </div>
        </div>
        {mode === 'local' && (
          <div className="flex gap-2">
            <button disabled={busy} onClick={() => run(true)} className="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-100">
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
        )}
      </div>

      {mode === 'local' ? (
        <>
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
            {/* Local Feeds CRUD */}
            <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
              <div className="font-semibold text-zinc-200">Local Feeds ({feeds.length})</div>
              <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                <input
                  value={feedName}
                  onChange={(e) => setFeedName(e.target.value)}
                  placeholder="Feed name (e.g. pt-4k)"
                  className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5"
                />
                <input
                  value={feedUrl}
                  onChange={(e) => setFeedUrl(e.target.value)}
                  placeholder="https://tracker.org/rss?passkey=..."
                  className="sm:col-span-2 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
                />
              </div>
              <button onClick={addFeed} className="inline-flex items-center gap-1 px-3 py-1.5 rounded bg-emerald-600 hover:bg-emerald-500 text-white">
                <Plus className="w-3.5 h-3.5" /> Add / Update Feed
              </button>
              <div className="space-y-1.5 pt-1">
                {feeds.map((f) => (
                  <div key={f.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="font-medium text-zinc-200">{f.name}</div>
                      <div className="font-mono text-[11px] text-zinc-500 truncate">{f.url}</div>
                    </div>
                    <button
                      onClick={async () => {
                        await api.deleteRssFeed(f.name)
                        onToast(`Deleted feed ${f.name}`)
                        loadLocal()
                      }}
                      className="p-1 text-zinc-500 hover:text-rose-400 shrink-0"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
                {feeds.length === 0 && <div className="text-zinc-500">No local RSS feeds configured yet.</div>}
              </div>
            </div>

            {/* Local Rules CRUD */}
            <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
              <div className="font-semibold text-zinc-200">Auto-Download Rules ({rules.length})</div>
              <div className="grid grid-cols-2 gap-2">
                <input value={ruleName} onChange={(e) => setRuleName(e.target.value)} placeholder="Rule name" className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5" />
                <input value={ruleFeeds} onChange={(e) => setRuleFeeds(e.target.value)} placeholder="Feeds CSV (blank=all)" className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5" />
                <input value={mustContain} onChange={(e) => setMustContain(e.target.value)} placeholder="Must contain (e.g. 2160p REMUX)" className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5 font-mono" />
                <input value={mustNotContain} onChange={(e) => setMustNotContain(e.target.value)} placeholder="Must NOT contain (e.g. CAM TS)" className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5 font-mono" />
                <input value={epFilter} onChange={(e) => setEpFilter(e.target.value)} placeholder="Episode filter (e.g. S02E01-12)" className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5 font-mono" />
                <select value={ruleProfile} onChange={(e) => setRuleProfile(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5">
                  <option value="">Auto Smart Route</option>
                  {profiles.map((p) => (
                    <option key={p.name} value={p.name}>
                      {p.name}
                    </option>
                  ))}
                </select>
                <input value={ruleCat} onChange={(e) => setRuleCat(e.target.value)} placeholder="Assign category" className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5" />
                <input value={ruleTags} onChange={(e) => setRuleTags(e.target.value)} placeholder="Assign tags CSV" className="bg-zinc-950 border border-zinc-800 rounded px-2 py-1.5" />
              </div>
              <div className="flex flex-wrap items-center gap-3">
                <label className="flex items-center gap-1.5 cursor-pointer">
                  <input type="checkbox" checked={useRegex} onChange={(e) => setUseRegex(e.target.checked)} className="accent-emerald-500" /> Regex
                </label>
                <label className="flex items-center gap-1.5 cursor-pointer">
                  <input type="checkbox" checked={freeOnly} onChange={(e) => setFreeOnly(e.target.checked)} className="accent-emerald-500" /> Freeleech Only
                </label>
                <label className="flex items-center gap-1.5 cursor-pointer">
                  <input type="checkbox" checked={addPaused} onChange={(e) => setAddPaused(e.target.checked)} className="accent-emerald-500" /> Add Paused
                </label>
                <button onClick={addRule} className="ml-auto inline-flex items-center gap-1 px-3 py-1.5 rounded bg-emerald-600 hover:bg-emerald-500 text-white">
                  <Plus className="w-3.5 h-3.5" /> Save Rule
                </button>
              </div>
              <div className="space-y-1.5 pt-1">
                {rules.map((r) => (
                  <div key={r.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-start justify-between gap-2">
                    <div className="space-y-0.5 min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="font-medium text-zinc-200">{r.name}</span>
                        {r.freeleech_only && <Badge text="FREE" tone="emerald" />}
                        {r.target_profile && <Badge text={r.target_profile} tone="sky" />}
                      </div>
                      <div className="text-zinc-400 font-mono text-[11px] truncate">
                        must: {r.must_contain || '*'} | not: {r.must_not_contain || '—'} | ep: {r.episode_filter || '—'}
                      </div>
                    </div>
                    <button
                      onClick={async () => {
                        await api.deleteRssRule(r.name)
                        onToast(`Deleted rule ${r.name}`)
                        loadLocal()
                      }}
                      className="p-1 text-zinc-500 hover:text-rose-400 shrink-0"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
                {rules.length === 0 && <div className="text-zinc-500">No auto-download rules configured yet.</div>}
              </div>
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
        </>
      ) : (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-4">
          {qbProfiles.length === 0 ? (
            <div className="text-zinc-500">No qBittorrent profiles configured. Add one in the Profiles tab to manage remote qB RSS.</div>
          ) : (
            <>
              <div className="flex items-center justify-between gap-2">
                <select value={remoteProf} onChange={(e) => setRemoteProf(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
                  {qbProfiles.map((p) => (
                    <option key={p.name} value={p.name}>
                      {p.name}
                    </option>
                  ))}
                </select>
                <button onClick={() => loadRemote(remoteProf)} className="px-3 py-1.5 rounded bg-zinc-800 hover:bg-zinc-700">
                  Refresh Remote RSS
                </button>
              </div>
              <div className="flex flex-wrap gap-2">
                <input value={remFeedPath} onChange={(e) => setRemFeedPath(e.target.value)} placeholder="Feed path / name" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
                <input value={remFeedUrl} onChange={(e) => setRemFeedUrl(e.target.value)} placeholder="Remote RSS feed URL" className="flex-1 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
                <button
                  onClick={async () => {
                    if (!remFeedUrl.trim()) return
                    try {
                      await api.remoteRssAction(remoteProf, { op: 'add_feed', url: remFeedUrl.trim(), path: remFeedPath.trim() })
                      onToast('Added remote qB RSS feed')
                      setRemFeedUrl('')
                      setRemFeedPath('')
                      loadRemote(remoteProf)
                    } catch (e) {
                      onToast((e as Error).message, true)
                    }
                  }}
                  className="px-3 py-1.5 rounded bg-emerald-600 hover:bg-emerald-500 text-white"
                >
                  Add Remote Feed
                </button>
              </div>
              <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                <div className="space-y-1.5">
                  <div className="font-semibold text-zinc-200">Remote Feeds ({remoteData.feeds.length})</div>
                  {remoteData.feeds.map((f) => (
                    <div key={f.name} className="p-2 rounded bg-zinc-950 border border-zinc-800 flex justify-between items-center gap-2">
                      <div className="min-w-0">
                        <div className="text-zinc-200">{f.name}</div>
                        <div className="text-[11px] font-mono text-zinc-500 truncate">{f.url}</div>
                      </div>
                      <button
                        onClick={async () => {
                          await api.remoteRssAction(remoteProf, { op: 'remove_item', path: f.name })
                          loadRemote(remoteProf)
                        }}
                        className="p-1 text-zinc-500 hover:text-rose-400"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
                <div className="space-y-1.5">
                  <div className="font-semibold text-zinc-200">Remote Auto-DL Rules ({remoteData.rules.length})</div>
                  {remoteData.rules.map((r) => (
                    <div key={r.name} className="p-2 rounded bg-zinc-950 border border-zinc-800 flex justify-between items-center gap-2">
                      <div className="min-w-0">
                        <div className="text-zinc-200">{r.name}</div>
                        <div className="text-[11px] font-mono text-zinc-500 truncate">must: {r.must_contain || '*'}</div>
                      </div>
                      <button
                        onClick={async () => {
                          await api.remoteRssAction(remoteProf, { op: 'remove_rule', name: r.name })
                          loadRemote(remoteProf)
                        }}
                        className="p-1 text-zinc-500 hover:text-rose-400"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            </>
          )}
        </div>
      )}
    </div>
  )
}

export function ToolsView({ onToast }: { onToast: ToastFn }) {
  const [inspectTarget, setInspectTarget] = useState('')
  const [inspectedMeta, setInspectedMeta] = useState<TorrentMeta | null>(null)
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

  const runInspect = async () => {
    if (!inspectTarget.trim()) return
    try {
      setInspectedMeta(await api.metaInspect({ target: inspectTarget.trim() }))
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  const onInspectFile = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    if (!file) return
    try {
      const b64 = await fileToBase64(file)
      setInspectedMeta(await api.metaInspect({ torrent_base64: b64 }))
    } catch (err) {
      onToast((err as Error).message, true)
    }
  }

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
      {/* .torrent / Magnet Inspector */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
        <div className="font-semibold text-sm flex items-center gap-2">
          <Info className="w-4 h-4 text-sky-400" /> .torrent &amp; Magnet Metadata Inspector (Passkeys Auto-Redacted)
        </div>
        <div className="flex flex-wrap gap-2">
          <input
            value={inspectTarget}
            onChange={(e) => setInspectTarget(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && runInspect()}
            placeholder="Paste magnet:?xt=urn:btih:... or /path/to/file.torrent"
            className="flex-1 min-w-64 bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5 font-mono"
          />
          <button onClick={runInspect} className="px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-500 text-white">
            Inspect
          </button>
          <label className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 cursor-pointer text-zinc-200">
            <Upload className="w-3.5 h-3.5" /> Inspect Local .torrent
            <input type="file" accept=".torrent" onChange={onInspectFile} className="hidden" />
          </label>
        </div>
        {inspectedMeta && (
          <div className="p-3 rounded bg-zinc-950 border border-zinc-800 space-y-2">
            <div className="flex flex-wrap items-center gap-2">
              <span className="font-semibold text-zinc-100">{inspectedMeta.name}</span>
              <Badge text={inspectedMeta.format.toUpperCase()} tone="sky" />
              <Badge text={inspectedMeta.private ? 'PRIVATE (BEP 27)' : 'PUBLIC'} tone={inspectedMeta.private ? 'rose' : 'emerald'} />
              {inspectedMeta.is_bdmv && <Badge text="BDMV" tone="violet" />}
              {inspectedMeta.is_bdiso && <Badge text="BD ISO" tone="violet" />}
              {inspectedMeta.source && <Badge text={`SRC: ${inspectedMeta.source}`} tone="amber" />}
            </div>
            <div className="grid grid-cols-2 md:grid-cols-4 gap-2 font-mono text-[11px] text-zinc-400">
              <div>InfoHash v1: <span className="text-zinc-200">{inspectedMeta.info_hash_v1 || '—'}</span></div>
              <div>Total Size: <span className="text-zinc-200">{formatBytes(inspectedMeta.total_size)}</span></div>
              <div>Piece Size: <span className="text-zinc-200">{formatBytes(inspectedMeta.piece_length)} ({inspectedMeta.piece_count} pcs)</span></div>
              <div>Files: <span className="text-zinc-200">{inspectedMeta.file_count}</span></div>
            </div>
            {inspectedMeta.announce && (
              <div className="font-mono text-[11px] text-zinc-400 truncate">Announce: {inspectedMeta.announce}</div>
            )}
          </div>
        )}
      </div>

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
            <input value={createIn} onChange={(e) => setCreateIn(e.target.value)} placeholder="Input file or BDMV folder" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={createOut} onChange={(e) => setCreateOut(e.target.value)} placeholder="Output .torrent path" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={createTracker} onChange={(e) => setCreateTracker(e.target.value)} placeholder="Tracker announce URL" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
            <input value={createSource} onChange={(e) => setCreateSource(e.target.value)} placeholder="Source tag (e.g. MTEAM)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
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
          <button onClick={() => api.crossSeedPlan('all').then(setCrossSeed)} className="text-zinc-400 hover:text-zinc-100 flex items-center gap-1">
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

export function Badge({ text, tone }: { text: string; tone: 'emerald' | 'sky' | 'violet' | 'amber' | 'rose' | 'zinc' }) {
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

export { CheckCircle2 }
