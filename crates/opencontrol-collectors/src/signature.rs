use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::File;
use std::io::{BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::UNIX_EPOCH;

use opencontrol_common::BinaryInfo;
use sha2::{Digest, Sha256};
use tracing::debug;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::Cryptography::Catalog::{
    CATALOG_INFO, CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2,
    CryptCATAdminEnumCatalogFromHash, CryptCATAdminReleaseCatalogContext,
    CryptCATAdminReleaseContext, CryptCATCatalogInfoFromContext,
};
use windows::Win32::Security::Cryptography::{
    CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_NAME_SIMPLE_DISPLAY_TYPE,
    CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED, CERT_QUERY_FORMAT_FLAG_BINARY,
    CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_INFO, CMSG_SIGNER_INFO_PARAM, CertCloseStore,
    CertFindCertificateInStore, CertFreeCertificateContext, CertGetNameStringW, CryptMsgClose,
    CryptMsgGetParam, CryptQueryObject, HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA, WINTRUST_DATA_0,
    WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_CATALOG, WTD_CHOICE_FILE,
    WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    WTD_UICONTEXT_EXECUTE, WinVerifyTrust,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::{PCWSTR, PWSTR};

#[derive(Debug, Clone, Default)]
pub struct BinaryMetadata {
    pub sha256: Option<String>,
    pub file_size: Option<u64>,
    pub company: Option<String>,
    pub description: Option<String>,
    pub file_version: Option<String>,
    pub signer_cn: Option<String>,
    pub is_signed: bool,
    pub inspected: bool,
}

/// Caches `BinaryMetadata` by `(PathBuf, mtime_secs, file_size)` so unchanged
/// binaries are never re-hashed or re-verified on every collection tick.
#[derive(Debug, Default)]
pub struct SignatureCache {
    cache: HashMap<(PathBuf, u64, u64), BinaryMetadata>,
}

impl SignatureCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    pub fn get_or_inspect(&mut self, path: &Path) -> BinaryMetadata {
        let Ok(meta) = std::fs::metadata(path) else {
            return BinaryMetadata::default();
        };
        let size = meta.len();
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let key = (path.to_path_buf(), mtime_secs, size);
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }

        let inspected = inspect_binary_with_size(path, Some(size));
        self.cache.insert(key, inspected.clone());
        inspected
    }
}

type CacheKey = (PathBuf, u64, u64);

/// Non-blocking signature & hash cache backed by a dedicated worker thread.
/// Cache misses enqueue background inspection and return immediately so the
/// 1-second collector loop never stalls on disk hashing or Authenticode checks.
pub struct AsyncSignatureCache {
    cache: Arc<RwLock<HashMap<CacheKey, BinaryMetadata>>>,
    pending: Arc<RwLock<HashSet<CacheKey>>>,
    tx: mpsc::Sender<CacheKey>,
}

impl AsyncSignatureCache {
    pub fn new() -> Self {
        let cache: Arc<RwLock<HashMap<CacheKey, BinaryMetadata>>> =
            Arc::new(RwLock::new(HashMap::new()));
        let pending: Arc<RwLock<HashSet<CacheKey>>> = Arc::new(RwLock::new(HashSet::new()));
        let (tx, rx) = mpsc::channel::<CacheKey>();
        let shared_rx = Arc::new(Mutex::new(rx));

        for worker_idx in 0..4 {
            let cache_bg = Arc::clone(&cache);
            let pending_bg = Arc::clone(&pending);
            let rx_bg = Arc::clone(&shared_rx);
            std::thread::Builder::new()
                .name(format!("opencontrol-sig-worker-{worker_idx}"))
                .spawn(move || {
                    loop {
                        let key = {
                            let Ok(guard) = rx_bg.lock() else { break };
                            guard.recv()
                        };
                        let Ok(key) = key else { break };
                        let meta = inspect_binary_with_size(&key.0, Some(key.2));
                        if let Ok(mut w) = cache_bg.write() {
                            w.insert(key.clone(), meta);
                        }
                        if let Ok(mut p) = pending_bg.write() {
                            p.remove(&key);
                        }
                    }
                })
                .ok();
        }

        Self { cache, pending, tx }
    }

    pub fn seed_from_binaries(&self, binaries: &[BinaryInfo]) {
        let Ok(mut w) = self.cache.write() else {
            return;
        };
        for b in binaries {
            let path = PathBuf::from(&b.path);
            if let Ok(meta) = std::fs::metadata(&path) {
                let size = meta.len();
                let mtime_secs = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                // Only seed if file size matches and it was already verified/signed or hashed
                if b.file_size == Some(size) && b.sha256.is_some() {
                    w.insert(
                        (path, mtime_secs, size),
                        BinaryMetadata {
                            sha256: b.sha256.clone(),
                            file_size: b.file_size,
                            company: b.company.clone(),
                            description: b.description.clone(),
                            file_version: b.file_version.clone(),
                            signer_cn: b.signer_cn.clone(),
                            is_signed: b.is_signed,
                            inspected: true,
                        },
                    );
                }
            }
        }
    }

    pub fn get_cached_or_enqueue(&self, path: &Path) -> BinaryMetadata {
        let Ok(meta) = std::fs::metadata(path) else {
            return BinaryMetadata::default();
        };
        let size = meta.len();
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let key = (path.to_path_buf(), mtime_secs, size);
        if let Ok(r) = self.cache.read()
            && let Some(hit) = r.get(&key)
        {
            return hit.clone();
        }

        let already_pending = self
            .pending
            .read()
            .map(|p| p.contains(&key))
            .unwrap_or(false);
        if !already_pending {
            if let Ok(mut p) = self.pending.write() {
                if p.insert(key.clone()) {
                    let _ = self.tx.send(key);
                }
            }
        }

        BinaryMetadata {
            file_size: Some(size),
            ..Default::default()
        }
    }
}

impl Default for AsyncSignatureCache {
    fn default() -> Self {
        Self::new()
    }
}

pub fn compute_sha256(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex::encode(hasher.finalize()))
}

pub fn inspect_binary(path: &Path) -> BinaryMetadata {
    let file_size = std::fs::metadata(path).ok().map(|m| m.len());
    inspect_binary_with_size(path, file_size)
}

fn inspect_binary_with_size(path: &Path, file_size: Option<u64>) -> BinaryMetadata {
    let sha256 = compute_sha256(path);
    let (is_signed, signer_cn) = verify_authenticode(path);
    let (company, description, file_version) = read_version_info(path);

    BinaryMetadata {
        sha256,
        file_size,
        company,
        description,
        file_version,
        signer_cn,
        is_signed,
        inspected: true,
    }
}

fn to_wide_null(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn verify_authenticode(path: &Path) -> (bool, Option<String>) {
    let wide_path = to_wide_null(path);

    let embedded_ok = unsafe { win_verify_trust_file(&wide_path) };
    if embedded_ok {
        let signer_cn = unsafe { extract_signer_cn(&wide_path) };
        return (true, signer_cn);
    }

    // Fallback to Windows catalog signature verification (used by OS binaries like notepad.exe)
    if let Some((cat_ok, cat_signer)) = unsafe { verify_catalog_signature(path, &wide_path) } {
        return (cat_ok, cat_signer);
    }

    // Fallback for MSIX / Microsoft Store apps under \WindowsApps\<Package>\...
    if let Some((appx_ok, appx_signer)) = verify_appx_package_signature(path) {
        return (appx_ok, appx_signer);
    }

    let signer_cn = unsafe { extract_signer_cn(&wide_path) };
    if signer_cn.is_some() {
        debug!(?path, "binary has signer cert but WinVerifyTrust did not pass");
    }
    (false, signer_cn)
}

fn verify_appx_package_signature(path: &Path) -> Option<(bool, Option<String>)> {
    let path_str = path.to_string_lossy();
    let lower = path_str.to_ascii_lowercase();
    let idx = lower.find("\\windowsapps\\")?;
    let after = &path_str[idx + "\\windowsapps\\".len()..];
    let pkg_dir_name = after.split('\\').next()?;
    if pkg_dir_name.is_empty() {
        return None;
    }
    let prefix = &path_str[..idx + "\\windowsapps\\".len()];
    let p7x_path = PathBuf::from(format!("{prefix}{pkg_dir_name}\\AppxSignature.p7x"));
    if !p7x_path.exists() {
        return None;
    }
    let wide_p7x = to_wide_null(&p7x_path);
    let signer_cn = unsafe { extract_signer_cn(&wide_p7x) };
    Some((signer_cn.is_some(), signer_cn))
}

unsafe fn win_verify_trust_file(wide_path: &[u16]) -> bool {
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide_path.as_ptr()),
        hFile: HANDLE::default(),
        pgKnownSubject: std::ptr::null_mut(),
    };

    let mut trust_data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: std::ptr::null_mut(),
        pSIPClientData: std::ptr::null_mut(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        hWVTStateData: HANDLE::default(),
        pwszURLReference: PWSTR::null(),
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        dwUIContext: WTD_UICONTEXT_EXECUTE,
        pSignatureSettings: std::ptr::null_mut(),
    };

    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            &mut trust_data as *mut WINTRUST_DATA as *mut c_void,
        )
    };

    trust_data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            &mut trust_data as *mut WINTRUST_DATA as *mut c_void,
        );
    }

    status == 0
}

unsafe fn verify_catalog_signature(
    path: &Path,
    wide_path: &[u16],
) -> Option<(bool, Option<String>)> {
    let file = File::open(path).ok()?;
    let file_handle = HANDLE(file.as_raw_handle() as *mut c_void);

    let mut h_cat_admin: isize = 0;
    if unsafe { CryptCATAdminAcquireContext2(&mut h_cat_admin, None, None, None, Some(0)) }.is_err()
    {
        return None;
    }

    let result = (|| {
        let mut hash_len: u32 = 0;
        let _ = unsafe {
            CryptCATAdminCalcHashFromFileHandle2(
                h_cat_admin,
                file_handle,
                &mut hash_len,
                None,
                Some(0),
            )
        };
        if hash_len == 0 {
            return None;
        }

        let mut hash = vec![0u8; hash_len as usize];
        if unsafe {
            CryptCATAdminCalcHashFromFileHandle2(
                h_cat_admin,
                file_handle,
                &mut hash_len,
                Some(hash.as_mut_ptr()),
                Some(0),
            )
        }
        .is_err()
        {
            return None;
        }
        hash.truncate(hash_len as usize);

        let h_cat_info =
            unsafe { CryptCATAdminEnumCatalogFromHash(h_cat_admin, &hash, Some(0), None) };
        if h_cat_info == 0 {
            return None;
        }

        let mut cat_info = CATALOG_INFO {
            cbStruct: std::mem::size_of::<CATALOG_INFO>() as u32,
            wszCatalogFile: [0u16; 260],
        };
        let got_info =
            unsafe { CryptCATCatalogInfoFromContext(h_cat_info, &mut cat_info, 0) }.is_ok();
        let _ = unsafe { CryptCATAdminReleaseCatalogContext(h_cat_admin, h_cat_info, 0) };
        if !got_info {
            return None;
        }

        let member_tag_wide = to_wide_str(&hex::encode_upper(&hash));
        let mut wvt_cat = WINTRUST_CATALOG_INFO {
            cbStruct: std::mem::size_of::<WINTRUST_CATALOG_INFO>() as u32,
            dwCatalogVersion: 0,
            pcwszCatalogFilePath: PCWSTR(cat_info.wszCatalogFile.as_ptr()),
            pcwszMemberTag: PCWSTR(member_tag_wide.as_ptr()),
            pcwszMemberFilePath: PCWSTR(wide_path.as_ptr()),
            hMemberFile: file_handle,
            pbCalculatedFileHash: hash.as_mut_ptr(),
            cbCalculatedFileHash: hash.len() as u32,
            pcCatalogContext: std::ptr::null_mut(),
            hCatAdmin: h_cat_admin,
        };

        let mut trust_data = WINTRUST_DATA {
            cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
            pPolicyCallbackData: std::ptr::null_mut(),
            pSIPClientData: std::ptr::null_mut(),
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_CATALOG,
            Anonymous: WINTRUST_DATA_0 {
                pCatalog: &mut wvt_cat,
            },
            dwStateAction: WTD_STATEACTION_VERIFY,
            hWVTStateData: HANDLE::default(),
            pwszURLReference: PWSTR::null(),
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            dwUIContext: WTD_UICONTEXT_EXECUTE,
            pSignatureSettings: std::ptr::null_mut(),
        };

        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let status = unsafe {
            WinVerifyTrust(
                HWND::default(),
                &mut action,
                &mut trust_data as *mut WINTRUST_DATA as *mut c_void,
            )
        };

        trust_data.dwStateAction = WTD_STATEACTION_CLOSE;
        unsafe {
            WinVerifyTrust(
                HWND::default(),
                &mut action,
                &mut trust_data as *mut WINTRUST_DATA as *mut c_void,
            );
        }

        let cat_end = cat_info
            .wszCatalogFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(cat_info.wszCatalogFile.len());
        let signer_cn =
            unsafe { extract_signer_cn(&cat_info.wszCatalogFile[..=cat_end.min(259)]) };
        Some((status == 0, signer_cn))
    })();

    let _ = unsafe { CryptCATAdminReleaseContext(h_cat_admin, 0) };
    result
}

unsafe fn extract_signer_cn(wide_path: &[u16]) -> Option<String> {
    let mut store = HCERTSTORE::default();
    let mut msg: *mut c_void = std::ptr::null_mut();

    let ok = unsafe {
        CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            wide_path.as_ptr() as *const c_void,
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            None,
            None,
            None,
            Some(&mut store),
            Some(&mut msg),
            None,
        )
    };
    if ok.is_err() || msg.is_null() || store.is_invalid() {
        if !msg.is_null() {
            let _ = unsafe { CryptMsgClose(Some(msg)) };
        }
        if !store.is_invalid() {
            let _ = unsafe { CertCloseStore(Some(store), 0) };
        }
        return None;
    }

    let result = unsafe { read_signer_cn_from_msg(store, msg) };

    let _ = unsafe { CryptMsgClose(Some(msg)) };
    let _ = unsafe { CertCloseStore(Some(store), 0) };
    result
}

unsafe fn read_signer_cn_from_msg(store: HCERTSTORE, msg: *mut c_void) -> Option<String> {
    let mut signer_info_size: u32 = 0;
    unsafe {
        CryptMsgGetParam(
            msg,
            CMSG_SIGNER_INFO_PARAM,
            0,
            None,
            &mut signer_info_size,
        )
    }
    .ok()?;

    if signer_info_size == 0 {
        return None;
    }

    let mut signer_buf = vec![0u8; signer_info_size as usize];
    unsafe {
        CryptMsgGetParam(
            msg,
            CMSG_SIGNER_INFO_PARAM,
            0,
            Some(signer_buf.as_mut_ptr() as *mut c_void),
            &mut signer_info_size,
        )
    }
    .ok()?;

    let signer_info = unsafe { &*(signer_buf.as_ptr() as *const CMSG_SIGNER_INFO) };
    let mut cert_info = CERT_INFO {
        Issuer: signer_info.Issuer,
        SerialNumber: signer_info.SerialNumber,
        ..Default::default()
    };

    let cert_ctx = unsafe {
        CertFindCertificateInStore(
            store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            0,
            CERT_FIND_SUBJECT_CERT,
            Some(&mut cert_info as *mut CERT_INFO as *const c_void),
            None,
        )
    };
    if cert_ctx.is_null() {
        return None;
    }

    let mut name_buf = [0u16; 256];
    let len = unsafe {
        CertGetNameStringW(
            cert_ctx,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            None,
            Some(&mut name_buf),
        )
    };

    let _ = unsafe { CertFreeCertificateContext(Some(cert_ctx)) };

    if len <= 1 {
        return None;
    }
    let cn = String::from_utf16_lossy(&name_buf[..(len as usize - 1)])
        .trim()
        .to_string();
    if cn.is_empty() { None } else { Some(cn) }
}

fn read_version_info(path: &Path) -> (Option<String>, Option<String>, Option<String>) {
    let wide_path = to_wide_null(path);
    let mut dummy: u32 = 0;
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), Some(&mut dummy)) };
    if size == 0 {
        return (None, None, None);
    }

    let mut buf = vec![0u8; size as usize];
    if unsafe {
        GetFileVersionInfoW(
            PCWSTR(wide_path.as_ptr()),
            Some(0),
            size,
            buf.as_mut_ptr() as *mut c_void,
        )
    }
    .is_err()
    {
        return (None, None, None);
    }

    let (lang, codepage) = query_lang_codepage(&buf).unwrap_or((0x0409, 0x04B0));

    let company = query_version_string(&buf, lang, codepage, "CompanyName");
    let description = query_version_string(&buf, lang, codepage, "FileDescription");
    let file_version = query_version_string(&buf, lang, codepage, "FileVersion");

    (company, description, file_version)
}

fn query_lang_codepage(buf: &[u8]) -> Option<(u16, u16)> {
    let sub_block = to_wide_str("\\VarFileInfo\\Translation");
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len: u32 = 0;
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            PCWSTR(sub_block.as_ptr()),
            &mut ptr,
            &mut len,
        )
    };
    if !ok.as_bool() || ptr.is_null() || (len as usize) < 4 {
        return None;
    }
    let words = unsafe { std::slice::from_raw_parts(ptr as *const u16, 2) };
    Some((words[0], words[1]))
}

fn query_version_string(buf: &[u8], lang: u16, codepage: u16, key: &str) -> Option<String> {
    let sub_block_str = format!("\\StringFileInfo\\{lang:04x}{codepage:04x}\\{key}");
    let sub_block = to_wide_str(&sub_block_str);
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len: u32 = 0;
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            PCWSTR(sub_block.as_ptr()),
            &mut ptr,
            &mut len,
        )
    };
    if !ok.as_bool() || ptr.is_null() || len == 0 {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u16, len as usize) };
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn to_wide_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn notepad_sha256_and_authenticode() {
        let notepad = Path::new(r"C:\Windows\System32\notepad.exe");
        assert!(notepad.exists(), "notepad.exe should exist on Windows");

        let mut cache = SignatureCache::new();
        let meta = cache.get_or_inspect(notepad);

        assert!(meta.sha256.as_ref().is_some_and(|h| h.len() == 64));
        assert!(meta.file_size.is_some_and(|s| s > 0));
        assert!(meta.is_signed, "notepad.exe should be Authenticode-signed");
        let signer = meta.signer_cn.as_deref().unwrap_or("");
        assert!(
            signer.contains("Microsoft"),
            "expected signer CN to contain 'Microsoft', got: {signer:?}"
        );

        // Second lookup should hit cache
        let meta2 = cache.get_or_inspect(notepad);
        assert_eq!(meta.sha256, meta2.sha256);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn appcontrol_exe_authenticode() {
        let appc = Path::new(r"C:\Program Files\AppControl\ui\AppControl.exe");
        if !appc.exists() {
            return;
        }
        let meta = inspect_binary(appc);
        assert!(meta.inspected);
        assert!(meta.is_signed, "AppControl.exe should be Authenticode-signed");
        let signer = meta.signer_cn.as_deref().unwrap_or("");
        assert!(
            signer.to_ascii_uppercase().contains("APPCONTROL"),
            "expected signer CN to contain 'APPCONTROL', got: {signer:?}"
        );
    }
}
