//! Turns an [`S3Error`] into the `io::Error` the rest of `nodh` reasons about.
//!
//! The engine decides what a failed read means from its [`io::ErrorKind`]: a missing
//! object is a file to copy again, anything else is a problem to report. An S3 reply
//! carries that difference only in its status and body, so it is read in one place.

use nodh_core::NodhError;
use s3::error::S3Error;
use std::io;
use std::path::PathBuf;

/// The status, if the provider answered at all.
pub(crate) fn status(error: &S3Error) -> Option<u16> {
    match error {
        S3Error::HttpFailWithBody(status, _) => Some(*status),
        _ => None,
    }
}

/// True when the object (not the bucket) is absent. A missing bucket also answers 404,
/// and reading that as "this file is gone" would report every file as missing.
pub(crate) fn is_missing_object(error: &S3Error) -> bool {
    matches!(error, S3Error::HttpFailWithBody(404, body)
        if element(body, "Code") != Some("NoSuchBucket"))
}

/// True when the same request may succeed later: the network failed, or the provider was
/// overloaded. A rejected key or a full quota gives the same answer every time.
pub(crate) fn is_transient(error: &S3Error) -> bool {
    match error {
        S3Error::HttpFailWithBody(status, _) => {
            matches!(status, 408 | 429 | 500 | 502 | 503 | 504)
        }
        S3Error::Io(_) | S3Error::Atto(_) => true,
        _ => false,
    }
}

/// Names the failure, with a kind the engine can act on.
///
/// Only the code and message of an error document are kept. The rest of the document can
/// repeat the access key id and the signed request.
pub(crate) fn to_io(error: &S3Error) -> io::Error {
    let S3Error::HttpFailWithBody(status, body) = error else {
        return io::Error::other(error.to_string());
    };
    let kind = match status {
        401 | 403 => io::ErrorKind::PermissionDenied,
        404 if is_missing_object(error) => io::ErrorKind::NotFound,
        _ => io::ErrorKind::Other,
    };
    let text = match (element(body, "Code"), element(body, "Message")) {
        (Some(code), Some(message)) => format!("S3 answered {status} {code}: {message}"),
        (Some(code), None) => format!("S3 answered {status} {code}"),
        _ => format!("S3 answered {status}"),
    };
    io::Error::new(kind, text)
}

/// [`to_io`] as a destination failure at `path`.
pub(crate) fn destination(path: impl Into<PathBuf>, error: &S3Error) -> NodhError {
    NodhError::destination_io(path, to_io(error))
}

/// [`to_io`] as a source failure at `path`.
pub(crate) fn source(path: impl Into<PathBuf>, error: &S3Error) -> NodhError {
    NodhError::source_io(path, to_io(error))
}

/// The error document inside a reply whose status claimed success.
///
/// S3 sends the `200` for `CompleteMultipartUpload` before the work is done, then writes
/// an `<Error>` document if the work fails. Only the body tells the two apart.
pub(crate) fn error_in_success_body(body: &str) -> Option<S3Error> {
    body.contains("<Error>")
        .then(|| S3Error::HttpFailWithBody(500, body.to_owned()))
}

/// Text of the first `<name>` element. Error documents are flat, so a scan is enough.
fn element<'b>(body: &'b str, name: &str) -> Option<&'b str> {
    let open = format!("<{name}>");
    let start = body.find(&open)? + open.len();
    let len = body[start..].find(&format!("</{name}>"))?;
    Some(body[start..start + len].trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(status: u16, body: &str) -> S3Error {
        S3Error::HttpFailWithBody(status, body.to_owned())
    }

    #[test]
    fn a_missing_object_is_not_found_but_a_missing_bucket_is_not() {
        let object = failed(404, "<Error><Code>NoSuchKey</Code></Error>");
        let bucket = failed(404, "<Error><Code>NoSuchBucket</Code></Error>");
        assert_eq!(to_io(&object).kind(), io::ErrorKind::NotFound);
        assert_eq!(to_io(&bucket).kind(), io::ErrorKind::Other);
    }

    #[test]
    fn the_message_leaves_out_everything_but_the_code_and_message() {
        let err = failed(
            403,
            "<Error><Code>SignatureDoesNotMatch</Code><Message>Check your key.</Message>\
             <AWSAccessKeyId>AKIAEXAMPLE</AWSAccessKeyId></Error>",
        );
        let text = to_io(&err).to_string();
        assert_eq!(
            text,
            "S3 answered 403 SignatureDoesNotMatch: Check your key."
        );
    }

    #[test]
    fn an_error_document_in_a_success_reply_is_a_failure() {
        let err = error_in_success_body(
            "<?xml version=\"1.0\"?>\n<Error><Code>InternalError</Code></Error>",
        )
        .unwrap();
        assert!(is_transient(&err));
        assert!(error_in_success_body("<CompleteMultipartUploadResult/>").is_none());
    }

    #[test]
    fn a_refused_key_is_not_worth_another_try() {
        assert!(!is_transient(&failed(403, "")));
        assert!(is_transient(&failed(503, "")));
    }
}
