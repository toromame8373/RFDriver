use crate::error::{ErrorCode, RfError, RfResult, Stage};
use std::path::Path;

/// Auth token: auto-generated on first start, saved, handed to frontend (Q23/Q30).
pub fn generate_token() -> RfResult<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| {
        RfError::new(Stage::Auth, ErrorCode::INTERNAL, format!("random: {e}"))
    })?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn load_or_create_token(path: &Path) -> RfResult<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let token = text.trim().to_string();
            if token.len() >= 32 {
                return Ok(token);
            }
            // Too short / corrupt: regenerate rather than accept a weak token.
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(RfError::new(Stage::Auth, ErrorCode::CONFIG_IO, e.to_string()));
        }
        Err(_) => {}
    }
    let token = generate_token()?;
    std::fs::write(path, format!("{token}\n"))
        .map_err(|e| RfError::new(Stage::Auth, ErrorCode::CONFIG_IO, e.to_string()))?;
    Ok(token)
}

/// Constant-time-ish comparison for equal-length tokens.
pub fn token_matches(expected: &str, presented: &str) -> bool {
    let (a, b) = (expected.as_bytes(), presented.as_bytes());
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_generation_and_match() {
        let t = generate_token().unwrap();
        assert_eq!(t.len(), 64);
        assert!(token_matches(&t, &t));
        assert!(!token_matches(&t, "wrong"));
        assert!(!token_matches("", ""));
    }
    #[test]
    fn token_persists() {
        let dir = std::env::temp_dir().join(format!("rfdriver-token-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("token.txt");
        let a = load_or_create_token(&path).unwrap();
        let b = load_or_create_token(&path).unwrap();
        assert_eq!(a, b);
        std::fs::remove_dir_all(&dir).ok();
    }
}
