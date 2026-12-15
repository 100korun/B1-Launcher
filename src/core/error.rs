//! Error type shared by the whole core. Messages are user-facing (Russian).

use std::path::Path;

pub type Result<T, E = LauncherError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum LauncherError {
    #[error("Ошибка сети: {0}")]
    Network(String),

    #[error("Сервер вернул ошибку {status} для {url}")]
    Http { status: u16, url: String },

    #[error("Ошибка файловой системы ({context}): {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("Некорректные данные ({context}): {message}")]
    Parse { context: String, message: String },

    #[error("Файл {0} повреждён: контрольная сумма не совпадает")]
    HashMismatch(String),

    #[error("Небезопасный путь в архиве: {0}")]
    UnsafePath(String),

    #[error("Запрещённый адрес загрузки: {0}")]
    ForbiddenUrl(String),

    #[error("Версия {0} не найдена")]
    VersionNotFound(String),

    #[error("Некорректный ник: допускаются 3–16 символов A–Z, a–z, 0–9 и _")]
    InvalidNickname,

    #[error("{0}")]
    Unsupported(String),

    #[error("Ошибка архива: {0}")]
    Archive(String),

    #[error("Java не найдена: {0}")]
    JavaNotFound(String),

    #[error("Операция отменена")]
    Cancelled,

    #[error("{0}")]
    Other(String),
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
            "превышено время ожидания"
        } else if err.is_connect() {
            "не удалось подключиться"
        } else if err.is_decode() || err.is_body() {
            "ошибка чтения ответа"
        } else {
            "ошибка запроса"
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
    fn ctx_msg(self, context: &str) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn ctx(self, path: &Path) -> Result<T> {
        self.map_err(|e| LauncherError::io(path.display().to_string(), e))
    }

    fn ctx_msg(self, context: &str) -> Result<T> {
        self.map_err(|e| LauncherError::io(context, e))
    }
}
