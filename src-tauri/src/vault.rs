use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use rand::RngCore;
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::Path;
use url::Url;
use zeroize::Zeroizing;

const ENC_PREFIX: &str = "enc:v1:";
const KEY_FILENAME: &str = "vault.key";

#[cfg(target_os = "windows")]
const DPAPI_PREFIX: &str = "DPAPI:";

pub struct VaultCipher {
    key: Zeroizing<[u8; 32]>,
}

impl VaultCipher {
    pub fn load_or_create(data_dir: &Path) -> Result<Self, String> {
        let key_path = data_dir.join(KEY_FILENAME);
        if key_path.is_file() {
            let raw = std::fs::read_to_string(&key_path)
                .map_err(|e| format!("read vault key: {}", e))?;
            let key_bytes = unprotect_master_key(raw.trim())?;
            if key_bytes.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&key_bytes);
                return Ok(Self {
                    key: Zeroizing::new(arr),
                });
            }
        }

        let mut arr = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut arr);
        let serialized = protect_master_key(&arr)?;
        std::fs::write(&key_path, serialized).map_err(|e| format!("write vault key: {}", e))?;
        restrict_file_permissions(&key_path);

        Ok(Self {
            key: Zeroizing::new(arr),
        })
    }

    pub fn is_encrypted(value: &str) -> bool {
        value.starts_with(ENC_PREFIX)
    }

    pub fn encrypt(&self, plaintext: &str) -> Result<String, String> {
        if plaintext.is_empty() {
            return Ok(String::new());
        }
        if Self::is_encrypted(plaintext) {
            return Ok(plaintext.to_string());
        }
        let cipher = Aes256Gcm::new_from_slice(&*self.key)
            .map_err(|e| format!("vault cipher init: {}", e))?;
        let mut nonce_bytes = [0u8; 12];
        rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext.as_bytes())
            .map_err(|e| format!("vault encrypt failed: {}", e))?;

        let mut combined = Vec::with_capacity(12 + ciphertext.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&ciphertext);
        let b64 = base64::engine::general_purpose::STANDARD.encode(combined);
        Ok(format!("{}{}", ENC_PREFIX, b64))
    }

    pub fn decrypt(&self, stored: &str) -> String {
        if stored.is_empty() {
            return String::new();
        }
        let Some(rest) = stored.strip_prefix(ENC_PREFIX) else {
            return stored.to_string();
        };
        let Ok(combined) = base64::engine::general_purpose::STANDARD.decode(rest) else {
            return String::new();
        };
        if combined.len() <= 12 {
            return String::new();
        }
        let (nonce_bytes, ciphertext) = combined.split_at(12);
        let Ok(cipher) = Aes256Gcm::new_from_slice(&*self.key) else {
            return String::new();
        };
        let nonce = Nonce::from_slice(nonce_bytes);
        match cipher.decrypt(nonce, ciphertext) {
            Ok(plain) => String::from_utf8(plain).unwrap_or_default(),
            Err(_) => String::new(),
        }
    }
}

pub fn restrict_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(target_os = "windows")]
mod win_dpapi {
    use core::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    const ENTROPY: &[u8] = b"VeloBrowserVaultMasterKeyV1";

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(hmem: *mut c_void) -> *mut c_void;
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        let mut input = data.to_vec();
        let mut entropy = ENTROPY.to_vec();
        let in_blob = DataBlob {
            cb_data: input.len() as u32,
            pb_data: input.as_mut_ptr(),
        };
        let ent_blob = DataBlob {
            cb_data: entropy.len() as u32,
            pb_data: entropy.as_mut_ptr(),
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: core::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                core::ptr::null(),
                &ent_blob,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err("Windows DPAPI CryptProtectData failed".into());
        }
        let slice = unsafe { core::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
        let result = slice.to_vec();
        unsafe {
            LocalFree(out_blob.pb_data as *mut c_void);
        }
        Ok(result)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        let mut input = data.to_vec();
        let mut entropy = ENTROPY.to_vec();
        let in_blob = DataBlob {
            cb_data: input.len() as u32,
            pb_data: input.as_mut_ptr(),
        };
        let ent_blob = DataBlob {
            cb_data: entropy.len() as u32,
            pb_data: entropy.as_mut_ptr(),
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: core::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                core::ptr::null_mut(),
                &ent_blob,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err("Windows DPAPI CryptUnprotectData failed".into());
        }
        let slice = unsafe { core::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
        let result = slice.to_vec();
        unsafe {
            LocalFree(out_blob.pb_data as *mut c_void);
        }
        Ok(result)
    }
}

fn protect_master_key(key: &[u8; 32]) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        let protected = win_dpapi::protect(key)?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(protected);
        Ok(format!("{}{}", DPAPI_PREFIX, b64))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let b64 = base64::engine::general_purpose::STANDARD.encode(key);
        Ok(format!("RAW:{}", b64))
    }
}

fn unprotect_master_key(encoded: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    #[cfg(target_os = "windows")]
    if let Some(rest) = encoded.strip_prefix(DPAPI_PREFIX) {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(rest)
            .map_err(|e| format!("decode dpapi key: {}", e))?;
        let raw = win_dpapi::unprotect(&bytes)?;
        return Ok(Zeroizing::new(raw));
    }

    let b64 = encoded.strip_prefix("RAW:").unwrap_or(encoded);
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("decode vault key: {}", e))?;
    Ok(Zeroizing::new(raw))
}

pub fn sha1_upper_hex(input: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(40);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02X}", b);
    }
    out
}

pub fn parse_hibp_range_count(body: &str, suffix_upper: &str) -> u64 {
    for line in body.lines() {
        if let Some((suf, cnt)) = line.trim().split_once(':') {
            if suf.eq_ignore_ascii_case(suffix_upper) {
                return cnt.trim().parse::<u64>().unwrap_or(0);
            }
        }
    }
    0
}

pub async fn check_passwords_breached_k_anon(
    passwords: &[String],
) -> HashMap<String, Option<u64>> {
    let mut prefix_to_suffixes: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut results: HashMap<String, Option<u64>> = HashMap::new();

    for pw in passwords {
        if pw.is_empty() {
            results.insert(pw.clone(), Some(0));
            continue;
        }
        let hex = sha1_upper_hex(pw);
        let prefix = hex[..5].to_string();
        let suffix = hex[5..].to_string();
        prefix_to_suffixes
            .entry(prefix)
            .or_default()
            .push((pw.clone(), suffix));
    }

    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent("LumaBrowser/1.0")
        .build()
    else {
        return results;
    };

    let hibp_host = "api.pwnedpasswords.com";
    for (prefix, pairs) in prefix_to_suffixes {
        let url = format!("https://{}/range/{}", hibp_host, prefix);
        let resp = client
            .get(&url)
            .header("Add-Padding", "true")
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                if let Ok(body) = r.text().await {
                    for (pw, suf) in pairs {
                        let count = parse_hibp_range_count(&body, &suf);
                        results.insert(pw, Some(count));
                    }
                }
            }
            _ => {
                for (pw, _) in pairs {
                    results.insert(pw, None);
                }
            }
        }
    }

    results
}

pub fn password_weakness_reason(password: &str) -> Option<String> {
    if password.is_empty() {
        return Some("Empty password".into());
    }
    if password.len() < 8 {
        return Some("Too short (under 8 characters)".into());
    }
    let lower = password.to_ascii_lowercase();
    const COMMON: &[&str] = &[
        "password", "12345678", "123456789", "qwerty123", "letmein1", "admin123", "welcome1",
        "iloveyou", "password1", "password123",
    ];
    if COMMON.contains(&lower.as_str()) {
        return Some("Commonly guessed password".into());
    }
    let has_lower = password.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = password.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = password.chars().any(|c| c.is_ascii_digit());
    let has_sym = password.chars().any(|c| !c.is_ascii_alphanumeric());
    let classes = [has_lower, has_upper, has_digit, has_sym]
        .iter()
        .filter(|&&b| b)
        .count();
    if password.len() < 10 && classes < 3 {
        return Some("Weak character variety".into());
    }
    None
}

pub fn registrable_domain(host: &str) -> String {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let h = h.strip_prefix("www.").unwrap_or(&h);
    if h == "localhost" || h.parse::<std::net::IpAddr>().is_ok() {
        return h.to_string();
    }
    let parts: Vec<&str> = h.split('.').collect();
    if parts.len() <= 2 {
        return h.to_string();
    }
    let last_two = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    const MULTI_PART_TLDS: &[&str] = &[
        "co.uk", "org.uk", "ac.uk", "com.au", "net.au", "com.br", "co.jp", "co.in", "com.mx",
        "co.nz", "com.tr", "com.sg", "com.hk", "co.kr",
    ];
    if MULTI_PART_TLDS.contains(&last_two.as_str()) && parts.len() >= 3 {
        format!(
            "{}.{}.{}",
            parts[parts.len() - 3],
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        )
    } else {
        last_two
    }
}

pub fn verify_autofill_target(saved_login_url: &str, current_tab_url: &str) -> Result<(), String> {
    let cur = Url::parse(current_tab_url)
        .map_err(|_| "Active tab does not have a valid web URL".to_string())?;
    let cur_host = cur
        .host_str()
        .ok_or_else(|| "Active tab URL has no host".to_string())?;

    let is_local = crate::shield::is_local_or_lan_host(cur_host);
    if cur.scheme() != "https" && !is_local {
        return Err(
            "Blocked autofill on insecure HTTP page to prevent password eavesdropping.".into(),
        );
    }

    let saved_trim = saved_login_url.trim();
    if saved_trim.is_empty() {
        return Err(
            "Blocked autofill: saved login has no bound website URL (anti-phishing protection)."
                .into(),
        );
    }
    let normalized_saved = if saved_trim.contains("://") {
        saved_trim.to_string()
    } else {
        format!("https://{}", saved_trim)
    };
    let saved = Url::parse(&normalized_saved).map_err(|_| {
        "Blocked autofill: saved login URL is malformed (anti-phishing protection).".to_string()
    })?;
    let saved_host = saved.host_str().ok_or_else(|| {
        "Blocked autofill: saved login URL has no host (anti-phishing protection).".to_string()
    })?;
    let d_saved = registrable_domain(saved_host);
    let d_cur = registrable_domain(cur_host);
    if d_saved != d_cur {
        return Err(format!(
            "Blocked autofill: this login belongs to '{}', not '{}' (anti-phishing protection).",
            d_saved, d_cur
        ));
    }

    Ok(())
}
