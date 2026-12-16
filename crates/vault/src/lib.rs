use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chrono::{DateTime, Utc};
use rand::RngCore;
use saptri_core::{ResearchError, Result};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedEntry {
    nonce_b64: String,
    ciphertext_b64: String,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct VaultFile {
    version: u32,
    entries: BTreeMap<String, EncryptedEntry>,
}

/// Encrypted-at-rest BYOK credential store.
///
/// Each credential is encrypted with AES-256-GCM using a fresh 96-bit random nonce
/// and authenticated associated data bound to `user_id` and `provider_id`.
#[derive(Debug, Clone)]
pub struct CredentialVault {
    vault_dir: PathBuf,
    user_id: String,
}

impl CredentialVault {
    pub fn new(vault_dir: impl AsRef<Path>, user_id: impl Into<String>) -> Result<Self> {
        let vault_dir = vault_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&vault_dir)?;
        let user_id = sanitize_id(&user_id.into());
        Ok(Self { vault_dir, user_id })
    }

    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    fn user_dir(&self) -> PathBuf {
        self.vault_dir.join("users").join(&self.user_id)
    }

    fn vault_path(&self) -> PathBuf {
        self.user_dir().join("credentials.vault.json")
    }

    fn key_path(&self) -> PathBuf {
        self.user_dir().join(".vault.key")
    }

    fn load_or_create_master_key(&self) -> Result<Zeroizing<[u8; 32]>> {
        if let Some((env_key, salt)) = std::env::var("SAPTRI_MASTER_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|v| (v, b"saptri-vault-v1:".as_slice()))
            .or_else(|| {
                std::env::var("RESEARCHOS_MASTER_KEY")
                    .ok()
                    .filter(|v| !v.trim().is_empty())
                    .map(|v| (v, b"researchos-vault-v1:".as_slice()))
            })
        {
            let mut hasher = Sha256::new();
            hasher.update(salt);
            hasher.update(self.user_id.as_bytes());
            hasher.update(b":");
            hasher.update(env_key.as_bytes());
            let digest = hasher.finalize();
            let mut key = Zeroizing::new([0u8; 32]);
            key.copy_from_slice(&digest);
            return Ok(key);
        }

        let user_dir = self.user_dir();
        std::fs::create_dir_all(&user_dir)?;
        let key_path = self.key_path();
        if key_path.exists() {
            let encoded = std::fs::read_to_string(&key_path)?;
            let decoded = B64
                .decode(encoded.trim())
                .map_err(|e| ResearchError::Vault(format!("corrupt vault key file: {e}")))?;
            if decoded.len() != 32 {
                return Err(ResearchError::Vault(
                    "corrupt vault key length".to_string(),
                ));
            }
            let mut key = Zeroizing::new([0u8; 32]);
            key.copy_from_slice(&decoded);
            return Ok(key);
        }

        let mut key = Zeroizing::new([0u8; 32]);
        rand::thread_rng().fill_bytes(&mut *key);
        let encoded = Zeroizing::new(B64.encode(&*key));
        std::fs::write(&key_path, encoded.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(key)
    }

    fn read_vault_file(&self) -> Result<VaultFile> {
        let path = self.vault_path();
        if !path.exists() {
            return Ok(VaultFile {
                version: 1,
                entries: BTreeMap::new(),
            });
        }
        let raw = std::fs::read_to_string(path)?;
        let parsed: VaultFile = serde_json::from_str(&raw)
            .map_err(|e| ResearchError::Vault(format!("failed to parse vault file: {e}")))?;
        Ok(parsed)
    }

    fn write_vault_file(&self, file: &VaultFile) -> Result<()> {
        let user_dir = self.user_dir();
        std::fs::create_dir_all(&user_dir)?;
        let path = self.vault_path();
        let json = serde_json::to_string_pretty(file)?;
        std::fs::write(&path, json)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    fn aad(&self, provider_id: &str) -> Vec<u8> {
        format!("v1:{}:{provider_id}", self.user_id).into_bytes()
    }

    pub fn set_credential(&self, provider_id: &str, secret: &SecretString) -> Result<()> {
        let raw_secret = secret.expose_secret().trim();
        if raw_secret.is_empty() {
            return Err(ResearchError::Vault(
                "API key cannot be empty".to_string(),
            ));
        }

        let key = self.load_or_create_master_key()?;
        let cipher = Aes256Gcm::new_from_slice(&*key)
            .map_err(|e| ResearchError::Vault(format!("cipher init failed: {e}")))?;

        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let aad = self.aad(provider_id);

        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: raw_secret.as_bytes(),
                    aad: &aad,
                },
            )
            .map_err(|_| ResearchError::Vault("encryption failed".to_string()))?;

        let mut vault = self.read_vault_file()?;
        vault.version = 1;
        vault.entries.insert(
            provider_id.to_string(),
            EncryptedEntry {
                nonce_b64: B64.encode(nonce_bytes),
                ciphertext_b64: B64.encode(ciphertext),
                updated_at: Utc::now(),
            },
        );
        self.write_vault_file(&vault)
    }

    pub fn get_stored_credential(&self, provider_id: &str) -> Result<Option<SecretString>> {
        let vault = self.read_vault_file()?;
        let Some(entry) = vault.entries.get(provider_id) else {
            return Ok(None);
        };

        let key = self.load_or_create_master_key()?;
        let cipher = Aes256Gcm::new_from_slice(&*key)
            .map_err(|e| ResearchError::Vault(format!("cipher init failed: {e}")))?;

        let nonce_bytes = B64
            .decode(&entry.nonce_b64)
            .map_err(|e| ResearchError::Vault(format!("invalid nonce: {e}")))?;
        if nonce_bytes.len() != 12 {
            return Err(ResearchError::Vault("invalid nonce length".to_string()));
        }
        let ciphertext = B64
            .decode(&entry.ciphertext_b64)
            .map_err(|e| ResearchError::Vault(format!("invalid ciphertext: {e}")))?;

        let aad = self.aad(provider_id);
        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                ResearchError::Vault(format!(
                    "failed to decrypt credential for provider '{provider_id}'"
                ))
            })?;

        let plaintext = Zeroizing::new(plaintext);
        let s = String::from_utf8(plaintext.to_vec())
            .map_err(|_| ResearchError::Vault("credential is not valid UTF-8".to_string()))?;
        Ok(Some(SecretString::from(s)))
    }

    pub fn resolve_credential(
        &self,
        provider_id: &str,
        env_var_name: Option<&str>,
    ) -> Result<Option<(SecretString, CredentialSource)>> {
        if let Some(secret) = self.get_stored_credential(provider_id)? {
            return Ok(Some((secret, CredentialSource::EncryptedVault)));
        }
        if let Some(var) = env_var_name {
            if let Ok(val) = std::env::var(var) {
                let trimmed = val.trim().to_string();
                if !trimmed.is_empty() {
                    return Ok(Some((
                        SecretString::from(trimmed),
                        CredentialSource::EnvironmentVariable(var.to_string()),
                    )));
                }
            }
        }
        Ok(None)
    }

    pub fn remove_credential(&self, provider_id: &str) -> Result<bool> {
        let mut vault = self.read_vault_file()?;
        let removed = vault.entries.remove(provider_id).is_some();
        if removed {
            self.write_vault_file(&vault)?;
        }
        Ok(removed)
    }

    pub fn list_stored_providers(&self) -> Result<Vec<String>> {
        let vault = self.read_vault_file()?;
        Ok(vault.entries.keys().cloned().collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialSource {
    EncryptedVault,
    EnvironmentVariable(String),
}

/// Scrubs any secret strings from text before surfacing errors or logs.
pub fn redact_text(input: &str, secrets: &[&SecretString]) -> String {
    let mut out = input.to_string();
    for secret in secrets {
        let raw = secret.expose_secret();
        if !raw.is_empty() {
            out = out.replace(raw, "[REDACTED]");
        }
    }
    out
}

fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "default".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn roundtrip_encrypt_decrypt_and_isolate_users() {
        let dir = tempdir().unwrap();
        let alice = CredentialVault::new(dir.path(), "alice").unwrap();
        let bob = CredentialVault::new(dir.path(), "bob").unwrap();

        let key = SecretString::from("sk-test-super-secret-12345".to_string());
        alice.set_credential("openai", &key).unwrap();

        // Plaintext must not appear in vault file on disk
        let raw_vault = std::fs::read_to_string(alice.vault_path()).unwrap();
        assert!(!raw_vault.contains("sk-test-super-secret-12345"));

        // Alice can decrypt her credential
        let decrypted = alice.get_stored_credential("openai").unwrap().unwrap();
        assert_eq!(decrypted.expose_secret(), "sk-test-super-secret-12345");

        // Bob cannot see or decrypt Alice's credential
        assert!(bob.get_stored_credential("openai").unwrap().is_none());

        // Redaction helper hides key
        let msg = "failed auth with sk-test-super-secret-12345";
        assert_eq!(
            redact_text(msg, &[&key]),
            "failed auth with [REDACTED]"
        );

        // Removal works
        assert!(alice.remove_credential("openai").unwrap());
        assert!(alice.get_stored_credential("openai").unwrap().is_none());
    }
}
