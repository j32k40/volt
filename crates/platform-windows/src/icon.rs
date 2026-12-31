//! Icônes des applis et des fichiers, en RGBA.

use crate::shell::ItemId;
use crate::{Result, wide};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1CreateFactory, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPRGBA, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromIDList, SHFILEINFOW, SHGFI_SYSICONINDEX,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE, SIIGBF_ICONONLY,
    SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{PCWSTR, w};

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

/// Icône d'un programme, lue dans son fichier. Seuls les programmes ont droit à la leur :
/// un raccourci (`.lnk`, `.url`) ou un dossier peut désigner la sienne n'importe où, y
/// compris sur un serveur, et l'afficher suffirait à s'y connecter. Pour la même raison,
/// un lien n'est pas suivi.
pub fn of_program(path: &[u8], size: i32) -> Result<Icon> {
    let units = volt_core::wtf8::to_wide(path).ok_or(E_INVALIDARG)?;
    let meta = std::fs::symlink_metadata(OsString::from_wide(&units))?;
    // « En ligne seulement » (OneDrive) : le lire le téléchargerait.
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    if !meta.is_file() || meta.file_attributes() & away.0 != 0 {
        return Err(E_INVALIDARG.into());
    }
    of(&ItemId::from_path(path)?, size)
}

/// Icône commune aux fichiers de cette extension, ou sans extension si elle est vide.
pub fn of_type(extension: &str) -> Result<Icon> {
    shared(&format!("x.{extension}"), FILE_ATTRIBUTE_NORMAL)
}

/// Emoji en couleur, dessiné par Windows. COM doit être actif sur ce fil.
pub fn of_emoji(emoji: &str, size: u32) -> Result<Icon> {
    let text: Vec<u16> = emoji.encode_utf16().collect();
    let side = size as f32;
    let area = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: side,
        bottom: side,
    };
    let mut rgba = vec![0; (4 * size * size) as usize];
    // SAFETY: interfaces COM renvoyées et libérées par la crate `windows` ; les structures
    // passées par adresse vivent pendant chaque appel, et `rgba` a la taille annoncée par la
    // largeur d'une ligne.
    unsafe {
        let images: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = images.CreateBitmap(
            size,
            size,
            &GUID_WICPixelFormat32bppPRGBA,
            WICBitmapCacheOnLoad,
        )?;
        let drawing: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_R8G8B8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let target = drawing.CreateWicBitmapRenderTarget(&bitmap, &properties)?;
        let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = writing.CreateTextFormat(
            w!("Segoe UI Emoji"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            side * 0.72,
            w!(""),
        )?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        // Pour les rares signes sans couleur : gris lisible sur fond clair comme sombre.
        let gray = D2D1_COLOR_F {
            r: 0.55,
            g: 0.55,
            b: 0.55,
            a: 1.0,
        };
        let brush = target.CreateSolidColorBrush(&gray, None)?;
        target.BeginDraw();
        target.Clear(None);
        target.DrawText(
            &text,
            &format,
            &area,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        target.EndDraw(None, None)?;
        bitmap.CopyPixels(std::ptr::null(), 4 * size, &mut rgba)?;
    }
    Ok(Icon { size, rgba })
}

pub fn of_folder() -> Result<Icon> {
    shared("x", FILE_ATTRIBUTE_DIRECTORY)
}

/// Icône que Windows associe à un nom, sans ouvrir aucun fichier : seuls le nom et les
/// attributs donnés comptent.
fn shared(name: &str, attributes: FILE_FLAGS_AND_ATTRIBUTES) -> Result<Icon> {
    let name = wide(name)?;
    let mut info = SHFILEINFOW::default();
    // SAFETY: `name` se termine par un zéro ; `info` est transmis avec sa taille.
    // L'icône reçue appartient à l'appelant et `Loaded` la libère.
    let icon = unsafe {
        let found = SHGetFileInfoW(
            PCWSTR(name.as_ptr()),
            attributes,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
        );
        if found == 0 {
            return Err(E_FAIL.into());
        }
        let list: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32)?;
        Loaded(list.GetIcon(info.iIcon, ILD_TRANSPARENT.0)?)
    };
    let mut parts = ICONINFO::default();
    // SAFETY: `parts` est valide ; les deux bitmaps reçus appartiennent à l'appelant et
    // `Bitmap` les libère.
    unsafe { GetIconInfo(icon.0, &mut parts)? };
    let (_mask, color) = (Bitmap(parts.hbmMask), Bitmap(parts.hbmColor));
    let mut about = windows::Win32::Graphics::Gdi::BITMAP::default();
    // SAFETY: `about` est transmis avec sa taille.
    let read = unsafe {
        GetObjectW(
            color.0.into(),
            size_of_val(&about) as i32,
            Some((&raw mut about).cast()),
        )
    };
    if read == 0 || about.bmWidth != about.bmHeight || !(1..=256).contains(&about.bmWidth) {
        return Err(E_INVALIDARG.into());
    }
    color.pixels(about.bmWidth)
}

struct Loaded(HICON);

impl Drop for Loaded {
    fn drop(&mut self) {
        // SAFETY: cette icône nous appartient et n'est libérée qu'ici.
        let _ = unsafe { DestroyIcon(self.0) };
    }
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
