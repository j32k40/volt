//! Image du presse-papiers (DIB) transformée en fichier BMP.

/// Ajoute l'en-tête de fichier, qui indique où commencent les pixels. `None` si l'en-tête
/// de l'image est incomplet. Le reste est vérifié par le lecteur d'images, isolé.
pub fn to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    const FILE_HEADER: usize = 14;
    const INFO_HEADER: usize = 40;
    /// Trois ou quatre masques de couleurs suivent l'en-tête.
    const BITFIELDS: usize = 3;
    const ALPHA_BITFIELDS: usize = 6;
    let u32_at = |at: usize| {
        let bytes = dib.get(at..at + 4)?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    };
    let header = u32_at(0).filter(|size| (INFO_HEADER..=dib.len()).contains(size))?;
    let depth = u16::from_le_bytes([*dib.get(14)?, *dib.get(15)?]);
    let masks = match u32_at(16)? {
        BITFIELDS if header == INFO_HEADER => 12,
        ALPHA_BITFIELDS if header == INFO_HEADER => 16,
        _ => 0,
    };
    let colors = match u32_at(32)? {
        0 if depth <= 8 => 1 << depth,
        used => used,
    };
    let pixels = colors
        .checked_mul(4)?
        .checked_add(FILE_HEADER + header + masks)?;
    let total = FILE_HEADER + dib.len();
    if pixels > total {
        return None;
    }
    let mut out = Vec::with_capacity(total);
    out.extend(b"BM");
    out.extend(u32::try_from(total).ok()?.to_le_bytes());
    out.extend([0; 4]);
    out.extend(u32::try_from(pixels).ok()?.to_le_bytes());
    out.extend(dib);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dib(depth: u16, compression: u32, colors: u32, rest: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(40u32.to_le_bytes());
        out.extend([0; 8]);
        out.extend(1u16.to_le_bytes());
        out.extend(depth.to_le_bytes());
        out.extend(compression.to_le_bytes());
        out.extend([0; 12]);
        out.extend(colors.to_le_bytes());
        out.extend([0; 4]);
        out.resize(40 + rest, 0);
        out
    }

    #[test]
    fn pixels_start_after_the_palette_or_the_masks() {
        for (depth, compression, colors, start) in [
            (32, 0, 0, 54),
            (32, 3, 0, 66),
            (24, 0, 0, 54),
            (8, 0, 0, 54 + 1024),
            (4, 0, 3, 54 + 12),
        ] {
            let bmp = to_bmp(&dib(depth, compression, colors, 2_000)).unwrap();
            assert_eq!(bmp[..2], *b"BM");
            assert_eq!(bmp[2..6], 2_054u32.to_le_bytes());
            assert_eq!(bmp[10..14], u32::to_le_bytes(start), "{depth} bits");
        }
    }

    #[test]
    fn broken_headers_are_refused() {
        assert_eq!(to_bmp(&[]), None);
        assert_eq!(to_bmp(&dib(32, 0, 0, 0)[..39]), None);
        assert_eq!(to_bmp(&dib(8, 0, 0, 100)), None);
        assert_eq!(to_bmp(&dib(32, 0, u32::MAX, 100)), None);
        let mut long = dib(32, 0, 0, 100);
        long[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(to_bmp(&long), None);
    }
}
