import { useEffect, useState } from 'react'
import {
  CheckCircle2,
  Database,
  Plus,
  RefreshCw,
  Route,
  Save,
  ShieldX,
  Star,
  Terminal,
  Trash2,
} from 'lucide-react'
import { api } from '../api'
import { formatTime } from '../format'
import { Badge } from './Views'
import type { BitConfig, LogEntry, PeerLogEntry, ProfileHealth, RoutingRule } from '../types'

interface ToastFn {
  (msg: string, isErr?: boolean): void
}

export function ProfilesView({
  profiles,
  routingRules,
  onRefresh,
  onToast,
}: {
  profiles: ProfileHealth[]
  routingRules: RoutingRule[]
  onRefresh: () => void
  onToast: ToastFn
}) {
  const [cfg, setCfg] = useState<BitConfig | null>(null)
  // Profile editor state
  const [pName, setPName] = useState('')
  const [pKind, setPKind] = useState('qbittorrent')
  const [pUrl, setPUrl] = useState('')
  const [pUser, setPUser] = useState('')
  const [pPass, setPPass] = useState('')
  const [pToken, setPToken] = useState('')
  const [pSave, setPSave] = useState('')

  // Indexer editor state
  const [iName, setIName] = useState('')
  const [iType, setIType] = useState('prowlarr')
  const [iUrl, setIUrl] = useState('')
  const [iKey, setIKey] = useState('')
  const [iPriv, setIPriv] = useState(true)

  // Routing rule editor state
  const [rName, setRName] = useState('')
  const [rTarget, setRTarget] = useState('')
  const [rPriv, setRPriv] = useState<'any' | 'true' | 'false'>('true')
  const [rBdmv, setRBdmv] = useState<'any' | 'true' | 'false'>('any')
  const [rDomains, setRDomains] = useState('')
  const [rCat, setRCat] = useState('')
  const [rTags, setRTags] = useState('')

  const loadConfig = () => {
    api.getConfig().then(setCfg).catch(() => {})
  }
  useEffect(loadConfig, [])

  const saveProfile = async () => {
    if (!pName.trim()) return
    try {
      await api.upsertProfile(pName.trim(), {
        kind: pKind,
        url: pUrl.trim(),
        username: pUser.trim(),
        password: pPass,
        token: pToken,
        save_path: pSave.trim(),
      })
      onToast(`Saved profile "${pName.trim()}"`)
      setPName('')
      setPUrl('')
      setPUser('')
      setPPass('')
      setPToken('')
      setPSave('')
      onRefresh()
      loadConfig()
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  const saveIndexer = async () => {
    if (!iName.trim() || !iUrl.trim()) return
    try {
      await api.upsertIndexer({
        name: iName.trim(),
        type: iType,
        url: iUrl.trim(),
        api_key: iKey.trim(),
        enabled: true,
        private: iPriv,
      })
      onToast(`Saved indexer "${iName.trim()}"`)
      setIName('')
      setIUrl('')
      setIKey('')
      loadConfig()
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  const saveRule = async () => {
    if (!rName.trim() || !rTarget.trim()) return
    try {
      await api.upsertRoutingRule({
        name: rName.trim(),
        target_profile: rTarget.trim(),
        private: rPriv === 'any' ? null : rPriv === 'true',
        is_bdmv: rBdmv === 'any' ? null : rBdmv === 'true',
        tracker_domains: rDomains.split(',').map((s) => s.trim()).filter(Boolean),
        assign_category: rCat.trim(),
        assign_tags: rTags.split(',').map((s) => s.trim()).filter(Boolean),
      })
      onToast(`Saved routing rule "${rName.trim()}"`)
      setRName('')
      setRDomains('')
      setRCat('')
      setRTags('')
      onRefresh()
      loadConfig()
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  return (
    <div className="p-5 space-y-5 overflow-auto flex-1 text-xs">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold">Multi-Backend Profiles, Indexers, Routing Rules &amp; Doctor</h2>
        <button
          onClick={() => {
            onRefresh()
            loadConfig()
          }}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700"
        >
          <RefreshCw className="w-3.5 h-3.5" /> Run Doctor
        </button>
      </div>

      {/* Live Health Cards */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        {profiles.map((p) => (
          <div key={p.name} className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                {p.reachable ? (
                  <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                ) : (
                  <ShieldX className="w-4 h-4 text-rose-400 shrink-0" />
                )}
                <span className="text-sm font-semibold text-zinc-100 truncate">{p.name}</span>
                <Badge text={p.kind} tone="zinc" />
                {p.default && <Badge text="DEFAULT" tone="sky" />}
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                <Badge text={p.pt_whitelisted ? 'PT SAFE' : 'PUBLIC'} tone={p.pt_whitelisted ? 'emerald' : 'amber'} />
                {!p.default && (
                  <button
                    onClick={async () => {
                      await api.setDefaultProfile(p.name)
                      onToast(`Default profile set to ${p.name}`)
                      onRefresh()
                    }}
                    title="Set as Default"
                    className="p-1 text-zinc-500 hover:text-sky-400"
                  >
                    <Star className="w-3.5 h-3.5" />
                  </button>
                )}
                {p.name !== 'native' && (
                  <button
                    onClick={async () => {
                      await api.deleteProfile(p.name)
                      onToast(`Removed profile ${p.name}`)
                      onRefresh()
                      loadConfig()
                    }}
                    title="Delete Profile"
                    className="p-1 text-zinc-500 hover:text-rose-400"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>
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

      {/* Add / Edit External Client Profile */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
        <div className="font-semibold text-zinc-200 flex items-center gap-2">
          <Plus className="w-4 h-4 text-emerald-400" /> Add / Update Client Profile (Persisted to config.yaml)
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
          <input value={pName} onChange={(e) => setPName(e.target.value)} placeholder="Profile name (e.g. pt-qb)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
          <select value={pKind} onChange={(e) => setPKind(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
            <option value="qbittorrent">qBittorrent (v4/v5, PT-Safe)</option>
            <option value="transmission">Transmission (RPC, PT-Safe)</option>
            <option value="deluge">Deluge (Web JSON-RPC, PT-Safe)</option>
            <option value="rtorrent">rTorrent (XML-RPC, PT-Safe)</option>
            <option value="biglybt">BiglyBT (XMWebUI RPC)</option>
            <option value="rqbit">rqbit (REST, Public)</option>
            <option value="aria2">aria2 (JSON-RPC, Public)</option>
          </select>
          <input value={pUrl} onChange={(e) => setPUrl(e.target.value)} placeholder="http://127.0.0.1:8080" className="sm:col-span-2 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
          <input value={pUser} onChange={(e) => setPUser(e.target.value)} placeholder="Username (optional)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
          <input type="password" value={pPass} onChange={(e) => setPPass(e.target.value)} placeholder="Password (optional)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
          <input type="password" value={pToken} onChange={(e) => setPToken(e.target.value)} placeholder="Bearer / RPC Secret (optional)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
          <input value={pSave} onChange={(e) => setPSave(e.target.value)} placeholder="Default save path" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
        </div>
        <button onClick={saveProfile} className="px-3.5 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium">
          Save Profile
        </button>
      </div>

      {/* Smart Routing Rules CRUD */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
        <div className="font-semibold text-zinc-200 flex items-center gap-2">
          <Route className="w-4 h-4 text-sky-400" /> Smart PT / BDMV Routing Rules ({routingRules.length})
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
          <input value={rName} onChange={(e) => setRName(e.target.value)} placeholder="Rule name (e.g. bdmv-nas)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
          <select value={rTarget} onChange={(e) => setRTarget(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
            <option value="">Target Profile...</option>
            {profiles.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name} ({p.kind})
              </option>
            ))}
          </select>
          <select value={rPriv} onChange={(e) => setRPriv(e.target.value as 'any' | 'true' | 'false')} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
            <option value="true">Match Private (PT) Only</option>
            <option value="false">Match Public Only</option>
            <option value="any">Match Both PT &amp; Public</option>
          </select>
          <select value={rBdmv} onChange={(e) => setRBdmv(e.target.value as 'any' | 'true' | 'false')} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
            <option value="any">Any Content Type</option>
            <option value="true">BDMV / BD ISO Only</option>
            <option value="false">Non-BDMV Only</option>
          </select>
          <input value={rDomains} onChange={(e) => setRDomains(e.target.value)} placeholder="Tracker domains CSV (optional)" className="sm:col-span-2 bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
          <input value={rCat} onChange={(e) => setRCat(e.target.value)} placeholder="Assign category" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
          <input value={rTags} onChange={(e) => setRTags(e.target.value)} placeholder="Assign tags CSV" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
        </div>
        <button onClick={saveRule} className="px-3.5 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-500 text-white font-medium">
          Add Routing Rule
        </button>
        <div className="space-y-1.5">
          {routingRules.map((r) => (
            <div key={r.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-center justify-between gap-2">
              <div className="font-mono text-[11px] text-zinc-300">
                <span className="font-semibold text-zinc-100">{r.name}</span> → <span className="text-emerald-400">{r.target_profile}</span>
                {r.private !== null && r.private !== undefined && ` | private=${String(r.private)}`}
                {r.is_bdmv ? ' | BDMV/BDISO' : ''}
                {r.assign_category ? ` | cat=${r.assign_category}` : ''}
              </div>
              <button
                onClick={async () => {
                  await api.deleteRoutingRule(r.name)
                  onToast(`Deleted rule ${r.name}`)
                  onRefresh()
                  loadConfig()
                }}
                className="p-1 text-zinc-500 hover:text-rose-400"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          ))}
        </div>
      </div>

      {/* Indexers CRUD */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-3">
        <div className="font-semibold text-zinc-200 flex items-center gap-2">
          <Database className="w-4 h-4 text-violet-400" /> Search Indexers ({cfg?.indexers.length ?? 0})
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
          <input value={iName} onChange={(e) => setIName(e.target.value)} placeholder="Indexer name (e.g. prowlarr)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
          <select value={iType} onChange={(e) => setIType(e.target.value)} className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5">
            <option value="prowlarr">Prowlarr v1 API</option>
            <option value="torznab">Torznab / Jackett</option>
            <option value="torrentcsv">TorrentCSV (Public)</option>
            <option value="bitmagnet">Bitmagnet GraphQL</option>
            <option value="nyaa">Nyaa RSS</option>
          </select>
          <input value={iUrl} onChange={(e) => setIUrl(e.target.value)} placeholder="http://127.0.0.1:9696" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono" />
          <input type="password" value={iKey} onChange={(e) => setIKey(e.target.value)} placeholder="API Key (stored locally)" className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5" />
        </div>
        <div className="flex items-center justify-between">
          <label className="flex items-center gap-1.5 cursor-pointer text-zinc-300">
            <input type="checkbox" checked={iPriv} onChange={(e) => setIPriv(e.target.checked)} className="accent-emerald-500" /> Private Tracker Indexer
          </label>
          <button onClick={saveIndexer} className="px-3.5 py-1.5 rounded-lg bg-violet-600 hover:bg-violet-500 text-white font-medium">
            Save Indexer
          </button>
        </div>
        <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
          {(cfg?.indexers || []).map((idx) => (
            <div key={idx.name} className="p-2.5 rounded bg-zinc-950 border border-zinc-800 flex items-center justify-between gap-2">
              <div className="min-w-0">
                <div className="flex items-center gap-1.5">
                  <span className="font-medium text-zinc-200">{idx.name}</span>
                  <Badge text={idx.type} tone="zinc" />
                  <Badge text={idx.private ? 'PT' : 'PUB'} tone={idx.private ? 'rose' : 'emerald'} />
                </div>
                <div className="font-mono text-[11px] text-zinc-500 truncate">{idx.url}</div>
              </div>
              <button
                onClick={async () => {
                  await api.deleteIndexer(idx.name)
                  onToast(`Deleted indexer ${idx.name}`)
                  loadConfig()
                }}
                className="p-1 text-zinc-500 hover:text-rose-400 shrink-0"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          ))}
        </div>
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
  const defaultProf = profiles.find((p) => p.default)?.name || profiles[0]?.name || 'native'
  const [target, setTarget] = useState(activeProfile === 'all' ? defaultProf : activeProfile)
  const [tab, setTab] = useState<'speed' | 'downloads' | 'bt' | 'json'>('speed')
  const [prefs, setPrefs] = useState<Record<string, unknown>>({})
  const [rawJson, setRawJson] = useState('{}')

  const load = (p: string) => {
    api
      .getPreferences(p)
      .then((res) => {
        setPrefs(res)
        setRawJson(JSON.stringify(res, null, 2))
      })
      .catch((e) => onToast((e as Error).message, true))
  }

  useEffect(() => {
    if (target) load(target)
  }, [target])

  const patchPrefs = async (patch: Record<string, unknown>, msg = `Saved preferences on ${target}`) => {
    try {
      await api.setPreferences(target, patch)
      onToast(msg)
      load(target)
    } catch (e) {
      onToast((e as Error).message, true)
    }
  }

  const field = (k: string) => String(prefs[k] ?? '')
  const setField = (k: string, val: unknown) => {
    const next = { ...prefs, [k]: val }
    setPrefs(next)
    setRawJson(JSON.stringify(next, null, 2))
  }

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-3">
          <h2 className="text-sm font-semibold">1:1 Client Preferences</h2>
          <div className="flex rounded-lg border border-zinc-800 bg-zinc-900 p-0.5">
            {(
              [
                ['speed', 'Speed & Alt-Speed'],
                ['downloads', 'Downloads & Paths'],
                ['bt', 'BitTorrent & Limits'],
                ['json', 'Raw JSON'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                onClick={() => setTab(id)}
                className={`px-2.5 py-1 rounded-md ${tab === id ? 'bg-emerald-500/20 text-emerald-300' : 'text-zinc-400'}`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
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

      {/* One-Click Multi-Client Tuning Presets */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2.5">
        <div className="flex items-center justify-between">
          <span className="font-semibold text-zinc-200">Quick Performance &amp; Tuning Presets ({target})</span>
          <span className="text-[11px] text-zinc-500">Applies curated connection, queue &amp; discovery settings</span>
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
          {(
            [
              ['balanced', 'Balanced Desktop', '300 peers · DHT/PEX on · unlimited'],
              ['seedbox_racing', 'Seedbox Racing (PT)', '1200 peers · DHT/PEX/LSD off · high slots'],
              ['nas_archival', 'NAS Archival', '150 peers · preallocate on · gentle caps'],
              ['public_streaming', 'Public Streaming', '400 peers · DHT/PEX/LSD on · low latency'],
            ] as const
          ).map(([id, title, desc]) => (
            <button
              key={id}
              onClick={async () => {
                try {
                  await api.applyPreset(target, id)
                  onToast(`Applied "${title}" preset to ${target}`)
                  load(target)
                } catch (e) {
                  onToast((e as Error).message, true)
                }
              }}
              className="text-left p-2.5 rounded-lg bg-zinc-950 border border-zinc-800 hover:border-emerald-500/50 transition"
            >
              <div className="font-medium text-zinc-100">{title}</div>
              <div className="text-[11px] text-zinc-500 mt-0.5">{desc}</div>
            </button>
          ))}
        </div>
      </div>

      {tab === 'speed' ? (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-4">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
            <div>
              <label className="block text-zinc-400 mb-1">Global Download Limit (B/s, 0=unlimited)</label>
              <input
                value={field('dl_limit')}
                onChange={(e) => setField('dl_limit', Number(e.target.value) || 0)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Global Upload Limit (B/s, 0=unlimited)</label>
              <input
                value={field('up_limit')}
                onChange={(e) => setField('up_limit', Number(e.target.value) || 0)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Alternative Download Limit (B/s)</label>
              <input
                value={field('alt_dl_limit')}
                onChange={(e) => setField('alt_dl_limit', Number(e.target.value) || 0)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Alternative Upload Limit (B/s)</label>
              <input
                value={field('alt_up_limit')}
                onChange={(e) => setField('alt_up_limit', Number(e.target.value) || 0)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
          </div>
          <button
            onClick={() =>
              patchPrefs({
                dl_limit: Number(prefs.dl_limit) || 0,
                up_limit: Number(prefs.up_limit) || 0,
                alt_dl_limit: Number(prefs.alt_dl_limit) || 0,
                alt_up_limit: Number(prefs.alt_up_limit) || 0,
              })
            }
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            <Save className="w-3.5 h-3.5" /> Apply Speed Settings
          </button>
        </div>
      ) : tab === 'downloads' ? (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-4">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
            <div>
              <label className="block text-zinc-400 mb-1">Default Save Path</label>
              <input
                value={field('save_path')}
                onChange={(e) => setField('save_path', e.target.value)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Incomplete Temp Path</label>
              <input
                value={field('temp_path')}
                onChange={(e) => setField('temp_path', e.target.value)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
          </div>
          <div className="flex flex-wrap gap-4">
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                checked={Boolean(prefs.preallocate_all)}
                onChange={(e) => setField('preallocate_all', e.target.checked)}
                className="accent-emerald-500"
              />
              Pre-allocate disk space for all files (Recommended for BDMV/HDD)
            </label>
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                checked={Boolean(prefs.auto_tmm_enabled)}
                onChange={(e) => setField('auto_tmm_enabled', e.target.checked)}
                className="accent-emerald-500"
              />
              Default Automatic Torrent Management (Auto-TMM)
            </label>
          </div>
          <button
            onClick={() =>
              patchPrefs({
                save_path: prefs.save_path,
                temp_path: prefs.temp_path,
                preallocate_all: Boolean(prefs.preallocate_all),
                auto_tmm_enabled: Boolean(prefs.auto_tmm_enabled),
              })
            }
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            <Save className="w-3.5 h-3.5" /> Save Download Settings
          </button>
        </div>
      ) : tab === 'bt' ? (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-4">
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-4">
            <div>
              <label className="block text-zinc-400 mb-1">Listening Port</label>
              <input
                value={field('listen_port')}
                onChange={(e) => setField('listen_port', Number(e.target.value) || 0)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Max Active Downloads</label>
              <input
                value={field('max_active_downloads')}
                onChange={(e) => setField('max_active_downloads', Number(e.target.value) || 0)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
            <div>
              <label className="block text-zinc-400 mb-1">Max Active Uploads</label>
              <input
                value={field('max_active_uploads')}
                onChange={(e) => setField('max_active_uploads', Number(e.target.value) || 0)}
                className="w-full bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 font-mono"
              />
            </div>
          </div>
          <div className="p-3 rounded bg-emerald-500/10 border border-emerald-500/30 text-emerald-200">
            BEP 27 PT Compliance Guard: <strong>{String(prefs.enforce_pt_guard ?? true)}</strong> — PeerID spoofing is permanently disabled across all engines.
          </div>
          <button
            onClick={() =>
              patchPrefs({
                listen_port: Number(prefs.listen_port) || 42069,
                max_active_downloads: Number(prefs.max_active_downloads) || 5,
                max_active_uploads: Number(prefs.max_active_uploads) || 5,
              })
            }
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white font-medium"
          >
            <Save className="w-3.5 h-3.5" /> Save BitTorrent Settings
          </button>
        </div>
      ) : (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-4 space-y-2">
          <div className="flex items-center justify-between">
            <span className="font-medium text-zinc-200">Raw Backend Preferences JSON ({target})</span>
            <button
              onClick={() => {
                try {
                  patchPrefs(JSON.parse(rawJson))
                } catch (e) {
                  onToast((e as Error).message, true)
                }
              }}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white"
            >
              <Save className="w-3.5 h-3.5" /> Save Raw JSON
            </button>
          </div>
          <textarea
            rows={18}
            value={rawJson}
            onChange={(e) => setRawJson(e.target.value)}
            className="w-full bg-zinc-950 border border-zinc-800 rounded-lg p-3 font-mono text-[11px] focus:outline-none focus:border-emerald-500"
          />
        </div>
      )}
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
  const defaultProf = profiles.find((p) => p.default)?.name || profiles[0]?.name || 'native'
  const [target, setTarget] = useState(activeProfile === 'all' ? defaultProf : activeProfile)
  const [levelFilter, setLevelFilter] = useState('all')
  const [textFilter, setTextFilter] = useState('')
  const [autoRefresh, setAutoRefresh] = useState(true)
  const [mainLogs, setMainLogs] = useState<LogEntry[]>([])
  const [peerLogs, setPeerLogs] = useState<PeerLogEntry[]>([])

  const load = (p: string) => {
    api
      .getLogs(p, 200)
      .then((res) => {
        setMainLogs(res.main || [])
        setPeerLogs(res.peers || [])
      })
      .catch((e) => onToast((e as Error).message, true))
  }

  useEffect(() => {
    if (!target) return
    load(target)
    if (!autoRefresh) return
    const id = setInterval(() => load(target), 3000)
    return () => clearInterval(id)
  }, [target, autoRefresh])

  const filteredLogs = mainLogs.filter((l) => {
    if (levelFilter !== 'all' && l.level.toLowerCase() !== levelFilter) return false
    if (textFilter && !l.message.toLowerCase().includes(textFilter.toLowerCase())) return false
    return true
  })

  return (
    <div className="p-5 space-y-4 overflow-auto flex-1 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold flex items-center gap-2">
          <Terminal className="w-4 h-4 text-emerald-400" /> Execution &amp; Peer Logs (Passkeys Redacted)
        </h2>
        <div className="flex flex-wrap items-center gap-2">
          <input
            value={textFilter}
            onChange={(e) => setTextFilter(e.target.value)}
            placeholder="Filter message..."
            className="bg-zinc-950 border border-zinc-800 rounded-lg px-2.5 py-1.5"
          />
          <select value={levelFilter} onChange={(e) => setLevelFilter(e.target.value)} className="bg-zinc-900 border border-zinc-700 rounded-lg px-2 py-1.5">
            <option value="all">All Levels</option>
            <option value="info">Info</option>
            <option value="warning">Warning</option>
            <option value="critical">Critical</option>
          </select>
          <select value={target} onChange={(e) => setTarget(e.target.value)} className="bg-zinc-900 border border-zinc-700 rounded-lg px-2.5 py-1.5">
            {profiles.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name}
              </option>
            ))}
          </select>
          <label className="flex items-center gap-1.5 cursor-pointer text-zinc-400">
            <input type="checkbox" checked={autoRefresh} onChange={(e) => setAutoRefresh(e.target.checked)} className="accent-emerald-500" /> Live
          </label>
          <button onClick={() => load(target)} className="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700">
            Refresh
          </button>
        </div>
      </div>

      <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-3 font-mono text-[11px] space-y-1 max-h-96 overflow-auto">
        {filteredLogs.map((l) => (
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
        {filteredLogs.length === 0 && <div className="text-zinc-500">No log entries match the current filter.</div>}
      </div>

      {peerLogs.length > 0 && (
        <div className="bg-zinc-900 border border-zinc-800 rounded-xl p-3 font-mono text-[11px] space-y-1">
          <div className="text-zinc-300 font-sans font-semibold mb-2">Peer Security Log ({peerLogs.length})</div>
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
