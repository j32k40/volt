//! Protocole entre Volt et `volt-sense`, sur les flux standard.
//!
//! Une fois le modèle chargé, `volt-sense` se présente : version, empreinte du modèle,
//! dimension. Il répond ensuite à chaque lot de textes par autant de vecteurs. Chaque longueur
//! est vérifiée avant allocation.

use std::io::{self, Read, Write};

/// Change dès que le protocole change : un module d'une autre version est refusé.
const VERSION: u32 = 1;
pub const MAX_TEXTS: usize = 32;
pub const MAX_TEXT: usize = 8 << 10;
const MAX_DIMENSION: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    /// SHA-256 du modèle.
    pub model: [u8; 32],
    pub dimension: usize,
}

fn refuse(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn number(input: &mut impl Read, max: usize) -> io::Result<usize> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    let n = u32::from_le_bytes(bytes) as usize;
    (n <= max).then_some(n).ok_or_else(|| refuse("trop long"))
}

fn put(out: &mut impl Write, n: usize) -> io::Result<()> {
    out.write_all(&(n as u32).to_le_bytes())
}

pub fn write_hello(mut out: impl Write, hello: Hello) -> io::Result<()> {
    put(&mut out, VERSION as usize)?;
    out.write_all(&hello.model)?;
    put(&mut out, hello.dimension)?;
    out.flush()
}

pub fn read_hello(mut input: impl Read) -> io::Result<Hello> {
    if number(&mut input, u32::MAX as usize)? != VERSION as usize {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let mut model = [0; 32];
    input.read_exact(&mut model)?;
    let dimension = number(&mut input, MAX_DIMENSION)?;
    Ok(Hello { model, dimension })
}

/// Un texte trop long est coupé.
pub fn write_texts(mut out: impl Write, texts: &[&str]) -> io::Result<()> {
    if texts.len() > MAX_TEXTS {
        return Err(refuse("trop de textes"));
    }
    put(&mut out, texts.len())?;
    for text in texts {
        let text = &text[..text.floor_char_boundary(MAX_TEXT)];
        put(&mut out, text.len())?;
        out.write_all(text.as_bytes())?;
    }
    out.flush()
}

/// `None` si Volt a fermé le tube.
pub fn read_texts(mut input: impl Read) -> io::Result<Option<Vec<String>>> {
    let count = match number(&mut input, MAX_TEXTS) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    };
    let mut texts = Vec::with_capacity(count);
    for _ in 0..count {
        let mut bytes = vec![0; number(&mut input, MAX_TEXT)?];
        input.read_exact(&mut bytes)?;
        texts.push(String::from_utf8(bytes).map_err(|_| refuse("texte invalide"))?);
    }
    Ok(Some(texts))
}

pub fn write_vectors(mut out: impl Write, vectors: &[Vec<f32>]) -> io::Result<()> {
    put(&mut out, vectors.len())?;
    for x in vectors.iter().flatten() {
        out.write_all(&x.to_le_bytes())?;
    }
    out.flush()
}

pub fn read_vectors(mut input: impl Read, dimension: usize) -> io::Result<Vec<Vec<f32>>> {
    let count = number(&mut input, MAX_TEXTS)?;
    let mut bytes = vec![0; 4 * dimension.min(MAX_DIMENSION)];
    let mut vectors = Vec::with_capacity(count);
    for _ in 0..count {
        input.read_exact(&mut bytes)?;
        let numbers = bytes.as_chunks::<4>().0;
        let vector: Vec<f32> = numbers.iter().map(|b| f32::from_le_bytes(*b)).collect();
        if !vector.iter().all(|x| x.is_finite()) {
            return Err(refuse("vecteur invalide"));
        }
        vectors.push(vector);
    }
    Ok(vectors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let hello = Hello {
            model: [9; 32],
            dimension: 2,
        };
        let mut buf = Vec::new();
        write_hello(&mut buf, hello).unwrap();
        assert_eq!(read_hello(&buf[..]).unwrap(), hello);
        buf[0] = 99;
        let other = read_hello(&buf[..]).unwrap_err();
        assert_eq!(other.kind(), io::ErrorKind::Unsupported);

        buf.clear();
        let long = "é".repeat(MAX_TEXT);
        write_texts(&mut buf, &["été", "", &long]).unwrap();
        let texts = read_texts(&buf[..]).unwrap().unwrap();
        assert_eq!(texts[..2], ["été", ""]);
        assert_eq!(texts[2].len(), MAX_TEXT);
        assert!(read_texts(&b""[..]).unwrap().is_none());

        buf.clear();
        let vectors = vec![vec![1.0, -2.5], vec![0.0, 3.0]];
        write_vectors(&mut buf, &vectors).unwrap();
        assert_eq!(read_vectors(&buf[..], 2).unwrap(), vectors);
    }

    #[test]
    fn hostile_frames_are_refused() {
        assert!(read_texts(&[0xFF; 8][..]).is_err());
        assert!(read_texts(&[1, 0, 0, 0, 0xFF, 0xFF, 0, 0][..]).is_err());
        assert!(read_vectors(&[0xFF; 8][..], 2).is_err());
        assert!(read_vectors(&[1, 0, 0, 0, 0, 0, 0xC0, 0x7F][..], 1).is_err());
        assert!(read_hello(&[1, 0, 0][..]).is_err());
    }
}
