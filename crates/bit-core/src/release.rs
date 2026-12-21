use regex::Regex;
use std::sync::OnceLock;

use crate::{ReleaseInfo, SearchResult};

#[derive(Debug, Clone, Default)]
pub struct ScorePreferences {
    pub prefer_resolution: Option<String>,
    pub prefer_source: Option<String>,
    pub prefer_codec: Option<String>,
    pub freeleech_bonus: bool,
    pub min_seeders: u64,
}

fn year_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(19\d{2}|20[0-3]\d)\b").unwrap())
}

fn se_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\bS(\d{1,2})(?:E(\d{1,3}))?\b").unwrap())
}

fn ep_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(?:EP|E)(\d{1,3})\b").unwrap())
}

fn group_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"-([A-Za-z0-9@]{2,20})(?:\.[a-z0-9]{2,4})?$").unwrap())
}

fn bracket_group_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\[([^\]]{2,24})\]").unwrap())
}

fn channels_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:^|[^0-9])(7\.1|5\.1|2\.0|1\.0)(?:\b|$)").unwrap())
}

pub fn parse(title: &str) -> ReleaseInfo {
    let mut info = ReleaseInfo::default();
    let upper = title.to_ascii_uppercase();
    let norm = format!(
        " {} ",
        upper
            .chars()
            .map(|c| match c {
                '.' | '_' | '-' | '[' | ']' | '(' | ')' => ' ',
                other => other,
            })
            .collect::<String>()
    );

    if let Some(c) = year_re().captures(title) {
        info.year = c[1].parse().ok();
    }

    if let Some(c) = se_re().captures(title) {
        info.season = c[1].parse().ok();
        if let Some(ep) = c.get(2) {
            info.episode = ep.as_str().parse().ok();
        } else {
            info.complete = true;
        }
    } else if let Some(c) = ep_re().captures(title) {
        info.episode = c[1].parse().ok();
    }
    if norm.contains(" COMPLETE ") {
        info.complete = true;
    }

    info.resolution =
        if norm.contains(" 2160P ") || norm.contains(" 4K ") || norm.contains(" UHD ") {
            "2160p"
        } else if norm.contains(" 1080P ") {
            "1080p"
        } else if norm.contains(" 1080I ") {
            "1080i"
        } else if norm.contains(" 720P ") {
            "720p"
        } else if norm.contains(" 576P ") {
            "576p"
        } else if norm.contains(" 480P ") {
            "480p"
        } else {
            ""
        }
        .to_string();

    let is_os_or_software_iso = [
        " UBUNTU ",
        " DEBIAN ",
        " FEDORA ",
        " LINUX ",
        " WINDOWS ",
        " WIN10 ",
        " WIN11 ",
        " LIVE SERVER ",
        " DESKTOP ",
        " AMD64 ",
        " ARM64 ",
        " X86 64 ",
        " PROXMOX ",
        " ARCHLINUX ",
        " KALI ",
        " CENTOS ",
        " ROCKY ",
        " ALMA ",
        " INSTALLER ",
    ]
    .iter()
    .any(|kw| norm.contains(kw));
    let has_bd_signal = [
        " BLURAY ",
        " BLU RAY ",
        " UHD ",
        " 2160P ",
        " 1080P ",
        " BD25 ",
        " BD50 ",
        " BD66 ",
        " BD100 ",
        " AVC ",
        " HEVC ",
        " TRUEHD ",
        " ATMOS ",
        " DTS ",
        " REMUX ",
    ]
    .iter()
    .any(|kw| norm.contains(kw));

    if norm.contains(" BDMV ") {
        info.source = "BDMV".to_string();
        info.is_bdmv = true;
    } else if norm.contains(" BDISO ")
        || norm.contains(" BD ISO ")
        || (upper.ends_with(".ISO") && !is_os_or_software_iso && has_bd_signal)
    {
        info.source = "BD-ISO".to_string();
        info.is_bdiso = true;
    } else if norm.contains(" REMUX ") {
        info.source = "REMUX".to_string();
        info.is_remux = true;
    } else if norm.contains(" BLU RAY ") || norm.contains(" BLURAY ") || norm.contains(" BDRIP ") {
        info.source = "BluRay".to_string();
    } else if norm.contains(" WEB DL ") || norm.contains(" WEBDL ") {
        info.source = "WEB-DL".to_string();
    } else if norm.contains(" WEBRIP ") {
        info.source = "WEBRip".to_string();
    } else if norm.contains(" HDTV ") {
        info.source = "HDTV".to_string();
    } else if norm.contains(" DVDRIP ") || norm.contains(" DVD ") {
        info.source = "DVD".to_string();
    }

    info.video_codec = if norm.contains(" AV1 ") {
        "AV1"
    } else if norm.contains(" HEVC ")
        || norm.contains(" X265 ")
        || norm.contains(" H265 ")
        || norm.contains(" H 265 ")
    {
        "HEVC"
    } else if norm.contains(" AVC ")
        || norm.contains(" X264 ")
        || norm.contains(" H264 ")
        || norm.contains(" H 264 ")
    {
        "AVC"
    } else if norm.contains(" VC 1 ") || norm.contains(" VC1 ") {
        "VC-1"
    } else if norm.contains(" MPEG 2 ") || norm.contains(" MPEG2 ") {
        "MPEG-2"
    } else {
        ""
    }
    .to_string();

    if norm.contains(" DOVI ") || norm.contains(" DOLBY VISION ") || norm.contains(" DV ") {
        info.hdr.push("DoVi".to_string());
    }
    if upper.contains("HDR10+") {
        info.hdr.push("HDR10+".to_string());
    } else if norm.contains(" HDR10 ") || norm.contains(" HDR ") {
        info.hdr.push("HDR10".to_string());
    }
    if norm.contains(" HLG ") {
        info.hdr.push("HLG".to_string());
    }

    info.audio = if norm.contains(" TRUEHD ") && norm.contains(" ATMOS ") {
        "TrueHD Atmos"
    } else if norm.contains(" TRUEHD ") {
        "TrueHD"
    } else if norm.contains(" DTS X ") || upper.contains("DTS:X") {
        "DTS:X"
    } else if norm.contains(" DTS HD MA ")
        || norm.contains(" DTSHD MA ")
        || norm.contains(" DTS HD ")
    {
        "DTS-HD MA"
    } else if norm.contains(" ATMOS ")
        && (norm.contains(" DDP") || upper.contains("DD+") || norm.contains(" EAC3 "))
    {
        "DDP Atmos"
    } else if norm.contains(" FLAC ") {
        "FLAC"
    } else if norm.contains(" LPCM ") || norm.contains(" PCM ") {
        "LPCM"
    } else if norm.contains(" DDP") || norm.contains(" EAC3 ") || upper.contains("DD+") {
        "DDP"
    } else if norm.contains(" DTS ") {
        "DTS"
    } else if norm.contains(" AC3 ") || norm.contains(" DD5 1 ") || norm.contains(" DD ") {
        "AC3"
    } else if norm.contains(" AAC ") {
        "AAC"
    } else {
        ""
    }
    .to_string();

    if let Some(c) = channels_re().captures(title) {
        info.channels = c[1].to_string();
    }

    for (tok, label) in [
        (" DIY ", "DIY"),
        (" IMAX ", "IMAX"),
        (" EXTENDED ", "Extended"),
        (" DIRECTORS CUT ", "Director's Cut"),
        (" PROPER ", "PROPER"),
        (" REPACK ", "REPACK"),
        (" HYBRID ", "Hybrid"),
    ] {
        if norm.contains(tok) {
            info.editions.push(label.to_string());
        }
    }

    let trimmed = title.trim();
    if let Some(c) = group_re().captures(trimmed) {
        let g = &c[1];
        if !g.eq_ignore_ascii_case("DL")
            && !g.eq_ignore_ascii_case("MA")
            && !g.eq_ignore_ascii_case("RAY")
        {
            info.group = g.to_string();
        }
    } else if let Some(c) = bracket_group_re().captures(trimmed) {
        info.group = c[1].to_string();
    }

    let clean = title.replace(['.', '_'], " ");
    info.clean_title = if let Some(m) = year_re().find(&clean) {
        clean[..m.start()].trim().to_string()
    } else if let Some(m) = se_re().find(&clean) {
        clean[..m.start()].trim().to_string()
    } else {
        clean.trim().to_string()
    };

    info
}

pub fn score(res: &mut SearchResult, prefs: &ScorePreferences) -> (f64, Vec<String>) {
    let rel = res.release.get_or_insert_with(|| parse(&res.title));
    let mut s = 0.0f64;
    let mut reasons = Vec::new();

    match res.seeders {
        50.. => {
            s += 30.0;
            reasons.push(format!("strong swarm ({} seeders)", res.seeders));
        }
        10..=49 => {
            s += 22.0;
            reasons.push(format!("healthy swarm ({} seeders)", res.seeders));
        }
        3..=9 => s += 12.0,
        1..=2 => s += 5.0,
        0 => {
            s -= 25.0;
            reasons.push("zero seeders".to_string());
        }
    }

    s += match rel.resolution.as_str() {
        "2160p" => 24.0,
        "1080p" => 18.0,
        "720p" => 10.0,
        _ => 0.0,
    };
    if let Some(pref) = &prefs.prefer_resolution
        && rel.resolution.eq_ignore_ascii_case(pref)
    {
        s += 20.0;
        reasons.push(format!("matches preferred resolution {}", rel.resolution));
    }

    s += match rel.source.as_str() {
        "BDMV" | "BD-ISO" => 22.0,
        "REMUX" => 20.0,
        "BluRay" => 16.0,
        "WEB-DL" => 14.0,
        "WEBRip" => 8.0,
        _ => 0.0,
    };
    if let Some(pref) = &prefs.prefer_source
        && rel.source.eq_ignore_ascii_case(pref)
    {
        s += 20.0;
        reasons.push(format!("matches preferred source {}", rel.source));
    }

    if let Some(pref) = &prefs.prefer_codec
        && rel.video_codec.eq_ignore_ascii_case(pref)
    {
        s += 10.0;
        reasons.push(format!("matches preferred codec {}", rel.video_codec));
    }

    if !rel.hdr.is_empty() {
        s += 6.0;
        reasons.push(format!("HDR:{}", rel.hdr.join("/")));
    }
    if rel.audio.contains("Atmos") || rel.audio.contains("TrueHD") || rel.audio.contains("DTS-HD") {
        s += 6.0;
    }
    if res.freeleech {
        s += if prefs.freeleech_bonus { 20.0 } else { 10.0 };
        reasons.push("freeleech".to_string());
    }
    if res.private {
        s += 5.0;
    }

    (s, reasons)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uhd_remux_and_web_dl_episodes() {
        let bd = parse(
            "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.HEVC.DoVi.HDR10+.TrueHD.7.1.Atmos-FraMeSToR",
        );
        assert_eq!(bd.year, Some(2024));
        assert_eq!(bd.resolution, "2160p");
        assert!(bd.is_remux);
        assert_eq!(bd.video_codec, "HEVC");
        assert_eq!(bd.audio, "TrueHD Atmos");
        assert_eq!(bd.channels, "7.1");
        assert_eq!(bd.group, "FraMeSToR");
        assert_eq!(bd.hdr.len(), 2);

        let ep = parse("Severance.S02E05.1080p.WEB-DL.DDP5.1.Atmos.H.265-FLUX");
        assert_eq!(ep.season, Some(2));
        assert_eq!(ep.episode, Some(5));
        assert_eq!(ep.source, "WEB-DL");
        assert_eq!(ep.channels, "5.1");
        assert_eq!(ep.group, "FLUX");

        // Linux / OS .iso images must never be misclassified as Blu-ray BD-ISO.
        let ubuntu = parse("ubuntu-26.04-live-server-arm64+largemem.iso");
        assert!(!ubuntu.is_bdiso);
        assert!(ubuntu.source.is_empty());

        let bdiso = parse("Dune.Part.Two.2024.2160p.UHD.BluRay.HEVC.TrueHD.7.1.iso");
        assert!(bdiso.is_bdiso);
        assert_eq!(bdiso.source, "BD-ISO");
    }
}
