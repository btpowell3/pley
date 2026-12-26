//! The sign-in's tokens, encrypted with a key Windows' data protection holds for the user the app
//! runs as. The file is in the app's own folder, which keeps other apps out.

use pley_core::store::Seal;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Security::Cryptography::DataProtection::DataProtectionProvider;
use windows::Storage::Streams::IBuffer;
use windows::core::{Array, Result, h};

/// Windows' data protection, for whoever the app runs as.
pub struct DataProtection;

impl Seal for DataProtection {
    fn seal(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        on_a_thread(bytes, |plain| {
            DataProtectionProvider::CreateOverloadExplicit(h!("LOCAL=user"))?.ProtectAsync(plain)?.join()
        })
        .inspect_err(|e| log::warn!("the sign-in lasts only until the app closes: {e}"))
        .ok()
    }

    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        on_a_thread(sealed, |sealed| DataProtectionProvider::new()?.UnprotectAsync(sealed)?.join())
            .inspect_err(|e| log::warn!("the sign-in can't be read: {e}"))
            .ok()
    }
}

/// Runs `work` on `bytes` away from the window's thread, which may not wait for the system.
fn on_a_thread(bytes: &[u8], work: impl FnOnce(&IBuffer) -> Result<IBuffer> + Send) -> Result<Vec<u8>> {
    std::thread::scope(|s| {
        let done = s.spawn(move || {
            let made = work(&CryptographicBuffer::CreateFromByteArray(bytes)?)?;
            let mut out = Array::new();
            CryptographicBuffer::CopyToByteArray(&made, &mut out)?;
            Ok(out.to_vec())
        });
        done.join().unwrap_or_else(|_| Err(windows::Win32::Foundation::E_FAIL.into()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sealed_opens_again_and_shows_nothing() {
        let token = b"refresh-0123456789";
        let sealed = DataProtection.seal(token).unwrap();
        assert!(!sealed.windows(token.len()).any(|w| w == token));
        assert_eq!(DataProtection.open(&sealed).as_deref(), Some(&token[..]));
        assert_eq!(DataProtection.open(b"not sealed"), None);
    }
}
