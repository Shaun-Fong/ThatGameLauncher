use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE,
    BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM,
};

const READ_BUFFER: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub enum HashError {
    Cancelled,
    Io(String),
    Crypto(String),
}

impl std::fmt::Display for HashError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => write!(f, "已取消"),
            Self::Io(msg) | Self::Crypto(msg) => write!(f, "{msg}"),
        }
    }
}

struct HashCtx {
    alg: BCRYPT_ALG_HANDLE,
    hash: BCRYPT_HASH_HANDLE,
}

impl HashCtx {
    fn new() -> Result<Self, HashError> {
        let mut alg = BCRYPT_ALG_HANDLE(std::ptr::null_mut());
        let status = unsafe {
            BCryptOpenAlgorithmProvider(
                &mut alg,
                BCRYPT_SHA256_ALGORITHM,
                PCWSTR::null(),
                BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
            )
        };
        if status.is_err() {
            return Err(HashError::Crypto(format!(
                "BCryptOpenAlgorithmProvider 失败：0x{:08X}",
                status.0 as u32
            )));
        }

        let mut hash = BCRYPT_HASH_HANDLE(std::ptr::null_mut());
        let status = unsafe { BCryptCreateHash(alg, &mut hash, None, None, 0) };
        if status.is_err() {
            unsafe {
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
            }
            return Err(HashError::Crypto(format!(
                "BCryptCreateHash 失败：0x{:08X}",
                status.0 as u32
            )));
        }

        Ok(Self { alg, hash })
    }

    fn update(&mut self, data: &[u8]) -> Result<(), HashError> {
        if data.is_empty() {
            return Ok(());
        }
        let status = unsafe { BCryptHashData(self.hash, data, 0) };
        if status.is_err() {
            return Err(HashError::Crypto(format!(
                "BCryptHashData 失败：0x{:08X}",
                status.0 as u32
            )));
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<[u8; 32], HashError> {
        let mut digest = [0u8; 32];
        let status = unsafe { BCryptFinishHash(self.hash, &mut digest, 0) };
        if status.is_err() {
            return Err(HashError::Crypto(format!(
                "BCryptFinishHash 失败：0x{:08X}",
                status.0 as u32
            )));
        }
        Ok(digest)
    }
}

impl Drop for HashCtx {
    fn drop(&mut self) {
        unsafe {
            if !self.hash.is_invalid() {
                let _ = BCryptDestroyHash(self.hash);
                self.hash = BCRYPT_HASH_HANDLE(std::ptr::null_mut());
            }
            if !self.alg.is_invalid() {
                let _ = BCryptCloseAlgorithmProvider(self.alg, 0);
                self.alg = BCRYPT_ALG_HANDLE(std::ptr::null_mut());
            }
        }
    }
}

pub fn hex_digest(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
pub fn hash_bytes(data: &[u8]) -> Result<String, HashError> {
    let mut ctx = HashCtx::new()?;
    ctx.update(data)?;
    Ok(hex_digest(&ctx.finish()?))
}

/// Hash one file, reporting bytes consumed through `done_bytes`. On cancellation
/// the function returns `HashError::Cancelled` as soon as the current read finishes.
pub fn hash_file(
    path: &Path,
    done_bytes: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<String, HashError> {
    let mut file = File::open(path)
        .map_err(|e| HashError::Io(format!("打开文件失败：{}（{}）", path.display(), e)))?;
    let mut ctx = HashCtx::new()?;
    let mut buf = vec![0u8; READ_BUFFER];

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(HashError::Cancelled);
        }
        let n = file
            .read(&mut buf)
            .map_err(|e| HashError::Io(format!("读取文件失败：{}（{}）", path.display(), e)))?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n])?;
        done_bytes.fetch_add(n as u64, Ordering::Relaxed);
    }

    Ok(hex_digest(&ctx.finish()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn known_empty_vector() {
        assert_eq!(
            hash_bytes(b"").unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn known_abc_vector() {
        assert_eq!(
            hash_bytes(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hashes_file_and_counts_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "that-game-launcher-hash-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.bin");
        std::fs::write(&path, b"abc").unwrap();

        let done = AtomicU64::new(0);
        let cancel = AtomicBool::new(false);
        let hash = hash_file(&path, &done, &cancel).unwrap();
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(done.load(Ordering::Relaxed), 3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
