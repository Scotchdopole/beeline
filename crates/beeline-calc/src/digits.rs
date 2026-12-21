//! A number as sign, significant digits and decimal exponent, for rounding and display.

use rust_decimal::Decimal;

use crate::eval::Num;

/// `±d₀.d₁d₂… × 10^exponent`; no leading or trailing zeros in `digits` (empty = 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Digits {
    pub negative: bool,
    pub digits: Vec<u8>,
    pub exponent: i32,
}

impl Digits {
    pub fn from_num(n: Num) -> Digits {
        match n {
            Num::Exact(d) => Digits::from_decimal(d),
            Num::Approx(f) => Digits::from_f64(f),
        }
    }

    fn zero() -> Digits {
        Digits { negative: false, digits: Vec::new(), exponent: 0 }
    }

    fn from_decimal(d: Decimal) -> Digits {
        if d.is_zero() {
            return Digits::zero();
        }
        let text = d.mantissa().unsigned_abs().to_string();
        let exponent = text.len() as i32 - 1 - d.scale() as i32;
        Digits { negative: d.is_sign_negative(), digits: text.bytes().map(|b| b - b'0').collect(), exponent }
            .trimmed()
    }

    fn from_f64(f: f64) -> Digits {
        if f == 0.0 || !f.is_finite() {
            return Digits::zero();
        }
        // Shortest representation that reads back as the same f64, e.g. "4.9999999999999994e-1".
        let text = format!("{:e}", f.abs());
        let (mantissa, exponent) = text.split_once('e').unwrap_or((text.as_str(), "0"));
        Digits {
            negative: f < 0.0,
            digits: mantissa.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect(),
            exponent: exponent.parse().unwrap_or(0),
        }
        .trimmed()
    }

    fn trimmed(mut self) -> Digits {
        while self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        if self.digits.is_empty() {
            return Digits::zero();
        }
        self
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// Rounded to `significant` digits, halves away from zero.
    pub fn rounded(&self, significant: usize) -> Digits {
        if self.digits.len() <= significant {
            return self.clone();
        }
        let mut digits = self.digits[..significant].to_vec();
        let mut exponent = self.exponent;
        if self.digits[significant] >= 5 {
            let mut i = digits.len();
            loop {
                if i == 0 {
                    // 9.99… rounded up to 10.
                    digits.insert(0, 1);
                    digits.pop();
                    exponent += 1;
                    break;
                }
                i -= 1;
                if digits[i] == 9 {
                    digits[i] = 0;
                } else {
                    digits[i] += 1;
                    break;
                }
            }
        }
        Digits { negative: self.negative, digits, exponent }.trimmed()
    }

    /// The same value as an exact decimal, if it fits.
    pub fn to_decimal(&self) -> Option<Decimal> {
        if self.is_zero() {
            return Some(Decimal::ZERO);
        }
        let mut mantissa: i128 = 0;
        for &d in &self.digits {
            mantissa = mantissa.checked_mul(10)?.checked_add(i128::from(d))?;
        }
        let scale = self.digits.len() as i32 - 1 - self.exponent;
        let (mantissa, scale) = if scale < 0 {
            (mantissa.checked_mul(10i128.checked_pow(scale.unsigned_abs())?)?, 0)
        } else {
            (mantissa, scale as u32)
        };
        let value = Decimal::try_from_i128_with_scale(mantissa, scale).ok()?;
        Some(if self.negative { -value } else { value })
    }

    /// Integer and fraction digits for positional notation (no sign).
    pub fn positional(&self) -> (String, String) {
        if self.is_zero() {
            return ("0".into(), String::new());
        }
        let digit = |d: &u8| char::from(b'0' + d);
        if self.exponent < 0 {
            let zeros = "0".repeat((-self.exponent - 1) as usize);
            return ("0".into(), zeros + &self.digits.iter().map(digit).collect::<String>());
        }
        let whole = self.exponent as usize + 1;
        let mut integer: String = self.digits.iter().take(whole).map(digit).collect();
        while integer.len() < whole {
            integer.push('0');
        }
        let fraction = self.digits.iter().skip(whole).map(digit).collect();
        (integer, fraction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(f: f64) -> Digits {
        Digits::from_f64(f)
    }

    #[test]
    fn rounding_carries() {
        let r = d(0.49999999999999994).rounded(15);
        assert_eq!((r.digits.clone(), r.exponent), (vec![5], -1));
        let r = d(999_999.5).rounded(3);
        assert_eq!((r.digits, r.exponent), (vec![1], 6));
    }

    #[test]
    fn positional_parts() {
        assert_eq!(d(1234.5).positional(), ("1234".into(), "5".into()));
        assert_eq!(d(0.00125).positional(), ("0".into(), "00125".into()));
        assert_eq!(d(1e3).positional(), ("1000".into(), String::new()));
    }

    #[test]
    fn decimal_round_trip() {
        let value: Decimal = "-12.034".parse().unwrap_or_default();
        assert_eq!(Digits::from_decimal(value).to_decimal(), Some(value));
        assert_eq!(d(2e20).to_decimal(), "200000000000000000000".parse().ok());
    }
}
