//! Action packet codec: the Rust port of `kards_headless/codec.py` (itself derived from HeadlessKards/FyCodec.cs).
//!
//! Layout of a packet string:
//!
//! ```text
//!   dd llllll IIII KKK... BBB...
//!   │  │      │    │      └ base64(cipher = plain ^ key, repeating)
//!   │  │      │    └ key characters (33..126), length LENGTHS[index]
//!   │  │      └ base64(identity), 3 bytes: action_id bytes XOR key[0..3]
//!   │  └ plain length, 6 digits
//!   └ key index, 2 digits
//! ```
//!
//! This is obfuscation, not authentication; `decode` validates every field the Python side validates.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;

/// Key lengths by index (codec.py:11).
pub const LENGTHS: [usize; 75] = [
    47, 53, 73, 55, 61, 103, 47, 103, 33, 45, 73, 37, 97, 71, 39, 71, 31, 61, 83, 101,
    53, 97, 79, 75, 37, 31, 33, 69, 43, 63, 39, 43, 79, 55, 49, 73, 83, 67, 59, 69,
    103, 39, 47, 37, 41, 71, 89, 55, 49, 45, 33, 45, 69, 49, 43, 53, 59, 31, 59, 101,
    61, 41, 79, 75, 83, 89, 75, 67, 41, 89, 63, 101, 67, 63, 97,
];

pub const MAX_PAYLOAD: usize = 999_999;
pub const MAX_ENCODED: usize = 1_333_448;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub text: String,
    pub action_id: u32,
}

fn is_key_char(c: char) -> bool {
    (33..=126).contains(&(c as u32))
}

/// Strict base64 decode (codec.py `_base64`): only the canonical padded or unpadded form is accepted.
fn strict_base64(value: &str) -> Result<Vec<u8>, String> {
    if !value.is_ascii() {
        return Err("invalid base64 encoding".into());
    }
    let raw = value.trim_end_matches('=');
    let pad = (4 - raw.len() % 4) % 4;
    let mut padded = String::with_capacity(raw.len() + pad);
    padded.push_str(raw);
    for _ in 0..pad {
        padded.push('=');
    }
    if value != raw && value != padded {
        return Err("invalid base64 padding".into());
    }
    let data = B64.decode(padded.as_bytes()).map_err(|_| "invalid base64 payload".to_string())?;
    if B64.encode(&data) != padded {
        return Err("non-canonical base64 payload".into());
    }
    Ok(data)
}

pub fn decode(packet: &str) -> Result<Packet, String> {
    if !(12..=MAX_ENCODED).contains(&packet.len()) || !packet.is_ascii() {
        return Err("invalid packet length".into());
    }
    let header = &packet[..8];
    if !header.chars().all(|c| c.is_ascii_digit()) {
        return Err("invalid packet header".into());
    }
    let index: usize = header[..2].parse().map_err(|_| "invalid packet index".to_string())?;
    let length: usize = header[2..].parse().map_err(|_| "invalid packet size".to_string())?;
    if index >= LENGTHS.len() || length > MAX_PAYLOAD {
        return Err("invalid packet index or size".into());
    }
    let key_len = LENGTHS[index];
    if packet.len() < 12 + key_len {
        return Err("truncated packet key".into());
    }
    let key = &packet[12..12 + key_len];
    if !key.chars().all(is_key_char) {
        return Err("invalid packet key".into());
    }
    let identity = strict_base64(&packet[8..12])?;
    let cipher = strict_base64(&packet[12 + key_len..])?;
    if identity.len() != 3 || cipher.len() != length {
        return Err("packet length mismatch".into());
    }
    let key_bytes = key.as_bytes();
    let decoded: Vec<u8> = cipher
        .iter()
        .enumerate()
        .map(|(i, value)| value ^ key_bytes[i % key_len])
        .collect();
    let text = String::from_utf8(decoded).map_err(|_| "packet is not valid UTF-8".to_string())?;
    let action_id = ((identity[0] ^ key_bytes[0]) as u32) << 16
        | ((identity[1] ^ key_bytes[1]) as u32) << 8
        | (identity[2] ^ key_bytes[2]) as u32;
    Ok(Packet { text, action_id })
}

pub fn encode_with_key(text: &str, action_id: u32, index: usize, key: &str) -> Result<String, String> {
    if action_id > 0xff_ffff {
        return Err("send_action_id must fit 24 bits".into());
    }
    if index >= LENGTHS.len() {
        return Err("invalid key index".into());
    }
    let key_len = LENGTHS[index];
    if key.chars().count() != key_len || !key.chars().all(is_key_char) {
        return Err("invalid packet key".into());
    }
    let plain = text.as_bytes();
    if plain.len() > MAX_PAYLOAD {
        return Err("packet too large".into());
    }
    let key_bytes = key.as_bytes();
    let identity = [
        ((action_id >> 16) as u8) ^ key_bytes[0],
        ((action_id >> 8) as u8) ^ key_bytes[1],
        (action_id as u8) ^ key_bytes[2],
    ];
    let body: Vec<u8> = plain
        .iter()
        .enumerate()
        .map(|(i, value)| value ^ key_bytes[i % key_len])
        .collect();
    Ok(format!(
        "{:02}{:06}{}{}{}",
        index,
        plain.len(),
        B64.encode(identity),
        key,
        B64.encode(body)
    ))
}

/// SplitMix64: the encoder only needs *some* index/key choice; the decoder is what has to be exact.
fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn encode(text: &str, action_id: u32, seed: u64) -> Result<String, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut state = seed | 1;
    let index = (next_random(&mut state) as usize) % LENGTHS.len();
    let key: String = (0..LENGTHS[index])
        .map(|_| ALPHABET[(next_random(&mut state) as usize) % ALPHABET.len()] as char)
        .collect();
    encode_with_key(text, action_id, index, &key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY47: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstu";

    #[test]
    fn round_trips_a_packet() {
        assert_eq!(KEY47.chars().count(), 47);
        let text = r#"{"action_type":"XActionPlayCardFromHand","action_id":45}"#;
        let packet = encode_with_key(text, 0x1234ab, 0, KEY47).expect("encode");
        let decoded = decode(&packet).expect("decode");
        assert_eq!(decoded.text, text);
        assert_eq!(decoded.action_id, 0x1234ab);
    }

    #[test]
    fn rejects_malformed_packets() {
        assert!(decode("short").is_err(), "too short");
        assert!(decode(&"x".repeat(20)).is_err(), "header not decimal");
        let good = encode_with_key("{}", 1, 0, KEY47).unwrap();
        assert!(decode(&good[..good.len() - 4]).is_err(), "truncated body");
        let mut tampered = good.clone();
        tampered.replace_range(8..12, "!!!!");
        assert!(decode(&tampered).is_err(), "bad base64 identity");
    }
}
