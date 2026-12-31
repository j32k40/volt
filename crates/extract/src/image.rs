//! Texte d'une image, reconnu par Windows, sur l'ordinateur et sans réseau.

use volt_core::extraction::Extracted;

/// Une image plus grande est réduite : 40 Mo en niveaux de gris.
const MAX_PIXELS: u64 = 40_000_000;
/// En dessous, c'est une icône ; Windows refuse aussi les images de moins de 40 pixels.
const MIN_SIDE: u32 = 40;

/// Taille à donner à l'image pour la lire. `None` si elle est trop petite.
#[cfg_attr(not(windows), allow(dead_code))]
fn reading_size(width: u32, height: u32, max_side: u32) -> Option<(u32, u32)> {
    let largest = width.max(height);
    let pixels = u64::from(width) * u64::from(height);
    let mut scale = 1f64;
    if largest > max_side {
        scale = f64::from(max_side) / f64::from(largest);
    }
    if pixels > MAX_PIXELS {
        scale = scale.min((MAX_PIXELS as f64 / pixels as f64).sqrt());
    }
    let resize = |side: u32| (f64::from(side) * scale) as u32;
    let size = (resize(width), resize(height));
    (size.0 >= MIN_SIDE && size.1 >= MIN_SIDE).then_some(size)
}

#[cfg(not(windows))]
pub fn read(_: &[u8]) -> Extracted {
    Err(volt_core::extraction::Unavailable)
}

#[cfg(windows)]
pub fn read(image: &[u8]) -> Extracted {
    let engine = windows_ocr::engine().ok_or(volt_core::extraction::Unavailable)?;
    Ok(windows_ocr::recognize(&engine, image).unwrap_or(None))
}

#[cfg(windows)]
mod windows_ocr {
    use super::reading_size;
    use volt_core::extraction::MAX_TEXT;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode,
    };
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use windows::core::Result;

    /// Lit les langues de l'utilisateur, ou à défaut la première installée.
    pub fn engine() -> Option<OcrEngine> {
        OcrEngine::TryCreateFromUserProfileLanguages()
            .or_else(|_| {
                let languages = OcrEngine::AvailableRecognizerLanguages()?;
                OcrEngine::TryCreateFromLanguage(&languages.GetAt(0)?)
            })
            .ok()
    }

    pub fn recognize(engine: &OcrEngine, image: &[u8]) -> Result<Option<String>> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(image)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;

        let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
        let max_side = OcrEngine::MaxImageDimension()?;
        let Some((width, height)) =
            reading_size(decoder.PixelWidth()?, decoder.PixelHeight()?, max_side)
        else {
            return Ok(None);
        };
        let transform = BitmapTransform::new()?;
        transform.SetScaledWidth(width)?;
        transform.SetScaledHeight(height)?;
        transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
        let bitmap = decoder
            .GetSoftwareBitmapTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Premultiplied,
                &transform,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::DoNotColorManage,
            )?
            .join()?;

        let mut text = String::new();
        for line in engine.RecognizeAsync(&bitmap)?.join()?.Lines()? {
            text.push_str(&line.Text()?.to_string_lossy());
            text.push('\n');
        }
        text.truncate(text.floor_char_boundary(MAX_TEXT));
        Ok(Some(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_images_are_reduced_and_icons_ignored() {
        assert_eq!(reading_size(1920, 1080, 10_000), Some((1920, 1080)));
        assert_eq!(reading_size(20_000, 1_000, 10_000), Some((10_000, 500)));
        assert_eq!(reading_size(32, 32, 10_000), None);
        assert_eq!(reading_size(0, 0, 10_000), None);
        // Une bande trop fine une fois réduite.
        assert_eq!(reading_size(60_000, 60, 10_000), None);
        for (width, height) in [(9_000, 9_000), (u32::MAX, u32::MAX)] {
            let (w, h) = reading_size(width, height, 10_000).unwrap();
            assert!(u64::from(w) * u64::from(h) <= MAX_PIXELS);
        }
    }
}
