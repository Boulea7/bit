package bencode

import (
	"bytes"
	"crypto/sha1"
	"encoding/hex"
	"testing"
)

func TestRoundTripAndExtractRawInfo(t *testing.T) {
	doc := map[string]any{
		"announce": "https://tracker.example.org/announce",
		"info": map[string]any{
			"name":         "ubuntu.iso",
			"length":       int64(1024),
			"piece length": int64(16384),
			"pieces":       bytes.Repeat([]byte{0xab}, 20),
			"private":      int64(1),
		},
	}

	encoded, err := Encode(doc)
	if err != nil {
		t.Fatalf("Encode failed: %v", err)
	}

	decoded, err := Decode(encoded)
	if err != nil {
		t.Fatalf("Decode failed: %v", err)
	}

	root, ok := decoded.(map[string]any)
	if !ok {
		t.Fatalf("expected map root, got %T", decoded)
	}
	if string(root["announce"].([]byte)) != "https://tracker.example.org/announce" {
		t.Fatalf("unexpected announce: %q", root["announce"])
	}

	rawInfo, err := ExtractRawInfoBytes(encoded)
	if err != nil {
		t.Fatalf("ExtractRawInfoBytes failed: %v", err)
	}
	reEncodedInfo, err := Encode(doc["info"])
	if err != nil {
		t.Fatalf("Encode info failed: %v", err)
	}
	if !bytes.Equal(rawInfo, reEncodedInfo) {
		t.Fatalf("raw info bytes mismatch")
	}

	h1 := sha1.Sum(rawInfo)
	if len(hex.EncodeToString(h1[:])) != 40 {
		t.Fatalf("invalid sha1 length")
	}
}
