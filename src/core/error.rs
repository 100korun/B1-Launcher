//! Error type shared by the whole core. Messages are user-facing, in the
//! current UI language.

use std::path::Path;

pub type Result<T, E = LauncherError> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum LauncherError {
    Network(String),
    Http {
        status: u16,
        url: String,
    },
    Io {
        context: String,
        source: std::io::Error,
    },
    Parse {
        context: String,
        message: String,
    },
    HashMismatch(String),
    UnsafePath(String),
    ForbiddenUrl(String),
    VersionNotFound(String),
    InvalidNickname,
    Unsupported(String),
    Archive(String),
    JavaNotFound(String),
    Cancelled,
    /// Installed mods do not fit together; the launch was stopped.
    ModProblems(Vec<crate::core::mods::deps::Problem>),
    Other(String),
}

impl std::fmt::Display for LauncherError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Network(e) => crate::tr!("Ошибка сети: {e}", "Network error: {e}"),
            Self::Http { status, url } => crate::tr!(
                "Сервер вернул ошибку {status} для {url}",
                "The server returned error {status} for {url}"
            ),
            Self::Io { context, source } => crate::tr!(
                "Ошибка файловой системы ({context}): {source}",
                "File system error ({context}): {source}"
            ),
            Self::Parse { context, message } => crate::tr!(
                "Некорректные данные ({context}): {message}",
                "Invalid data ({context}): {message}"
            ),
            Self::HashMismatch(file) => crate::tr!(
                "Файл {file} повреждён: контрольная сумма не совпадает",
                "File {file} is damaged: checksum mismatch"
            ),
            Self::UnsafePath(path) => crate::tr!(
                "Небезопасный путь в архиве: {path}",
                "Unsafe path in archive: {path}"
            ),
            Self::ForbiddenUrl(url) => crate::tr!(
                "Запрещённый адрес загрузки: {url}",
                "Forbidden download address: {url}"
            ),
            Self::VersionNotFound(v) => {
                crate::tr!("Версия {v} не найдена", "Version {v} not found")
            }
            Self::InvalidNickname => crate::tr!(
                "Некорректный ник: допускаются 3–16 символов A–Z, a–z, 0–9 и _",
                "Invalid nickname: use 3–16 characters A–Z, a–z, 0–9 and _"
            ),
            Self::Unsupported(text) | Self::Other(text) => text.clone(),
            Self::Archive(e) => crate::tr!("Ошибка архива: {e}", "Archive error: {e}"),
            Self::JavaNotFound(e) => crate::tr!("Java не найдена: {e}", "Java not found: {e}"),
            Self::Cancelled => crate::tr!("Операция отменена", "Operation cancelled"),
            Self::ModProblems(problems) => problems
                .iter()
                .map(|p| p.describe())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for LauncherError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl LauncherError {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    pub fn parse(context: impl Into<String>, message: impl ToString) -> Self {
        Self::Parse {
            context: context.into(),
            message: message.to_string(),
        }
    }
}

impl From<reqwest::Error> for LauncherError {
    fn from(err: reqwest::Error) -> Self {
        if let Some(status) = err.status() {
            return Self::Http {
                status: status.as_u16(),
                url: err.url().map(|u| u.to_string()).unwrap_or_default(),
            };
        }
        let kind = if err.is_timeout() {
            crate::core::i18n::t("превышено время ожидания", "timed out")
        } else if err.is_connect() {
            crate::core::i18n::t("не удалось подключиться", "could not connect")
        } else if err.is_decode() || err.is_body() {
            crate::core::i18n::t("ошибка чтения ответа", "error reading the response")
        } else {
            crate::core::i18n::t("ошибка запроса", "request error")
        };
        let url = err.url().map(|u| u.to_string()).unwrap_or_default();
        Self::Network(format!("{kind} ({url})"))
    }
}

impl From<zip::result::ZipError> for LauncherError {
    fn from(err: zip::result::ZipError) -> Self {
        Self::Archive(err.to_string())
    }
}

/// Adds path context to `std::io::Result`.
pub trait IoContext<T> {
    fn ctx(self, path: &Path) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn ctx(self, path: &Path) -> Result<T> {
        self.map_err(|e| LauncherError::io(path.display().to_string(), e))
    }
}
