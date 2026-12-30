//! The float-to-declared-Q adapter, with an outward-rounding enclosure.
//!
//! An engine reports channel values as `f64`. This module is the only place
//! in the crate that touches one, and it never does float arithmetic: it reads
//! the IEEE-754 bit pattern, recovers the exact dyadic rational
//! `mantissa * 2^exponent`, and does the rest in `i128`.
//!
//! The result is an **enclosure**, not a point: `lo` and `hi` are the exact
//! floor and ceiling of `value * 2^frac_bits`, so the true rational is always
//! inside `[lo, hi]`, and `q` is the nearest integer inside it (ties to even).
//! Because `hi - lo <= 1`, the error of `q` is at most half of the declared
//! band [`QFormat::epsilon`] — and the band comes from the format, never from
//! the data.
//!
//! The enclosure is checked against the declared band *before* it is
//! returned: a reading whose floor is below `min` or whose ceiling is above
//! `max` is refused, never clamped. Clamping would silently move a value and
//! leave the certificate describing something the reader never saw.

use honest_core::Value;

use crate::error::MotionError;
use crate::program::{QFormat, MAX_FRAC_BITS};

/// A float reading converted into a declared Q format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quantized {
    /// The chosen Q integer, always inside `[lo, hi]`.
    pub q: i64,
    /// `floor(value * 2^frac_bits)`, exact.
    pub lo: i64,
    /// `ceil(value * 2^frac_bits)`, exact.
    pub hi: i64,
}

impl Quantized {
    /// The width of the enclosure in Q units: 0 or 1.
    pub const fn width(&self) -> i64 {
        self.hi - self.lo
    }

    /// The declared quantisation band of the format this reading went into.
    pub fn band(&self, q: &QFormat) -> Value {
        q.epsilon()
    }
}

/// The exact value of a finite `f64` as `(mantissa, exponent)`, meaning
/// `mantissa * 2^exponent`. Subnormals included; the caller has already
/// refused NaN and the infinities.
fn decompose(v: f64) -> (i128, i32) {
    let bits = v.to_bits();
    let negative = (bits >> 63) != 0;
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let frac = (bits & ((1_u64 << 52) - 1)) as i128;
    let (mantissa, exponent) = if biased == 0 {
        (frac, -1074)
    } else {
        (frac | (1_i128 << 52), biased - 1075)
    };
    (if negative { -mantissa } else { mantissa }, exponent)
}

/// `mantissa * 2^shift`, refusing anything that leaves `i128`. A finite
/// `f64` whose scaled value overflows `i128` is far outside any declared
/// band, so refusing it as out of band is the same answer.
fn scale_up(mantissa: i128, shift: u32) -> Result<i128, MotionError> {
    if shift > 120 {
        return Err(MotionError::ReadingOutOfBand);
    }
    let factor = 1_i128
        .checked_shl(shift)
        .ok_or(MotionError::ReadingOutOfBand)?;
    mantissa
        .checked_mul(factor)
        .ok_or(MotionError::ReadingOutOfBand)
}

/// Convert one float reading into `q`'s declared format.
///
/// Refuses a non-finite reading, an unusable format, and any reading whose
/// outward enclosure leaves the declared band.
pub fn quantize(v: f64, q: &QFormat) -> Result<Quantized, MotionError> {
    if !v.is_finite() {
        return Err(MotionError::NotFinite);
    }
    if q.frac_bits > MAX_FRAC_BITS || q.max < q.min {
        return Err(MotionError::BadFormat);
    }
    let (mantissa, exponent) = decompose(v);
    let shift = exponent + q.frac_bits as i32;

    let (lo, hi, chosen) = if shift >= 0 {
        // The scaled value is already an integer: the enclosure is a point.
        let n = scale_up(mantissa, shift as u32)?;
        (n, n, n)
    } else {
        let s = shift.unsigned_abs();
        if s > 126 {
            // |mantissa| < 2^53 < 2^s, so the scaled value lies strictly
            // inside (-1, 1) and the nearest integer is 0.
            let (lo, hi) = if mantissa < 0 {
                (-1_i128, 0_i128)
            } else if mantissa > 0 {
                (0_i128, 1_i128)
            } else {
                (0_i128, 0_i128)
            };
            (lo, hi, 0_i128)
        } else {
            let den = 1_i128 << s;
            let lo = mantissa.div_euclid(den);
            let rem = mantissa.rem_euclid(den);
            let hi = if rem == 0 { lo } else { lo + 1 };
            let twice = rem.checked_mul(2).ok_or(MotionError::Overflow)?;
            let chosen = if twice < den {
                lo
            } else if twice > den {
                hi
            } else if lo & 1 == 0 {
                lo // exact tie: round to even
            } else {
                hi
            };
            (lo, hi, chosen)
        }
    };

    if lo < q.min as i128 || hi > q.max as i128 {
        return Err(MotionError::ReadingOutOfBand);
    }
    Ok(Quantized {
        q: chosen as i64,
        lo: lo as i64,
        hi: hi as i64,
    })
}
