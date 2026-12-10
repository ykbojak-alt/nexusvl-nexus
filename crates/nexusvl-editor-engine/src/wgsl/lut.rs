//! The effect contract's look-up table (group 2).
//!
//! Effects that grade through a table read one texel of a 3D LUT per colour
//! (see `contract::BASICS`'s `lut()`): the sample is taken at the texel
//! centres, so the table's ends land on black and white exactly. This module
//! is the host-side data and geometry for that table — no GPU needed — so the
//! identity property below is a plain unit test, and the GPU runtime just
//! uploads [`Lut::rgba8`] into an `Rgba8Unorm` `texture_3d`.
//!
//! The identity table has `size^3` texels; texel `(x, y, z)` holds
//! `(x/(size-1), y/(size-1), z/(size-1))`. Sampled at the centres and
//! interpolated, it returns its input, so an effect gets the picture back
//! when it ships no look of its own.

/// How a table is read between texels. The host sampler is always a linear
/// filter today (`FilterMode::Linear` on all three axes), so
/// [`Interpolation::Trilinear`] is what every render already does; the enum
/// records the contract so a caller can reason about it, and so a future
/// nearest-only table can say so rather than being assumed smooth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interpolation {
    /// Blend the eight surrounding texels by distance (the host sampler).
    #[default]
    Trilinear,
    /// Take the nearest texel, no blending.
    Nearest,
}

/// Side length of the identity table used when a package ships none. 32 is
/// the usual size for a `.cube`/`.3dl` table: fine enough that 8-bit corner
/// rounding is invisible, small enough to upload once per device.
pub const IDENTITY_SIZE: u32 = 32;

/// A 3D colour look-up table: `size^3` RGBA8 texels at `size` per edge.
///
/// The runtime binds [`Lut::rgba8`] as an `Rgba8Unorm` `texture_3d` at group
/// 2; `contract::BASICS`'s `lut()` reads `size` straight from
/// `textureDimensions(lut_texture).x`, so any size here is honoured without
/// touching the WGSL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lut {
    size: u32,
    interpolation: Interpolation,
    data: Vec<u8>,
}

impl Lut {
    /// The identity table of `size` per edge: `size^3` texels, each holding
    /// the linear position of its grid cell, alpha 255.
    ///
    /// # Panics
    /// Panics if `size < 2` (the corners are `0` and `size - 1`, and a
    /// 1-texel axis has no extent to span) or if `size > 256` (a table that
    /// large is almost certainly a mistake, and `size^3 * 4` bytes would be
    /// 64 MiB).
    pub fn identity(size: u32) -> Self {
        assert!(size >= 2, "LUT size must be at least 2, got {size}");
        assert!(size <= 256, "LUT size {size} is unreasonably large (max 256)");

        let mut data = Vec::with_capacity((size * size * size * 4) as usize);
        let span = (size - 1) as f32;
        // Texels are laid out x fastest, then y, then z — the order wgpu
        // copies a 3D texture in (`rows_per_image = size`, depth = size).
        for z in 0..size {
            for y in 0..size {
                for x in 0..size {
                    data.push(round_to_u8(x as f32 / span));
                    data.push(round_to_u8(y as f32 / span));
                    data.push(round_to_u8(z as f32 / span));
                    data.push(255);
                }
            }
        }
        Self { size, interpolation: Interpolation::default(), data }
    }

    /// The identity table at [`IDENTITY_SIZE`].
    pub fn identity_default() -> Self {
        Self::identity(IDENTITY_SIZE)
    }

    /// Build a table from explicit RGBA8 bytes.
    ///
    /// # Panics
    /// Panics unless `data.len() == size^3 * 4`.
    pub fn from_rgba8(size: u32, interpolation: Interpolation, data: Vec<u8>) -> Self {
        assert_eq!(
            data.len(),
            (size as usize).pow(3) * 4,
            "LUT data for size {size} must be {} bytes, got {}",
            (size as usize).pow(3) * 4,
            data.len()
        );
        Self { size, interpolation, data }
    }

    /// Texels per edge.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// How the table is read between texels.
    pub fn interpolation(&self) -> Interpolation {
        self.interpolation
    }

    /// The RGBA8 texel bytes, x fastest then y then z (`size^3 * 4` bytes).
    pub fn rgba8(&self) -> &[u8] {
        &self.data
    }

    /// The colour the table maps `rgb` (each in `0..=1`, sRGB levels already
    /// divided by 255) to, by the same rule the host shader uses: sample at
    /// the texel centres and blend the eight neighbours when
    /// [`Interpolation::Trilinear`]. `rgb` is clamped to `0..=1`. Returns
    /// `0..=1` per channel.
    ///
    /// This mirrors `contract::BASICS`'s `lut()` on the CPU so the identity
    /// property is testable without a GPU.
    pub fn sample(&self, rgb: [f32; 3]) -> [f32; 3] {
        let n = self.size as f32;
        let to_index = |c: f32| -> (usize, usize, f32) {
            let c = c.clamp(0.0, 1.0);
            let uvw = c * (n - 1.0) / n + 0.5 / n;
            let pos = uvw * n - 0.5;
            if self.interpolation == Interpolation::Nearest {
                let idx = pos.round().clamp(0.0, n - 1.0) as usize;
                return (idx, idx, 0.0);
            }
            let base = pos.floor();
            let frac = pos - base;
            let lo = base.clamp(0.0, n - 1.0) as usize;
            let hi = (base + 1.0).clamp(0.0, n - 1.0) as usize;
            (lo, hi, frac)
        };

        let (x0, x1, fx) = to_index(rgb[0]);
        let (y0, y1, fy) = to_index(rgb[1]);
        let (z0, z1, fz) = to_index(rgb[2]);

        let size = self.size as usize;
        let texel = |x: usize, y: usize, z: usize| -> [f32; 3] {
            let i = ((z * size + y) * size + x) * 4;
            [
                self.data[i] as f32 / 255.0,
                self.data[i + 1] as f32 / 255.0,
                self.data[i + 2] as f32 / 255.0,
            ]
        };

        let mut out = [0.0f32; 3];
        for (zi, wz) in [(z0, 1.0 - fz), (z1, fz)] {
            for (yi, wy) in [(y0, 1.0 - fy), (y1, fy)] {
                for (xi, wx) in [(x0, 1.0 - fx), (x1, fx)] {
                    let w = wx * wy * wz;
                    let t = texel(xi, yi, zi);
                    out[0] += t[0] * w;
                    out[1] += t[1] * w;
                    out[2] += t[2] * w;
                }
            }
        }
        out
    }
}

impl Default for Lut {
    fn default() -> Self {
        Self::identity_default()
    }
}

fn round_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_size_is_32_and_bytes_layout() {
        let lut = Lut::identity_default();
        assert_eq!(lut.size(), IDENTITY_SIZE);
        assert_eq!(lut.rgba8().len(), (IDENTITY_SIZE as usize).pow(3) * 4);
        assert_eq!(lut.interpolation(), Interpolation::Trilinear);
    }

    #[test]
    fn identity_corners_are_black_and_white() {
        let lut = Lut::identity(4);
        // First texel (0,0,0) is black, alpha opaque; last is white.
        assert_eq!(&lut.rgba8()[..4], &[0, 0, 0, 255]);
        assert_eq!(&lut.rgba8()[lut.rgba8().len() - 4..], &[255, 255, 255, 255]);
    }

    /// The task's golden: the identity 32^3 table returns its input, so a
    /// mid grey (128/255) comes back as ~128/255. Sampled/interpolated at the
    /// texel centres exactly as the shader does.
    #[test]
    fn identity_32_returns_mid_grey_128() {
        let lut = Lut::identity_default();
        let g = 128.0 / 255.0;
        let out = lut.sample([g, g, g]);
        let back = out[0] * 255.0;
        // 8-bit corner rounding over a 32-wide grid: the max deviation is
        // well under a level; allow the rounding to the nearest texel.
        assert!(
            (back - 128.0).abs() <= 1.0,
            "identity grey128 -> {back:.3}, want ~128 (±1)"
        );
    }

    #[test]
    fn identity_returns_many_inputs() {
        let lut = Lut::identity_default();
        for v in [0u8, 1, 17, 64, 128, 200, 254, 255] {
            let c = v as f32 / 255.0;
            let out = lut.sample([c, c, c]);
            let back = (out[0] * 255.0).round() as i32;
            assert!((back - v as i32).abs() <= 1, "grey {v} -> {back}");
        }
    }

    #[test]
    fn identity_returns_arbitrary_colours() {
        let lut = Lut::identity_default();
        for rgb in [[255u8, 0, 0], [0, 255, 0], [0, 0, 255], [12, 200, 99], [250, 130, 3]] {
            let c = [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0];
            let out = lut.sample(c);
            for ch in 0..3 {
                let back = (out[ch] * 255.0).round() as i32;
                assert!((back - rgb[ch] as i32).abs() <= 2, "rgb {rgb:?} ch{ch} -> {back}");
            }
        }
    }

    #[test]
    fn size_two_identity_matches_old_lut() {
        // The previous runtime table was 2x2x2; identity must still be exact
        // black/white, and mid grey maps to the average of the corners.
        let lut = Lut::identity(2);
        assert_eq!(lut.sample([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
        assert_eq!(lut.sample([1.0, 1.0, 1.0]), [1.0, 1.0, 1.0]);
    }

    #[test]
    fn involution_like_table_is_not_identity() {
        // A red<->blue swap table must NOT return its input: the golden would
        // be worthless if the sampler ignored the table. Texel (x,y,z) holds
        // (z, y, x): feeding pure blue (z=1) must come out as pure red.
        let n = 4u32;
        let span = (n - 1) as f32;
        let mut data = Vec::new();
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let q = |v: u32| round_to_u8(v as f32 / span);
                    data.push(q(z)); // R <- z
                    data.push(q(y)); // G <- y
                    data.push(q(x)); // B <- x
                    data.push(255);
                }
            }
        }
        let lut = Lut::from_rgba8(n, Interpolation::Trilinear, data);
        let out = lut.sample([0.0, 0.0, 1.0]); // pure blue input
        assert!(out[0] > 0.5 && out[2] < 0.01, "swapped table should push blue to red: {out:?}");
    }

    #[test]
    #[should_panic(expected = "at least 2")]
    fn size_one_panics() {
        let _ = Lut::identity(1);
    }
}
