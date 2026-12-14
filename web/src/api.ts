import type {
  AuditReport,
  Category,
  CrossSeedCandidate,
  DeletePreview,
  LogEntry,
  PeerLogEntry,
  ProfileHealth,
  SearchPlugin,
  SearchResult,
  Torrent,
  TorrentDetail,
  WhitelistEntry,
} from './types'

async function req<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, {
    headers: { 'Content-Type': 'application/json', ...(init?.headers || {}) },
    ...init,
  })
  const text = await res.text()
  const data = text ? JSON.parse(text) : {}
  if (!res.ok) {
    const msg = data?.message || data?.error || `HTTP ${res.status}`
    const hint = data?.hint ? ` (${data.hint})` : ''
    throw new Error(`${msg}${hint}`)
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
      routing_rules: Array<Record<string, unknown>>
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
    req<{ profile: string; hash: string; name: string; routed_by: string; warnings?: string[] }>('/api/v1/torrents', {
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

  getLogs: (profile: string, limit = 100) =>
    req<{ main: LogEntry[]; peers: PeerLogEntry[] }>(`/api/v1/logs/${encodeURIComponent(profile)}?limit=${limit}`),

  search: (payload: Record<string, unknown>) =>
    req<{ query: string; total: number; results: SearchResult[]; errors?: Record<string, string> }>('/api/v1/search', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  listSearchPlugins: (profile: string) =>
    req<SearchPlugin[]>(`/api/v1/search/plugins/${encodeURIComponent(profile)}`),

  listRss: () =>
    req<{ feeds: Array<Record<string, unknown>>; rules: Array<Record<string, unknown>> }>('/api/v1/rss'),

  runRss: (dry_run: boolean) =>
    req<Array<Record<string, unknown>>>('/api/v1/rss/run', {
      method: 'POST',
      body: JSON.stringify({ dry_run }),
    }),

  metaAudit: (target: string) =>
    req<AuditReport>('/api/v1/meta/audit', {
      method: 'POST',
      body: JSON.stringify({ target }),
    }),

  metaCreate: (payload: Record<string, unknown>) =>
    req<{ output_path: string; meta: Record<string, unknown> }>('/api/v1/meta/create', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  crossSeedPlan: (profile = 'all') =>
    req<CrossSeedCandidate[]>(`/api/v1/cross-seed/plan?profile=${encodeURIComponent(profile)}`),

  whitelist: (query = '') =>
    req<WhitelistEntry[]>(`/api/v1/whitelist?q=${encodeURIComponent(query)}`),
}
