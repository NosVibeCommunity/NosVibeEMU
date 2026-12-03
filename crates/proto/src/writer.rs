//! The writer of packet lines into a reusable buffer.

use alloc::string::String;

/// Writes packet text into a caller-owned `String`. Keep the buffer and clear it between packets: once it has grown
/// to the largest packet, writing never allocates.
#[derive(Debug)]
pub struct Writer<'b> {
    out: &'b mut String,
}

impl<'b> Writer<'b> {
    /// A writer appending to `out`.
    pub const fn new(out: &'b mut String) -> Self {
        Self { out }
    }

    /// Appends text as it is.
    pub fn push_str(&mut self, text: &str) {
        self.out.push_str(text);
    }

    /// Appends one ASCII separator (` `, `.`, `:`, ...).
    pub fn separator(&mut self, separator: u8) {
        self.out.push(char::from(separator));
    }

    /// Appends an unsigned number in decimal.
    pub fn push_u64(&mut self, value: u64) {
        let mut digits = [0_u8; 20];
        self.out
            .extend(decimal(value, &mut digits).iter().map(|&d| char::from(d)));
    }

    /// Appends a signed number in decimal.
    pub fn push_i64(&mut self, value: i64) {
        if value < 0 {
            self.out.push('-');
        }
        self.push_u64(value.unsigned_abs());
    }

    /// The number of bytes written to the buffer so far, including what it held before.
    #[must_use]
    pub fn len(&self) -> usize {
        self.out.len()
    }

    /// Whether the buffer is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    /// Cuts the buffer back to `len` bytes, undoing what was written after [`Writer::len`] returned `len`.
    pub fn truncate(&mut self, len: usize) {
        self.out.truncate(len);
    }
}

/// The decimal digits of `value`, written at the end of `digits`.
pub(crate) fn decimal(mut value: u64, digits: &mut [u8; 20]) -> &[u8] {
    let mut start = digits.len();
    loop {
        start -= 1;
        // `value % 10` is a single digit, so the cast is exact.
        let digit = (value % 10) as u8;
        if let Some(slot) = digits.get_mut(start) {
            *slot = b'0' + digit;
        }
        value /= 10;
        if value == 0 {
            break;
        }
    }
    digits.get(start..).unwrap_or(&[])
}
