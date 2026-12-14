use std::collections::BTreeMap;

use crate::{BitError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Dict(BTreeMap<Vec<u8>, Value>),
}

impl Value {
    pub fn str_val(s: impl Into<String>) -> Self {
        Self::Bytes(s.into().into_bytes())
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<String> {
        self.as_bytes()
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Self::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&BTreeMap<Vec<u8>, Value>> {
        match self {
            Self::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn dict_get(&self, key: &str) -> Option<&Value> {
        self.as_dict()?.get(key.as_bytes())
    }
}

pub fn encode(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(v, &mut out);
    out
}

fn encode_into(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Int(i) => {
            out.push(b'i');
            out.extend_from_slice(i.to_string().as_bytes());
            out.push(b'e');
        }
        Value::Bytes(b) => {
            out.extend_from_slice(b.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(b);
        }
        Value::List(items) => {
            out.push(b'l');
            for it in items {
                encode_into(it, out);
            }
            out.push(b'e');
        }
        Value::Dict(map) => {
            // BTreeMap guarantees canonical lexicographical raw-byte key ordering.
            out.push(b'd');
            for (k, val) in map {
                out.extend_from_slice(k.len().to_string().as_bytes());
                out.push(b':');
                out.extend_from_slice(k);
                encode_into(val, out);
            }
            out.push(b'e');
        }
    }
}

pub fn decode(data: &[u8]) -> Result<Value> {
    let mut p = Parser { data, pos: 0 };
    p.parse_value()
}

/// Extracts the exact raw byte slice of the top-level `info` dictionary for canonical SHA-1/SHA-256 infohashing.
pub fn extract_raw_info_bytes(data: &[u8]) -> Result<&[u8]> {
    let mut p = Parser { data, pos: 0 };
    if p.peek() != Some(b'd') {
        return Err(BitError::invalid_input("bencode root is not a dictionary"));
    }
    p.pos += 1;
    while let Some(b) = p.peek() {
        if b == b'e' {
            break;
        }
        let key = p.parse_bytes()?;
        let start = p.pos;
        let _ = p.parse_value()?;
        let end = p.pos;
        if key == b"info" {
            return Ok(&data[start..end]);
        }
    }
    Err(BitError::invalid_input(
        "bencode dictionary missing info key",
    ))
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<Value> {
        let Some(b) = self.peek() else {
            return Err(BitError::invalid_input("unexpected EOF in bencode"));
        };
        match b {
            b'i' => self.parse_int().map(Value::Int),
            b'l' => self.parse_list().map(Value::List),
            b'd' => self.parse_dict().map(Value::Dict),
            b'0'..=b'9' => self.parse_bytes().map(Value::Bytes),
            _ => Err(BitError::invalid_input(format!(
                "unexpected bencode byte 0x{b:02x} at offset {}",
                self.pos
            ))),
        }
    }

    fn parse_int(&mut self) -> Result<i64> {
        self.pos += 1; // skip 'i'
        let end_rel = self.data[self.pos..]
            .iter()
            .position(|&b| b == b'e')
            .ok_or_else(|| BitError::invalid_input("unterminated bencode integer"))?;
        let raw = std::str::from_utf8(&self.data[self.pos..self.pos + end_rel])
            .map_err(|_| BitError::invalid_input("non-utf8 bencode integer"))?;
        let val = raw
            .parse::<i64>()
            .map_err(|_| BitError::invalid_input(format!("invalid bencode integer: {raw}")))?;
        self.pos += end_rel + 1;
        Ok(val)
    }

    fn parse_bytes(&mut self) -> Result<Vec<u8>> {
        let colon_rel = self.data[self.pos..]
            .iter()
            .position(|&b| b == b':')
            .ok_or_else(|| BitError::invalid_input("unterminated bencode length"))?;
        let len_str = std::str::from_utf8(&self.data[self.pos..self.pos + colon_rel])
            .map_err(|_| BitError::invalid_input("non-utf8 bencode length"))?;
        let len = len_str
            .parse::<usize>()
            .map_err(|_| BitError::invalid_input(format!("invalid bencode length: {len_str}")))?;
        self.pos += colon_rel + 1;
        if self.pos + len > self.data.len() {
            return Err(BitError::invalid_input("bencode string extends past EOF"));
        }
        let out = self.data[self.pos..self.pos + len].to_vec();
        self.pos += len;
        Ok(out)
    }

    fn parse_list(&mut self) -> Result<Vec<Value>> {
        self.pos += 1; // skip 'l'
        let mut out = Vec::new();
        while let Some(b) = self.peek() {
            if b == b'e' {
                self.pos += 1;
                return Ok(out);
            }
            out.push(self.parse_value()?);
        }
        Err(BitError::invalid_input("unterminated bencode list"))
    }

    fn parse_dict(&mut self) -> Result<BTreeMap<Vec<u8>, Value>> {
        self.pos += 1; // skip 'd'
        let mut out = BTreeMap::new();
        while let Some(b) = self.peek() {
            if b == b'e' {
                self.pos += 1;
                return Ok(out);
            }
            let k = self.parse_bytes()?;
            let v = self.parse_value()?;
            out.insert(k, v);
        }
        Err(BitError::invalid_input("unterminated bencode dict"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_raw_info_slice() {
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), Value::Int(1024));
        info.insert(b"name".to_vec(), Value::str_val("debian.iso"));
        info.insert(b"piece length".to_vec(), Value::Int(16384));
        info.insert(b"pieces".to_vec(), Value::Bytes(vec![0xaa; 20]));
        info.insert(b"private".to_vec(), Value::Int(1));

        let mut root = BTreeMap::new();
        root.insert(
            b"announce".to_vec(),
            Value::str_val("https://pt.example.org/announce"),
        );
        root.insert(b"info".to_vec(), Value::Dict(info.clone()));

        let encoded = encode(&Value::Dict(root.clone()));
        let decoded = decode(&encoded).unwrap();
        assert_eq!(decoded, Value::Dict(root));

        let raw_info = extract_raw_info_bytes(&encoded).unwrap();
        assert_eq!(raw_info, encode(&Value::Dict(info)).as_slice());
    }
}
