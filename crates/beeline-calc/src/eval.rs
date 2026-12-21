//! Evaluates the AST. Exact decimal arithmetic wherever possible; `f64` only for
//! roots, logarithms, trigonometry, fractional powers and results beyond the
//! decimal range (ADR-004).

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};

use crate::digits::Digits;
use crate::parse::{BinOp, Constant, Expr, Func};

/// Why a complete expression has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcError {
    DivideByZero,
    TooLarge,
    /// Square root or logarithm outside its domain.
    NoRealResult,
    /// `tan(90)` and the like.
    Undefined,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Num {
    Exact(Decimal),
    Approx(f64),
}

/// Exponents above this are computed with `f64` (the result is huge or tiny anyway).
const MAX_EXACT_EXPONENT: i64 = 4096;

impl Num {
    pub(crate) fn to_f64(self) -> f64 {
        match self {
            Num::Exact(d) => d.to_f64().unwrap_or(f64::NAN),
            Num::Approx(f) => f,
        }
    }

    fn is_zero(self) -> bool {
        match self {
            Num::Exact(d) => d.is_zero(),
            Num::Approx(f) => f == 0.0,
        }
    }

    /// A finite `f64`, or the matching error.
    fn approx(f: f64) -> Result<Num, CalcError> {
        if f.is_nan() {
            Err(CalcError::NoRealResult)
        } else if f.is_infinite() {
            Err(CalcError::TooLarge)
        } else {
            Ok(Num::Approx(f))
        }
    }

    /// Result of a function computed with `f64`: rounded to 15 significant digits,
    /// and kept exact when that leaves a short number (`sin(30)` = 0.5, `log(1000)` = 3),
    /// so later steps stay exact.
    fn rounded(f: f64) -> Result<Num, CalcError> {
        let n = Num::approx(f)?;
        let digits = Digits::from_num(n).rounded(15);
        if digits.digits.len() <= 12
            && let Some(d) = digits.to_decimal()
        {
            return Ok(Num::Exact(d));
        }
        Ok(n)
    }
}

pub(crate) fn evaluate(expr: &Expr) -> Result<Num, CalcError> {
    match expr {
        Expr::Number(text) => Ok(number(text)),
        Expr::Constant(Constant::Pi) => Ok(Num::Approx(std::f64::consts::PI)),
        Expr::Constant(Constant::E) => Ok(Num::Approx(std::f64::consts::E)),
        Expr::Neg(inner) => Ok(match evaluate(inner)? {
            Num::Exact(d) => Num::Exact(-d),
            Num::Approx(f) => Num::Approx(-f),
        }),
        Expr::Percent(inner) => divide(evaluate(inner)?, Num::Exact(Decimal::ONE_HUNDRED)),
        Expr::Binary(op @ (BinOp::Add | BinOp::Sub), left, right) if right.is_percent() => {
            // Calculator-style percent: `200 + 10%` = 220, `200 − 10%` = 180.
            let base = evaluate(left)?;
            let share = multiply(base, evaluate(right)?)?;
            if *op == BinOp::Add { add(base, share) } else { subtract(base, share) }
        }
        Expr::Binary(op, left, right) => {
            let (a, b) = (evaluate(left)?, evaluate(right)?);
            match op {
                BinOp::Add => add(a, b),
                BinOp::Sub => subtract(a, b),
                BinOp::Mul => multiply(a, b),
                BinOp::Div => divide(a, b),
                BinOp::Pow => power(a, b),
            }
        }
        Expr::Call(func, arg) => call(*func, evaluate(arg)?),
    }
}

fn number(text: &str) -> Num {
    let mut text = text.trim_end_matches('.').to_owned();
    if text.starts_with('.') {
        text.insert(0, '0');
    }
    match text.parse::<Decimal>() {
        Ok(d) => Num::Exact(d),
        // Longer than a decimal holds.
        Err(_) => Num::Approx(text.parse::<f64>().unwrap_or(f64::INFINITY)),
    }
}

fn add(a: Num, b: Num) -> Result<Num, CalcError> {
    if let (Num::Exact(x), Num::Exact(y)) = (a, b)
        && let Some(sum) = x.checked_add(y)
    {
        return Ok(Num::Exact(sum));
    }
    Num::approx(a.to_f64() + b.to_f64())
}

fn subtract(a: Num, b: Num) -> Result<Num, CalcError> {
    let negated = match b {
        Num::Exact(d) => Num::Exact(-d),
        Num::Approx(f) => Num::Approx(-f),
    };
    add(a, negated)
}

fn multiply(a: Num, b: Num) -> Result<Num, CalcError> {
    if let (Num::Exact(x), Num::Exact(y)) = (a, b)
        && let Some(product) = x.checked_mul(y)
        // A product too small for a decimal rounds to 0.
        && (!product.is_zero() || x.is_zero() || y.is_zero())
    {
        return Ok(Num::Exact(product));
    }
    Num::approx(a.to_f64() * b.to_f64())
}

fn divide(a: Num, b: Num) -> Result<Num, CalcError> {
    if b.is_zero() {
        return Err(CalcError::DivideByZero);
    }
    if let (Num::Exact(x), Num::Exact(y)) = (a, b)
        && let Some(quotient) = x.checked_div(y)
        && (!quotient.is_zero() || x.is_zero())
    {
        return Ok(Num::Exact(quotient));
    }
    Num::approx(a.to_f64() / b.to_f64())
}

fn power(base: Num, exponent: Num) -> Result<Num, CalcError> {
    if let (Num::Exact(b), Num::Exact(e)) = (base, exponent)
        && e.fract().is_zero()
        && let Some(n) = e.to_i64()
        && n.abs() <= MAX_EXACT_EXPONENT
    {
        if b.is_zero() && n < 0 {
            return Err(CalcError::DivideByZero);
        }
        if let Some(p) = exact_power(b, n.unsigned_abs()) {
            if n >= 0 {
                return Ok(Num::Exact(p));
            }
            return divide(Num::Exact(Decimal::ONE), Num::Exact(p));
        }
    }
    let (b, e) = (base.to_f64(), exponent.to_f64());
    if b == 0.0 && e < 0.0 {
        return Err(CalcError::DivideByZero);
    }
    Num::approx(b.powf(e))
}

/// `base^n` by repeated squaring; `None` when it leaves the decimal range.
fn exact_power(base: Decimal, mut n: u64) -> Option<Decimal> {
    let mut result = Decimal::ONE;
    let mut square = base;
    while n > 0 {
        if n & 1 == 1 {
            result = result.checked_mul(square)?;
        }
        n >>= 1;
        if n > 0 {
            square = square.checked_mul(square)?;
        }
    }
    // Too small for a decimal: let f64 handle it.
    (!result.is_zero() || base.is_zero()).then_some(result)
}

fn call(func: Func, x: Num) -> Result<Num, CalcError> {
    match func {
        Func::Abs => Ok(match x {
            Num::Exact(d) => Num::Exact(d.abs()),
            Num::Approx(f) => Num::Approx(f.abs()),
        }),
        Func::Round => Ok(match x {
            Num::Exact(d) => Num::Exact(d.round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)),
            Num::Approx(f) => Num::Approx(f.round()),
        }),
        Func::Sqrt => {
            let f = x.to_f64();
            if f < 0.0 {
                return Err(CalcError::NoRealResult);
            }
            Num::rounded(f.sqrt())
        }
        Func::Ln | Func::Log => {
            let f = x.to_f64();
            if f <= 0.0 {
                return Err(CalcError::NoRealResult);
            }
            Num::rounded(if func == Func::Ln { f.ln() } else { f.log10() })
        }
        Func::Sin | Func::Cos | Func::Tan => trig(func, x),
    }
}

/// Trigonometry in degrees. Whole multiples of 90° are exact.
fn trig(func: Func, x: Num) -> Result<Num, CalcError> {
    let full = Decimal::from(360);
    let quarter = Decimal::from(90);
    let degrees = match x {
        Num::Exact(d) => {
            let mut r = d % full;
            if r.is_sign_negative() {
                r += full;
            }
            if (r % quarter).is_zero() {
                let q = (r / quarter).to_i64().unwrap_or(0);
                let exact = |v: i64| Ok(Num::Exact(Decimal::from(v)));
                return match func {
                    Func::Sin => exact([0, 1, 0, -1][(q & 3) as usize]),
                    Func::Cos => exact([1, 0, -1, 0][(q & 3) as usize]),
                    _ if q % 2 == 1 => Err(CalcError::Undefined),
                    _ => exact(0),
                };
            }
            r.to_f64().unwrap_or(f64::NAN)
        }
        Num::Approx(f) => f.rem_euclid(360.0),
    };
    let radians = degrees.to_radians();
    Num::rounded(match func {
        Func::Sin => radians.sin(),
        Func::Cos => radians.cos(),
        _ => radians.tan(),
    })
}

