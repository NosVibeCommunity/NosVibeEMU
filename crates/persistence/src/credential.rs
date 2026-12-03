//! Account credentials: what the client sends for a password, and the argon2id hash stored for it.
//!
//! The client never sends the password the same way twice (`docs/spec/characters/data.md`, "Credential"): the login
//! packet carries the SHA-512 of the password as hex digits, while the channel handshake and the character deletion
//! carry the password itself, which the reference server hashes with SHA-512 before comparing. Both reduce to the same
//! 64-byte SHA-512 digest, the [`ClientPasswordDigest`], and only that digest is ever hashed or verified. The stored
//! credential is an argon2id hash of it ([`PasswordHash`]); the password itself is never stored.
//!
//! Argon2id is slow on purpose (tens of milliseconds, about 19 MiB of memory per hash with the recommended
//! parameters), so [`CredentialHasher`] runs it on tokio's blocking pool, at most
//! [`HasherConfig::max_concurrent`] at a time: a burst of logins queues instead of stalling the runtime's worker
//! threads or using unbounded memory.

use crate::error::CredentialError;
use argon2::password_hash::phc::PasswordHash as PhcHash;
use argon2::password_hash::{self, PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha512};
use std::fmt;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// The SHA-512 digest of a password typed in the client: the only form of a password this crate handles.
///
/// Its `Debug` output does not show the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientPasswordDigest([u8; Self::LEN]);

impl ClientPasswordDigest {
    /// Length of a SHA-512 digest in bytes.
    pub const LEN: usize = 64;

    /// The digest the login packet carries: [`Self::LEN`] × 2 hexadecimal digits, in either case (the reference server
    /// compares them without case).
    ///
    /// # Errors
    /// [`DigestError`] when the text has the wrong length or a character that is not a hex digit.
    pub fn from_hex(hex: &str) -> Result<Self, DigestError> {
        let bytes = hex.as_bytes();
        if bytes.len() != Self::LEN * 2 {
            return Err(DigestError::Length { found: bytes.len() });
        }
        let mut digest = [0; Self::LEN];
        let (pairs, _) = bytes.as_chunks::<2>();
        for (i, (out, [high, low])) in digest.iter_mut().zip(pairs).enumerate() {
            let digit = |at: usize, c: u8| char::from(c).to_digit(16).ok_or(DigestError::NotHex { at });
            let (high, low) = (digit(2 * i, *high)?, digit(2 * i + 1, *low)?);
            // Two hex digits make one byte: the value is at most 0xFF.
            *out = u8::try_from(high << 4 | low).unwrap_or(u8::MAX);
        }
        Ok(Self(digest))
    }

    /// The digest of a password the client sends in clear text: SHA-512 of its UTF-8 bytes, as the reference server
    /// computes it for the channel handshake and the character deletion.
    #[must_use]
    pub fn from_password(password: &str) -> Self {
        Self(Sha512::digest(password.as_bytes()).into())
    }

    /// The digest bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

impl fmt::Debug for ClientPasswordDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClientPasswordDigest(..)")
    }
}

/// The text of a password digest is not [`ClientPasswordDigest::LEN`] × 2 hex digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestError {
    /// The text has `found` bytes instead of 128.
    Length {
        /// Its length in bytes.
        found: usize,
    },
    /// The byte at offset `at` is not a hex digit.
    NotHex {
        /// Offset of the first bad byte.
        at: usize,
    },
}

impl fmt::Display for DigestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length { found } => write!(f, "a password digest has 128 hex digits, not {found} bytes"),
            Self::NotHex { at } => write!(f, "byte {at} of the password digest is not a hex digit"),
        }
    }
}

impl std::error::Error for DigestError {}

/// A stored credential: an argon2id hash of a [`ClientPasswordDigest`] in the PHC string format
/// (`$argon2id$v=19$m=...,t=...,p=...$<salt>$<hash>`), which carries its own salt and parameters, so the parameters
/// can be raised later without invalidating old hashes.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordHash(Box<str>);

impl PasswordHash {
    /// Reads a stored PHC string.
    ///
    /// # Errors
    /// [`CredentialError::MalformedHash`] when it is not a well-formed argon2id hash with a salt and an output.
    pub fn parse(phc: &str) -> Result<Self, CredentialError> {
        let parsed = PhcHash::new(phc).map_err(|_| CredentialError::MalformedHash)?;
        let argon2id = parsed.algorithm.as_str() == argon2::ARGON2ID_IDENT.as_str();
        if !argon2id || parsed.salt.is_none() || parsed.hash.is_none() || Params::try_from(&parsed).is_err() {
            return Err(CredentialError::MalformedHash);
        }
        Ok(Self(phc.into()))
    }

    /// The PHC string, as stored.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PasswordHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The parameters are not secret, the salt and output are not shown anyway.
        let params = self.0.split('$').take(4).collect::<Vec<_>>().join("$");
        write!(f, "PasswordHash({params}$..)")
    }
}

/// Parameters of a [`CredentialHasher`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HasherConfig {
    /// Memory per hash in KiB (argon2 `m`).
    pub memory_kib: u32,
    /// Passes over the memory (argon2 `t`).
    pub iterations: u32,
    /// Lanes (argon2 `p`); this crate computes them on one thread.
    pub parallelism: u32,
    /// Hashes computed at the same time at most; further calls wait for a free turn.
    pub max_concurrent: usize,
}

impl HasherConfig {
    /// The OWASP recommendation for argon2id (19 MiB, 2 passes, 1 lane), two at a time.
    pub const RECOMMENDED: Self = Self {
        memory_kib: 19 * 1024,
        iterations: 2,
        parallelism: 1,
        max_concurrent: 2,
    };

    /// The cheapest parameters argon2 accepts. **Insecure**: only for tests, where hashing speed matters and the
    /// hashes protect nothing.
    pub const INSECURE_FAST: Self = Self {
        memory_kib: Params::MIN_M_COST,
        iterations: 1,
        parallelism: 1,
        max_concurrent: 4,
    };
}

impl Default for HasherConfig {
    fn default() -> Self {
        Self::RECOMMENDED
    }
}

/// Hashes and verifies credentials on tokio's blocking pool, bounded by [`HasherConfig::max_concurrent`].
///
/// Cheap to clone; clones share the bound. The `*_blocking` methods do the same work on the calling thread, for code
/// that runs outside a tokio runtime (tools, the simulator).
#[derive(Clone)]
pub struct CredentialHasher {
    params: Params,
    turns: Arc<Semaphore>,
}

/// Salt of [`CredentialHasher::verify_unknown`]: the value is irrelevant, only the cost of the computation matters.
const DECOY_SALT: &[u8; 16] = b"nosvibe-no-login";

impl CredentialHasher {
    /// A hasher with these parameters.
    ///
    /// # Errors
    /// [`CredentialError::InvalidParams`] when argon2 refuses the parameters or `max_concurrent` is 0.
    pub fn new(config: HasherConfig) -> Result<Self, CredentialError> {
        let params = Params::new(config.memory_kib, config.iterations, config.parallelism, None)
            .map_err(|_| CredentialError::InvalidParams)?;
        if config.max_concurrent == 0 {
            return Err(CredentialError::InvalidParams);
        }
        Ok(Self {
            params,
            turns: Arc::new(Semaphore::new(config.max_concurrent)),
        })
    }

    /// The credential to store for `digest`, with a fresh random salt.
    ///
    /// # Errors
    /// [`CredentialError::Salt`] when the system random generator fails; [`CredentialError::Interrupted`] when the
    /// blocking task does not finish.
    pub async fn hash(&self, digest: &ClientPasswordDigest) -> Result<PasswordHash, CredentialError> {
        let digest = digest.clone();
        self.run(move |hasher| hasher.hash_blocking(&digest)).await
    }

    /// Whether `digest` matches the stored credential. Constant-time in the comparison of the outputs.
    ///
    /// # Errors
    /// [`CredentialError::MalformedHash`] when the stored hash cannot be read; [`CredentialError::Interrupted`] when
    /// the blocking task does not finish.
    pub async fn verify(&self, stored: &PasswordHash, digest: &ClientPasswordDigest) -> Result<bool, CredentialError> {
        let (stored, digest) = (stored.clone(), digest.clone());
        self.run(move |hasher| hasher.verify_blocking(&stored, &digest)).await
    }

    /// The same work as [`verify`](Self::verify), for a login name that has no account: the answer for an unknown
    /// name then takes as long as for a wrong password, so timing does not reveal which names exist. Always `false`.
    ///
    /// # Errors
    /// [`CredentialError::Interrupted`] when the blocking task does not finish.
    pub async fn verify_unknown(&self, digest: &ClientPasswordDigest) -> Result<bool, CredentialError> {
        let digest = digest.clone();
        self.run(move |hasher| {
            hasher.verify_unknown_blocking(&digest);
            Ok(false)
        })
        .await
    }

    /// [`hash`](Self::hash) on the calling thread, without the concurrency bound.
    ///
    /// # Errors
    /// As [`hash`](Self::hash), except [`CredentialError::Interrupted`].
    pub fn hash_blocking(&self, digest: &ClientPasswordDigest) -> Result<PasswordHash, CredentialError> {
        let hash = self.argon2().hash_password(digest.as_bytes()).map_err(|e| match e {
            password_hash::Error::RngFailure => CredentialError::Salt,
            _ => CredentialError::InvalidParams,
        })?;
        Ok(PasswordHash(hash.to_string().into()))
    }

    /// [`verify`](Self::verify) on the calling thread, without the concurrency bound.
    ///
    /// # Errors
    /// As [`verify`](Self::verify), except [`CredentialError::Interrupted`].
    pub fn verify_blocking(
        &self,
        stored: &PasswordHash,
        digest: &ClientPasswordDigest,
    ) -> Result<bool, CredentialError> {
        let parsed = PhcHash::new(stored.as_str()).map_err(|_| CredentialError::MalformedHash)?;
        // The hash carries its own parameters; `self.params` only applies to new hashes.
        match self.argon2().verify_password(digest.as_bytes(), &parsed) {
            Ok(()) => Ok(true),
            Err(password_hash::Error::PasswordInvalid) => Ok(false),
            Err(_) => Err(CredentialError::MalformedHash),
        }
    }

    /// [`verify_unknown`](Self::verify_unknown) on the calling thread, without the concurrency bound.
    pub fn verify_unknown_blocking(&self, digest: &ClientPasswordDigest) {
        let mut output = [0; Params::DEFAULT_OUTPUT_LEN];
        // Same parameters, same cost; the parameters were accepted in `new`, so this cannot fail on them.
        let _ = self
            .argon2()
            .hash_password_into(digest.as_bytes(), DECOY_SALT, &mut output);
    }

    fn argon2(&self) -> Argon2<'static> {
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params.clone())
    }

    /// Runs `work` on the blocking pool once a turn is free. The turn moves into the task, so a caller that stops
    /// waiting (a client that disconnects) does not let more than `max_concurrent` hashes run.
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, CredentialError> + Send + 'static,
    ) -> Result<T, CredentialError> {
        let turn = Arc::clone(&self.turns)
            .acquire_owned()
            .await
            .map_err(|_| CredentialError::Interrupted)?;
        let hasher = self.clone();
        tokio::task::spawn_blocking(move || {
            let result = work(&hasher);
            drop(turn);
            result
        })
        .await
        .map_err(|_| CredentialError::Interrupted)?
    }
}

impl fmt::Debug for CredentialHasher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CredentialHasher")
            .field("params", &self.params)
            .field("free_turns", &self.turns.available_permits())
            .finish()
    }
}
