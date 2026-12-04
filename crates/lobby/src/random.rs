//! Secrets drawn from the operating system: session keys, launcher codes and tokens.

use proto::channel::SessionKey;

/// The operating system's random generator failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomUnavailable;

impl std::fmt::Display for RandomUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the system random generator failed")
    }
}

impl std::error::Error for RandomUnavailable {}

/// A random session key in `1..=`[`SessionKey::MAX`] (31 random bits; the client reads the key as a signed 32-bit
/// number). The reference server counts keys up from 2, so anyone can guess the next one; the key is the only secret
/// the channel handshake checks before the password, so ours are random (`docs/spec/connection/sessions.md`).
///
/// # Errors
/// [`RandomUnavailable`] when the generator fails.
pub fn session_key() -> Result<SessionKey, RandomUnavailable> {
    loop {
        let number = getrandom::u32().map_err(|_| RandomUnavailable)? & SessionKey::MAX;
        if let Some(key) = SessionKey::new(number) {
            return Ok(key);
        }
    }
}

/// A random launcher code: 16 random bytes as a GUID text (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, lower-case hex),
/// the shape the game's own launcher hands the client (reference server's launcher backend).
///
/// # Errors
/// [`RandomUnavailable`] when the generator fails.
pub fn launcher_code() -> Result<String, RandomUnavailable> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| RandomUnavailable)?;
    let mut code = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            code.push('-');
        }
        code.push(char::from(HEX[usize::from(byte >> 4)]));
        code.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    Ok(code)
}

/// A random token: 32 random bytes as 64 lower-case hex digits (a scratch server's MCP token).
///
/// # Errors
/// [`RandomUnavailable`] when the generator fails.
pub fn hex_token() -> Result<String, RandomUnavailable> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| RandomUnavailable)?;
    let mut token = String::with_capacity(64);
    for byte in bytes {
        token.push(char::from(HEX[usize::from(byte >> 4)]));
        token.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    Ok(token)
}

const HEX: &[u8; 16] = b"0123456789abcdef";
