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

#[cfg(test)]
mod tests {
    use super::Writer;
    use alloc::format;
    use alloc::string::{String, ToString};

    fn u(value: u64) -> String {
        let mut out = String::new();
        Writer::new(&mut out).push_u64(value);
        out
    }

    fn i(value: i64) -> String {
        let mut out = String::new();
        Writer::new(&mut out).push_i64(value);
        out
    }

    #[test]
    fn every_small_number_and_its_neighbours_of_each_power_of_ten() {
        for value in 0..=105 {
            assert_eq!(u(value), format!("{value}"));
        }
        let mut power = 1u64;
        loop {
            for value in [power - 1, power, power + 1] {
                assert_eq!(u(value), format!("{value}"));
            }
            let Some(next) = power.checked_mul(10) else { break };
            power = next;
        }
    }

    #[test]
    fn odd_and_even_digit_counts_and_the_extremes() {
        // 1, 12, 123, ... up to twenty digits: the pair loop ends on one digit or on two.
        let mut value = 0u64;
        for digits in 1..=20u64 {
            value = value * 10 + digits % 10;
            assert_eq!(u(value).len(), usize::try_from(digits).unwrap());
            assert_eq!(u(value), value.to_string());
        }
        assert_eq!(u(u64::MAX), "18446744073709551615");
        assert_eq!(i(i64::MAX), "9223372036854775807");
        assert_eq!(i(i64::MIN), "-9223372036854775808");
        assert_eq!(i(-1), "-1");
        assert_eq!(i(-10), "-10");
        assert_eq!(i(0), "0");
    }

    #[test]
    fn numbers_append_to_what_the_buffer_holds() {
        let mut out = String::from("in 1 ");
        let mut writer = Writer::new(&mut out);
        writer.push_u64(7);
        writer.separator(b' ');
        writer.push_u64(1234);
        assert_eq!(out, "in 1 7 1234");
    }
}
