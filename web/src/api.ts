import type {
  AuditReport,
  BandwidthSchedule,
  BitConfig,
  BlocklistConfig,
  BlocklistStatus,
  Category,
  CrossSeedCandidate,
  DeletePreview,
  EventHook,
  IndexerConfig,
  LogEntry,
  PeerLogEntry,
  ProfileConfig,
  ProfileHealth,
  RatioGroup,
  RatioGroupReport,
  RoutingRule,
  RssFeed,
  RssRule,
  SearchPlugin,
  SearchResult,
  Torrent,
  TorrentDetail,
  TorrentMeta,
  WatchFolderConfig,
  WatchScanReport,
  WhitelistEntry,
} from './types'

const TOKEN_KEY = 'bit_auth_token'

export function getAuthToken(): string {
  try {
    return localStorage.getItem(TOKEN_KEY) || ''
  } catch {
    return ''
  }
}

export function setAuthToken(tok: string): void {
  try {
    if (tok.trim()) localStorage.setItem(TOKEN_KEY, tok.trim())
    else localStorage.removeItem(TOKEN_KEY)
  } catch {
    // ignore storage restriction
  }
}

export class ApiError extends Error {
  status: number
  code?: string
  constructor(message: string, status: number, code?: string) {
    super(message)
    this.status = status
    this.code = code
  }
}

async function req<T>(url: string, init?: RequestInit): Promise<T> {
  const token = getAuthToken()
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
    ...((init?.headers as Record<string, string>) || {}),
  }
  if (token) headers['Authorization'] = `Bearer ${token}`

  const res = await fetch(url, { ...init, headers })
  const text = await res.text()
  let data: Record<string, unknown> = {}
  try {
    data = text ? JSON.parse(text) : {}
  } catch {
    data = { message: text }
  }
  if (!res.ok) {
    const msg = String(data?.message || data?.error || `HTTP ${res.status}`)
    const hint = data?.hint ? ` (${String(data.hint)})` : ''
    throw new ApiError(`${msg}${hint}`, res.status, data?.code ? String(data.code) : undefined)
  }
  return data as T
}

export const api = {
  status: () =>
    req<{
      total_download_speed: number
      total_upload_speed: number
      active_torrents: number
      total_torrents: number
      profiles: ProfileHealth[]
      routing_rules: RoutingRule[]
    }>('/api/v1/status'),

  listTorrents: (params: Record<string, string | number | boolean | undefined>) => {
    const q = new URLSearchParams()
    Object.entries(params).forEach(([k, v]) => {
      if (v !== undefined && v !== '' && v !== false) q.set(k, String(v))
    })
    return req<{ torrents: Torrent[]; errors?: Record<string, string> }>(`/api/v1/torrents?${q.toString()}`)
  },

  torrentDetail: (profile: string, hash: string) =>
    req<TorrentDetail>(`/api/v1/torrents/${encodeURIComponent(profile)}/${encodeURIComponent(hash)}`),

  addTorrent: (payload: Record<string, unknown>) =>
    req<{
      batch?: boolean
      added?: number
      results?: Array<{ profile: string; hash: string; name: string; routed_by: string }>
      errors?: Array<{ source: string; error: string }>
      profile?: string
      hash?: string
      name?: string
      routed_by?: string
      warnings?: string[]
    }>('/api/v1/torrents', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  action: (profile: string, payload: Record<string, unknown>) =>
    req<{ ok: boolean }>(`/api/v1/action/${encodeURIComponent(profile)}`, {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  previewDelete: (profile: string, hashes: string[], deleteFiles: boolean) =>
    req<DeletePreview>('/api/v1/torrents/delete-preview', {
      method: 'POST',
      body: JSON.stringify({ profile, hashes, delete_files: deleteFiles }),
    }),

  removeTorrents: (profile: string, hashes: string[], deleteFiles: boolean, confirm: boolean) =>
    req<{ ok: boolean }>('/api/v1/torrents/delete', {
      method: 'POST',
      body: JSON.stringify({ profile, hashes, delete_files: deleteFiles, confirm }),
    }),

  listCategories: (profile: string) => req<Category[]>(`/api/v1/categories/${encodeURIComponent(profile)}`),
  createCategory: (profile: string, name: string, save_path: string) =>
    api.action(profile, { op: 'create_category', name, save_path }),
  editCategory: (profile: string, name: string, save_path: string) =>
    api.action(profile, { op: 'edit_category', name, save_path }),
  removeCategories: (profile: string, names: string[]) =>
    api.action(profile, { op: 'remove_categories', names }),

  listTags: (profile: string) => req<string[]>(`/api/v1/tags/${encodeURIComponent(profile)}`),
  createTags: (profile: string, tags: string[]) => api.action(profile, { op: 'create_tags', tags }),
  deleteTags: (profile: string, tags: string[]) => api.action(profile, { op: 'delete_tags', tags }),

  toggleAltSpeed: (profile: string) =>
    req<{ alt_speed_enabled: boolean }>(`/api/v1/alt-speed/${encodeURIComponent(profile)}`, { method: 'POST' }),

  setGlobalLimits: (profile: string, download_limit?: number, upload_limit?: number) =>
    api.action(profile, { op: 'global_limits', global_limits: { download_limit, upload_limit } }),

  getPreferences: (profile: string) =>
    req<Record<string, unknown>>(`/api/v1/preferences/${encodeURIComponent(profile)}`),

  setPreferences: (profile: string, prefs: Record<string, unknown>) =>
    req<{ ok: boolean }>(`/api/v1/preferences/${encodeURIComponent(profile)}`, {
      method: 'POST',
      body: JSON.stringify(prefs),
    }),

  getLogs: (profile: string, limit = 150) =>
    req<{ main: LogEntry[]; peers: PeerLogEntry[] }>(`/api/v1/logs/${encodeURIComponent(profile)}?limit=${limit}`),

  // Search & Plugins
  search: (payload: Record<string, unknown>) =>
    req<{ query: string; total: number; results: SearchResult[]; errors?: Record<string, string> }>('/api/v1/search', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  listSearchPlugins: (profile: string) =>
    req<SearchPlugin[]>(`/api/v1/search/plugins/${encodeURIComponent(profile)}`),

  searchPluginAction: (profile: string, payload: Record<string, unknown>) =>
    req<{ ok: boolean }>(`/api/v1/search/plugins/${encodeURIComponent(profile)}/action`, {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  // RSS (Local + Remote qBittorrent)
  listRss: () => req<{ feeds: RssFeed[]; rules: RssRule[] }>('/api/v1/rss'),
  runRss: (dry_run: boolean) =>
    req<Array<Record<string, unknown>>>('/api/v1/rss/run', {
      method: 'POST',
      body: JSON.stringify({ dry_run }),
    }),
  upsertRssFeed: (feed: RssFeed) =>
    req<{ ok: boolean }>('/api/v1/rss/feeds', { method: 'POST', body: JSON.stringify(feed) }),
  deleteRssFeed: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/rss/feeds/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  upsertRssRule: (rule: RssRule) =>
    req<{ ok: boolean }>('/api/v1/rss/rules', { method: 'POST', body: JSON.stringify(rule) }),
  deleteRssRule: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/rss/rules/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  listRemoteRss: (profile: string) =>
    req<{ feeds: RssFeed[]; rules: RssRule[] }>(`/api/v1/rss/remote/${encodeURIComponent(profile)}`),
  remoteRssAction: (profile: string, payload: Record<string, unknown>) =>
    req<{ ok: boolean }>(`/api/v1/rss/remote/${encodeURIComponent(profile)}/action`, {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  // Live Config / Profiles / Routing Rules / Indexers
  getConfig: () => req<BitConfig>('/api/v1/config'),
  upsertProfile: (name: string, profile: ProfileConfig) =>
    req<{ ok: boolean }>('/api/v1/profiles', { method: 'POST', body: JSON.stringify({ name, ...profile }) }),
  deleteProfile: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/profiles/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  setDefaultProfile: (name: string) =>
    req<{ ok: boolean }>('/api/v1/profiles/default', { method: 'POST', body: JSON.stringify({ name }) }),
  upsertRoutingRule: (rule: RoutingRule) =>
    req<{ ok: boolean }>('/api/v1/routing-rules', { method: 'POST', body: JSON.stringify(rule) }),
  deleteRoutingRule: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/routing-rules/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  upsertIndexer: (indexer: IndexerConfig) =>
    req<{ ok: boolean }>('/api/v1/indexers', { method: 'POST', body: JSON.stringify(indexer) }),
  deleteIndexer: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/indexers/${encodeURIComponent(name)}`, { method: 'DELETE' }),

  // Multi-Client Automation (Watch Folders, Schedule, Ratio Groups, Hooks, IP Blocklist, Presets)
  upsertWatchFolder: (wf: WatchFolderConfig) =>
    req<{ ok: boolean }>('/api/v1/watch-folders', { method: 'POST', body: JSON.stringify(wf) }),
  deleteWatchFolder: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/watch-folders/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  scanWatchFolders: () => req<WatchScanReport>('/api/v1/watch-folders/scan', { method: 'POST' }),

  setSchedule: (sched: BandwidthSchedule) =>
    req<{ ok: boolean }>('/api/v1/schedule', { method: 'POST', body: JSON.stringify(sched) }),
  syncSchedule: () =>
    req<{ enabled: boolean; active_window: boolean; changed: boolean; alt_speed_enabled: boolean }>(
      '/api/v1/schedule/sync',
      { method: 'POST' },
    ),

  upsertRatioGroup: (rg: RatioGroup) =>
    req<{ ok: boolean }>('/api/v1/ratio-groups', { method: 'POST', body: JSON.stringify(rg) }),
  deleteRatioGroup: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/ratio-groups/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  runRatioGroups: (dry_run: boolean) =>
    req<RatioGroupReport>('/api/v1/ratio-groups/run', {
      method: 'POST',
      body: JSON.stringify({ dry_run }),
    }),

  upsertHook: (hook: EventHook) =>
    req<{ ok: boolean }>('/api/v1/hooks', { method: 'POST', body: JSON.stringify(hook) }),
  deleteHook: (name: string) =>
    req<{ ok: boolean }>(`/api/v1/hooks/${encodeURIComponent(name)}`, { method: 'DELETE' }),

  getBlocklist: () => req<BlocklistStatus>('/api/v1/blocklist'),
  setBlocklist: (bl: BlocklistConfig) =>
    req<BlocklistStatus>('/api/v1/blocklist', { method: 'POST', body: JSON.stringify(bl) }),
  reloadBlocklist: () => req<BlocklistStatus>('/api/v1/blocklist/reload', { method: 'POST' }),
  checkBlocklist: (ip: string) =>
    req<{ ip: string; blocked: boolean }>('/api/v1/blocklist/check', {
      method: 'POST',
      body: JSON.stringify({ ip }),
    }),

  applyPreset: (profile: string, preset: string) =>
    req<{ ok: boolean; preset: string; applied: Record<string, unknown> }>(
      `/api/v1/presets/${encodeURIComponent(profile)}`,
      { method: 'POST', body: JSON.stringify({ preset }) },
    ),

  // PT / BD Meta & Cross-Seed
  metaInspect: (payload: { target?: string; torrent_base64?: string }) =>
    req<TorrentMeta>('/api/v1/meta/inspect', { method: 'POST', body: JSON.stringify(payload) }),
  metaAudit: (target: string) =>
    req<AuditReport>('/api/v1/meta/audit', { method: 'POST', body: JSON.stringify({ target }) }),
  metaCreate: (payload: Record<string, unknown>) =>
    req<{ output_path: string; meta: TorrentMeta }>('/api/v1/meta/create', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  crossSeedPlan: (profile = 'all') =>
    req<CrossSeedCandidate[]>(`/api/v1/cross-seed/plan?profile=${encodeURIComponent(profile)}`),
  whitelist: (query = '') =>
    req<WhitelistEntry[]>(`/api/v1/whitelist?q=${encodeURIComponent(query)}`),
}
