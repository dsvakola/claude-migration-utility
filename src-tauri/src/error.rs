use serde::{Serialize, Serializer};

/// Error type returned by every command. It reaches the UI as a plain,
/// user-readable message string.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Could not open {target}: {reason}")]
    Open { target: String, reason: String },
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
}
