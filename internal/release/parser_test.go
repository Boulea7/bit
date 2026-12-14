package release

import (
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestParseBluRayAndWebDL(t *testing.T) {
	bd := Parse("Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.HEVC.DoVi.HDR10+.TrueHD.7.1.Atmos-FraMeSToR")
	if bd.Year != 2024 || bd.Resolution != "2160p" || !bd.IsRemux || bd.VideoCodec != "HEVC" {
		t.Fatalf("unexpected parse: %+v", bd)
	}
	if bd.Audio != "TrueHD Atmos" || bd.Channels != "7.1" || bd.Group != "FraMeSToR" {
		t.Fatalf("unexpected audio/group: %+v", bd)
	}
	if len(bd.HDR) != 2 {
		t.Fatalf("expected DoVi + HDR10+, got %+v", bd.HDR)
	}

	ep := Parse("Severance.S02E05.1080p.WEB-DL.DDP5.1.Atmos.H.265-FLUX")
	if ep.Season != 2 || ep.Episode != 5 || ep.Source != "WEB-DL" || ep.Group != "FLUX" {
		t.Fatalf("unexpected episode parse: %+v", ep)
	}
}

func TestScorePrefersHealthyMatchingRelease(t *testing.T) {
	a := &core.SearchResult{
		Title:     "Interstellar.2014.2160p.UHD.BluRay.REMUX.HEVC.DTS-HD.MA.5.1-WiKi",
		Seeders:   45,
		Freeleech: true,
		Private:   true,
	}
	b := &core.SearchResult{
		Title:   "Interstellar.2014.720p.WEBRip.x264-NOGRP",
		Seeders: 0,
	}
	sa, _ := Score(a, ScorePreferences{PreferResolution: "2160p", PreferSource: "REMUX", FreeleechBonus: true})
	sb, _ := Score(b, ScorePreferences{PreferResolution: "2160p", PreferSource: "REMUX", FreeleechBonus: true})
	if sa <= sb {
		t.Fatalf("expected high-quality healthy release to outscore dead rip: %v vs %v", sa, sb)
	}
}
