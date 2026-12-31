//! The numeric boundary. Preserve integer units through an operation, even above 2^53.
use super::Value::{self, *};
use crate::units::{self, OVERFLOW, SIZE, round};
use num_bigint::BigInt;
use num_rational::BigRational as Ratio;
use num_traits::{ToPrimitive, Zero};
const DIV_ZERO: &str = "division by zero";
/// Keep the shortest round-trip precision but resolve equal decimal distances to even.
pub fn decimal(n: f64) -> String {
    if n == 0. {
        return "0".into();
    }
    let shortest = n.to_string();
    if let Some((_, tail)) = shortest.split_once('.') {
        format!("{n:.digits$}", digits = tail.len())
    } else {
        shortest
    }
}
pub fn real(v: f64) -> Result<Value, String> {
    if !v.is_finite() {
        return Err("expected a finite real number".into());
    }
    Ok(Real(if v == 0. { 0. } else { v }))
}
fn int(v: BigInt) -> Result<Value, String> {
    if v.bits() > 65536 {
        return Err(SIZE.into());
    }
    Ok(Int(v))
}
pub fn literal(s: &str) -> Result<Value, String> {
    use units::Quantity;
    match units::quantity(s)? {
        Some(Quantity::Angle(n)) => Ok(Angle(n)),
        Some(Quantity::Length(n)) => Ok(Length(n)),
        None if s.contains(['.', 'e', 'E']) => real(s.parse().map_err(|_| "invalid real number")?),
        None => int(s.parse().map_err(|_| "invalid integer")?),
    }
}
pub fn unary(op: &str, v: Value) -> Result<Value, String> {
    Ok(match (op, v) {
        ("!", Bool(x)) => Bool(!x),
        ("-", Int(x)) => Int(-x),
        ("-", Real(x)) => return real(-x),
        ("-", Length(x)) => Length(x.checked_neg().ok_or(OVERFLOW)?),
        ("-", Angle(x)) => Angle(x.checked_neg().ok_or(OVERFLOW)?),
        _ => return Err("invalid unary operation".into()),
    })
}

fn scale(q: i64, v: &Value, op: &str) -> Result<i64, String> {
    let n = Ratio::from_integer(q.into());
    let k = match v {
        Int(x) => Ratio::from_integer(x.clone()),
        Real(x) => Ratio::from_float(*x).ok_or(OVERFLOW)?,
        _ => return Err("expected a scalar".into()),
    };
    match op {
        "*" => round(n * k),
        "/" if k.is_zero() => Err(DIV_ZERO.into()),
        "/" => round(n / k),
        _ => Err("invalid scale".into()),
    }
}
fn compare<T: PartialOrd>(a: T, op: &str, b: T) -> Result<Value, String> {
    Ok(Bool(match op {
        "==" => a == b,
        "!=" => a != b,
        ">" => a > b,
        "<" => a < b,
        ">=" => a >= b,
        "<=" => a <= b,
        _ => return Err("invalid comparison".into()),
    }))
}
fn quantity(x: i64, op: &str, y: i64, wrap: fn(i64) -> Value) -> Result<Value, String> {
    match op {
        "+" => Ok(wrap(x.checked_add(y).ok_or(OVERFLOW)?)),
        "-" => Ok(wrap(x.checked_sub(y).ok_or(OVERFLOW)?)),
        "/" if y == 0 => Err(DIV_ZERO.into()),
        "/" => real(Ratio::new(x.into(), y.into()).to_f64().ok_or(OVERFLOW)?),
        _ => compare(x, op, y),
    }
}
pub fn binary(a: Value, op: &str, b: Value) -> Result<Value, String> {
    match (a, b) {
        (Int(x), Int(y)) => match op {
            "/" | "%" if y.is_zero() => Err(DIV_ZERO.into()),
            "+" => int(x + y),
            "-" => int(x - y),
            "*" => int(x * y),
            "/" => int(x / y),
            "%" => int(x % y),
            _ => compare(x, op, y),
        },
        (Real(x), Real(y)) => match op {
            "/" if y == 0. => Err(DIV_ZERO.into()),
            "+" => real(x + y),
            "-" => real(x - y),
            "*" => real(x * y),
            "/" => real(x / y),
            _ => compare(x, op, y),
        },
        (Length(x), Length(y)) => quantity(x, op, y, Length),
        (Angle(x), Angle(y)) => quantity(x, op, y, Angle),
        (Length(q), v) | (v, Length(q)) => Ok(Length(scale(q, &v, op)?)),
        (Angle(q), v) | (v, Angle(q)) => Ok(Angle(scale(q, &v, op)?)),
        (Text(x), Text(y)) if op == "+" => Ok(Text(format!("{x}{y}").into())),
        (Text(x), Text(y)) => compare(x, op, y),
        (a @ (List(_) | Prefix(..)), b) if op == "+" => {
            Ok(List([a.list()?, b.list()?].concat().into()))
        }
        (Bool(_), Bool(y)) if matches!(op, "&&" | "||") => Ok(Bool(y)),
        (Bool(x), Bool(y)) => compare(x, op, y),
        _ => Err("invalid binary operation".into()),
    }
}
pub fn math(name: &str, x: &Value) -> Result<Value, String> {
    match (name, x) {
        ("sqrt", Real(r)) if *r >= 0. => real(libm::sqrt(*r)),
        ("sqrt", _) => Err("sqrt requires a nonnegative argument".into()),
        ("real", Int(n)) => real(n.to_f64().ok_or(OVERFLOW)?),
        ("sin" | "cos", Angle(a)) => {
            let n = a.rem_euclid(360_000_000);
            if n % 90_000_000 == 0 {
                let offset = usize::from(name == "cos");
                return real([0., 1., 0., -1.][(n as usize / 90_000_000 + offset) % 4]);
            }
            let rad = (n as f64 / 1e6).to_radians();
            real(if name == "sin" {
                libm::sin(rad)
            } else {
                libm::cos(rad)
            })
        }
        _ => Err("invalid math function".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortest_decimal_ties() {
        let halfway = 1e15 + 0.25;
        assert_eq!(decimal(halfway), "1000000000000000.2");
        assert_eq!(decimal(-halfway), "-1000000000000000.2");
        assert_eq!(decimal(1e-5), "0.00001");
        assert_eq!(decimal(-0.), "0");
        assert_eq!(decimal(1e20), "100000000000000000000");
        for n in [
            f64::from_bits(1),
            f64::MAX,
            f64::MIN,
            f64::MIN_POSITIVE,
            0.1,
            1.25,
            1e-30,
        ] {
            assert_eq!(decimal(n).parse::<f64>().unwrap(), n);
        }
    }
    #[test]
    fn exact_dimensions() {
        for (s, n) in [
            ("1pt", 352778),
            ("72pt", 25_400_000),
            ("1.5e-6mm", 2),
            ("0.0000005mm", 0),
        ] {
            assert!(matches!(literal(s),Ok(Length(v)) if v==n));
        }
        assert!(matches!(
            binary(literal("9007199254.740993mm").unwrap(), "*", Real(1.)),
            Ok(Length(9007199254740993))
        ));
        assert!(matches!(
            binary(Length(-3), "/", Int(2.into())),
            Ok(Length(-2))
        ));
        assert!(matches!(
            binary(Length(-1), "/", Int(2.into())),
            Ok(Length(0))
        ));
        assert!(matches!(math("sin", &Angle(-90_000_000)), Ok(Real(-1.))));
        assert!(matches!(binary(Angle(3), "-", Angle(1)), Ok(Angle(2))));
        assert!(matches!(binary(Angle(3), "/", Angle(2)), Ok(Real(1.5))));
        assert!(binary(Angle(1), "/", Real(0.)).is_err());
        assert!(binary(Length(i64::MAX), "+", Length(1)).is_err());
        assert!(literal("3e1000000mm").is_err());
    }
}
