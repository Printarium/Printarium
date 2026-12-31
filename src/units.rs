//! Exact dimensional literals shared by PF, PM and the editor.
use num_bigint::BigInt;
use num_rational::BigRational as Ratio;
use num_traits::{Signed, ToPrimitive};

pub(crate) const SIZE: &str = "number exceeds the evaluation budget";
pub(crate) const OVERFLOW: &str = "quantity out of range";

pub(crate) fn round(v: Ratio) -> Result<i64, String> {
    let (num, den) = v.into_raw();
    let n = num.abs();
    let mut whole = &n / &den;
    let rem = (&n % &den) << 1usize;
    if rem > den || rem == den && whole.bit(0) {
        whole += 1;
    }
    (if num.is_negative() { -whole } else { whole })
        .to_i64()
        .ok_or_else(|| OVERFLOW.into())
}

pub(crate) enum Quantity {
    Length(i64),
    Angle(i64),
}

/// A bare number is a scalar. Check the budget before parsing any digits.
pub(crate) fn quantity(s: &str) -> Result<Option<Quantity>, String> {
    if s.len() > 8192 {
        return Err(SIZE.into());
    }
    if let Some(body) = s.strip_suffix("mm") {
        scaled(body, false).map(Quantity::Length).map(Some)
    } else if let Some(body) = s.strip_suffix("pt") {
        scaled(body, true).map(Quantity::Length).map(Some)
    } else if let Some(body) = s.strip_suffix("deg") {
        scaled(body, false).map(Quantity::Angle).map(Some)
    } else {
        Ok(None)
    }
}

fn scaled(body: &str, points: bool) -> Result<i64, String> {
    let (base, power) = body.split_once(['e', 'E']).unwrap_or((body, "0"));
    let fraction = base.split_once('.').map_or(0, |(_, n)| n.len());
    let pow = power
        .parse::<i32>()
        .map_err(|_| SIZE)?
        .checked_sub(fraction as i32)
        .ok_or(SIZE)?;
    if pow.unsigned_abs() > 16384 {
        return Err(SIZE.into());
    }
    let mantissa: BigInt = base
        .replace('.', "")
        .parse()
        .map_err(|_| "invalid quantity")?;
    let mut v = if points {
        Ratio::new(mantissa * 25_400_000, 72.into())
    } else {
        Ratio::from_integer(mantissa * 1_000_000)
    };
    let scale = BigInt::from(10).pow(pow.unsigned_abs());
    if pow < 0 {
        v /= scale;
    } else {
        v *= scale;
    }
    round(v)
}
