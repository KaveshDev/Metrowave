use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use thiserror::Error;

use crate::properties::{
    PropertiesError, atomic_write_bytes, parse_properties, preserve_corrupt_file,
    serialize_properties,
};

const WINDOWS_SECRET_ENTROPY: &[u8] = b"MetrolistDesktopSecretsV1";

#[derive(Debug, Error)]
pub enum SecretStoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Properties decode error: {0}")]
    Properties(#[from] PropertiesError),
    #[error("Windows DPAPI error (win32 code {0})")]
    Dpapi(u32),
}

#[cfg(windows)]
pub fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, SecretStoreError> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{GetLastError, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData};

    if plain.is_empty() {
        // DPAPI handles zero-length inputs too, passing a valid slice pointer avoids null issues.
    }
    let input_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).map_err(|_| SecretStoreError::Dpapi(87))?,
        pbData: if plain.is_empty() {
            null_mut()
        } else {
            plain.as_ptr() as *mut u8
        },
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: WINDOWS_SECRET_ENTROPY.len() as u32,
        pbData: WINDOWS_SECRET_ENTROPY.as_ptr() as *mut u8,
    };
    let mut output_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    // SAFETY: Blobs point to valid stack/slice memory for the duration of the synchronous Win32 call;
    // output_blob.pbData is allocated by CryptProtectData and freed with LocalFree before returning.
    let ok = unsafe {
        CryptProtectData(
            &input_blob,
            std::ptr::null(),
            &entropy_blob,
            null_mut(),
            null_mut(),
            0,
            &mut output_blob,
        )
    };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        return Err(SecretStoreError::Dpapi(code));
    }

    let slice =
        unsafe { std::slice::from_raw_parts(output_blob.pbData, output_blob.cbData as usize) };
    let encrypted = slice.to_vec();
    unsafe {
        LocalFree(output_blob.pbData as *mut _);
    }
    Ok(encrypted)
}

#[cfg(windows)]
pub fn unprotect_bytes(cipher: &[u8]) -> Result<Vec<u8>, SecretStoreError> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{GetLastError, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};

    let input_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(cipher.len()).map_err(|_| SecretStoreError::Dpapi(87))?,
        pbData: if cipher.is_empty() {
            null_mut()
        } else {
            cipher.as_ptr() as *mut u8
        },
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: WINDOWS_SECRET_ENTROPY.len() as u32,
        pbData: WINDOWS_SECRET_ENTROPY.as_ptr() as *mut u8,
    };
    let mut output_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    // SAFETY: Blobs point to valid slice memory for the synchronous Win32 call;
    // output_blob.pbData is freed via LocalFree before returning.
    let ok = unsafe {
        CryptUnprotectData(
            &input_blob,
            null_mut(),
            &entropy_blob,
            null_mut(),
            null_mut(),
            0,
            &mut output_blob,
        )
    };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        return Err(SecretStoreError::Dpapi(code));
    }

    let slice =
        unsafe { std::slice::from_raw_parts(output_blob.pbData, output_blob.cbData as usize) };
    let plain = slice.to_vec();
    unsafe {
        LocalFree(output_blob.pbData as *mut _);
    }
    Ok(plain)
}

#[cfg(not(windows))]
pub fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, SecretStoreError> {
    Ok(plain.to_vec())
}

#[cfg(not(windows))]
pub fn unprotect_bytes(cipher: &[u8]) -> Result<Vec<u8>, SecretStoreError> {
    Ok(cipher.to_vec())
}

/// Encrypted secrets store compatible with `WindowsEncryptedSecretStore` in `PlatformSettings.desktop.kt`.
#[derive(Debug, Default)]
pub struct SecretStore {
    values: BTreeMap<String, String>,
}

impl SecretStore {
    pub fn load(file: &Path) -> Self {
        if !file.exists() {
            return Self::default();
        }
        match fs::read(file)
            .map_err(SecretStoreError::Io)
            .and_then(|bytes| unprotect_bytes(&bytes))
            .and_then(|plain| {
                let text = String::from_utf8_lossy(&plain).into_owned();
                Ok(parse_properties(&text)?)
            }) {
            Ok(values) => Self { values },
            Err(err) => {
                tracing::warn!("Preserving unreadable Windows secrets file: {err}");
                let _ = preserve_corrupt_file(file);
                Self::default()
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn put(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.values.insert(key.into(), value.into());
    }

    pub fn remove(&mut self, key: &str) -> Option<String> {
        self.values.remove(key)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    pub fn flush(&self, file: &Path) -> Result<(), SecretStoreError> {
        let serialized = serialize_properties(&self.values, Some("Metrolist desktop secrets"));
        let encrypted = protect_bytes(serialized.as_bytes())?;
        atomic_write_bytes(file, &encrypted, false)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_preserves_secret_properties() {
        let mut store = SecretStore::default();
        store.put("innerTubeCookie", "SAPISID=abc; SID=xyz");
        store.put("visitorData", "Cgt12345");

        let plain = serialize_properties(&store.values, Some("Metrolist desktop secrets"));
        let protected = protect_bytes(plain.as_bytes()).unwrap();
        assert_ne!(protected, plain.as_bytes());
        let restored = unprotect_bytes(&protected).unwrap();
        let parsed = parse_properties(std::str::from_utf8(&restored).unwrap()).unwrap();
        assert_eq!(
            parsed.get("innerTubeCookie").unwrap(),
            "SAPISID=abc; SID=xyz"
        );
        assert_eq!(parsed.get("visitorData").unwrap(), "Cgt12345");
    }
}
