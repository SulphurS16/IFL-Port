//! Mathematics.

use crate::names;
use host::for_game;

for_game! {
    fn acosf(x: f32) -> f32 {
        x.acos()
    }
    fn asinf(x: f32) -> f32 {
        x.asin()
    }
    fn atanf(x: f32) -> f32 {
        x.atan()
    }
    fn atan2(y: f64, x: f64) -> f64 {
        y.atan2(x)
    }
    fn atan2f(y: f32, x: f32) -> f32 {
        y.atan2(x)
    }
    fn tanf(x: f32) -> f32 {
        x.tan()
    }
    fn expf(x: f32) -> f32 {
        x.exp()
    }
    fn exp2f(x: f32) -> f32 {
        x.exp2()
    }
    fn pow(x: f64, y: f64) -> f64 {
        x.powf(y)
    }
    fn powf(x: f32, y: f32) -> f32 {
        x.powf(y)
    }
    fn fmodf(x: f32, y: f32) -> f32 {
        x % y
    }
    /// Sine; with `quarters` of a turn added (1: cosine).
    fn _FSin(x: f32, quarters: u32) -> f32 {
        match quarters & 3 {
            0 => x.sin(),
            1 => x.cos(),
            2 => -x.sin(),
            _ => -x.cos(),
        }
    }
    fn _Sin(x: f64, quarters: u32) -> f64 {
        match quarters & 3 {
            0 => x.sin(),
            1 => x.cos(),
            2 => -x.sin(),
            _ => -x.cos(),
        }
    }
    fn _FSinh(x: f32, times: f32) -> f32 {
        x.sinh() * times
    }
    /// Natural logarithm, or to the base of ten.
    fn _FLog(x: f32, ten: i32) -> f32 {
        if ten != 0 { x.log10() } else { x.ln() }
    }
    fn _Log(x: f64, ten: i32) -> f64 {
        if ten != 0 { x.log10() } else { x.ln() }
    }
    fn __isfinitef(x: f32) -> i32 {
        x.is_finite() as i32
    }
    /// Fraction from a half to one, and the power of two.
    fn frexpf(x: f32, power: *mut i32) -> f32 {
        let (f, p) = if x == 0.0 || !x.is_finite() {
            (x, 0)
        } else {
            // (Very small numbers are made larger first, so that they have a power of their own.)
            let (b, less) = if x.is_subnormal() { ((x * 2f32.powi(32)).to_bits(), 32) } else { (x.to_bits(), 0) };
            (f32::from_bits(b & 0x807F_FFFF | 0x3F00_0000), (b >> 23 & 0xFF) as i32 - 126 - less)
        };
        // SAFETY: the program's own place.
        unsafe { *power = p };
        f
    }
    fn ldexpf(x: f32, power: i32) -> f32 {
        (x as f64 * 2f64.powi(power.clamp(-400, 400))) as f32
    }
}
/// A kind of number in this library's `float.h`: how many digits and powers it has, then three of its values, each in 16 bytes. (Seen used:
/// the first and the last of the three. The order of the six numbers before them is nobody's concern here.)
#[repr(C, align(16))]
struct Kind<T> {
    digits: i32,
    bits: i32,
    most_ten: i32,
    most_two: i32,
    least_ten: i32,
    least_two: i32,
    /// What lies between 1 and the next number.
    step: Value<T>,
    most: Value<T>,
    /// The smallest one held exactly.
    least: Value<T>,
}
#[repr(C, align(16))]
struct Value<T>(T);
static FLOAT: Kind<f32> = Kind { digits: 6, bits: 24, most_ten: 38, most_two: 128, least_ten: -37, least_two: -125, step: Value(f32::EPSILON), most: Value(f32::MAX), least: Value(f32::MIN_POSITIVE) };
static DOUBLE: Kind<f64> = Kind { digits: 15, bits: 53, most_ten: 308, most_two: 1024, least_ten: -307, least_two: -1021, step: Value(f64::EPSILON), most: Value(f64::MAX), least: Value(f64::MIN_POSITIVE) };

names! { acosf, asinf, atanf, atan2, atan2f, tanf, expf, exp2f, pow, powf, fmodf, _FSin, _Sin, _FSinh, _FLog, _Log, __isfinitef, frexpf, ldexpf, _Flt = &raw const FLOAT as usize, _Dbl = &raw const DOUBLE as usize }

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the program reads them: 0x20, 0x30 and 0x40 bytes from the beginning.
    #[test]
    fn the_limits_lie_where_they_are_read() {
        // SAFETY: within the two tables.
        let f = |o: usize| unsafe { *((&raw const FLOAT).cast::<u8>().add(o) as *const f32) };
        let d = |o: usize| unsafe { *((&raw const DOUBLE).cast::<u8>().add(o) as *const f64) };
        assert_eq!((f(0x20), f(0x30), f(0x40)), (f32::EPSILON, f32::MAX, f32::MIN_POSITIVE));
        assert_eq!((d(0x20), d(0x30), d(0x40)), (f64::EPSILON, f64::MAX, f64::MIN_POSITIVE));
        assert_eq!((FLOAT.digits, FLOAT.bits, DOUBLE.digits, DOUBLE.bits), (6, 24, 15, 53));
    }
    #[test]
    fn fractions_and_powers_of_two() {
        for x in [1.0f32, -3.7, 0.1, 1e-40, f32::MAX, f32::MIN_POSITIVE, 0.0] {
            let mut p = 0;
            let f = frexpf(x, &mut p);
            assert!(x == 0.0 || (0.5..1.0).contains(&f.abs()), "{x} {f}");
            assert_eq!(ldexpf(f, p), x);
        }
        assert_eq!((ldexpf(1.0, 200), ldexpf(-1.0, -300)), (f32::INFINITY, -0.0));
        assert!((_FSin(0.5, 1) - 0.5f32.cos()).abs() < 1e-7 && (_FLog(100.0, 1) - 2.0).abs() < 1e-6);
    }
}
