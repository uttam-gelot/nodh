//! Gets S3 keys from the person or the script that runs `nodh`.
//!
//! There is no flag that takes a secret: arguments land in the shell's history, and every
//! user of the computer can see them in the process list.

use nodh_core::{NodhError, Result};
use nodh_fs_s3::Keys;
use std::io::{BufRead, IsTerminal as _, Write as _};

/// What AWS starts the ID of a temporary key with. Such a key needs its session token.
const TEMPORARY_KEY: &str = "ASIA";

/// Reads keys from standard input if `is_piped`, or else asks for them on the terminal.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if there is no terminal to ask on, the input cannot be
/// read, or the keys are not usable.
pub fn read(is_piped: bool) -> Result<Keys> {
    let stdin = std::io::stdin();
    if is_piped {
        return from_lines(stdin.lock());
    }
    if !stdin.is_terminal() {
        return Err(NodhError::Validation {
            message: "there is no terminal to ask for the S3 keys on. Pass --keys-stdin and \
                      send the access key ID and the secret access key as two lines"
                .to_owned(),
        });
    }
    ask()
}

/// Prompts on stderr, so that stdout holds only the result of the command.
fn ask() -> Result<Keys> {
    let mut err = std::io::stderr();
    write!(err, "Access key ID: ").ok();
    err.flush().ok();
    let id = read_line(&mut std::io::stdin().lock())?;
    let secret = ask_hidden("Secret access key (hidden): ")?;
    let token = if id.trim().starts_with(TEMPORARY_KEY) {
        Some(ask_hidden("Session token (hidden): ")?)
    } else {
        None
    };
    Keys::new(&id, &secret, token.as_deref())
}

fn ask_hidden(prompt: &str) -> Result<String> {
    rpassword::prompt_password(prompt).map_err(|e| unreadable(&e))
}

fn from_lines(mut input: impl BufRead) -> Result<Keys> {
    let id = read_line(&mut input)?;
    let secret = read_line(&mut input)?;
    let token = read_line(&mut input)?;
    Keys::new(&id, &secret, Some(&token))
}

/// One line, empty at the end of the input.
fn read_line(input: &mut impl BufRead) -> Result<String> {
    let mut line = String::new();
    input.read_line(&mut line).map_err(|e| unreadable(&e))?;
    Ok(line)
}

fn unreadable(error: &std::io::Error) -> NodhError {
    NodhError::Validation {
        message: format!("could not read the S3 keys: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_lines_are_enough_and_windows_line_ends_are_fine() {
        assert!(from_lines(&b"AKIA\r\nsecret\r\n"[..]).is_ok());
        assert!(from_lines(&b"ASIA\nsecret\ntoken"[..]).is_ok());
    }

    #[test]
    fn input_that_ends_early_says_what_is_missing() {
        let err = from_lines(&b"AKIA\n"[..]).unwrap_err();
        assert!(err.to_string().contains("secret access key"), "{err}");
    }
}
