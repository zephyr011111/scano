//! Color conversion and HDR FP16 tone-mapping helpers adapted from `just4pepsi/RustPin` (MIT).

/// Decode IEEE-754 half-precision float (FP16) to `f32` for HDR desktop frames.
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits & 0x8000) as u32) << 16;
    let exp = ((bits >> 10) & 0x1F) as u32;
    let mant = (bits & 0x03FF) as u32;

    match exp {
        0 => {
            if mant == 0 {
                f32::from_bits(sign)
            } else {
                let value = (mant as f32) * (1.0 / 16_777_216.0);
                if sign != 0 {
                    -value
                } else {
                    value
                }
            }
        }
        31 => 0.0,
        _ => f32::from_bits(sign | ((exp + 112) << 23) | (mant << 13)),
    }
}

/// Narkowicz ACES filmic tone-mapping from linear HDR (scRGB) to sRGB u8.
pub fn linear_hdr_to_srgb_u8(linear: f32) -> u8 {
    let x = linear.max(0.0);
    let mapped = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    let clamped = mapped.clamp(0.0, 1.0);
    let srgb = if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round().clamp(0.0, 255.0) as u8
}

pub fn f16_hdr_to_srgb_u8(bits: u16) -> u8 {
    linear_hdr_to_srgb_u8(f16_to_f32(bits))
}

/// Convert top-down 32-bit BGRA (opaque) to tightly packed RGBA with alpha = 255.
pub fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut rgba = vec![0u8; bgra.len()];
    for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    }
    rgba
}

/// Convert tightly packed RGBA to top-down 32-bit BGRA (opaque) for Win32 DIB `BitBlt`.
pub fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut bgra = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(bgra.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    }
    bgra
}

/// Produce a dimmed copy of a top-down 32-bit BGRA buffer (133/256 brightness, opaque).
pub fn dim_bgra(bgra: &[u8]) -> Vec<u8> {
    let mut dim = vec![0u8; bgra.len()];
    for (src, dst) in bgra.chunks_exact(4).zip(dim.chunks_exact_mut(4)) {
        dst[0] = ((src[0] as u16 * 133) >> 8) as u8;
        dst[1] = ((src[1] as u16 * 133) >> 8) as u8;
        dst[2] = ((src[2] as u16 * 133) >> 8) as u8;
        dst[3] = 255;
    }
    dim
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_and_dims_bgra() {
        let bgra = [10u8, 20, 30, 0, 255, 128, 0, 12];
        assert_eq!(bgra_to_rgba(&bgra), [30, 20, 10, 255, 0, 128, 255, 255]);
        let dim = dim_bgra(&bgra);
        assert_eq!(dim[3], 255);
        assert_eq!(dim[7], 255);
        assert!(dim[4] < bgra[4]);
    }
}
