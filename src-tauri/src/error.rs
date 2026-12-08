use serde::{Serialize, Serializer};

/// Error type returned by every command. It reaches the UI as a plain,
/// user-readable message string.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Could not open {target}: {reason}")]
    Open { target: String, reason: String },
    #[error("A scan is already running. Wait for it to finish or cancel it.")]
    Busy,
    #[error("The scan was cancelled.")]
    Cancelled,
    #[error("Could not {action} \"{path}\": {source}")]
    Io {
        action: &'static str,
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("The settings file is damaged: {0}")]
    Settings(String),
    #[error("{0}")]
    Message(String),
}

impl AppError {
    pub fn io(action: &'static str, path: &std::path::Path, source: std::io::Error) -> Self {
        Self::Io {
            action,
            path: path.display().to_string(),
            source,
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_readable_message() {
        let err = AppError::Open {
            target: "the website".into(),
            reason: "no browser".into(),
        };
        let json = serde_json::to_string(&err).expect("serialize");
        assert_eq!(json, "\"Could not open the website: no browser\"");
    }

    #[test]
    fn io_error_names_the_path() {
        let err = AppError::io(
            "read",
            std::path::Path::new(r"C:\x\settings.json"),
            std::io::Error::new(std::io::ErrorKind::NotFound, "missing"),
        );
        assert_eq!(
            err.to_string(),
            "Could not read \"C:\\x\\settings.json\": missing"
        );
    }
}
