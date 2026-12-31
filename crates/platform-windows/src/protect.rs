//! Chiffrement par Windows (DPAPI), avec une clé liée au compte de l'utilisateur.

use crate::Result;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::PCWSTR;

pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    convert(data, |input, output| {
        // SAFETY: `input` décrit `data`, vivant pendant l'appel ; `output` est valide.
        unsafe {
            let no_name = PCWSTR::null();
            CryptProtectData(
                input,
                no_name,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                output,
            )
        }
    })
}

/// Échoue si les données ont été modifiées, ou protégées par un autre compte.
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
    convert(data, |input, output| {
        // SAFETY: comme dans `protect`.
        unsafe {
            CryptUnprotectData(
                input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                output,
            )
        }
    })
}

fn convert(
    data: &[u8],
    run: impl FnOnce(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> Result<()>,
) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| windows::Win32::Foundation::E_INVALIDARG)?,
        // Jamais modifié par Windows, malgré le type.
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    run(&input, &mut output)?;
    if output.pbData.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: en cas de succès, Windows a alloué `cbData` octets, à libérer par LocalFree.
    unsafe {
        let out = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(out)
    }
}
