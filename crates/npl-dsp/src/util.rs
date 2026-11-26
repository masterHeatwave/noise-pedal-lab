// SPDX-License-Identifier: GPL-3.0-or-later
//! Small numeric helpers.

/// Convert decibels to linear gain.
#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// Convert linear gain to decibels. Returns `-inf` for zero.
#[inline]
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.abs().log10()
}

/// Linear interpolation between `a` and `b`.
#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Map a normalised 0..1 value onto `min..max` on a logarithmic scale
/// (useful for frequency and gain knobs). `min` must be > 0.
#[inline]
pub fn map_log(t: f32, min: f32, max: f32) -> f32 {
    min * (max / min).powf(t.clamp(0.0, 1.0))
}

/// Replace NaN/inf and denormal-range values with zero.
///
/// Used inside feedback paths so one bad sample can't poison the state forever.
#[inline]
pub fn sanitize(x: f32) -> f32 {
    if x.is_finite() && x.abs() > 1.0e-20 {
        x
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_round_trip() {
        for db in [-60.0, -6.0, 0.0, 6.0, 24.0] {
            assert!((gain_to_db(db_to_gain(db)) - db).abs() < 1e-3);
        }
    }

    #[test]
    fn log_map_endpoints() {
        assert!((map_log(0.0, 20.0, 20_000.0) - 20.0).abs() < 1e-3);
        assert!((map_log(1.0, 20.0, 20_000.0) - 20_000.0).abs() < 1e-1);
    }

    #[test]
    fn sanitize_kills_bad_values() {
        assert_eq!(sanitize(f32::NAN), 0.0);
        assert_eq!(sanitize(f32::INFINITY), 0.0);
        assert_eq!(sanitize(1.0e-30), 0.0);
        assert_eq!(sanitize(0.5), 0.5);
    }
}
