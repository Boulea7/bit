export interface Torrent {
  profile: string
  backend_kind: string
  hash: string
  hash_v2?: string
  name: string
  state: string
  raw_state: string
  progress: number
  size: number
  total_size: number
  downloaded: number
  uploaded: number
  amount_left: number
  download_speed: number
  upload_speed: number
  ratio: number
  eta: number
  num_seeds: number
  num_leeches: number
  total_seeds: number
  total_leeches: number
  availability: number
  priority: number
  category: string
  tags: string[]
  save_path: string
  content_path: string
  tracker: string
  private: boolean
  sequential: boolean
  first_last_prio: boolean
  force_start: boolean
  super_seeding: boolean
  auto_tmm: boolean
  download_limit: number
  upload_limit: number
  ratio_limit: number
  seeding_time_limit: number
  seeding_time: number
  time_active: number
  added_at: number
  completed_at: number
  magnet_uri?: string
  comment?: string
  error?: string
}

export interface TorrentProperties {
  hash: string
  save_path: string
  creation_date: number
  piece_size: number
  pieces_have: number
  pieces_num: number
  comment: string
  created_by: string
  total_wasted: number
  total_uploaded: number
  total_downloaded: number
  up_limit: number
  dl_limit: number
  time_elapsed: number
  seeding_time: number
  nb_connections: number
  nb_connections_limit: number
  share_ratio: number
  addition_date: number
  completion_date: number
  is_private: boolean
}

export interface TorrentFile {
  index: number
  path: string
  size: number
  progress: number
  priority: number | string
  availability: number
}

export interface Tracker {
  url: string
  status: string
  tier: number
  num_peers: number
  num_seeds: number
  num_leeches: number
  num_downloaded: number
  message: string
}

export interface Peer {
  address: string
  port: number
  client: string
  country: string
  progress: number
  download_speed: number
  upload_speed: number
  downloaded: number
  uploaded: number
  flags: string
  connection: string
}

export interface WebSeed {
  url: string
}

export interface TorrentDetail {
  torrent: Torrent
  properties?: TorrentProperties
  files: TorrentFile[]
  trackers: Tracker[]
  peers: Peer[]
  piece_states: number[]
  piece_hashes?: string[]
  webseeds: WebSeed[]
  stream_url?: string
}

export interface ProfileConfig {
  kind: string
  url?: string
  username?: string
  password?: string
  token?: string
  save_path?: string
  data_dir?: string
  pt_whitelisted?: boolean | null
  timeout_sec?: number
  insecure_tls?: boolean
  description?: string
}

export interface RoutingRule {
  name: string
  private?: boolean | null
  tracker_domains?: string[]
  is_bdmv?: boolean | null
  min_size_bytes?: number
  category?: string
  target_profile: string
  save_path?: string
  assign_category?: string
  assign_tags?: string[]
  preallocate?: boolean | null
}

export interface IndexerConfig {
  name: string
  type: string
  url: string
  api_key?: string
  enabled: boolean
  private: boolean
}

export interface RssFeed {
  name: string
  url: string
  enabled: boolean
  profile?: string
  uid?: string
}

export interface RssRule {
  name: string
  enabled: boolean
  feeds: string[]
  must_contain: string
  must_not_contain: string
  use_regex: boolean
  episode_filter: string
  smart_filter: boolean
  min_size_bytes: number
  max_size_bytes: number
  freeleech_only: boolean
  assigned_category: string
  tags: string[]
  save_path: string
  target_profile: string
  add_paused: boolean
  ignore_days: number
}

export interface WatchFolderConfig {
  name: string
  dir: string
  target_profile?: string
  save_path?: string
  category?: string
  tags?: string[]
  paused: boolean
  delete_after_add: boolean
  enabled: boolean
}

export interface BandwidthSchedule {
  enabled: boolean
  start_hour: number
  start_minute: number
  end_hour: number
  end_minute: number
  days: number[]
  alt_download_limit: number
  alt_upload_limit: number
}

export interface RatioGroup {
  name: string
  enabled: boolean
  min_ratio: number
  max_ratio: number
  min_seeding_minutes: number
  max_seeding_minutes: number
  categories?: string[]
  tags?: string[]
  tracker_domains?: string[]
  action: string
}

export interface EventHook {
  name: string
  enabled: boolean
  event: string
  webhook_url?: string
  command?: string
}

export interface BlocklistConfig {
  enabled: boolean
  url?: string
  file_path?: string
  auto_update_hours: number
}

export interface BlocklistStatus {
  enabled: boolean
  entries: number
  updated_at: number
  source: string
  url: string
  file_path: string
  last_error?: string
}

export interface WatchScanReport {
  scanned_folders: number
  added: Array<{ folder: string; file: string; profile: string; hash: string; name: string; action: string }>
  skipped: number
  errors: string[]
}

export interface RatioGroupReport {
  dry_run: boolean
  evaluated_torrents: number
  actions: Array<{
    group: string
    profile: string
    hash: string
    name: string
    ratio: number
    seeding_minutes: number
    action: string
    applied: boolean
    skipped_reason?: string
  }>
  errors: string[]
}

export interface BitConfig {
  default_profile: string
  profiles: Record<string, ProfileConfig>
  routing_rules: RoutingRule[]
  indexers: IndexerConfig[]
  rss_feeds: RssFeed[]
  rss_rules: RssRule[]
  watch_folders: WatchFolderConfig[]
  bandwidth_schedule: BandwidthSchedule
  ratio_groups: RatioGroup[]
  hooks: EventHook[]
  blocklist: BlocklistConfig
  daemon: {
    listen_addr: string
    state_dir: string
    download_dir: string
    torrent_port: number
    rss_poll_minutes: number
  }
  safety: {
    enforce_pt_guard: boolean
    redact_passkeys: boolean
    require_delete_confirm: boolean
    protected_tags: string[]
  }
}

export interface TorrentMeta {
  format: string
  info_hash_v1: string
  info_hash_v2?: string
  name: string
  private: boolean
  source?: string
  announce?: string
  announce_list?: string[][]
  url_list?: string[]
  piece_length: number
  piece_count: number
  total_size: number
  files: Array<{ path: string; length: number }>
  file_count: number
  comment?: string
  created_by?: string
  creation_date?: number
  is_bdmv: boolean
  is_bdiso: boolean
  magnet_uri?: string
  contains_passkey: boolean
}

export interface TransferStats {
  profile: string
  backend_kind: string
  backend_version: string
  webapi_version: string
  download_speed: number
  upload_speed: number
  downloaded_total: number
  uploaded_total: number
  download_limit: number
  upload_limit: number
  alt_speed_enabled: boolean
  dht_nodes: number
  connection_status: string
  free_space_bytes: number
  active_torrents: number
  total_torrents: number
}

export interface ProfileHealth {
  name: string
  kind: string
  default: boolean
  pt_whitelisted: boolean
  reachable: boolean
  version?: string
  error?: string
  capabilities: Record<string, boolean>
  stats?: TransferStats
}

export interface Category {
  name: string
  save_path: string
}

export interface ReleaseInfo {
  clean_title?: string
  year?: number
  season?: number
  episode?: number
  complete?: boolean
  resolution?: string
  source?: string
  video_codec?: string
  hdr?: string[]
  audio?: string
  channels?: string
  group?: string
  editions?: string[]
  is_bdmv?: boolean
  is_bdiso?: boolean
  is_remux?: boolean
}

export interface SearchResult {
  search_result_id?: string
  title: string
  indexer: string
  source_type: string
  info_hash?: string
  magnet_uri?: string
  download_url?: string
  details_url?: string
  size: number
  seeders: number
  leechers: number
  freeleech: boolean
  private: boolean
  release?: ReleaseInfo
  score: number
  score_reasons?: string[]
}

export interface SearchPlugin {
  name: string
  full_name: string
  enabled: boolean
  url: string
  version: string
}

export interface DeletePreview {
  profile: string
  delete_files: boolean
  targets: Torrent[]
  protected?: string[]
  warnings?: string[]
}

export interface AuditIssue {
  severity: string
  code: string
  message: string
  hint?: string
}

export interface AuditReport {
  target: string
  passed: boolean
  pt_ready: boolean
  bd_compliant: boolean
  recommended_piece_bytes: number
  meta?: Record<string, unknown>
  issues: AuditIssue[]
}

export interface CrossSeedCandidate {
  source_profile: string
  source_hash: string
  name: string
  size: number
  save_path: string
  ready: boolean
  blockers?: string[]
  recommended_step: string
}

export interface WhitelistEntry {
  client: string
  backend_kind?: string
  tier: string
  peer_id_prefix: string
  user_agent_sample: string
  notes: string
  recommended_for: string
}

export interface LogEntry {
  id: number
  timestamp: number
  level: string
  message: string
}

export interface PeerLogEntry {
  id: number
  ip: string
  timestamp: number
  blocked: boolean
  reason: string
}
