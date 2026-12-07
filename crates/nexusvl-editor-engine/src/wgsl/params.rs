//! The uniform buffer behind a shader's parameters.
//!
//! Ported from Concat v0.2.13 `crates/concat-effects/src/shader.rs`
//! (AGPL-3.0-or-later — the same licence as this repository).
//!
//! The layout is naga's: the offsets were read from the module when the
//! shader was compiled, and this writes the values where naga says they
//! go. A parameter's value comes from the applied set, else from the
//! package's default.

use crate::effects::ParamType;
use super::compile::{Slot, MAX_CURVE_POINTS};
use std::collections::BTreeMap;

/// The `Params` uniform for `values`, laid out to `slots` over a
/// buffer of `span` bytes.
///
/// A wheel is three f32s (`x`, `y` and the master `m`), a point two,
/// a colour four (the packed RGBA the document stores), a curve eight
/// points of four (the point, its slope and how many points there are).
pub fn lay_params(
    slots: &[Slot],
    span: usize,
    values: &BTreeMap<String, f64>,
    defaults: &BTreeMap<String, f64>,
) -> Vec<u8> {
    let mut bytes = vec![0u8; span];
    let mut put = |offset: usize, value: f64| {
        let at = offset..offset + 4;
        if at.end <= bytes.len() {
            bytes[at].copy_from_slice(&(value as f32).to_le_bytes());
        }
    };
    let default_of = |key: &str| defaults.get(key).copied().unwrap_or(0.0);
    for slot in slots {
        match slot.kind {
            ParamType::Wheel => {
                let sub = |axis: &str| values.get(&format!("{}.{axis}", slot.key)).copied();
                put(slot.offset, sub("x").unwrap_or(0.0));
                put(slot.offset + 4, sub("y").unwrap_or(0.0));
                put(slot.offset + 8, sub("m").unwrap_or_else(|| default_of(&slot.key)));
            }
            ParamType::Curve => {
                let points = curve_points(values, &slot.key);
                let slopes = monotone_slopes(&points);
                for (index, (&(x, y), slope)) in points.iter().zip(slopes).enumerate() {
                    let at = slot.offset + index * 16;
                    put(at, x);
                    put(at + 4, y);
                    put(at + 8, slope);
                    put(at + 12, points.len() as f64);
                }
            }
            ParamType::Point => {
                put(
                    slot.offset,
                    values
                        .get(&format!("{}.x", slot.key))
                        .copied()
                        .unwrap_or(0.5),
                );
                put(
                    slot.offset + 4,
                    values
                        .get(&format!("{}.y", slot.key))
                        .copied()
                        .unwrap_or(0.5),
                );
            }
            ParamType::Color => {
                // Packed RGBA in one number, as the document stores it.
                let packed = values.get(&slot.key).copied().unwrap_or(0.0).max(0.0) as u32;
                for (index, shift) in [24u32, 16, 8, 0].into_iter().enumerate() {
                    put(
                        slot.offset + index * 4,
                        f64::from((packed >> shift) & 0xff) / 255.0,
                    );
                }
            }
            _ => {
                let fallback = default_of(&slot.key);
                put(
                    slot.offset,
                    values.get(&slot.key).copied().unwrap_or(fallback),
                );
            }
        }
    }
    bytes
}

/// A curve's points as the document stores them under `key`, in the unit
/// square and in order along it, at most `MAX_CURVE_POINTS`; a curve with
/// fewer than two is the straight line from black to white. Two points at
/// one place along the curve are one, the later.
pub fn curve_points(values: &BTreeMap<String, f64>, key: &str) -> Vec<(f64, f64)> {
    let mut points: Vec<(f64, f64)> = (0..MAX_CURVE_POINTS)
        .filter_map(|n| {
            let x = values.get(&format!("{key}.{n}.x"))?;
            let y = values.get(&format!("{key}.{n}.y"))?;
            (x.is_finite() && y.is_finite()).then(|| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
        })
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points.dedup_by(|later, earlier| {
        let same = (later.0 - earlier.0).abs() < 1e-6;
        if same {
            *earlier = *later;
        }
        same
    });
    if points.len() < 2 {
        return vec![(0.0, 0.0), (1.0, 1.0)];
    }
    points
}

/// The slope a curve leaves each of its points at: Fritsch and Carlson's
/// (1980), so a curve through points that climb climbs everywhere between
/// them, and one that turns never overshoots its points.
pub fn monotone_slopes(points: &[(f64, f64)]) -> Vec<f64> {
    let n = points.len();
    if n < 2 {
        return vec![1.0; n];
    }
    let secants: Vec<f64> = points
        .windows(2)
        .map(|pair| (pair[1].1 - pair[0].1) / (pair[1].0 - pair[0].0).max(1e-9))
        .collect();
    let mut slopes = vec![0.0; n];
    slopes[0] = secants[0];
    slopes[n - 1] = secants[n - 2];
    for k in 1..n - 1 {
        slopes[k] = if secants[k - 1] * secants[k] > 0.0 {
            (secants[k - 1] + secants[k]) / 2.0
        } else {
            0.0
        };
    }
    for k in 0..n - 1 {
        if secants[k] == 0.0 {
            slopes[k] = 0.0;
            slopes[k + 1] = 0.0;
            continue;
        }
        let a = slopes[k] / secants[k];
        let b = slopes[k + 1] / secants[k];
        let length = (a * a + b * b).sqrt();
        if length > 3.0 {
            slopes[k] = 3.0 / length * a * secants[k];
            slopes[k + 1] = 3.0 / length * b * secants[k];
        }
    }
    slopes
}
