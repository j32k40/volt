//! Initialisation de COM, liée au fil d'exécution courant.

use crate::Result;
use std::marker::PhantomData;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};

/// COM reste actif sur ce fil tant que cette valeur existe.
pub struct Com(PhantomData<*const ()>);

impl Com {
    pub fn init() -> Result<Self> {
        // SAFETY: appel sans pointeur ; l'équilibre avec CoUninitialize est
        // assuré par Drop, sur le même fil car `Com` n'est pas Send.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: CoInitializeEx a réussi sur ce fil (voir `init`).
        unsafe { CoUninitialize() }
    }
}
