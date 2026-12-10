//! Minimal bencode reading and writing, to rewrite a .torrent
//! (remove the tracker) and spot a private torrent.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Dict(BTreeMap<Vec<u8>, Value>),
}

/// Maximum accepted depth (a .torrent has 4 or 5).
const MAX_DEPTH: usize = 32;

pub fn decode(data: &[u8]) -> anyhow::Result<Value> {
    let mut pos = 0;
    let value = parse(data, &mut pos, 0)?;
    anyhow::ensure!(pos == data.len(), "données en trop après le .torrent");
    Ok(value)
}

fn parse(data: &[u8], pos: &mut usize, depth: usize) -> anyhow::Result<Value> {
    anyhow::ensure!(depth < MAX_DEPTH, ".torrent trop imbriqué");
    let bad = || anyhow::anyhow!(".torrent illisible");
    match *data.get(*pos).ok_or_else(bad)? {
        b'i' => {
            let end = find(data, *pos, b'e').ok_or_else(bad)?;
            let n = std::str::from_utf8(&data[*pos + 1..end])?.parse()?;
            *pos = end + 1;
            Ok(Value::Int(n))
        }
        b'l' => {
            *pos += 1;
            let mut list = Vec::new();
            while *data.get(*pos).ok_or_else(bad)? != b'e' {
                list.push(parse(data, pos, depth + 1)?);
            }
            *pos += 1;
            Ok(Value::List(list))
        }
        b'd' => {
            *pos += 1;
            let mut dict = BTreeMap::new();
            while *data.get(*pos).ok_or_else(bad)? != b'e' {
                let Value::Bytes(key) = parse(data, pos, depth + 1)? else {
                    return Err(bad());
                };
                dict.insert(key, parse(data, pos, depth + 1)?);
            }
            *pos += 1;
            Ok(Value::Dict(dict))
        }
        b'0'..=b'9' => {
            let colon = find(data, *pos, b':').ok_or_else(bad)?;
            let len: usize = std::str::from_utf8(&data[*pos..colon])?.parse()?;
            let start = colon + 1;
            let end = start
                .checked_add(len)
                .filter(|e| *e <= data.len())
                .ok_or_else(bad)?;
            *pos = end;
            Ok(Value::Bytes(data[start..end].to_vec()))
        }
        _ => Err(bad()),
    }
}

fn find(data: &[u8], from: usize, byte: u8) -> Option<usize> {
    data[from..]
        .iter()
        .position(|b| *b == byte)
        .map(|i| from + i)
}

#[cfg(test)]
pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write(value, &mut out);
    out
}

fn write(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Int(n) => out.extend_from_slice(format!("i{n}e").as_bytes()),
        Value::Bytes(b) => {
            out.extend_from_slice(format!("{}:", b.len()).as_bytes());
            out.extend_from_slice(b);
        }
        Value::List(list) => {
            out.push(b'l');
            list.iter().for_each(|v| write(v, out));
            out.push(b'e');
        }
        Value::Dict(dict) => {
            out.push(b'd');
            for (k, v) in dict {
                write(&Value::Bytes(k.clone()), out);
                write(v, out);
            }
            out.push(b'e');
        }
    }
}

/// True if the .torrent is marked private (`private` set to 1 in "info").
/// Such a torrent belongs to a private tracker: Veldra Mesh refuses to
/// share it, rather than removing this flag from it (which these trackers
/// forbid, and which would expose the user's IP address on the DHT).
pub fn is_private(torrent: &[u8]) -> anyhow::Result<bool> {
    let Value::Dict(root) = decode(torrent)? else {
        anyhow::bail!(".torrent illisible");
    };
    match root.get(b"info".as_slice()) {
        Some(Value::Dict(info)) => Ok(matches!(
            info.get(b"private".as_slice()),
            Some(Value::Int(n)) if *n != 0
        )),
        _ => anyhow::bail!(".torrent sans partie « info »"),
    }
}

/// Copy of a public .torrent without its trackers (the address often contains
/// a personal key). The kept values, including the "info" part, are
/// copied byte for byte: the fingerprint stays that of the original, even
/// if the tool that made the .torrent did not sort its keys in order.
/// Refuses a private torrent.
pub fn strip_trackers(torrent: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(!is_private(torrent)?, "torrent privé");
    let bad = || anyhow::anyhow!(".torrent illisible");
    anyhow::ensure!(torrent.first() == Some(&b'd'), ".torrent illisible");
    let mut pos = 1;
    let mut kept: Vec<(Vec<u8>, &[u8])> = Vec::new();
    while *torrent.get(pos).ok_or_else(bad)? != b'e' {
        let Value::Bytes(key) = parse(torrent, &mut pos, 1)? else {
            return Err(bad());
        };
        let start = pos;
        parse(torrent, &mut pos, 1)?;
        let removed = ["announce", "announce-list", "url-list", "httpseeds"]
            .iter()
            .any(|k| k.as_bytes() == key.as_slice());
        if !removed {
            kept.retain(|(k, _)| *k != key);
            kept.push((key, &torrent[start..pos]));
        }
    }
    anyhow::ensure!(
        pos + 1 == torrent.len(),
        "données en trop après le .torrent"
    );
    kept.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = vec![b'd'];
    for (key, raw) in kept {
        write(&Value::Bytes(key), &mut out);
        out.extend_from_slice(raw);
    }
    out.push(b'e');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let raw =
            b"d8:announce14:http://t/a/key4:infod6:lengthi7e4:name1:x7:privatei1e6:source3:TRKee";
        assert_eq!(encode(&decode(raw).unwrap()), raw);
        assert!(is_private(raw).unwrap());
        assert!(strip_trackers(raw).is_err());
        let public = b"d8:announce14:http://t/a/key4:infod6:lengthi7e4:name1:x6:source3:TRKee";
        assert!(!is_private(public).unwrap());
        assert_eq!(
            strip_trackers(public).unwrap(),
            b"d4:infod6:lengthi7e4:name1:x6:source3:TRKee"
        );
        assert!(!is_private(b"d4:infod4:name1:x7:privatei0eee").unwrap());
        assert!(decode(b"d3:abc").is_err());
        assert!(decode(b"5:ab").is_err());
    }

    #[test]
    fn info_part_copied_as_is() {
        // Keys of "info" out of order: rewriting it would change
        // the torrent's fingerprint.
        let info: &[u8] = b"d4:name1:x6:lengthi7e12:piece lengthi16384ee";
        let mut raw = b"d8:announce3:x/a4:info".to_vec();
        raw.extend_from_slice(info);
        raw.push(b'e');
        let mut expected = b"d4:info".to_vec();
        expected.extend_from_slice(info);
        expected.push(b'e');
        assert_eq!(strip_trackers(&raw).unwrap(), expected);
        assert!(strip_trackers(b"d4:infod4:name1:xeexx").is_err());
    }
}
