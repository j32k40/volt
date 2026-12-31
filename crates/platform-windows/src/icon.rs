//! Icônes des applis et des fichiers, en RGBA.

use crate::Result;
use crate::shell::ItemId;
use windows::Win32::Foundation::{E_FAIL, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP,
    ReleaseDC,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromIDList, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};

/// Pixels RGBA prémultipliés, ligne du haut en premier.
#[derive(Clone, Debug)]
pub struct Icon {
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// Uniquement l'icône associée : aucune miniature n'est générée, donc le contenu
/// du fichier n'est jamais décodé dans ce processus.
pub(crate) fn of(item: &ItemId, size: i32) -> Result<Icon> {
    // SAFETY: `item` est valide pendant l'appel ; le bitmap renvoyé appartient à
    // l'appelant et `Bitmap` le libère.
    let bitmap = unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromIDList(item.as_ptr())?;
        Bitmap(factory.GetImage(
            SIZE { cx: size, cy: size },
            SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT,
        )?)
    };
    bitmap.pixels(size)
}

pub fn of_path(path: &[u8], size: i32) -> Result<Icon> {
    of(&ItemId::from_path(path)?, size)
}

struct Bitmap(HBITMAP);

impl Bitmap {
    fn pixels(&self, size: i32) -> Result<Icon> {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                // Hauteur négative : la première ligne est celle du haut.
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let side = usize::try_from(size).map_err(|_| E_FAIL)?;
        let mut rgba = vec![0u8; side * side * 4];
        // SAFETY: `rgba` contient `size` lignes de `size` pixels de 4 octets,
        // exactement ce que décrit `info`. Le contexte d'écran est rendu.
        let lines = unsafe {
            let dc = GetDC(None);
            let lines = GetDIBits(
                dc,
                self.0,
                0,
                size as u32,
                Some(rgba.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
            lines
        };
        if lines == 0 {
            return Err(E_FAIL.into());
        }
        // BGRA → RGBA.
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        premultiply(&mut rgba);
        Ok(Icon {
            size: size as u32,
            rgba,
        })
    }
}

/// Donne des pixels prémultipliés, quel que soit le format choisi par Windows, qui
/// ne l'indique pas : prémultiplié, alpha simple, ou alpha nul partout pour une
/// vieille icône sans transparence.
fn premultiply(rgba: &mut [u8]) {
    let pixels = rgba.as_chunks_mut::<4>().0;
    let opaque = pixels.iter().all(|p| p[3] == 0);
    // Une composante prémultipliée ne dépasse son alpha que d'un arrondi.
    let simple = pixels
        .iter()
        .any(|p| p[..3].iter().any(|c| *c > p[3].saturating_add(2)));
    for p in pixels {
        if opaque {
            p[3] = 255;
        }
        let alpha = p[3];
        for c in &mut p[..3] {
            if simple {
                *c = (u16::from(*c) * u16::from(alpha) / 255) as u8;
            }
            *c = (*c).min(alpha);
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: ce bitmap nous appartient et n'est sélectionné dans aucun contexte.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

#[cfg(test)]
mod tests {
    use super::premultiply;

    fn done(mut rgba: Vec<u8>) -> Vec<u8> {
        premultiply(&mut rgba);
        rgba
    }

    #[test]
    fn every_format_becomes_premultiplied() {
        // Alpha simple.
        assert_eq!(
            done(vec![255, 0, 100, 128, 9, 9, 9, 0]),
            [128, 0, 50, 128, 0, 0, 0, 0]
        );
        // Déjà prémultiplié, à un arrondi près.
        assert_eq!(done(vec![100, 50, 129, 128]), [100, 50, 128, 128]);
        // Sans transparence.
        assert_eq!(done(vec![10, 20, 30, 0]), [10, 20, 30, 255]);
    }
}
