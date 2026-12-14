import { useCallback, useEffect, useMemo, useState } from 'react'
import {
  Activity,
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronUp,
  FolderOpen,
  Gauge,
  HardDrive,
  Pause,
  Play,
  Plus,
  Radio,
  RefreshCw,
  Rss,
  Search,
  Server,
  Settings,
  Shield,
  Tag,
  Terminal,
  Trash2,
  Wrench,
} from 'lucide-react'
import { api } from './api'
import { InspectorDrawer } from './components/InspectorDrawer'
import { AddTorrentModal, DeleteConfirmModal } from './components/Modals'
import { LogsView, ProfilesView, RssView, SearchView, SettingsView, ToolsView } from './components/Views'
import { formatBytes, formatEta, formatSpeed, stateBadgeColor } from './format'
import type { Category, DeletePreview, ProfileHealth, Torrent, TorrentDetail } from './types'

type Page = 'transfers' | 'search' | 'rss' | 'tools' | 'profiles' | 'settings' | 'logs'

export default function App() {
  const [page, setPage] = useState<Page>('transfers')
  const [profiles, setProfiles] = useState<ProfileHealth[]>([])
  const [routingRules, setRoutingRules] = useState<Array<Record<string, unknown>>>([])
  const [activeProfile, setActiveProfile] = useState<string>('all')
  const [stateFilter, setStateFilter] = useState<string>('all')
  const [catFilter, setCatFilter] = useState<string>('')
  const [tagFilter, setTagFilter] = useState<string>('')
  const [searchQuery, setSearchQuery] = useState<string>('')
  const [sortBy, setSortBy] = useState<string>('name')
  const [sortRev, setSortRev] = useState<boolean>(false)

  const [torrents, setTorrents] = useState<Torrent[]>([])
  const [categories, setCategories] = useState<Category[]>([])
  const [tags, setTags] = useState<string[]>([])
  const [selected, setSelected] = useState<Record<string, boolean>>({})
  const [inspected, setInspected] = useState<{ profile: string; hash: string } | null>(null)
  const [detail, setDetail] = useState<TorrentDetail | null>(null)
  const [detailLoading, setDetailLoading] = useState(false)

  const [dlHistory, setDlHistory] = useState<number[]>(Array(24).fill(0))
  const [upHistory, setUpHistory] = useState<number[]>(Array(24).fill(0))
  const [globalStats, setGlobalStats] = useState({ dl: 0, up: 0, active: 0, total: 0 })

  const [showAdd, setShowAdd] = useState(false)
  const [deletePreview, setDeletePreview] = useState<DeletePreview | null>(null)
  const [toast, setToast] = useState<{ msg: string; isErr?: boolean } | null>(null)

  const showToast = useCallback((msg: string, isErr = false) => {
    setToast({ msg, isErr })
    setTimeout(() => setToast(null), 4000)
  }, [])

  const refreshStatus = useCallback(async () => {
    try {
      const st = await api.status()
      setProfiles(st.profiles || [])
      setRoutingRules(st.routing_rules || [])
      setGlobalStats({
        dl: st.total_download_speed || 0,
        up: st.total_upload_speed || 0,
        active: st.active_torrents || 0,
        total: st.total_torrents || 0,
      })
      setDlHistory((prev) => [...prev.slice(1), st.total_download_speed || 0])
      setUpHistory((prev) => [...prev.slice(1), st.total_upload_speed || 0])
    } catch {
      // Backend may be starting up
    }
  }, [])

  const refreshTorrents = useCallback(async () => {
    try {
      const res = await api.listTorrents({
        profile: activeProfile,
        state: stateFilter !== 'all' ? stateFilter : undefined,
        category: catFilter || undefined,
        tag: tagFilter || undefined,
        query: searchQuery || undefined,
        sort: sortBy,
        reverse: sortRev,
      })
      setTorrents(res.torrents || [])
    } catch {
      // ignore transient poll error
    }
  }, [activeProfile, stateFilter, catFilter, tagFilter, searchQuery, sortBy, sortRev])

  const refreshTaxonomy = useCallback(async () => {
    const p = activeProfile === 'all' ? profiles[0]?.name || 'native' : activeProfile
    if (!p) return
    api.listCategories(p).then(setCategories).catch(() => setCategories([]))
    api.listTags(p).then(setTags).catch(() => setTags([]))
  }, [activeProfile, profiles])

  const refreshDetail = useCallback(async () => {
    if (!inspected) return
    setDetailLoading(true)
    try {
      setDetail(await api.torrentDetail(inspected.profile, inspected.hash))
    } catch {
      setDetail(null)
    } finally {
      setDetailLoading(false)
    }
  }, [inspected])

  useEffect(() => {
    refreshStatus()
    refreshTorrents()
    const timer = setInterval(() => {
      refreshStatus()
      if (page === 'transfers') refreshTorrents()
    }, 2000)
    return () => clearInterval(timer)
  }, [refreshStatus, refreshTorrents, page])

  useEffect(() => {
    refreshTaxonomy()
  }, [refreshTaxonomy])

  useEffect(() => {
    refreshDetail()
  }, [refreshDetail])

  const selectedTorrents = useMemo(
    () => torrents.filter((t) => selected[`${t.profile}:${t.hash}`]),
    [torrents, selected],
  )

  const batchOp = async (op: string, extra: Record<string, unknown> = {}) => {
    if (selectedTorrents.length === 0) {
      showToast('Select one or more torrents first', true)
      return
    }
    const grouped: Record<string, string[]> = {}
    for (const t of selectedTorrents) {
      grouped[t.profile] = [...(grouped[t.profile] || []), t.hash]
    }
    try {
      for (const [prof, hashes] of Object.entries(grouped)) {
        await api.action(prof, { op, hashes, ...extra })
      }
      showToast(`${op}: ${selectedTorrents.length} torrent(s)`)
      refreshTorrents()
      refreshDetail()
    } catch (e) {
      showToast((e as Error).message, true)
    }
  }

  const openDelete = async () => {
    if (selectedTorrents.length === 0) {
      showToast('Select one or more torrents to remove', true)
      return
    }
    const prof = selectedTorrents[0].profile
    const hashes = selectedTorrents.filter((t) => t.profile === prof).map((t) => t.hash)
    try {
      const prev = await api.previewDelete(prof, hashes, false)
      setDeletePreview(prev)
    } catch (e) {
      showToast((e as Error).message, true)
    }
  }

  const toggleSort = (col: string) => {
    if (sortBy === col) setSortRev(!sortRev)
    else {
      setSortBy(col)
      setSortRev(false)
    }
  }

  const altSpeedActive = profiles.some((p) => p.stats?.alt_speed_enabled)

  return (
    <div className="h-screen flex flex-col bg-zinc-950 text-zinc-100 overflow-hidden">
      {/* Top Bar */}
      <header className="h-12 px-4 border-b border-zinc-800 bg-zinc-900/90 flex items-center justify-between gap-4 shrink-0">
        <div className="flex items-center gap-3">
          <div className="flex items-center gap-2 font-bold tracking-tight text-zinc-100">
            <span className="w-6 h-6 rounded-md bg-emerald-500/20 border border-emerald-500/40 flex items-center justify-center text-emerald-400 font-mono text-xs">
              bt
            </span>
            <span>bit</span>
            <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-400">Rust 1:1</span>
          </div>

          <div className="hidden md:flex items-center gap-1 ml-2 text-xs">
            {(
              [
                ['transfers', 'Transfers', HardDrive],
                ['search', 'Search Hub', Search],
                ['rss', 'RSS & Rules', Rss],
                ['tools', 'PT / BD Tools', Wrench],
                ['profiles', 'Profiles', Server],
                ['settings', 'Settings', Settings],
                ['logs', 'Logs', Terminal],
              ] as const
            ).map(([id, label, Icon]) => (
              <button
                key={id}
                onClick={() => setPage(id)}
                className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg font-medium transition ${
                  page === id
                    ? 'bg-emerald-500/15 text-emerald-300 border border-emerald-500/30'
                    : 'text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800/70'
                }`}
              >
                <Icon className="w-3.5 h-3.5" />
                {label}
              </button>
            ))}
          </div>
        </div>

        {/* Live Telemetry */}
        <div className="flex items-center gap-3 text-xs">
          <Sparkline dl={dlHistory} up={upHistory} />
          <div className="flex items-center gap-3 font-mono">
            <span className="flex items-center gap-1 text-sky-400">
              <ArrowDown className="w-3.5 h-3.5" /> {formatSpeed(globalStats.dl)}
            </span>
            <span className="flex items-center gap-1 text-emerald-400">
              <ArrowUp className="w-3.5 h-3.5" /> {formatSpeed(globalStats.up)}
            </span>
          </div>
          <button
            onClick={async () => {
              const p = activeProfile === 'all' ? profiles[0]?.name || 'native' : activeProfile
              try {
                const res = await api.toggleAltSpeed(p)
                showToast(`Alt-Speed on ${p}: ${res.alt_speed_enabled ? 'ON' : 'OFF'}`)
                refreshStatus()
              } catch (e) {
                showToast((e as Error).message, true)
              }
            }}
            title="Toggle Alternative Speed Limits"
            className={`p-1.5 rounded-lg border transition ${
              altSpeedActive
                ? 'bg-amber-500/20 border-amber-500/40 text-amber-300'
                : 'bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-100'
            }`}
          >
            <Gauge className="w-3.5 h-3.5" />
          </button>
          <span
            title="BEP 27 Private Torrent Guard Active"
            className="hidden sm:inline-flex items-center gap-1 px-2 py-1 rounded-md bg-emerald-500/10 border border-emerald-500/30 text-emerald-300 text-[11px]"
          >
            <Shield className="w-3 h-3" /> PT Guard
          </span>
        </div>
      </header>

      {/* Main Content */}
      <div className="flex-1 flex min-h-0">
        {/* Sidebar (on Transfers view) */}
        {page === 'transfers' && (
          <aside className="w-56 border-r border-zinc-800 bg-zinc-900/50 p-3 space-y-5 overflow-y-auto shrink-0 text-xs hidden sm:block">
            <div>
              <div className="text-[10px] uppercase tracking-wider text-zinc-500 font-semibold px-2 mb-1.5">
                Profiles
              </div>
              <button
                onClick={() => setActiveProfile('all')}
                className={`w-full flex items-center justify-between px-2 py-1.5 rounded-md ${
                  activeProfile === 'all' ? 'bg-zinc-800 text-zinc-100 font-medium' : 'text-zinc-400 hover:bg-zinc-800/50'
                }`}
              >
                <span>All Profiles</span>
                <span className="font-mono text-[11px] text-zinc-500">{globalStats.total}</span>
              </button>
              {profiles.map((p) => (
                <button
                  key={p.name}
                  onClick={() => setActiveProfile(p.name)}
                  className={`w-full flex items-center justify-between px-2 py-1.5 rounded-md mt-0.5 ${
                    activeProfile === p.name
                      ? 'bg-zinc-800 text-zinc-100 font-medium'
                      : 'text-zinc-400 hover:bg-zinc-800/50'
                  }`}
                >
                  <span className="flex items-center gap-1.5 truncate">
                    <span className={`w-1.5 h-1.5 rounded-full ${p.reachable ? 'bg-emerald-400' : 'bg-rose-500'}`} />
                    {p.name}
                  </span>
                  <span className="text-[10px] font-mono text-zinc-500">{p.pt_whitelisted ? 'PT' : 'PUB'}</span>
                </button>
              ))}
            </div>

            <div>
              <div className="text-[10px] uppercase tracking-wider text-zinc-500 font-semibold px-2 mb-1.5">
                Status
              </div>
              {['all', 'downloading', 'seeding', 'completed', 'stopped', 'active', 'stalled', 'error'].map((st) => (
                <button
                  key={st}
                  onClick={() => setStateFilter(st)}
                  className={`w-full text-left capitalize px-2 py-1 rounded-md ${
                    stateFilter === st ? 'bg-emerald-500/15 text-emerald-300 font-medium' : 'text-zinc-400 hover:bg-zinc-800/50'
                  }`}
                >
                  {st}
                </button>
              ))}
            </div>

            <div>
              <div className="flex items-center justify-between text-[10px] uppercase tracking-wider text-zinc-500 font-semibold px-2 mb-1.5">
                <span className="flex items-center gap-1">
                  <FolderOpen className="w-3 h-3" /> Categories
                </span>
                <button
                  onClick={async () => {
                    const name = prompt('New category name:')
                    if (!name) return
                    const p = activeProfile === 'all' ? profiles[0]?.name || 'native' : activeProfile
                    await api.createCategory(p, name, '')
                    refreshTaxonomy()
                  }}
                  className="hover:text-zinc-200"
                >
                  <Plus className="w-3 h-3" />
                </button>
              </div>
              <button
                onClick={() => setCatFilter('')}
                className={`w-full text-left px-2 py-1 rounded-md ${!catFilter ? 'text-zinc-200 bg-zinc-800/70' : 'text-zinc-400'}`}
              >
                All Categories
              </button>
              {categories.map((c) => (
                <button
                  key={c.name}
                  onClick={() => setCatFilter(c.name)}
                  className={`w-full text-left px-2 py-1 rounded-md truncate ${
                    catFilter === c.name ? 'bg-emerald-500/15 text-emerald-300' : 'text-zinc-400 hover:bg-zinc-800/50'
                  }`}
                >
                  {c.name}
                </button>
              ))}
            </div>

            <div>
              <div className="flex items-center justify-between text-[10px] uppercase tracking-wider text-zinc-500 font-semibold px-2 mb-1.5">
                <span className="flex items-center gap-1">
                  <Tag className="w-3 h-3" /> Tags
                </span>
                <button
                  onClick={async () => {
                    const name = prompt('New tag:')
                    if (!name) return
                    const p = activeProfile === 'all' ? profiles[0]?.name || 'native' : activeProfile
                    await api.createTags(p, [name])
                    refreshTaxonomy()
                  }}
                  className="hover:text-zinc-200"
                >
                  <Plus className="w-3 h-3" />
                </button>
              </div>
              <div className="flex flex-wrap gap-1 px-1">
                {tags.map((t) => (
                  <button
                    key={t}
                    onClick={() => setTagFilter(tagFilter === t ? '' : t)}
                    className={`px-2 py-0.5 rounded border text-[11px] ${
                      tagFilter === t
                        ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300'
                        : 'bg-zinc-950 border-zinc-800 text-zinc-400 hover:text-zinc-200'
                    }`}
                  >
                    #{t}
                  </button>
                ))}
              </div>
            </div>
          </aside>
        )}

        {/* Active View */}
        {page === 'transfers' ? (
          <main className="flex-1 flex flex-col min-w-0">
            {/* Action Toolbar */}
            <div className="px-4 py-2 border-b border-zinc-800 bg-zinc-900/40 flex flex-wrap items-center justify-between gap-2 text-xs">
              <div className="flex items-center gap-1.5">
                <button
                  onClick={() => setShowAdd(true)}
                  className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
                >
                  <Plus className="w-3.5 h-3.5" /> Add
                </button>
                <div className="h-4 w-px bg-zinc-800 mx-1" />
                <ToolBtn icon={Play} label="Start" onClick={() => batchOp('start')} />
                <ToolBtn icon={Pause} label="Stop" onClick={() => batchOp('stop')} />
                <ToolBtn icon={RefreshCw} label="Recheck" onClick={() => batchOp('recheck')} />
                <ToolBtn icon={Radio} label="Reannounce" onClick={() => batchOp('reannounce')} />
                <ToolBtn icon={ChevronUp} label="Queue Up" onClick={() => batchOp('queue', { queue: 'up' })} />
                <ToolBtn icon={ChevronDown} label="Queue Down" onClick={() => batchOp('queue', { queue: 'down' })} />
                <ToolBtn icon={Trash2} label="Remove" danger onClick={openDelete} />
              </div>
              <div className="flex items-center gap-2">
                <input
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Filter torrents..."
                  className="w-52 bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1 text-xs focus:outline-none focus:border-emerald-500"
                />
                <button
                  onClick={() => {
                    refreshStatus()
                    refreshTorrents()
                  }}
                  className="p-1.5 rounded-lg bg-zinc-900 border border-zinc-800 text-zinc-400 hover:text-zinc-100"
                  title="Refresh"
                >
                  <RefreshCw className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            {/* Torrent Table */}
            <div className="flex-1 overflow-auto">
              <table className="w-full text-left text-xs border-collapse">
                <thead className="sticky top-0 bg-zinc-950/95 backdrop-blur border-b border-zinc-800 text-zinc-400 z-10">
                  <tr>
                    <th className="py-2 pl-3 pr-2 w-8">
                      <input
                        type="checkbox"
                        checked={torrents.length > 0 && selectedTorrents.length === torrents.length}
                        onChange={(e) => {
                          const next: Record<string, boolean> = {}
                          if (e.target.checked) {
                            torrents.forEach((t) => (next[`${t.profile}:${t.hash}`] = true))
                          }
                          setSelected(next)
                        }}
                        className="accent-emerald-500"
                      />
                    </th>
                    <SortTh label="Name" col="name" active={sortBy} rev={sortRev} onClick={toggleSort} />
                    <th className="py-2 px-2">Profile</th>
                    <SortTh label="Size" col="size" active={sortBy} rev={sortRev} onClick={toggleSort} />
                    <SortTh label="Progress" col="progress" active={sortBy} rev={sortRev} onClick={toggleSort} />
                    <th className="py-2 px-2">State</th>
                    <SortTh label="DL" col="dl_speed" active={sortBy} rev={sortRev} onClick={toggleSort} />
                    <SortTh label="UP" col="up_speed" active={sortBy} rev={sortRev} onClick={toggleSort} />
                    <SortTh label="Ratio" col="ratio" active={sortBy} rev={sortRev} onClick={toggleSort} />
                    <th className="py-2 px-2">ETA</th>
                    <th className="py-2 px-2">Category / Tags</th>
                  </tr>
                </thead>
                <tbody>
                  {torrents.map((t) => {
                    const key = `${t.profile}:${t.hash}`
                    const isInspected = inspected?.profile === t.profile && inspected?.hash === t.hash
                    return (
                      <tr
                        key={key}
                        onClick={() => setInspected({ profile: t.profile, hash: t.hash })}
                        className={`border-b border-zinc-800/50 cursor-pointer transition ${
                          isInspected ? 'bg-emerald-500/10' : 'hover:bg-zinc-900/70'
                        }`}
                      >
                        <td className="py-2 pl-3 pr-2" onClick={(e) => e.stopPropagation()}>
                          <input
                            type="checkbox"
                            checked={!!selected[key]}
                            onChange={(e) => setSelected((prev) => ({ ...prev, [key]: e.target.checked }))}
                            className="accent-emerald-500"
                          />
                        </td>
                        <td className="py-2 px-2 max-w-sm">
                          <div className="flex items-center gap-1.5">
                            {t.private && (
                              <span className="px-1 py-0.2 rounded bg-rose-500/15 border border-rose-500/30 text-rose-300 text-[9px] font-semibold">
                                PT
                              </span>
                            )}
                            <span className="truncate font-medium text-zinc-100" title={t.name}>
                              {t.name}
                            </span>
                          </div>
                        </td>
                        <td className="py-2 px-2 font-mono text-zinc-400">{t.profile}</td>
                        <td className="py-2 px-2 font-mono whitespace-nowrap">{formatBytes(t.size)}</td>
                        <td className="py-2 px-2 w-36">
                          <div className="flex items-center gap-2">
                            <div className="flex-1 h-1.5 bg-zinc-800 rounded overflow-hidden">
                              <div
                                className={`h-full ${t.progress >= 1 ? 'bg-emerald-500' : 'bg-sky-500'}`}
                                style={{ width: `${Math.round(t.progress * 100)}%` }}
                              />
                            </div>
                            <span className="font-mono text-[11px] w-11 text-right">
                              {(t.progress * 100).toFixed(1)}%
                            </span>
                          </div>
                        </td>
                        <td className="py-2 px-2">
                          <span className={`px-1.5 py-0.5 rounded border text-[10px] ${stateBadgeColor(t.state)}`}>
                            {t.state}
                          </span>
                        </td>
                        <td className="py-2 px-2 font-mono text-sky-400 whitespace-nowrap">
                          {formatSpeed(t.download_speed)}
                        </td>
                        <td className="py-2 px-2 font-mono text-emerald-400 whitespace-nowrap">
                          {formatSpeed(t.upload_speed)}
                        </td>
                        <td className="py-2 px-2 font-mono">{t.ratio.toFixed(2)}</td>
                        <td className="py-2 px-2 font-mono text-zinc-400 whitespace-nowrap">{formatEta(t.eta)}</td>
                        <td className="py-2 px-2">
                          <div className="flex flex-wrap gap-1">
                            {t.category && (
                              <span className="px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-300 text-[10px]">
                                {t.category}
                              </span>
                            )}
                            {t.tags?.map((tag) => (
                              <span key={tag} className="px-1.5 py-0.5 rounded bg-zinc-900 border border-zinc-800 text-zinc-400 text-[10px]">
                                #{tag}
                              </span>
                            ))}
                          </div>
                        </td>
                      </tr>
                    )
                  })}
                  {torrents.length === 0 && (
                    <tr>
                      <td colSpan={11} className="py-16 text-center text-zinc-500">
                        <Activity className="w-6 h-6 mx-auto mb-2 opacity-40" />
                        No torrents match the current filter. Click <strong>Add</strong> or open <strong>Search Hub</strong> to start.
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>

            <InspectorDrawer
              detail={detail}
              loading={detailLoading}
              onClose={() => {
                setInspected(null)
                setDetail(null)
              }}
              onRefresh={refreshDetail}
              onToast={showToast}
            />
          </main>
        ) : page === 'search' ? (
          <SearchView
            onToast={showToast}
            onEnqueued={() => {
              setPage('transfers')
              refreshTorrents()
            }}
          />
        ) : page === 'rss' ? (
          <RssView onToast={showToast} />
        ) : page === 'tools' ? (
          <ToolsView onToast={showToast} />
        ) : page === 'profiles' ? (
          <ProfilesView profiles={profiles} routingRules={routingRules} onRefresh={refreshStatus} />
        ) : page === 'settings' ? (
          <SettingsView profiles={profiles} activeProfile={activeProfile} onToast={showToast} />
        ) : (
          <LogsView profiles={profiles} activeProfile={activeProfile} onToast={showToast} />
        )}
      </div>

      {showAdd && (
        <AddTorrentModal
          profiles={profiles}
          onClose={() => setShowAdd(false)}
          onAdded={() => {
            refreshTorrents()
            refreshStatus()
          }}
          onToast={showToast}
        />
      )}

      {deletePreview && (
        <DeleteConfirmModal
          preview={deletePreview}
          onClose={() => setDeletePreview(null)}
          onDeleted={() => {
            setSelected({})
            setInspected(null)
            setDetail(null)
            refreshTorrents()
            refreshStatus()
          }}
          onToast={showToast}
        />
      )}

      {toast && (
        <div
          className={`fixed bottom-4 right-4 z-50 px-4 py-2.5 rounded-lg border text-xs shadow-xl ${
            toast.isErr
              ? 'bg-rose-950/95 border-rose-500/40 text-rose-200'
              : 'bg-zinc-900/95 border-emerald-500/40 text-emerald-200'
          }`}
        >
          {toast.msg}
        </div>
      )}
    </div>
  )
}

function ToolBtn({
  icon: Icon,
  label,
  danger,
  onClick,
}: {
  icon: typeof Play
  label: string
  danger?: boolean
  onClick: () => void
}) {
  return (
    <button
      onClick={onClick}
      title={label}
      className={`flex items-center gap-1 px-2 py-1.5 rounded-lg transition ${
        danger
          ? 'text-rose-400 hover:bg-rose-500/15'
          : 'text-zinc-300 hover:bg-zinc-800 hover:text-zinc-100'
      }`}
    >
      <Icon className="w-3.5 h-3.5" />
      <span className="hidden xl:inline">{label}</span>
    </button>
  )
}

function SortTh({
  label,
  col,
  active,
  rev,
  onClick,
}: {
  label: string
  col: string
  active: string
  rev: boolean
  onClick: (col: string) => void
}) {
  return (
    <th onClick={() => onClick(col)} className="py-2 px-2 cursor-pointer hover:text-zinc-200 select-none">
      {label} {active === col ? (rev ? '↓' : '↑') : ''}
    </th>
  )
}

function Sparkline({ dl, up }: { dl: number[]; up: number[] }) {
  const max = Math.max(1024, ...dl, ...up)
  const pts = (arr: number[]) =>
    arr
      .map((v, i) => `${(i / Math.max(1, arr.length - 1)) * 72},${22 - (v / max) * 20}`)
      .join(' ')
  return (
    <svg width="74" height="24" className="hidden lg:block opacity-90">
      <polyline fill="none" stroke="#38bdf8" strokeWidth="1.5" points={pts(dl)} />
      <polyline fill="none" stroke="#34d399" strokeWidth="1.5" points={pts(up)} />
    </svg>
  )
}
