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
        // BGRA → RGBA. Une vieille icône sans transparence a un alpha nul partout.
        let opaque = rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
        }
        Ok(Icon {
            size: size as u32,
            rgba,
        })
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: ce bitmap nous appartient et n'est sélectionné dans aucun contexte.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}
