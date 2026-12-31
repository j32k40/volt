//! Lecture des enregistrements USN_RECORD_V2 produits par NTFS.

pub const REASON_CREATE: u32 = 0x0000_0100;
pub const REASON_DELETE: u32 = 0x0000_0200;
pub const REASON_RENAME_OLD: u32 = 0x0000_1000;
pub const REASON_RENAME_NEW: u32 = 0x0000_2000;
pub const REASON_HARD_LINK: u32 = 0x0001_0000;

const DIRECTORY: u32 = 0x10;
const REPARSE_POINT: u32 = 0x400;
const HEADER: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: u64,
    pub parent: u64,
    pub reason: u32,
    /// Vrai dossier, hors jonctions et liens.
    pub dir: bool,
    pub name: Vec<u16>,
}

/// Enregistrements d'un tampon rempli par Windows, sans les 8 premiers octets.
/// S'arrête au premier enregistrement incohérent.
pub fn records(mut bytes: &[u8]) -> impl Iterator<Item = Record> {
    std::iter::from_fn(move || {
        loop {
            let len = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
            if len < HEADER {
                return None;
            }
            let record = bytes.get(..len)?;
            bytes = &bytes[len..];
            // Les autres versions (ReFS) sont ignorées.
            if record[4..6] == [2, 0] {
                return parse(record);
            }
        }
    })
}

fn parse(r: &[u8]) -> Option<Record> {
    let u16_at = |i: usize| u16::from_le_bytes([r[i], r[i + 1]]);
    let u32_at = |i: usize| Some(u32::from_le_bytes(r.get(i..i + 4)?.try_into().ok()?));
    let u64_at = |i: usize| Some(u64::from_le_bytes(r.get(i..i + 8)?.try_into().ok()?));
    let attributes = u32_at(52)?;
    let (len, start) = (usize::from(u16_at(56)), usize::from(u16_at(58)));
    let name = r.get(start..start.checked_add(len)?)?;
    Some(Record {
        id: u64_at(8)?,
        parent: u64_at(16)?,
        reason: u32_at(40)?,
        dir: attributes & DIRECTORY != 0 && attributes & REPARSE_POINT == 0,
        name: name
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn encode(id: u64, parent: u64, reason: u32, attributes: u32, name: &str) -> Vec<u8> {
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let len = (HEADER + name.len()).next_multiple_of(8);
        let mut r = vec![0; len];
        r[..4].copy_from_slice(&(len as u32).to_le_bytes());
        r[4] = 2;
        r[8..16].copy_from_slice(&id.to_le_bytes());
        r[16..24].copy_from_slice(&parent.to_le_bytes());
        r[40..44].copy_from_slice(&reason.to_le_bytes());
        r[52..56].copy_from_slice(&attributes.to_le_bytes());
        r[56..58].copy_from_slice(&(name.len() as u16).to_le_bytes());
        r[58] = HEADER as u8;
        r[HEADER..HEADER + name.len()].copy_from_slice(&name);
        r
    }

    #[test]
    fn reads_records_in_order() {
        let mut bytes = encode(7, 5, REASON_CREATE, DIRECTORY, "été");
        bytes.extend(encode(8, 7, REASON_DELETE, 0, "a.txt"));
        bytes.extend(encode(9, 7, 0, DIRECTORY | REPARSE_POINT, "jonction"));
        let got: Vec<_> = records(&bytes).collect();
        assert_eq!(got.len(), 3);
        assert_eq!((got[0].id, got[0].parent, got[0].dir), (7, 5, true));
        assert_eq!(String::from_utf16(&got[0].name).unwrap(), "été");
        assert_eq!(
            (got[1].reason, got[1].dir, got[2].dir),
            (REASON_DELETE, false, false)
        );
    }

    #[test]
    fn malformed_records_stop_cleanly() {
        let good = encode(7, 5, 0, 0, "abc");
        for cut in 0..good.len() {
            assert_eq!(records(&good[..cut]).count(), 0);
        }
        for (at, value) in [(0, 0), (0, 59), (0, 255), (56, 255), (58, 255), (59, 255)] {
            let mut bad = good.clone();
            bad[at] = value;
            assert_eq!(records(&bad).count(), 0, "octet {at} = {value}");
        }
    }
}
