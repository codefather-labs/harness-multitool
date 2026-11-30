//! A Telegram Mini App's launch data, checked (CON-215): whoever opens the project dashboard through
//! a tunnel proves, with data Telegram signed for this daemon's own bot, that they are an allowed
//! user. core.telegram.org/bots/webapps, 'Validating data received via the Mini App': the
//! data-check-string is every received field but `hash`, as `key=value`, sorted by key, joined by
//! line feeds; the secret key is HMAC-SHA256 of the bot token keyed with "WebAppData"; the hash is
//! the hex HMAC-SHA256 of the data-check-string with that key.

use sha2::{Digest, Sha256};

/// How old a launch may be (CON-215): a day.
pub const MAX_AGE_S: u64 = 24 * 3600;

/// HMAC-SHA256 (RFC 2104) over SHA-256, whose block is 64 bytes.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(message).finalize();
    Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `%XX` and `+` decoded, as a query string's values are.
pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() && s.is_char_boundary(i + 1) && s.is_char_boundary(i + 3) => match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                Ok(b) => {
                    out.push(b);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Comparison in time that does not depend on where two strings first differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The Telegram user id the launch data `raw` (the Mini App's initData, a query string) was signed
/// for, when it was signed with `token`'s bot, at most `MAX_AGE_S` before `now_s`, for one of
/// `allowed`; else why not.
pub fn check_init_data(raw: &str, token: &str, allowed: &[i64], now_s: u64) -> Result<i64, String> {
    if token.is_empty() {
        return Err("Telegram is not set up on this daemon".into());
    }
    let mut fields: Vec<(String, String)> = raw.split('&').filter(|kv| !kv.is_empty()).filter_map(|kv| kv.split_once('=')).map(|(k, v)| (url_decode(k), url_decode(v))).collect();
    let Some(at) = fields.iter().position(|(k, _)| k == "hash") else { return Err("the launch data is not signed".into()) };
    let given = fields.remove(at).1;
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    let check: String = fields.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
    let secret = hmac_sha256(b"WebAppData", token.as_bytes());
    if !same(&hex(&hmac_sha256(&secret, check.as_bytes())), &given.to_ascii_lowercase()) {
        return Err("the launch data's signature is not this bot's".into());
    }
    let field = |name: &str| fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let auth: u64 = field("auth_date").and_then(|d| d.parse().ok()).ok_or("the launch data has no date")?;
    if now_s.saturating_sub(auth) > MAX_AGE_S || auth > now_s + 300 {
        return Err("the launch data is too old: open the dashboard again from Telegram".into());
    }
    let user: serde_json::Value = field("user").and_then(|u| serde_json::from_str(u).ok()).ok_or("the launch data names no user")?;
    let id = user["id"].as_i64().ok_or("the launch data names no user")?;
    if !allowed.contains(&id) {
        return Err("this Telegram user is not allowed here".into());
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Launch data as Telegram would sign it for `token`.
    fn signed(token: &str, fields: &[(&str, &str)]) -> String {
        let mut sorted: Vec<(&str, &str)> = fields.to_vec();
        sorted.sort();
        let check = sorted.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
        let hash = hex(&hmac_sha256(&hmac_sha256(b"WebAppData", token.as_bytes()), check.as_bytes()));
        let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
        let mut parts: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect();
        parts.push(format!("hash={hash}"));
        parts.join("&")
    }

    const TOKEN: &str = "123456:ABC-test-token";
    const NOW: u64 = 1_800_000_000;

    fn launch(user: i64, at: u64) -> String {
        signed(TOKEN, &[("auth_date", &at.to_string()), ("query_id", "AAH"), ("user", &format!(r#"{{"id":{user},"first_name":"Vlad","username":"v"}}"#)), ("signature", "sig")])
    }

    #[test]
    fn hmac_matches_rfc_4231_case_2() {
        assert_eq!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }

    #[test]
    fn a_launch_signed_by_this_bot_for_an_allowed_user_passes() {
        assert_eq!(check_init_data(&launch(42, NOW - 60), TOKEN, &[42], NOW), Ok(42));
    }

    #[test]
    fn anything_else_is_refused_with_its_reason() {
        let good = launch(42, NOW - 60);
        assert!(check_init_data(&good, "999:other", &[42], NOW).unwrap_err().contains("signature"));
        assert!(check_init_data(&good.replace("query_id=AAH", "query_id=AAX"), TOKEN, &[42], NOW).unwrap_err().contains("signature"));
        assert!(check_init_data(&launch(42, NOW - MAX_AGE_S - 10), TOKEN, &[42], NOW).unwrap_err().contains("too old"));
        assert!(check_init_data(&launch(7, NOW - 60), TOKEN, &[42], NOW).unwrap_err().contains("not allowed"));
        let unsigned: String = good.split('&').filter(|kv| !kv.starts_with("hash=")).collect::<Vec<_>>().join("&");
        assert!(check_init_data(&unsigned, TOKEN, &[42], NOW).unwrap_err().contains("not signed"));
        assert!(check_init_data(&good, "", &[42], NOW).unwrap_err().contains("not set up"));
    }
}
