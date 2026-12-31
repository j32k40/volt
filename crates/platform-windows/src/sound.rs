//! Volume du son de la sortie par défaut.

use crate::Result;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

/// COM doit être actif sur ce fil (voir `Com`).
fn output() -> Result<IAudioEndpointVolume> {
    // SAFETY: interfaces COM renvoyées et libérées par la crate `windows`.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_ALL, None)
    }
}

/// De 0 à 100.
pub fn volume() -> Result<u8> {
    // SAFETY: appel sans pointeur.
    let level = unsafe { output()?.GetMasterVolumeLevelScalar()? };
    Ok((level * 100.0).round().clamp(0.0, 100.0) as u8)
}

/// De 0 à 100. Remet aussi le son s'il était coupé.
pub fn set_volume(percent: u8) -> Result<()> {
    let output = output()?;
    // SAFETY: appels sans contexte à identifier.
    unsafe {
        output.SetMasterVolumeLevelScalar(f32::from(percent.min(100)) / 100.0, std::ptr::null())?;
        output.SetMute(false, std::ptr::null())
    }
}
