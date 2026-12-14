# PT & Blu-ray (BDMV / BD ISO) Multi-Backend Workflow Guide

This guide outlines a safe production layout combining `bit` with whitelisted PT clients, Prowlarr, and hardlink cross-seeding.

## Recommended Multi-Profile Topology

1. **`native` (built-in `bit daemon`)**: Handles public BT, Linux ISOs, open datasets, and quick HTTP Range streaming with zero external setup.
2. **`pt-qb` (official vanilla qBittorrent v4.6 / v5.x)**: Primary PT workhorse for general private trackers, RSS, and *arr automation. Disable Anonymous Mode and pin your version to your trackers' whitelist intersection.
3. **`nas-tr` (Transmission 4.x) or `box-rt` (rTorrent)**: Low-memory archival seeding for large 4K UHD BDMV / BD ISO collections (40–100+ GB per release).

## Automatic Routing Rules

Configure `routing_rules` in `~/.config/bit/config.yaml`:
- Private BDMV / BD ISO releases → `nas-tr` (with `preallocate: true`, category `bdmv`, tags `["bdmv", "hr"]`)
- Other private torrents → `pt-qb`
- Public torrents → `native`

If an agent or script accidentally passes `--profile native` for a private `.torrent`, `bit` blocks the request (`PT_WHITELIST_BLOCKED`, exit code `4`) and lists configured whitelisted profiles.

## Pre-Upload & Pre-Seed Compliance Checklist

```bash
# 1. Audit release folder before packing (checks BDMV/CERTIFICATE & OS junk files)
bit meta audit /data/releases/Film.2025.2160p.UHD.Blu-ray.HEVC.TrueHD.7.1-GROUP

# 2. Pack with auto PT/BD piece-size ladder (16 MiB for BD25/50, 32 MiB for BD66/100+)
bit meta create /data/releases/Film.2025.2160p.UHD.Blu-ray.HEVC.TrueHD.7.1-GROUP \
  -o /tmp/film.torrent \
  --private \
  --source YOURTRACKER \
  --tracker "https://tracker.example.org/announce"

# 3. Verify the resulting .torrent file
bit meta audit /tmp/film.torrent
```

## Safe Hardlink Cross-Seeding

```bash
# Verify 100% completion across seeding library (never hardlink incomplete tasks)
bit cross-seed plan --profile pt-qb

# Add target tracker .torrent in paused state, verify hash to 100%, then start
bit --profile pt-qb add /path/to/second-tracker.torrent --save-path /data/cross-seed/target --paused
bit --profile pt-qb recheck <hash>
bit --profile pt-qb start <hash>
```
