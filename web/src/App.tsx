import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent } from 'react'
import {
  Activity,
  ArrowDown,
  ArrowUp,
  BarChart3,
  ChevronsDown,
  ChevronsUp,
  ChevronDown,
  ChevronUp,
  Copy,
  Download,
  Edit3,
  FolderInput,
  FolderOpen,
  Gauge,
  Globe,
  HardDrive,
  List,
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
  Sliders,
  Tag,
  Terminal,
  Trash2,
  Upload,
  Wifi,
  Wrench,
  X,
  Zap,
} from 'lucide-react'
import { ApiError, api, getAuthToken } from './api'
import { LogsView, ProfilesView, SettingsView } from './components/AdminViews'
import { AutomationView } from './components/AutomationView'
import { InspectorDrawer } from './components/InspectorDrawer'
import {
  AddTorrentModal,
  AuthTokenModal,
  DeleteConfirmModal,
  fileToBase64,
  QuickInputModal,
  StreamPlayerModal,
  type QuickPromptConfig,
} from './components/Modals'
import { RssView, SearchView, ToolsView } from './components/Views'
import { formatBytes, formatEta, formatSpeed, stateBadgeColor } from './format'
import type { Category, DeletePreview, ProfileHealth, RoutingRule, Torrent, TorrentDetail } from './types'

type Page = 'transfers' | 'search' | 'rss' | 'automation' | 'tools' | 'profiles' | 'settings' | 'logs'

type OptionalCol = 'seeds' | 'downloaded' | 'uploaded' | 'tracker' | 'save_path' | 'availability'

const OPTIONAL_COLS: Array<{ id: OptionalCol; label: string }> = [
  { id: 'seeds', label: 'Seeds / Peers' },
  { id: 'downloaded', label: 'Downloaded' },
  { id: 'uploaded', label: 'Uploaded' },
  { id: 'tracker', label: 'Tracker' },
  { id: 'save_path', label: 'Save Path' },
  { id: 'availability', label: 'Availability' },
]

function extractTrackerHost(raw: string): string {
  const s = (raw || '').trim()
  if (!s) return 'trackerless'
  try {
    return new URL(s).hostname.toLowerCase() || 'trackerless'
  } catch {
    return s.replace(/^https?:\/\/|^udp:\/\//i, '').split(/[/:?]/)[0]?.toLowerCase() || 'trackerless'
  }
}

interface ContextMenuState {
  x: number
  y: number
  torrent: Torrent
}

export default function App() {
  const [page, setPage] = useState<Page>('transfers')
  const [profiles, setProfiles] = useState<ProfileHealth[]>([])
  const [routingRules, setRoutingRules] = useState<RoutingRule[]>([])
  const [activeProfile, setActiveProfile] = useState<string>('all')
  const [stateFilter, setStateFilter] = useState<string>('all')
  const [catFilter, setCatFilter] = useState<string>('')
  const [tagFilter, setTagFilter] = useState<string>('')
  const [trackerFilter, setTrackerFilter] = useState<string>('')
  const [searchQuery, setSearchQuery] = useState<string>('')
  const [sortBy, setSortBy] = useState<string>('name')
  const [sortRev, setSortRev] = useState<boolean>(false)
  const [compactRows, setCompactRows] = useState<boolean>(false)
  const [visibleCols, setVisibleCols] = useState<Record<OptionalCol, boolean>>({
    seeds: true,
    downloaded: false,
    uploaded: false,
    tracker: false,
    save_path: false,
    availability: false,
  })
  const [showColPicker, setShowColPicker] = useState<boolean>(false)
  const [showSpeedPanel, setShowSpeedPanel] = useState<boolean>(false)

  const [torrents, setTorrents] = useState<Torrent[]>([])
  const [sidebarTorrents, setSidebarTorrents] = useState<Torrent[]>([])
  const [categories, setCategories] = useState<Category[]>([])
  const [tags, setTags] = useState<string[]>([])
  const [selected, setSelected] = useState<Record<string, boolean>>({})
  const [inspected, setInspected] = useState<{ profile: string; hash: string } | null>(null)
  const [detail, setDetail] = useState<TorrentDetail | null>(null)
  const [detailLoading, setDetailLoading] = useState(false)

  const [dlHistory, setDlHistory] = useState<number[]>(Array(60).fill(0))
  const [upHistory, setUpHistory] = useState<number[]>(Array(60).fill(0))
  const [globalStats, setGlobalStats] = useState({ dl: 0, up: 0, active: 0, total: 0 })
  const [sseLive, setSseLive] = useState(false)
  const [needsAuth, setNeedsAuth] = useState(false)

  const [showAdd, setShowAdd] = useState(false)
  const [droppedFiles, setDroppedFiles] = useState<Array<{ name: string; base64: string }>>([])
  const [dragOver, setDragOver] = useState(false)
  const [deletePreview, setDeletePreview] = useState<DeletePreview | null>(null)
  const [streamModal, setStreamModal] = useState<{ title: string; url: string } | null>(null)
  const [quickPrompt, setQuickPrompt] = useState<QuickPromptConfig | null>(null)
  const [ctxMenu, setCtxMenu] = useState<ContextMenuState | null>(null)
  const [toast, setToast] = useState<{ msg: string; isErr?: boolean } | null>(null)

  const filterInputRef = useRef<HTMLInputElement>(null)

  const showToast = useCallback((msg: string, isErr = false) => {
    setToast({ msg, isErr })
    setTimeout(() => setToast(null), 4000)
  }, [])

  const applyStatusPayload = useCallback(
    (st: {
      total_download_speed?: number
      total_upload_speed?: number
      active_torrents?: number
      total_torrents?: number
      profiles?: ProfileHealth[]
      routing_rules?: RoutingRule[]
    }) => {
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
    },
    [],
  )

  const refreshStatus = useCallback(async () => {
    try {
      const st = await api.status()
      setNeedsAuth(false)
      applyStatusPayload(st)
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) setNeedsAuth(true)
    }
  }, [applyStatusPayload])

  const refreshTorrents = useCallback(async () => {
    try {
      const res = await api.listTorrents({
        profile: activeProfile,
        state: stateFilter !== 'all' ? stateFilter : undefined,
        category: catFilter || undefined,
        tag: tagFilter || undefined,
        tracker: trackerFilter || undefined,
        query: searchQuery || undefined,
        sort: sortBy,
        reverse: sortRev,
      })
      setTorrents(res.torrents || [])
      if (!trackerFilter && stateFilter === 'all' && !catFilter && !tagFilter && !searchQuery) {
        setSidebarTorrents(res.torrents || [])
      }
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) setNeedsAuth(true)
    }
  }, [activeProfile, stateFilter, catFilter, tagFilter, trackerFilter, searchQuery, sortBy, sortRev])

  const defaultProfileName = useMemo(
    () => profiles.find((p) => p.default)?.name || profiles[0]?.name || 'native',
    [profiles],
  )
  const targetTaxProfile = activeProfile === 'all' ? defaultProfileName : activeProfile

  const refreshTaxonomy = useCallback(async () => {
    if (!targetTaxProfile) return
    api.listCategories(targetTaxProfile).then(setCategories).catch(() => setCategories([]))
    api.listTags(targetTaxProfile).then(setTags).catch(() => setTags([]))
  }, [targetTaxProfile])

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

  // Live SSE stream (when no custom auth token blocks EventSource headers), with graceful polling fallback.
  useEffect(() => {
    refreshStatus()
    refreshTorrents()

    if (!getAuthToken() && typeof EventSource !== 'undefined') {
      const es = new EventSource('/api/v1/events')
      es.addEventListener('snapshot', (ev) => {
        try {
          const parsed = JSON.parse((ev as MessageEvent).data)
          if (parsed?.status) {
            setSseLive(true)
            applyStatusPayload(parsed.status)
          }
          if (Array.isArray(parsed?.torrents)) {
            setSidebarTorrents(parsed.torrents)
          }
        } catch {
          // ignore malformed event
        }
      })
      es.onerror = () => setSseLive(false)
      const poll = setInterval(() => {
        if (page === 'transfers') refreshTorrents()
      }, 2500)
      return () => {
        es.close()
        clearInterval(poll)
      }
    }

    const timer = setInterval(() => {
      refreshStatus()
      if (page === 'transfers') refreshTorrents()
    }, 2500)
    return () => clearInterval(timer)
  }, [refreshStatus, refreshTorrents, applyStatusPayload, page])

  useEffect(() => {
    refreshTaxonomy()
  }, [refreshTaxonomy])

  useEffect(() => {
    refreshDetail()
  }, [refreshDetail])

  // Close popovers / context menu on any window click
  useEffect(() => {
    const close = () => {
      setCtxMenu(null)
      setShowColPicker(false)
      setShowSpeedPanel(false)
    }
    window.addEventListener('click', close)
    return () => window.removeEventListener('click', close)
  }, [])

  const trackerCounts = useMemo(() => {
    const src = sidebarTorrents.length > 0 ? sidebarTorrents : torrents
    const map: Record<string, number> = {}
    for (const t of src) {
      if (activeProfile !== 'all' && t.profile !== activeProfile) continue
      const host = extractTrackerHost(t.tracker)
      map[host] = (map[host] || 0) + 1
    }
    return Object.entries(map).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
  }, [sidebarTorrents, torrents, activeProfile])

  const selectedTorrents = useMemo(
    () => torrents.filter((t) => selected[`${t.profile}:${t.hash}`]),
    [torrents, selected],
  )

  const batchOp = useCallback(
    async (op: string, extra: Record<string, unknown> = {}, explicitTargets?: Torrent[]) => {
      const targets = explicitTargets || selectedTorrents
      if (targets.length === 0) {
        showToast('Select one or more torrents first', true)
        return
      }
      const grouped: Record<string, string[]> = {}
      for (const t of targets) {
        grouped[t.profile] = [...(grouped[t.profile] || []), t.hash]
      }
      try {
        for (const [prof, hashes] of Object.entries(grouped)) {
          await api.action(prof, { op, hashes, ...extra })
        }
        showToast(`${op}: ${targets.length} torrent(s)`)
        refreshTorrents()
        refreshDetail()
      } catch (e) {
        showToast((e as Error).message, true)
      }
    },
    [selectedTorrents, showToast, refreshTorrents, refreshDetail],
  )

  const openDelete = useCallback(
    async (explicitTargets?: Torrent[]) => {
      const targets = explicitTargets || selectedTorrents
      if (targets.length === 0) {
        showToast('Select one or more torrents to remove', true)
        return
      }
      const prof = targets[0].profile
      const hashes = targets.filter((t) => t.profile === prof).map((t) => t.hash)
      try {
        const prev = await api.previewDelete(prof, hashes, false)
        setDeletePreview(prev)
      } catch (e) {
        showToast((e as Error).message, true)
      }
    },
    [selectedTorrents, showToast],
  )

  // Global keyboard shortcuts (qBittorrent / VueTorrent ergonomics)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement)?.tagName
      if (e.key === 'Escape') {
        setCtxMenu(null)
        setShowAdd(false)
        setQuickPrompt(null)
        setStreamModal(null)
        setDeletePreview(null)
        if (!showAdd && !quickPrompt && !deletePreview && !streamModal) {
          setInspected(null)
          setDetail(null)
        }
        return
      }
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return
      if (e.key === '/' && page === 'transfers') {
        e.preventDefault()
        filterInputRef.current?.focus()
      } else if (e.key === 'a' && !e.metaKey && !e.ctrlKey) {
        e.preventDefault()
        setShowAdd(true)
      } else if (e.key === ' ' && page === 'transfers' && selectedTorrents.length > 0) {
        e.preventDefault()
        const anyStopped = selectedTorrents.some((t) => t.state === 'paused' || t.state === 'stopped')
        batchOp(anyStopped ? 'start' : 'stop')
      } else if (e.key === 'Delete' && page === 'transfers' && selectedTorrents.length > 0) {
        e.preventDefault()
        openDelete()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [page, selectedTorrents, batchOp, openDelete, showAdd, quickPrompt, deletePreview, streamModal])

  // Global multi-file .torrent drag-and-drop handler
  const onDropFile = async (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault()
    setDragOver(false)
    const files = Array.from(e.dataTransfer.files).filter((f) => f.name.toLowerCase().endsWith('.torrent'))
    if (files.length === 0) return
    const loaded = await Promise.all(files.map(async (f) => ({ name: f.name, base64: await fileToBase64(f) })))
    setDroppedFiles(loaded)
    setShowAdd(true)
  }

  const toggleSort = (col: string) => {
    if (sortBy === col) setSortRev(!sortRev)
    else {
      setSortBy(col)
      setSortRev(false)
    }
  }

  const altSpeedActive = profiles.some((p) => p.stats?.alt_speed_enabled)
  const totalDht = profiles.reduce((acc, p) => acc + (p.stats?.dht_nodes || 0), 0)
  const primaryStats = profiles.find((p) => p.name === targetTaxProfile)?.stats || profiles.find((p) => p.stats)?.stats

  const navItems = [
    ['transfers', 'Transfers', HardDrive],
    ['search', 'Search', Search],
    ['rss', 'RSS', Rss],
    ['automation', 'Automation', Sliders],
    ['tools', 'PT / BD', Wrench],
    ['profiles', 'Profiles', Server],
    ['settings', 'Settings', Settings],
    ['logs', 'Logs', Terminal],
  ] as const

  return (
    <div
      className="h-screen flex flex-col bg-zinc-950 text-zinc-100 overflow-hidden select-none"
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes('Files')) {
          e.preventDefault()
          setDragOver(true)
        }
      }}
      onDragLeave={(e) => {
        if (e.currentTarget === e.target) setDragOver(false)
      }}
      onDrop={onDropFile}
    >
      {/* Global Drag-Drop Overlay */}
      {dragOver && (
        <div className="fixed inset-0 z-50 bg-emerald-950/80 border-2 border-dashed border-emerald-400 backdrop-blur-sm flex flex-col items-center justify-center gap-3 pointer-events-none">
          <Upload className="w-12 h-12 text-emerald-300" />
          <div className="text-lg font-semibold text-emerald-100">Drop .torrent file to add with PT/BD Smart Routing</div>
        </div>
      )}

      {/* Top Bar */}
      <header className="h-12 px-3 border-b border-zinc-800 bg-zinc-900/90 flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0 flex-1 overflow-hidden">
          <div className="flex items-center gap-1.5 font-bold tracking-tight text-zinc-100 shrink-0">
            <span className="w-6 h-6 rounded-md bg-emerald-500/20 border border-emerald-500/40 flex items-center justify-center text-emerald-400 font-mono text-xs">
              bt
            </span>
            <span>bit</span>
            <span className="hidden xl:inline text-[10px] font-mono px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-400">
              Rust 1:1
            </span>
          </div>

          <div className="hidden md:flex items-center gap-0.5 ml-1 text-xs overflow-x-auto no-scrollbar min-w-0">
            {navItems.map(([id, label, Icon]) => (
              <button
                key={id}
                onClick={() => setPage(id)}
                className={`flex items-center gap-1 px-1.5 xl:px-2.5 py-1 rounded-md font-medium whitespace-nowrap shrink-0 transition ${
                  page === id
                    ? 'bg-emerald-500/15 text-emerald-300 border border-emerald-500/30'
                    : 'text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800/70'
                }`}
              >
                <Icon className="w-3.5 h-3.5 shrink-0" />
                <span>{label === 'Automation' ? 'Auto' : label}</span>
              </button>
            ))}
          </div>
        </div>

        {/* Live Telemetry */}
        <div className="relative flex items-center gap-2 text-xs shrink-0">
          <button
            onClick={(e) => {
              e.stopPropagation()
              setShowSpeedPanel((v) => !v)
            }}
            title="Click for Live Bandwidth Chart & Quick Speed Presets"
            className="flex items-center gap-2 px-2 py-1 rounded-lg hover:bg-zinc-800/80 transition whitespace-nowrap"
          >
            <Sparkline dl={dlHistory.slice(-24)} up={upHistory.slice(-24)} />
            <div className="flex items-center gap-2.5 font-mono">
              <span className="flex items-center gap-0.5 text-sky-400">
                <ArrowDown className="w-3 h-3" /> {formatSpeed(globalStats.dl)}
              </span>
              <span className="flex items-center gap-0.5 text-emerald-400">
                <ArrowUp className="w-3 h-3" /> {formatSpeed(globalStats.up)}
              </span>
            </div>
          </button>

          {showSpeedPanel && (
            <div
              onClick={(e) => e.stopPropagation()}
              className="fixed right-4 top-14 z-50 w-96 bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl p-4 space-y-3 text-xs"
            >
              <div className="flex items-center justify-between">
                <span className="font-semibold text-zinc-100 flex items-center gap-1.5">
                  <BarChart3 className="w-4 h-4 text-sky-400" /> Live Bandwidth ({targetTaxProfile})
                </span>
                <button onClick={() => setShowSpeedPanel(false)} className="text-zinc-400 hover:text-zinc-100">
                  <X className="w-4 h-4" />
                </button>
              </div>
              <SpeedChart dl={dlHistory} up={upHistory} />
              <div className="grid grid-cols-2 gap-2 font-mono text-[11px] bg-zinc-950 p-2 rounded border border-zinc-800">
                <div>
                  <span className="text-zinc-500">DL Peak:</span>{' '}
                  <span className="text-sky-400">{formatSpeed(Math.max(...dlHistory, 0))}</span>
                </div>
                <div>
                  <span className="text-zinc-500">UP Peak:</span>{' '}
                  <span className="text-emerald-400">{formatSpeed(Math.max(...upHistory, 0))}</span>
                </div>
              </div>
              <div className="space-y-1.5">
                <div className="text-[11px] text-zinc-400">Quick Global Speed Limit Presets (DL / UP)</div>
                <div className="flex flex-wrap gap-1.5">
                  {(
                    [
                      ['Unlimited', 0, 0],
                      ['512 KiB/s', 524288, 262144],
                      ['2 MiB/s', 2097152, 1048576],
                      ['10 MiB/s', 10485760, 5242880],
                      ['50 MiB/s', 52428800, 26214400],
                    ] as const
                  ).map(([label, dl, up]) => (
                    <button
                      key={label}
                      onClick={async () => {
                        try {
                          await api.setGlobalLimits(targetTaxProfile, dl, up)
                          showToast(`Set global speed preset (${label}) on ${targetTaxProfile}`)
                          refreshStatus()
                        } catch (err) {
                          showToast((err as Error).message, true)
                        }
                      }}
                      className="px-2 py-1 rounded bg-zinc-950 border border-zinc-800 hover:border-emerald-500/50 text-zinc-300"
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )}
          <button
            onClick={async () => {
              try {
                const res = await api.toggleAltSpeed(targetTaxProfile)
                showToast(`Alt-Speed on ${targetTaxProfile}: ${res.alt_speed_enabled ? 'ON' : 'OFF'}`)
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
            className="hidden sm:inline-flex items-center gap-1 px-1.5 xl:px-2 py-1 rounded-md bg-emerald-500/10 border border-emerald-500/30 text-emerald-300 text-[11px] shrink-0"
          >
            <Shield className="w-3.5 h-3.5" />
            <span className="hidden xl:inline">PT Guard</span>
          </span>
        </div>
      </header>

      {/* Mobile Nav Strip */}
      <nav className="flex md:hidden items-center gap-1 px-3 py-1.5 border-b border-zinc-800 bg-zinc-900/70 overflow-x-auto text-xs shrink-0">
        {navItems.map(([id, label, Icon]) => (
          <button
            key={id}
            onClick={() => setPage(id)}
            className={`flex items-center gap-1 px-2 py-1 rounded whitespace-nowrap ${
              page === id ? 'bg-emerald-500/20 text-emerald-300' : 'text-zinc-400'
            }`}
          >
            <Icon className="w-3.5 h-3.5" />
            {label}
          </button>
        ))}
      </nav>

      {/* Main Content */}
      <div className="flex-1 flex min-h-0">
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

            {/* Categories CRUD */}
            <div>
              <div className="flex items-center justify-between text-[10px] uppercase tracking-wider text-zinc-500 font-semibold px-2 mb-1.5">
                <span className="flex items-center gap-1">
                  <FolderOpen className="w-3 h-3" /> Categories
                </span>
                <button
                  onClick={() =>
                    setQuickPrompt({
                      title: `Create Category (${targetTaxProfile})`,
                      fields: [
                        { key: 'name', label: 'Category Name', placeholder: 'movies-4k' },
                        { key: 'save_path', label: 'Save Path (optional)', placeholder: '/data/movies' },
                      ],
                      submitLabel: 'Create',
                      onSubmit: async (v) => {
                        if (!v.name?.trim()) return
                        await api.createCategory(targetTaxProfile, v.name.trim(), v.save_path?.trim() || '')
                        showToast(`Created category "${v.name.trim()}"`)
                        refreshTaxonomy()
                      },
                    })
                  }
                  title="New Category"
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
                <div
                  key={c.name}
                  className={`group flex items-center justify-between px-2 py-1 rounded-md ${
                    catFilter === c.name ? 'bg-emerald-500/15 text-emerald-300' : 'text-zinc-400 hover:bg-zinc-800/50'
                  }`}
                >
                  <button onClick={() => setCatFilter(c.name)} className="truncate flex-1 text-left">
                    {c.name}
                  </button>
                  <div className="hidden group-hover:flex items-center gap-0.5 shrink-0">
                    <button
                      onClick={() =>
                        setQuickPrompt({
                          title: `Edit Category "${c.name}"`,
                          fields: [{ key: 'save_path', label: 'Save Path', initial: c.save_path }],
                          submitLabel: 'Update',
                          onSubmit: async (v) => {
                            await api.editCategory(targetTaxProfile, c.name, v.save_path?.trim() || '')
                            showToast(`Updated category "${c.name}"`)
                            refreshTaxonomy()
                          },
                        })
                      }
                      className="p-0.5 hover:text-emerald-300"
                      title="Edit Save Path"
                    >
                      <Edit3 className="w-3 h-3" />
                    </button>
                    <button
                      onClick={async () => {
                        await api.removeCategories(targetTaxProfile, [c.name])
                        if (catFilter === c.name) setCatFilter('')
                        showToast(`Removed category "${c.name}"`)
                        refreshTaxonomy()
                      }}
                      className="p-0.5 hover:text-rose-400"
                      title="Remove Category"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  </div>
                </div>
              ))}
            </div>

            {/* Tags CRUD */}
            <div>
              <div className="flex items-center justify-between text-[10px] uppercase tracking-wider text-zinc-500 font-semibold px-2 mb-1.5">
                <span className="flex items-center gap-1">
                  <Tag className="w-3 h-3" /> Tags
                </span>
                <button
                  onClick={() =>
                    setQuickPrompt({
                      title: `Create Tags (${targetTaxProfile})`,
                      fields: [{ key: 'tags', label: 'Tag(s) (comma-separated)', placeholder: 'hr, 4k, keep' }],
                      submitLabel: 'Create',
                      onSubmit: async (v) => {
                        const list = (v.tags || '').split(',').map((s) => s.trim()).filter(Boolean)
                        if (list.length === 0) return
                        await api.createTags(targetTaxProfile, list)
                        showToast(`Created tag(s): ${list.join(', ')}`)
                        refreshTaxonomy()
                      },
                    })
                  }
                  title="New Tag"
                  className="hover:text-zinc-200"
                >
                  <Plus className="w-3 h-3" />
                </button>
              </div>
              <div className="flex flex-wrap gap-1 px-1">
                {tags.map((t) => (
                  <span
                    key={t}
                    className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded border text-[11px] ${
                      tagFilter === t
                        ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300'
                        : 'bg-zinc-950 border-zinc-800 text-zinc-400 hover:text-zinc-200'
                    }`}
                  >
                    <button onClick={() => setTagFilter(tagFilter === t ? '' : t)}>#{t}</button>
                    <button
                      onClick={async () => {
                        await api.deleteTags(targetTaxProfile, [t])
                        if (tagFilter === t) setTagFilter('')
                        showToast(`Deleted tag #${t}`)
                        refreshTaxonomy()
                      }}
                      title="Delete Tag"
                      className="text-zinc-600 hover:text-rose-400"
                    >
                      ×
                    </button>
                  </span>
                ))}
              </div>
            </div>

            {/* Trackers Sidebar Grouping (qBittorrent & ruTorrent parity) */}
            <div>
              <div className="flex items-center gap-1 text-[10px] uppercase tracking-wider text-zinc-500 font-semibold px-2 mb-1.5">
                <Globe className="w-3 h-3" /> Trackers
              </div>
              <button
                onClick={() => setTrackerFilter('')}
                className={`w-full flex items-center justify-between px-2 py-1 rounded-md ${
                  !trackerFilter ? 'text-zinc-200 bg-zinc-800/70' : 'text-zinc-400 hover:bg-zinc-800/50'
                }`}
              >
                <span>All Trackers</span>
                <span className="font-mono text-[11px] text-zinc-500">
                  {trackerCounts.reduce((a, [, c]) => a + c, 0)}
                </span>
              </button>
              {trackerCounts.map(([host, count]) => (
                <button
                  key={host}
                  onClick={() => setTrackerFilter(trackerFilter === host ? '' : host)}
                  className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-md mt-0.5 ${
                    trackerFilter === host
                      ? 'bg-emerald-500/15 text-emerald-300 font-medium'
                      : 'text-zinc-400 hover:bg-zinc-800/50'
                  }`}
                >
                  <span className="truncate font-mono text-[11px]">
                    {host === 'trackerless' ? 'Trackerless (DHT)' : host}
                  </span>
                  <span className="font-mono text-[10px] text-zinc-500 shrink-0">{count}</span>
                </button>
              ))}
            </div>
          </aside>
        )}

        {/* Active View */}
        {page === 'transfers' ? (
          <main className="flex-1 flex flex-col min-w-0">
            {/* Action Toolbar */}
            <div className="px-4 py-2 border-b border-zinc-800 bg-zinc-900/40 flex flex-wrap items-center justify-between gap-2 text-xs">
              <div className="flex flex-wrap items-center gap-1">
                <button
                  onClick={() => {
                    setDroppedFiles([])
                    setShowAdd(true)
                  }}
                  title="Add Torrent (Shortcut: a)"
                  className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
                >
                  <Plus className="w-3.5 h-3.5" /> Add
                </button>
                <div className="h-4 w-px bg-zinc-800 mx-1" />
                <ToolBtn icon={Play} label="Start" onClick={() => batchOp('start')} />
                <ToolBtn icon={Pause} label="Stop" onClick={() => batchOp('stop')} />
                <ToolBtn icon={RefreshCw} label="Recheck" onClick={() => batchOp('recheck')} />
                <ToolBtn icon={Radio} label="Reannounce" onClick={() => batchOp('reannounce')} />
                <div className="h-4 w-px bg-zinc-800 mx-0.5" />
                <ToolBtn icon={ChevronsUp} label="Top" onClick={() => batchOp('queue', { queue: 'top' })} />
                <ToolBtn icon={ChevronUp} label="Up" onClick={() => batchOp('queue', { queue: 'up' })} />
                <ToolBtn icon={ChevronDown} label="Down" onClick={() => batchOp('queue', { queue: 'down' })} />
                <ToolBtn icon={ChevronsDown} label="Bottom" onClick={() => batchOp('queue', { queue: 'bottom' })} />
                <div className="h-4 w-px bg-zinc-800 mx-0.5" />
                {selectedTorrents.length > 0 && (
                  <>
                    <select
                      defaultValue=""
                      onChange={(e) => {
                        if (e.target.value !== '__none__') {
                          batchOp('set_category', { category: e.target.value })
                          e.target.value = '__none__'
                        }
                      }}
                      className="bg-zinc-950 border border-zinc-800 rounded-lg px-2 py-1 text-zinc-300"
                    >
                      <option value="__none__">Set Category...</option>
                      <option value="">(Clear Category)</option>
                      {categories.map((c) => (
                        <option key={c.name} value={c.name}>
                          {c.name}
                        </option>
                      ))}
                    </select>
                    <ToolBtn
                      icon={Tag}
                      label="Add Tag"
                      onClick={() =>
                        setQuickPrompt({
                          title: `Add Tag(s) to ${selectedTorrents.length} Torrent(s)`,
                          fields: [{ key: 'tags', label: 'Tags (comma-separated)', placeholder: 'hr, keep' }],
                          onSubmit: async (v) => {
                            const list = (v.tags || '').split(',').map((s) => s.trim()).filter(Boolean)
                            if (list.length > 0) await batchOp('add_tags', { tags: list })
                          },
                        })
                      }
                    />
                  </>
                )}
                <ToolBtn icon={Trash2} label="Remove" danger onClick={() => openDelete()} />
              </div>
              <div className="relative flex items-center gap-1.5">
                <input
                  ref={filterInputRef}
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Filter torrents... (press /)"
                  className="w-48 bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1 text-xs focus:outline-none focus:border-emerald-500"
                />
                <button
                  onClick={() => setCompactRows((v) => !v)}
                  title={compactRows ? 'Switch to Detailed Row Density' : 'Switch to Compact Row Density'}
                  className={`p-1.5 rounded-lg border transition ${
                    compactRows
                      ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300'
                      : 'bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-100'
                  }`}
                >
                  <List className="w-3.5 h-3.5" />
                </button>
                <button
                  onClick={(e) => {
                    e.stopPropagation()
                    setShowColPicker((v) => !v)
                  }}
                  title="Toggle Visible Table Columns"
                  className={`p-1.5 rounded-lg border transition ${
                    showColPicker
                      ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300'
                      : 'bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-100'
                  }`}
                >
                  <Sliders className="w-3.5 h-3.5" />
                </button>
                {showColPicker && (
                  <div
                    onClick={(e) => e.stopPropagation()}
                    className="absolute right-8 top-9 z-40 w-44 bg-zinc-900 border border-zinc-700 rounded-lg shadow-xl p-2 space-y-1 text-xs"
                  >
                    <div className="text-[10px] uppercase tracking-wider text-zinc-500 px-1 mb-1">Columns</div>
                    {OPTIONAL_COLS.map((c) => (
                      <label
                        key={c.id}
                        className="flex items-center gap-2 px-1.5 py-1 rounded hover:bg-zinc-800 cursor-pointer text-zinc-300"
                      >
                        <input
                          type="checkbox"
                          checked={visibleCols[c.id]}
                          onChange={(e) =>
                            setVisibleCols((prev) => ({ ...prev, [c.id]: e.target.checked }))
                          }
                          className="accent-emerald-500"
                        />
                        {c.label}
                      </label>
                    ))}
                  </div>
                )}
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
                    {visibleCols.seeds && <th className="py-2 px-2">Seeds / Peers</th>}
                    {visibleCols.downloaded && <th className="py-2 px-2">Downloaded</th>}
                    {visibleCols.uploaded && <th className="py-2 px-2">Uploaded</th>}
                    {visibleCols.tracker && <th className="py-2 px-2">Tracker</th>}
                    {visibleCols.save_path && <th className="py-2 px-2">Save Path</th>}
                    {visibleCols.availability && <th className="py-2 px-2">Avail</th>}
                    <th className="py-2 px-2">Category / Tags</th>
                  </tr>
                </thead>
                <tbody>
                  {torrents.map((t) => {
                    const key = `${t.profile}:${t.hash}`
                    const isInspected = inspected?.profile === t.profile && inspected?.hash === t.hash
                    const py = compactRows ? 'py-1' : 'py-2'
                    return (
                      <tr
                        key={key}
                        onClick={() => setInspected({ profile: t.profile, hash: t.hash })}
                        onContextMenu={(e) => {
                          e.preventDefault()
                          setCtxMenu({ x: e.clientX, y: e.clientY, torrent: t })
                        }}
                        className={`border-b border-zinc-800/50 cursor-pointer transition ${
                          isInspected ? 'bg-emerald-500/10' : 'hover:bg-zinc-900/70'
                        }`}
                      >
                        <td className={`${py} pl-3 pr-2`} onClick={(e) => e.stopPropagation()}>
                          <input
                            type="checkbox"
                            checked={!!selected[key]}
                            onChange={(e) => setSelected((prev) => ({ ...prev, [key]: e.target.checked }))}
                            className="accent-emerald-500"
                          />
                        </td>
                        <td className={`${py} px-2 min-w-[200px] max-w-sm`}>
                          <div className="flex items-center gap-1.5">
                            {t.private && (
                              <span className="px-1 py-0.2 rounded bg-rose-500/15 border border-rose-500/30 text-rose-300 text-[9px] font-semibold">
                                PT
                              </span>
                            )}
                            {t.force_start && <Zap className="w-3 h-3 text-amber-400 shrink-0" />}
                            <span className="truncate font-medium text-zinc-100" title={t.name}>
                              {t.name}
                            </span>
                          </div>
                        </td>
                        <td className={`${py} px-2 font-mono text-zinc-400 whitespace-nowrap`}>{t.profile}</td>
                        <td className={`${py} px-2 font-mono whitespace-nowrap`}>{formatBytes(t.size)}</td>
                        <td className={`${py} px-2 min-w-[128px]`}>
                          <div className="flex items-center gap-2">
                            <div className="flex-1 min-w-[58px] h-2 bg-zinc-800 rounded-full overflow-hidden">
                              <div
                                className={`h-full transition-all ${t.progress >= 1 ? 'bg-emerald-500' : 'bg-sky-500'}`}
                                style={{ width: `${Math.round(t.progress * 100)}%` }}
                              />
                            </div>
                            <span className="font-mono text-[11px] w-11 text-right shrink-0">
                              {(t.progress * 100).toFixed(1)}%
                            </span>
                          </div>
                        </td>
                        <td className={`${py} px-2`}>
                          <span className={`px-1.5 py-0.5 rounded border text-[10px] ${stateBadgeColor(t.state)}`}>
                            {t.state}
                          </span>
                        </td>
                        <td className={`${py} px-2 font-mono text-sky-400 whitespace-nowrap`}>
                          {formatSpeed(t.download_speed)}
                        </td>
                        <td className={`${py} px-2 font-mono text-emerald-400 whitespace-nowrap`}>
                          {formatSpeed(t.upload_speed)}
                        </td>
                        <td className={`${py} px-2 font-mono`}>{t.ratio.toFixed(2)}</td>
                        <td className={`${py} px-2 font-mono text-zinc-400 whitespace-nowrap`}>{formatEta(t.eta)}</td>
                        {visibleCols.seeds && (
                          <td className={`${py} px-2 font-mono text-zinc-400 whitespace-nowrap`}>
                            {t.num_seeds}/{t.num_leeches}
                          </td>
                        )}
                        {visibleCols.downloaded && (
                          <td className={`${py} px-2 font-mono text-zinc-400 whitespace-nowrap`}>
                            {formatBytes(t.downloaded)}
                          </td>
                        )}
                        {visibleCols.uploaded && (
                          <td className={`${py} px-2 font-mono text-zinc-400 whitespace-nowrap`}>
                            {formatBytes(t.uploaded)}
                          </td>
                        )}
                        {visibleCols.tracker && (
                          <td className={`${py} px-2 font-mono text-zinc-400 max-w-36 truncate`}>
                            {extractTrackerHost(t.tracker)}
                          </td>
                        )}
                        {visibleCols.save_path && (
                          <td className={`${py} px-2 font-mono text-zinc-500 max-w-44 truncate`} title={t.save_path}>
                            {t.save_path}
                          </td>
                        )}
                        {visibleCols.availability && (
                          <td className={`${py} px-2 font-mono text-zinc-400`}>
                            {(t.availability || 0).toFixed(2)}
                          </td>
                        )}
                        <td className={`${py} px-2`}>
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
                      <td colSpan={17} className="py-16 text-center text-zinc-500">
                        <Activity className="w-6 h-6 mx-auto mb-2 opacity-40" />
                        No torrents match the current filter. Drop a <code>.torrent</code> file anywhere, press{' '}
                        <kbd className="px-1 py-0.5 rounded bg-zinc-800 text-zinc-300">a</kbd>, or open <strong>Search Hub</strong>.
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
              onPlayStream={(title, url) => setStreamModal({ title, url })}
            />
          </main>
        ) : page === 'search' ? (
          <SearchView
            profiles={profiles}
            onToast={showToast}
            onEnqueued={() => {
              setPage('transfers')
              refreshTorrents()
            }}
          />
        ) : page === 'rss' ? (
          <RssView profiles={profiles} onToast={showToast} />
        ) : page === 'automation' ? (
          <AutomationView profiles={profiles} onToast={showToast} />
        ) : page === 'tools' ? (
          <ToolsView onToast={showToast} />
        ) : page === 'profiles' ? (
          <ProfilesView profiles={profiles} routingRules={routingRules} onRefresh={refreshStatus} onToast={showToast} />
        ) : page === 'settings' ? (
          <SettingsView profiles={profiles} activeProfile={activeProfile} onToast={showToast} />
        ) : (
          <LogsView profiles={profiles} activeProfile={activeProfile} onToast={showToast} />
        )}
      </div>

      {/* Classic qBittorrent Bottom Status Bar */}
      <footer className="h-7 px-4 border-t border-zinc-800 bg-zinc-900/95 flex items-center justify-between gap-4 text-[11px] text-zinc-400 shrink-0 font-mono">
        <div className="flex items-center gap-4 truncate">
          <span className="flex items-center gap-1.5">
            <Wifi className={`w-3 h-3 ${sseLive ? 'text-emerald-400' : 'text-sky-400'}`} />
            {sseLive ? 'SSE Live' : 'Connected'}
          </span>
          <span>DHT: {totalDht} nodes</span>
          {primaryStats && primaryStats.free_space_bytes > 0 && (
            <span>Free: {formatBytes(primaryStats.free_space_bytes)}</span>
          )}
          <span className="hidden sm:inline">
            Active: {globalStats.active} / {globalStats.total}
          </span>
        </div>
        <div className="flex items-center gap-4 shrink-0">
          <button
            onClick={() =>
              setQuickPrompt({
                title: `Global Speed Limits (${targetTaxProfile})`,
                fields: [
                  {
                    key: 'dl',
                    label: 'Download Limit (B/s, 0 = unlimited)',
                    initial: String(primaryStats?.download_limit ?? 0),
                  },
                  {
                    key: 'up',
                    label: 'Upload Limit (B/s, 0 = unlimited)',
                    initial: String(primaryStats?.upload_limit ?? 0),
                  },
                ],
                submitLabel: 'Apply',
                onSubmit: async (v) => {
                  await api.setGlobalLimits(targetTaxProfile, Number(v.dl) || 0, Number(v.up) || 0)
                  showToast(`Updated global speed limits on ${targetTaxProfile}`)
                  refreshStatus()
                },
              })
            }
            className="hover:text-zinc-100 transition flex items-center gap-3"
            title="Click to configure global speed limits"
          >
            <span className="text-sky-400">
              ↓ {formatSpeed(globalStats.dl)}
              {primaryStats && primaryStats.download_limit > 0 ? ` [${formatSpeed(primaryStats.download_limit)}]` : ''}
            </span>
            <span className="text-emerald-400">
              ↑ {formatSpeed(globalStats.up)}
              {primaryStats && primaryStats.upload_limit > 0 ? ` [${formatSpeed(primaryStats.upload_limit)}]` : ''}
            </span>
          </button>
          <span className={altSpeedActive ? 'text-amber-300 font-semibold' : 'text-zinc-500'}>
            {altSpeedActive ? 'ALT-LIMIT' : 'NORMAL'}
          </span>
        </div>
      </footer>

      {/* Classic qBittorrent Right-Click Context Menu */}
      {ctxMenu && (
        <div
          style={{ left: Math.min(ctxMenu.x, window.innerWidth - 210), top: Math.min(ctxMenu.y, window.innerHeight - 360) }}
          onClick={(e) => e.stopPropagation()}
          className="fixed z-50 w-52 bg-zinc-900 border border-zinc-700 rounded-lg shadow-2xl py-1 text-xs text-zinc-200"
        >
          <CtxItem icon={Play} label="Start / Resume" onClick={() => { batchOp('start', {}, [ctxMenu.torrent]); setCtxMenu(null) }} />
          <CtxItem icon={Zap} label="Toggle Force Start" onClick={() => { batchOp('flags', { flags: { force_start: !ctxMenu.torrent.force_start } }, [ctxMenu.torrent]); setCtxMenu(null) }} />
          <CtxItem icon={Pause} label="Stop / Pause" onClick={() => { batchOp('stop', {}, [ctxMenu.torrent]); setCtxMenu(null) }} />
          <div className="my-1 border-t border-zinc-800" />
          <CtxItem icon={RefreshCw} label="Force Recheck" onClick={() => { batchOp('recheck', {}, [ctxMenu.torrent]); setCtxMenu(null) }} />
          <CtxItem icon={Radio} label="Force Reannounce" onClick={() => { batchOp('reannounce', {}, [ctxMenu.torrent]); setCtxMenu(null) }} />
          <CtxItem icon={ChevronsUp} label="Queue to Top" onClick={() => { batchOp('queue', { queue: 'top' }, [ctxMenu.torrent]); setCtxMenu(null) }} />
          <CtxItem icon={ChevronsDown} label="Queue to Bottom" onClick={() => { batchOp('queue', { queue: 'bottom' }, [ctxMenu.torrent]); setCtxMenu(null) }} />
          <div className="my-1 border-t border-zinc-800" />
          <CtxItem
            icon={FolderInput}
            label="Set Location..."
            onClick={() => {
              const t = ctxMenu.torrent
              setCtxMenu(null)
              setQuickPrompt({
                title: `Move "${t.name}"`,
                fields: [{ key: 'loc', label: 'New Save Path', initial: t.save_path }],
                submitLabel: 'Move',
                onSubmit: async (v) => {
                  if (v.loc?.trim()) await batchOp('location', { location: v.loc.trim() }, [t])
                },
              })
            }}
          />
          <CtxItem
            icon={Edit3}
            label="Rename Torrent..."
            onClick={() => {
              const t = ctxMenu.torrent
              setCtxMenu(null)
              setQuickPrompt({
                title: 'Rename Torrent',
                fields: [{ key: 'name', label: 'Display Name', initial: t.name }],
                submitLabel: 'Rename',
                onSubmit: async (v) => {
                  if (v.name?.trim()) {
                    await api.action(t.profile, { op: 'rename', hash: t.hash, name: v.name.trim() })
                    showToast('Renamed torrent')
                    refreshTorrents()
                  }
                },
              })
            }}
          />
          <CtxItem
            icon={Copy}
            label="Copy InfoHash"
            onClick={() => {
              navigator.clipboard?.writeText(ctxMenu.torrent.hash)
              showToast('Copied InfoHash')
              setCtxMenu(null)
            }}
          />
          <a
            href={`/api/v1/export/${encodeURIComponent(ctxMenu.torrent.profile)}/${encodeURIComponent(ctxMenu.torrent.hash)}`}
            onClick={() => setCtxMenu(null)}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-zinc-800"
          >
            <Download className="w-3.5 h-3.5 text-zinc-400" /> Export .torrent
          </a>
          <div className="my-1 border-t border-zinc-800" />
          <CtxItem
            icon={Trash2}
            label="Remove..."
            danger
            onClick={() => {
              const t = ctxMenu.torrent
              setCtxMenu(null)
              openDelete([t])
            }}
          />
        </div>
      )}

      {showAdd && (
        <AddTorrentModal
          profiles={profiles}
          initialFiles={droppedFiles}
          onClose={() => {
            setShowAdd(false)
            setDroppedFiles([])
          }}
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

      {streamModal && (
        <StreamPlayerModal
          title={streamModal.title}
          url={streamModal.url}
          onClose={() => setStreamModal(null)}
          onToast={showToast}
        />
      )}

      {quickPrompt && <QuickInputModal config={quickPrompt} onClose={() => setQuickPrompt(null)} />}

      {needsAuth && (
        <AuthTokenModal
          onSaved={() => {
            setNeedsAuth(false)
            refreshStatus()
            refreshTorrents()
          }}
        />
      )}

      {toast && (
        <div
          className={`fixed bottom-10 right-4 z-50 px-4 py-2.5 rounded-lg border text-xs shadow-xl ${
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

function CtxItem({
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
      className={`w-full flex items-center gap-2 px-3 py-1.5 text-left ${
        danger ? 'text-rose-400 hover:bg-rose-500/15' : 'hover:bg-zinc-800'
      }`}
    >
      <Icon className="w-3.5 h-3.5 opacity-80" />
      {label}
    </button>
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

function SpeedChart({ dl, up }: { dl: number[]; up: number[] }) {
  const w = 344
  const h = 104
  const max = Math.max(1024, ...dl, ...up)
  const line = (arr: number[]) =>
    arr
      .map((v, i) => `${(i / Math.max(1, arr.length - 1)) * w},${h - 6 - (v / max) * (h - 14)}`)
      .join(' ')
  const area = (arr: number[]) => `0,${h - 6} ${line(arr)} ${w},${h - 6}`
  return (
    <div className="bg-zinc-950 border border-zinc-800 rounded-lg p-2">
      <svg viewBox={`0 0 ${w} ${h}`} className="w-full h-24">
        <line x1="0" y1={h / 2} x2={w} y2={h / 2} stroke="#27272a" strokeDasharray="3 3" />
        <polygon fill="rgba(56,189,248,0.12)" points={area(dl)} />
        <polygon fill="rgba(52,211,153,0.12)" points={area(up)} />
        <polyline fill="none" stroke="#38bdf8" strokeWidth="2" points={line(dl)} />
        <polyline fill="none" stroke="#34d399" strokeWidth="2" points={line(up)} />
      </svg>
      <div className="flex justify-between text-[10px] font-mono text-zinc-500 mt-1">
        <span>-2m</span>
        <span className="flex gap-3">
          <span className="text-sky-400">● Download</span>
          <span className="text-emerald-400">● Upload</span>
        </span>
        <span>now</span>
      </div>
    </div>
  )
}
