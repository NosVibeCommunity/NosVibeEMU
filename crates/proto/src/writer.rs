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
        if value < 10 {
            self.out.push((b'0' + value as u8) as char);
            return;
        }
        let mut digits = [0_u8; 20];
        if let Ok(text) = core::str::from_utf8(decimal(value, &mut digits)) {
            self.out.push_str(text);
        }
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

/// Two ASCII decimal digits for each value `0..100`.
const DIGIT_PAIRS: &[u8; 200] = b"\
    0001020304050607080910111213141516171819\
    2021222324252627282930313233343536373839\
    4041424344454647484950515253545556575859\
    6061626364656667686970717273747576777879\
    8081828384858687888990919293949596979899";

/// The decimal digits of `value`, written at the end of `digits`.
pub(crate) fn decimal(mut value: u64, digits: &mut [u8; 20]) -> &[u8] {
    let mut start = digits.len();
    while value >= 100 {
        let pair = ((value % 100) as usize) * 2;
        value /= 100;
        start -= 2;
        digits[start] = DIGIT_PAIRS[pair];
        digits[start + 1] = DIGIT_PAIRS[pair + 1];
    }
    if value >= 10 {
        let pair = (value as usize) * 2;
        start -= 2;
        digits[start] = DIGIT_PAIRS[pair];
        digits[start + 1] = DIGIT_PAIRS[pair + 1];
    } else {
        start -= 1;
        digits[start] = b'0' + value as u8;
    }
    digits.get(start..).unwrap_or(&[])
}
