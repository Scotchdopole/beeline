//! Random bytes, SHA-256 and user-bound encryption (DPAPI), all through Windows'
//! own cryptography APIs (`bcrypt` and `crypt32`). No extra library is needed.

use std::sync::atomic::{Ordering, compiler_fence};

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash, CRYPT_INTEGER_BLOB,
    CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows_core::PCWSTR;

/// Fills an array with cryptographically secure random bytes from Windows' RNG.
pub fn random_bytes<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    if N == 0 {
        return Some(bytes);
    }
    u32::try_from(N).ok()?;
    // SAFETY: `bytes` is a valid mutable slice whose length fits in `u32`; `None` with
    // `BCRYPT_USE_SYSTEM_PREFERRED_RNG` asks BCrypt for the system RNG.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    status.is_ok().then_some(bytes)
}

/// SHA-256 digest of `data`, using Windows' BCrypt pseudo-handle.
pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    u32::try_from(data.len()).ok()?;
    let mut digest = [0u8; 32];
    // SAFETY: `BCRYPT_SHA256_ALG_HANDLE` is a predefined pseudo-handle, `data.len()` fits
    // in `u32`, and `digest` is the 32-byte output buffer for SHA-256.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut digest) };
    status.is_ok().then_some(digest)
}

/// Encrypts `secret` for the signed-in Windows user with DPAPI (no UI prompts).
pub fn protect(secret: &[u8]) -> Option<Vec<u8>> {
    let length = u32::try_from(secret.len()).ok()?;
    let input = CRYPT_INTEGER_BLOB { cbData: length, pbData: secret.as_ptr().cast_mut() };
    let mut output = LocalBlob::new(false);
    // SAFETY: `input` points to `secret` (non-null even when empty, with `cbData = 0`) and is
    // only read by `CryptProtectData`; `output.blob` is freed on drop via `LocalFree`.
    unsafe { CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output.blob) }
        .ok()?;
    output.copy_bytes()
}

/// Decrypts data previously returned by [`protect`] for the signed-in Windows user.
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    let length = u32::try_from(data.len()).ok()?;
    let input = CRYPT_INTEGER_BLOB { cbData: length, pbData: data.as_ptr().cast_mut() };
    let mut output = LocalBlob::new(true);
    // SAFETY: `input` points to `data` (non-null even when empty, with `cbData = 0`) and is
    // only read by `CryptUnprotectData`; `output.blob` is wiped and freed on drop.
    unsafe { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output.blob) }.ok()?;
    output.copy_bytes()
}

/// A `CRYPT_INTEGER_BLOB` allocated by DPAPI, freed with `LocalFree` when dropped.
struct LocalBlob {
    blob: CRYPT_INTEGER_BLOB,
    wipe: bool,
}

impl LocalBlob {
    fn new(wipe: bool) -> Self {
        Self { blob: CRYPT_INTEGER_BLOB::default(), wipe }
    }

    fn copy_bytes(&self) -> Option<Vec<u8>> {
        let len = usize::try_from(self.blob.cbData).ok()?;
        if len == 0 {
            return Some(Vec::new());
        }
        if self.blob.pbData.is_null() {
            return None;
        }
        // SAFETY: DPAPI allocated `len` initialised bytes at non-null `pbData`, valid until `Drop`.
        let slice = unsafe { std::slice::from_raw_parts(self.blob.pbData, len) };
        Some(slice.to_vec())
    }
}

impl Drop for LocalBlob {
    fn drop(&mut self) {
        if self.blob.pbData.is_null() {
            return;
        }
        if self.wipe && self.blob.cbData > 0 {
            let len = self.blob.cbData as usize;
            // SAFETY: `pbData` points to `len` writable bytes allocated by DPAPI and owned by `self`.
            let slice = unsafe { std::slice::from_raw_parts_mut(self.blob.pbData, len) };
            wipe(slice);
        }
        // SAFETY: `pbData` was allocated by `CryptProtectData`/`CryptUnprotectData`, which
        // document freeing it with `LocalFree` once.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.blob.pbData.cast())));
        }
    }
}

fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: `byte` is a valid, uniquely borrowed pointer to a byte in the slice.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        let abc = sha256(b"abc");
        assert_eq!(
            abc,
            Some([
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
                0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
            ])
        );
        let empty = sha256(b"");
        assert_eq!(
            empty,
            Some([
                0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9, 0x24,
                0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52, 0xb8, 0x55,
            ])
        );
    }

    #[test]
    fn random_bytes_differ() {
        let (Some(first), Some(second)) = (random_bytes::<32>(), random_bytes::<32>()) else {
            panic!("random bytes should succeed");
        };
        assert_ne!(first, second);
        assert_ne!(first, [0u8; 32]);
        assert_eq!(random_bytes::<0>(), Some([]));
    }

    #[test]
    fn protect_and_unprotect_round_trip_and_refuse_tampering() {
        let secret = b"spotify-refresh-token-example";
        let Some(sealed) = protect(secret) else {
            panic!("protect should succeed");
        };
        assert_ne!(sealed.as_slice(), secret);
        assert_eq!(unprotect(&sealed).as_deref(), Some(secret.as_slice()));

        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert_eq!(unprotect(&tampered), None);

        assert_eq!(unprotect(b"not valid dpapi data"), None);
        assert_eq!(unprotect(b""), None);

        let Some(empty_sealed) = protect(b"") else {
            panic!("protect empty should succeed");
        };
        assert_eq!(unprotect(&empty_sealed).as_deref(), Some(b"".as_slice()));
    }
}
