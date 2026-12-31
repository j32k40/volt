//! Noms Windows sans perte : UTF-16 quelconque ↔ WTF-8.
//!
//! NTFS accepte des demi-codets isolés. Les convertir avec `from_utf16_lossy`
//! rendrait ces fichiers impossibles à ouvrir.

pub fn from_wide(wide: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(wide.len());
    for unit in char::decode_utf16(wide.iter().copied()) {
        match unit {
            Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(e) => {
                let s = e.unpaired_surrogate();
                out.extend([
                    0xE0 | (s >> 12) as u8,
                    0x80 | ((s >> 6) & 0x3F) as u8,
                    0x80 | (s & 0x3F) as u8,
                ]);
            }
        }
    }
    out
}

/// `None` si les octets ne sont pas du WTF-8 valide.
pub fn to_wide(mut bytes: &[u8]) -> Option<Vec<u16>> {
    let mut out = Vec::with_capacity(bytes.len());
    loop {
        let valid = match std::str::from_utf8(bytes) {
            Ok(s) => {
                out.extend(s.encode_utf16());
                return Some(out);
            }
            Err(e) => e.valid_up_to(),
        };
        let (head, tail) = bytes.split_at(valid);
        out.extend(std::str::from_utf8(head).ok()?.encode_utf16());
        // Seule suite tolérée : un demi-codet isolé, ED A0..BF 80..BF.
        let [0xED, b @ 0xA0..=0xBF, c @ 0x80..=0xBF, rest @ ..] = tail else {
            return None;
        };
        let unit = 0xD000 | (u16::from(b & 0x3F) << 6) | u16::from(c & 0x3F);
        // Une paire écrite en deux morceaux donnerait deux écritures d'un même nom.
        if unit >= 0xDC00 && matches!(out.last(), Some(0xD800..=0xDBFF)) {
            return None;
        }
        out.push(unit);
        bytes = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_including_lone_surrogates() {
        for wide in [
            "été 🦀.txt".encode_utf16().collect::<Vec<_>>(),
            vec![0x61, 0xD800, 0x62],
            vec![0xDFFF],
            vec![0xDC00, 0xD800],
            vec![],
        ] {
            assert_eq!(to_wide(&from_wide(&wide)).as_deref(), Some(&wide[..]));
        }
    }

    #[test]
    fn garbage_is_refused() {
        // Le dernier : une paire de demi-codets, trouvée par fuzzing.
        let pair = [0xED, 0xA9, 0x8A, 0xED, 0xB9, 0x8A];
        for bad in [&[0xFF][..], &[0xED, 0xA0], &[0xC0, 0x80], &[0x80], &pair] {
            assert_eq!(to_wide(bad), None);
        }
    }
}
