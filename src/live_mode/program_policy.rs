//! Validates programs before granting them an interactive PTY session.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::Path;

use crate::diagnostics::Error;

const ALLOWED_PROGRAMS: &[&str] = &["codex", "claude", "gemini"];

/// Enforces the basename allowlist unless `GLIDE_ALLOW_ANY` is exactly `1`.
pub(super) fn validate_program(program: &OsStr) -> Result<(), Error> {
    validate_program_with_override(program, env::var_os("GLIDE_ALLOW_ANY").as_deref())
}

fn validate_program_with_override(program: &OsStr, allow_any: Option<&OsStr>) -> Result<(), Error> {
    match allow_any {
        Some(value) if value == OsStr::new("1") => return Ok(()),
        Some(value) => {
            return Err(Error::operation_message(
                "invalid GLIDE_ALLOW_ANY value",
                format!("expected exactly 1, received {:?}", OsString::from(value)),
            ));
        }
        None => {}
    }

    let basename = Path::new(program).file_name().unwrap_or(program);
    if ALLOWED_PROGRAMS
        .iter()
        .any(|allowed| basename == OsStr::new(*allowed))
    {
        Ok(())
    } else {
        Err(Error::operation_message(
            "interactive program is not allowlisted",
            format!("allowed basenames: {}", ALLOWED_PROGRAMS.join(", ")),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::validate_program_with_override;
    use std::ffi::OsStr;

    #[test]
    fn allow_any_requires_the_exact_opt_in_value() {
        assert!(
            validate_program_with_override(OsStr::new("anything"), Some(OsStr::new("1"))).is_ok()
        );

        for value in ["", "0", "true", " 1", "1 "] {
            assert!(validate_program_with_override(
                OsStr::new("anything"),
                Some(OsStr::new(value))
            )
            .is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_unicode_opt_in_values() {
        use std::os::unix::ffi::OsStrExt;

        assert!(validate_program_with_override(
            OsStr::new("anything"),
            Some(OsStr::from_bytes(b"\xff"))
        )
        .is_err());
    }

    #[test]
    fn validates_only_the_program_basename() {
        assert!(validate_program_with_override(OsStr::new("/usr/bin/codex"), None).is_ok());
        assert!(validate_program_with_override(OsStr::new("codex-other"), None).is_err());
    }
}
