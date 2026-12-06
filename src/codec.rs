//! 消息编解码（Base64 + XOR，查表密钥长度）。与原 C# CodecService 逐字节兼容。
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rand::Rng;

const SALT_LENGTH_TABLE: [usize; 75] = [
    47, 53, 73, 55, 61, 103, 47, 103, 33, 45, 73, 37, 97, 71, 39, 71, 31, 61, 83, 101, 53, 97, 79, 75, 37, 31,
    33, 69, 43, 63, 39, 43, 79, 55, 49, 73, 83, 67, 59, 69, 103, 39, 47, 37, 41, 71, 89, 55, 49, 45, 33, 45, 69,
    49, 43, 53, 59, 31, 59, 101, 61, 41, 79, 75, 83, 89, 75, 67, 41, 89, 63, 101, 67, 63, 97,
];
const B64_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(plaintext: &str, action_id: i32) -> String {
    let mut rng = rand::thread_rng();
    let table_index = rng.gen_range(0..SALT_LENGTH_TABLE.len());
    let key_len = SALT_LENGTH_TABLE[table_index];
    let key: Vec<u8> = (0..key_len).map(|_| B64_CHARS[rng.gen_range(0..B64_CHARS.len())]).collect();
    let plain = plaintext.as_bytes();

    let id = [
        ((action_id >> 16) & 0xFF) as u8,
        ((action_id >> 8) & 0xFF) as u8,
        (action_id & 0xFF) as u8,
    ];
    let enc_id = [id[0] ^ key[0], id[1] ^ key[1 % key_len], id[2] ^ key[2 % key_len]];
    let cipher: Vec<u8> = plain.iter().enumerate().map(|(i, b)| b ^ key[i % key_len]).collect();

    format!(
        "{:02}{:06}{}{}{}",
        table_index,
        plain.len(),
        B64.encode(enc_id),
        String::from_utf8_lossy(&key),
        B64.encode(cipher)
    )
}

pub fn decode(encoded: &str) -> Result<(String, i32), String> {
    if !encoded.is_ascii() || encoded.len() < 8 {
        return Err("invalid encoded text".into());
    }
    let table_index: usize = encoded[0..2].parse().map_err(|_| "bad table index")?;
    let _data_len: usize = encoded[2..8].parse().map_err(|_| "bad data length")?;
    let key_len = *SALT_LENGTH_TABLE.get(table_index).ok_or("table index out of range")?;
    let body = &encoded[8..];
    if body.len() < 4 + key_len {
        return Err("body too short".into());
    }
    let id_bytes = B64.decode(&body[0..4]).map_err(|e| e.to_string())?;
    let key = body[4..4 + key_len].as_bytes();
    let cipher = B64.decode(&body[4 + key_len..]).map_err(|e| e.to_string())?;
    if id_bytes.len() < 3 {
        return Err("bad action id".into());
    }
    let plain: Vec<u8> = cipher.iter().enumerate().map(|(i, b)| b ^ key[i % key_len]).collect();
    let hi = (id_bytes[0] ^ key[0]) as i32;
    let mid = (id_bytes[1] ^ key[1 % key_len]) as i32;
    let lo = (id_bytes[2] ^ key[2 % key_len]) as i32;
    Ok((String::from_utf8_lossy(&plain).into_owned(), (hi << 16) | (mid << 8) | lo))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let s = encode("hello 世界", 12345);
        let (p, id) = decode(&s).unwrap();
        assert_eq!(p, "hello 世界");
        assert_eq!(id, 12345);
    }
}
