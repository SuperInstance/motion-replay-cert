//! The float-to-declared-Q adapter, against an independent exact oracle.
//!
//! `mod oracle` is written from scratch and shares no code with the crate.
//! It recovers the exact dyadic rational of an `f64` from its bit pattern and
//! then decides containment, tightness and the band by exact integer
//! reasoning, with its own overflow handling. A reference that calls the
//! same code proves nothing.

use honest_core::Value;
use motion_replay_cert::{quantize, MotionError, QFormat, SplitMix64, SEED};

/// Seeded readings swept by the property test.
const SAMPLES: usize = 100_000;

mod oracle {
    /// The exact value of a finite `f64` as `(mantissa, exponent)`, meaning
    /// `mantissa * 2^exponent`.
    pub fn exact(v: f64) -> (i128, i32) {
        let bits = v.to_bits();
        let sign: i128 = if bits >> 63 == 1 { -1 } else { 1 };
        let biased = ((bits >> 52) & 0x7ff) as i32;
        let tail = (bits & 0x000f_ffff_ffff_ffff) as i128;
        if biased == 0 {
            (sign * tail, -1074)
        } else {
            (sign * (tail + (1_i128 << 52)), biased - 1075)
        }
    }

    /// The exact floor and ceiling of `mantissa * 2^shift`. `None` when the
    /// oracle itself runs out of range.
    pub fn floor_ceil(m: i128, shift: i32) -> Option<(i128, i128)> {
        if shift >= 0 {
            let t = shift as u32;
            if t > 120 {
                return None;
            }
            let v = m.checked_mul(1_i128.checked_shl(t)?)?;
            Some((v, v))
        } else {
            let s = shift.unsigned_abs();
            if s >= 54 {
                // |m| < 2^54 <= 2^s, so the value lies strictly inside
                // (-1, 1) and the enclosure is decided by sign alone
                let lo = if m < 0 { -1 } else { 0 };
                let hi = if m > 0 { 1 } else { 0 };
                Some((lo, hi))
            } else {
                let den = 1_i128.checked_shl(s)?;
                let lo = m.div_euclid(den);
                let hi = if m.rem_euclid(den) == 0 { lo } else { lo + 1 };
                Some((lo, hi))
            }
        }
    }

    /// Whether `lo <= mantissa * 2^shift <= hi`, decided without multiplying
    /// anything that could overflow.
    pub fn contains(lo: i128, hi: i128, m: i128, shift: i32) -> Option<bool> {
        if shift >= 0 {
            let t = shift as u32;
            if t > 120 {
                return None;
            }
            let v = m.checked_mul(1_i128.checked_shl(t)?)?;
            Some(lo <= v && v <= hi)
        } else {
            let s = shift.unsigned_abs();
            if s >= 54 {
                let upper = if hi >= 1 {
                    true
                } else if hi == 0 {
                    m <= 0
                } else {
                    false
                };
                let lower = if lo <= -1 {
                    true
                } else if lo == 0 {
                    m >= 0
                } else {
                    false
                };
                Some(lower && upper)
            } else {
                let den = 1_i128.checked_shl(s)?;
                Some(lo.checked_mul(den)? <= m && m <= hi.checked_mul(den)?)
            }
        }
    }

    /// Whether `|mantissa * 2^shift - q| <= 1/2`: the chosen integer is
    /// within half of the declared band.
    pub fn within_half_band(q: i128, m: i128, shift: i32) -> Option<bool> {
        if shift >= 0 {
            let t = shift as u32;
            if t > 120 {
                return None;
            }
            let v = m.checked_mul(1_i128.checked_shl(t)?)?;
            Some((v - q).abs() * 2 <= 1)
        } else {
            let s = shift.unsigned_abs();
            if s >= 54 {
                // 2|m| <= 2^54 <= 2^s always holds here, so the only thing
                // left to check is that the adapter rounded to zero
                Some(q == 0)
            } else {
                let den = 1_i128.checked_shl(s)?;
                let num = m - q.checked_mul(den)?;
                Some(num.abs() * 2 <= den)
            }
        }
    }
}

/// One seeded reading, drawn from four different shapes so the sweep covers
/// exact grid values, integers, arbitrary exponents and raw bit patterns.
fn sample(rng: &mut SplitMix64, i: usize) -> f64 {
    match i % 4 {
        0 => f64::from_bits(rng.next_u64()),
        1 => (rng.next_i64_in(-(1 << 31), 1 << 31) as f64) / 65536.0,
        2 => rng.next_i64_in(-(1 << 31), 1 << 31) as f64,
        _ => {
            let m = rng.next_i64_in(-(1 << 52), 1 << 52) as f64;
            let e = rng.next_i64_in(-40, 30) as i32;
            m * 2f64.powi(e)
        }
    }
}

#[test]
fn the_true_rational_is_always_inside_the_returned_interval() {
    let q = QFormat::q16();
    let mut rng = SplitMix64::new(SEED);

    let mut in_band = 0usize;
    let mut refused = 0usize;
    let mut oracle_out_of_range = 0usize;
    let mut violations: Vec<String> = Vec::new();

    for i in 0..SAMPLES {
        let v = sample(&mut rng, i);
        if !v.is_finite() {
            continue;
        }
        let (m, e) = oracle::exact(v);
        let shift = e + i32::from(q.frac_bits);
        let got = quantize(v, &q);

        let (floor, ceil) = match oracle::floor_ceil(m, shift) {
            Some(t) => t,
            None => {
                // the oracle ran out of range: such a value is far outside
                // any declared band and must be refused
                oracle_out_of_range += 1;
                if !matches!(got, Err(MotionError::ReadingOutOfBand)) {
                    violations.push(format!(
                        "sample {i}: {v:?} is past the oracle's range but got {got:?}"
                    ));
                }
                continue;
            }
        };
        let inside_band = floor >= i128::from(q.min) && ceil <= i128::from(q.max);

        match got {
            Err(MotionError::ReadingOutOfBand) => {
                refused += 1;
                if inside_band {
                    violations.push(format!("sample {i}: {v:?} is in band but was refused"));
                }
            }
            Err(other) => {
                violations.push(format!("sample {i}: {v:?} unexpected error {other:?}"));
            }
            Ok(r) => {
                in_band += 1;
                if !inside_band {
                    violations.push(format!("sample {i}: {v:?} is out of band but was accepted"));
                }
                if i128::from(r.lo) != floor || i128::from(r.hi) != ceil {
                    violations.push(format!(
                        "sample {i}: {v:?} enclosure [{}, {}] is not the exact [{}, {}]",
                        r.lo, r.hi, floor, ceil
                    ));
                }
                if oracle::contains(i128::from(r.lo), i128::from(r.hi), m, shift) != Some(true) {
                    violations.push(format!(
                        "sample {i}: {v:?} true value outside [{}, {}]",
                        r.lo, r.hi
                    ));
                }
                if !(r.lo <= r.q && r.q <= r.hi) {
                    violations.push(format!(
                        "sample {i}: {v:?} q={} outside [{}, {}]",
                        r.q, r.lo, r.hi
                    ));
                }
                if r.width() < 0 || r.width() > 1 {
                    violations.push(format!("sample {i}: {v:?} width {}", r.width()));
                }
                if oracle::within_half_band(i128::from(r.q), m, shift) != Some(true) {
                    violations.push(format!(
                        "sample {i}: {v:?} q={} exceeds half the declared band",
                        r.q
                    ));
                }
                if r.band(&q) != q.epsilon() {
                    violations.push(format!(
                        "sample {i}: {v:?} band is not the declared epsilon"
                    ));
                }
            }
        }
    }

    println!(
        "samples={SAMPLES} in_band={in_band} refused={refused} \
         oracle_out_of_range={oracle_out_of_range} violations={}",
        violations.len()
    );
    for v in violations.iter().take(10) {
        println!("VIOLATION {v}");
    }
    assert!(
        violations.is_empty(),
        "{} violations in {SAMPLES} seeded readings",
        violations.len()
    );
    assert!(
        in_band > 10_000,
        "the sweep did not exercise the adapter enough: {in_band}"
    );
}

#[test]
fn known_readings_land_where_the_arithmetic_says() {
    let q = QFormat::q16();
    // (reading, lo, chosen, hi)
    let table: [(f64, i64, i64, i64); 9] = [
        (0.0, 0, 0, 0),
        (-0.0, 0, 0, 0),
        (1.0, 65_536, 65_536, 65_536),
        (-1.0, -65_536, -65_536, -65_536),
        (0.5, 32_768, 32_768, 32_768),
        (0.1, 6_553, 6_554, 6_554),
        (f64::from_bits(1), 0, 0, 1),
        (-f64::from_bits(1), -1, 0, 0),
        (32768.0, 1 << 31, 1 << 31, 1 << 31),
    ];
    for (v, lo, chosen, hi) in table {
        let r = quantize(v, &q).unwrap();
        assert_eq!((r.lo, r.q, r.hi), (lo, chosen, hi), "reading {v:?}");
    }
}

#[test]
fn readings_outside_the_declared_band_are_refused_not_clamped() {
    let q = QFormat::q16();
    // the top of the band itself is representable
    assert!(quantize(32768.0, &q).is_ok());
    // one Q unit past it is not, and is refused rather than clamped
    let over = 32768.0 + 1.0 / 65536.0;
    assert_eq!(
        quantize(over, &q).unwrap_err(),
        MotionError::ReadingOutOfBand
    );
    let under = -32768.0 - 1.0 / 65536.0;
    assert_eq!(
        quantize(under, &q).unwrap_err(),
        MotionError::ReadingOutOfBand
    );
    assert_eq!(
        quantize(f64::MAX, &q).unwrap_err(),
        MotionError::ReadingOutOfBand
    );
    assert_eq!(
        quantize(-f64::MAX, &q).unwrap_err(),
        MotionError::ReadingOutOfBand
    );
}

#[test]
fn non_finite_readings_are_refused() {
    let q = QFormat::q16();
    assert_eq!(quantize(f64::NAN, &q).unwrap_err(), MotionError::NotFinite);
    assert_eq!(
        quantize(f64::INFINITY, &q).unwrap_err(),
        MotionError::NotFinite
    );
    assert_eq!(
        quantize(f64::NEG_INFINITY, &q).unwrap_err(),
        MotionError::NotFinite
    );
}

#[test]
fn the_band_comes_from_the_format_and_never_from_the_data() {
    for bits in [0u8, 1, 8, 15, 16, 30, 62] {
        let q = QFormat::new(bits, -(1_i64 << 62), 1_i64 << 62).unwrap();
        let r = quantize(0.1, &q).unwrap();
        assert_eq!(r.band(&q), q.epsilon());
        assert_eq!(q.epsilon(), Value::ratio(1, 1_u64 << bits).unwrap());
        assert!(r.width() <= 1);
    }
}
