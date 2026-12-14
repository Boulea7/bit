package bencode

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"sort"
	"strconv"
)

// Encode serializes a Go value (int/int64, string/[]byte, []any, map[string]any) into canonical Bencode.
func Encode(v any) ([]byte, error) {
	var buf bytes.Buffer
	if err := encodeValue(&buf, v); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

func encodeValue(buf *bytes.Buffer, v any) error {
	switch val := v.(type) {
	case int:
		buf.WriteByte('i')
		buf.WriteString(strconv.Itoa(val))
		buf.WriteByte('e')
	case int64:
		buf.WriteByte('i')
		buf.WriteString(strconv.FormatInt(val, 10))
		buf.WriteByte('e')
	case uint64:
		buf.WriteByte('i')
		buf.WriteString(strconv.FormatUint(val, 10))
		buf.WriteByte('e')
	case string:
		buf.WriteString(strconv.Itoa(len(val)))
		buf.WriteByte(':')
		buf.WriteString(val)
	case []byte:
		buf.WriteString(strconv.Itoa(len(val)))
		buf.WriteByte(':')
		buf.Write(val)
	case []string:
		buf.WriteByte('l')
		for _, item := range val {
			if err := encodeValue(buf, item); err != nil {
				return err
			}
		}
		buf.WriteByte('e')
	case []any:
		buf.WriteByte('l')
		for _, item := range val {
			if err := encodeValue(buf, item); err != nil {
				return err
			}
		}
		buf.WriteByte('e')
	case map[string]any:
		// Bencode requires lexicographically sorted raw byte keys.
		keys := make([]string, 0, len(val))
		for k := range val {
			keys = append(keys, k)
		}
		sort.Strings(keys)
		buf.WriteByte('d')
		for _, k := range keys {
			if err := encodeValue(buf, k); err != nil {
				return err
			}
			if err := encodeValue(buf, val[k]); err != nil {
				return err
			}
		}
		buf.WriteByte('e')
	default:
		return fmt.Errorf("unsupported bencode type %T", v)
	}
	return nil
}

// Decode parses a single Bencode value into int64, []byte, []any, or map[string]any.
func Decode(data []byte) (any, error) {
	p := &parser{data: data}
	val, err := p.parseValue()
	if err != nil {
		return nil, err
	}
	return val, nil
}

// ExtractRawInfoBytes returns the exact undecoded byte slice of the top-level "info" dictionary.
// Hashing the raw bytes guarantees exact v1/v2 infohash fidelity even when non-standard fields exist.
func ExtractRawInfoBytes(data []byte) ([]byte, error) {
	p := &parser{data: data}
	if p.pos >= len(p.data) || p.data[p.pos] != 'd' {
		return nil, errors.New("bencode root is not a dictionary")
	}
	p.pos++
	for p.pos < len(p.data) && p.data[p.pos] != 'e' {
		keyBytes, err := p.parseBytes()
		if err != nil {
			return nil, err
		}
		start := p.pos
		if _, err := p.parseValue(); err != nil {
			return nil, err
		}
		end := p.pos
		if string(keyBytes) == "info" {
			return data[start:end], nil
		}
	}
	return nil, errors.New("bencode dictionary has no info key")
}

type parser struct {
	data []byte
	pos  int
}

func (p *parser) parseValue() (any, error) {
	if p.pos >= len(p.data) {
		return nil, io.ErrUnexpectedEOF
	}
	switch p.data[p.pos] {
	case 'i':
		return p.parseInt()
	case 'l':
		return p.parseList()
	case 'd':
		return p.parseDict()
	default:
		if p.data[p.pos] >= '0' && p.data[p.pos] <= '9' {
			return p.parseBytes()
		}
		return nil, fmt.Errorf("unexpected bencode byte %q at offset %d", p.data[p.pos], p.pos)
	}
}

func (p *parser) parseInt() (int64, error) {
	p.pos++ // skip 'i'
	end := bytes.IndexByte(p.data[p.pos:], 'e')
	if end < 0 {
		return 0, errors.New("unterminated bencode integer")
	}
	raw := string(p.data[p.pos : p.pos+end])
	p.pos += end + 1
	val, err := strconv.ParseInt(raw, 10, 64)
	if err != nil {
		return 0, fmt.Errorf("invalid bencode integer %q: %w", raw, err)
	}
	return val, nil
}

func (p *parser) parseBytes() ([]byte, error) {
	colon := bytes.IndexByte(p.data[p.pos:], ':')
	if colon < 0 {
		return nil, errors.New("unterminated bencode string length")
	}
	length, err := strconv.Atoi(string(p.data[p.pos : p.pos+colon]))
	if err != nil || length < 0 {
		return nil, fmt.Errorf("invalid bencode string length at offset %d", p.pos)
	}
	p.pos += colon + 1
	if p.pos+length > len(p.data) {
		return nil, io.ErrUnexpectedEOF
	}
	out := make([]byte, length)
	copy(out, p.data[p.pos:p.pos+length])
	p.pos += length
	return out, nil
}

func (p *parser) parseList() ([]any, error) {
	p.pos++ // skip 'l'
	out := make([]any, 0)
	for p.pos < len(p.data) && p.data[p.pos] != 'e' {
		v, err := p.parseValue()
		if err != nil {
			return nil, err
		}
		out = append(out, v)
	}
	if p.pos >= len(p.data) {
		return nil, errors.New("unterminated bencode list")
	}
	p.pos++ // skip 'e'
	return out, nil
}

func (p *parser) parseDict() (map[string]any, error) {
	p.pos++ // skip 'd'
	out := make(map[string]any)
	for p.pos < len(p.data) && p.data[p.pos] != 'e' {
		key, err := p.parseBytes()
		if err != nil {
			return nil, err
		}
		val, err := p.parseValue()
		if err != nil {
			return nil, err
		}
		out[string(key)] = val
	}
	if p.pos >= len(p.data) {
		return nil, errors.New("unterminated bencode dict")
	}
	p.pos++ // skip 'e'
	return out, nil
}
