//! Player accounts. Launching only depends on `name`, `uuid`, `access_token`
//! and `user_type`, so new account kinds (Microsoft) can be added later.

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::error::{LauncherError, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Account {
    Offline { name: String, uuid: Uuid },
}

impl Account {
    /// Creates an offline account after validating the nickname.
    pub fn offline(name: &str) -> Result<Self> {
        let name = name.trim();
        if !is_valid_nickname(name) {
            return Err(LauncherError::InvalidNickname);
        }
        Ok(Self::Offline {
            name: name.to_string(),
            uuid: offline_uuid(name),
        })
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Offline { name, .. } => name,
        }
    }

    pub fn uuid(&self) -> Uuid {
        match self {
            Self::Offline { uuid, .. } => *uuid,
        }
    }

    pub fn access_token(&self) -> &str {
        match self {
            Self::Offline { .. } => "0",
        }
    }

    pub fn user_type(&self) -> &str {
        match self {
            Self::Offline { .. } => "legacy",
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::Offline { .. } => crate::core::i18n::t("Офлайн", "Offline"),
        }
    }
}

pub fn validation_message() -> &'static str {
    crate::core::i18n::t(
        "Ник: 3–16 символов, только латиница, цифры и _",
        "Nickname: 3–16 characters, Latin letters, digits and _ only",
    )
}

/// Matches `^[A-Za-z0-9_]{3,16}$`.
pub fn is_valid_nickname(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Same algorithm as the vanilla server (`UUID.nameUUIDFromBytes`):
/// md5 of `"OfflinePlayer:" + name` with version 3 and IETF variant bits.
pub fn offline_uuid(name: &str) -> Uuid {
    let digest = Md5::digest(format!("OfflinePlayer:{name}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest);
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_vanilla() {
        // Values produced by the vanilla server for these names.
        assert_eq!(
            offline_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
        assert_eq!(
            offline_uuid("jeb_").to_string(),
            "a762f560-4fce-3236-812a-b80efff0b62b"
        );
    }

    #[test]
    fn offline_uuid_is_version_3() {
        assert_eq!(offline_uuid("Steve").get_version_num(), 3);
    }

    #[test]
    fn nickname_validation() {
        assert!(is_valid_nickname("Steve"));
        assert!(is_valid_nickname("a_b"));
        assert!(is_valid_nickname("abcdefghijklmnop"));
        assert!(!is_valid_nickname("ab"));
        assert!(!is_valid_nickname("abcdefghijklmnopq"));
        assert!(!is_valid_nickname("bad name"));
        assert!(!is_valid_nickname("Стив"));
        assert!(!is_valid_nickname("a-b-c"));
    }

    #[test]
    fn account_fields() {
        let acc = Account::offline("  Steve ").unwrap();
        assert_eq!(acc.name(), "Steve");
        assert_eq!(acc.access_token(), "0");
        assert_eq!(acc.user_type(), "legacy");
        assert!(Account::offline("x").is_err());
    }
}
