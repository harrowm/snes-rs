//! The SA-1 arithmetic unit (`$2250-$2254`, results at `$2306-$230B`): signed 16x16 multiply,
//! signed/unsigned 16-bit divide, and multiply-accumulate into a 40-bit sum.
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Math {
    /// 0 multiply, 1 divide, 2 multiply-accumulate.
    mode: u8,
    ma: u16,
    mb: u16,
    /// What the result registers show (40 bits, kept sign-extended).
    result: i64,
    /// The running sum of multiply-accumulate.
    sum: i64,
    overflow: bool,
}

impl Math {
    /// `$2250` MCNT: the mode. Setting bit 1 clears the sum; the overflow flag clears too.
    pub fn write_control(&mut self, v: u8) {
        self.mode = v & 3;
        if v & 2 != 0 {
            self.sum = 0;
        }
        self.overflow = false;
    }

    /// `$2251/$2252` the first operand (signed), `$2253/$2254` the second. Writing `$2254` starts
    /// the operation, which the chip finishes in 5-6 of its cycles *(verify V20: here it is instant)*.
    pub fn write_operand(&mut self, index: u8, v: u8) {
        match index {
            0 => self.ma = self.ma & 0xFF00 | u16::from(v),
            1 => self.ma = self.ma & 0x00FF | u16::from(v) << 8,
            2 => self.mb = self.mb & 0xFF00 | u16::from(v),
            _ => {
                self.mb = self.mb & 0x00FF | u16::from(v) << 8;
                self.start();
            }
        }
    }

    fn start(&mut self) {
        match self.mode {
            1 => {
                // The dividend is signed and the divisor unsigned; the remainder is never negative,
                // so the quotient rounds down. Dividing by zero gives zero *(verify V20)*.
                let (a, b) = (i32::from(self.ma as i16), i32::from(self.mb));
                let (q, r) = if b == 0 {
                    (0, 0)
                } else {
                    (a.div_euclid(b), a.rem_euclid(b))
                };
                self.result = i64::from(r) << 16 | i64::from(q as u16);
                self.ma = 0;
            }
            mode => {
                let product = i64::from(self.ma as i16) * i64::from(self.mb as i16);
                if mode == 2 {
                    let sum = self.sum + product;
                    // 40 bits, two's complement.
                    let wrapped = (sum << 24) >> 24;
                    self.overflow |= wrapped != sum;
                    self.sum = wrapped;
                    self.result = wrapped;
                } else {
                    self.result = product;
                }
            }
        }
        self.mb = 0;
    }

    /// Result byte `index` (0-4) of `$2306-$230A`.
    pub fn result_byte(&self, index: u8) -> u8 {
        (self.result >> (8 * u32::from(index.min(4)))) as u8
    }

    /// `$230B`: bit 7 is the sum overflow flag.
    pub fn overflow_flag(&self) -> u8 {
        u8::from(self.overflow) << 7
    }

    /// The first operand register, for tests.
    pub fn ma(&self) -> u16 {
        self.ma
    }

    /// The second operand register, for tests.
    pub fn mb(&self) -> u16 {
        self.mb
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(m: &mut Math, a: u16, b: u16) {
        m.write_operand(0, a as u8);
        m.write_operand(1, (a >> 8) as u8);
        m.write_operand(2, b as u8);
        m.write_operand(3, (b >> 8) as u8);
    }

    fn result(m: &Math) -> i64 {
        (0..5).fold(0i64, |acc, i| acc | i64::from(m.result_byte(i)) << (8 * i))
    }

    #[test]
    fn multiplies_signed_and_destroys_only_the_second_operand() {
        let mut m = Math::default();
        run(&mut m, 300, 200);
        assert_eq!(result(&m), 60_000);
        assert_eq!((m.ma(), m.mb()), (300, 0));
        run(&mut m, (-3i16) as u16, 7);
        assert_eq!(result(&m) as i32, -21, "low 32 bits are the signed product");
        assert_eq!(m.result_byte(4), 0xFF, "and the fifth byte sign-extends it");
    }

    #[test]
    fn divides_with_an_unsigned_divisor_and_a_non_negative_remainder() {
        let mut m = Math::default();
        m.write_control(1);
        run(&mut m, 1000, 7);
        assert_eq!(result(&m) & 0xFFFF, 142);
        assert_eq!(result(&m) >> 16 & 0xFFFF, 6);
        assert_eq!((m.ma(), m.mb()), (0, 0), "both operands are used up");
        run(&mut m, (-7i16) as u16, 2);
        assert_eq!(result(&m) as u16 as i16, -4, "rounds down");
        assert_eq!(
            result(&m) >> 16 & 0xFFFF,
            1,
            "so the remainder stays positive"
        );
        run(&mut m, 5, 0);
        assert_eq!(result(&m), 0, "division by zero gives zero");
        // -32768 / 65535 rounds down to -1 remainder 32767; a signed divisor (-1) would give 32768.
        run(&mut m, 0x8000, 0xFFFF);
        assert_eq!(result(&m) as u16 as i16, -1, "the divisor is unsigned");
        assert_eq!(result(&m) >> 16 & 0xFFFF, 0x7FFF);
    }

    #[test]
    fn multiply_accumulate_keeps_a_40_bit_sum_until_it_is_reset() {
        let mut m = Math::default();
        m.write_control(2);
        run(&mut m, 100, 100);
        run(&mut m, 100, 100);
        assert_eq!(result(&m), 20_000);
        m.write_control(2);
        run(&mut m, 1, 1);
        assert_eq!(result(&m), 1, "writing mode 2 again clears the sum");
        assert_eq!(m.overflow_flag(), 0);
    }

    #[test]
    fn the_sum_flags_an_overflow_past_40_bits() {
        let mut m = Math::default();
        m.write_control(2);
        // 0x7FFF * 0x7FFF is nearly 2^30; 2^39 / 2^30 = 512 additions reach the limit.
        for _ in 0..511 {
            run(&mut m, 0x7FFF, 0x7FFF);
        }
        assert_eq!(m.overflow_flag(), 0);
        for _ in 0..4 {
            run(&mut m, 0x7FFF, 0x7FFF);
        }
        assert_eq!(m.overflow_flag(), 0x80);
        m.write_control(0);
        assert_eq!(m.overflow_flag(), 0, "a new mode clears it");
    }
}
