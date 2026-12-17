//! A small S3 server for tests: path-style addresses, one process, objects in memory.
//!
//! It answers the requests `nodh` makes and nothing else. It does not check signatures. What
//! it does check is the shape a real provider insists on, such as the part size of a
//! multipart upload, so that a test fails where a provider would refuse.

// Replies are short, and `push_str(&format!(..))` keeps them readable.
#![allow(clippy::format_push_string)]

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The bucket every server holds.
pub const BUCKET: &str = "backups";

/// S3 refuses a part under this size, except for the last one.
const MIN_PART: usize = 5 * 1024 * 1024;

/// Keys per listing page. Small, so that tests read more than one page.
const PAGE: usize = 3;

#[derive(Default)]
struct State {
    objects: BTreeMap<String, Vec<u8>>,
    uploads: BTreeMap<String, (String, BTreeMap<u32, Vec<u8>>)>,
    next_upload: u64,
    /// `METHOD /path?query` of every request.
    requests: Vec<String>,
    /// Answers 403 to a listing once this many pages were served.
    list_pages_left: Option<usize>,
    /// Answers 403 to everything once this many files were uploaded.
    files_left: Option<usize>,
    /// Answers 403 to everything.
    refuse_all: bool,
    /// Downloads still to be cut off in the middle.
    cut_downloads: usize,
}

/// A running server. Stops when dropped.
pub struct FakeS3 {
    endpoint: String,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

struct Request {
    method: String,
    key: String,
    query: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl FakeS3 {
    /// Starts a server with one empty bucket on a free local port.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("could not bind a local port");
        let endpoint = format!(
            "http://{}",
            listener.local_addr().expect("no local address")
        );
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopping) = (Arc::clone(&state), Arc::clone(&stop));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stopping.load(Ordering::SeqCst) {
                    return;
                }
                let state = Arc::clone(&shared);
                // A client that hangs up mid-request ends its own thread and nothing else.
                std::thread::spawn(move || serve(&stream, &state).ok());
            }
        });
        Self {
            endpoint,
            state,
            stop,
        }
    }

    /// The address to register a location with.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("a server thread panicked")
    }

    /// Every key in the bucket, sorted.
    pub fn keys(&self) -> Vec<String> {
        self.state().objects.keys().cloned().collect()
    }

    /// The bytes of one object.
    pub fn object(&self, key: &str) -> Option<Vec<u8>> {
        self.state().objects.get(key).cloned()
    }

    /// Stores an object without going through the client.
    pub fn put(&self, key: &str, body: &[u8]) {
        self.state().objects.insert(key.to_owned(), body.to_vec());
    }

    /// Deletes an object without going through the client.
    pub fn delete(&self, key: &str) {
        self.state().objects.remove(key);
    }

    /// Multipart uploads that were neither completed nor aborted.
    pub fn open_uploads(&self) -> usize {
        self.state().uploads.len()
    }

    /// Requests served so far, as `METHOD /path?query`.
    pub fn requests(&self) -> Vec<String> {
        self.state().requests.clone()
    }

    /// Serves `pages` more listing pages, then refuses listings. `None` removes the limit.
    pub fn limit_listing(&self, pages: Option<usize>) {
        self.state().list_pages_left = pages;
    }

    /// Accepts `files` more backed-up files, then refuses every request, as a key that was
    /// revoked in the middle of a run does.
    pub fn revoke_after_files(&self, files: usize) {
        self.state().files_left = Some(files);
    }

    /// Closes the connection in the middle of the next `count` downloads.
    pub fn cut_downloads(&self, count: usize) {
        self.state().cut_downloads = count;
    }

    /// Refuses every request while `refuse` is true.
    pub fn refuse_all(&self, refuse: bool) {
        let mut state = self.state();
        state.refuse_all = refuse;
        state.files_left = None;
    }
}

impl Drop for FakeS3 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop so that it sees the flag.
        TcpStream::connect(self.endpoint.trim_start_matches("http://")).ok();
    }
}

fn serve(stream: &TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let Some(request) = read_request(&mut reader)? else {
        return Ok(());
    };
    let (response, cut) = {
        let mut state = state.lock().expect("a server thread panicked");
        let response = answer(&request, &mut state);
        let cut = response.status == 206 && state.cut_downloads > 0;
        if cut {
            state.cut_downloads -= 1;
        }
        (response, cut)
    };
    let mut out = stream;
    write!(
        out,
        "HTTP/1.1 {} X\r\nConnection: close\r\n",
        response.status
    )?;
    for (name, value) in &response.headers {
        write!(out, "{name}: {value}\r\n")?;
    }
    if response.status != 204 {
        write!(out, "Content-Length: {}\r\n", response.body.len())?;
    }
    write!(out, "\r\n")?;
    if request.method != "HEAD" {
        let sent = if cut {
            response.body.len() / 2
        } else {
            response.body.len()
        };
        out.write_all(&response.body[..sent])?;
    }
    out.flush()?;
    // Windows can discard what was sent but not yet read when a socket closes at once. Say
    // that this side is done, then wait for the client to hang up.
    stream.shutdown(Shutdown::Write)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    std::io::copy(&mut reader, &mut std::io::sink()).map(drop)
}

fn read_request(reader: &mut BufReader<TcpStream>) -> std::io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let mut headers = BTreeMap::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        let Some((name, value)) = header.trim_end().split_once(':') else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let length = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;

    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    Ok(Some(Request {
        method,
        key: decode(path),
        query: query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
            .map(|(name, value)| (decode(name), decode(value)))
            .collect(),
        headers,
        body,
    }))
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn answer(request: &Request, state: &mut State) -> Response {
    state.requests.push(format!(
        "{} {}?{}",
        request.method,
        request.key,
        request
            .query
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&")
    ));
    if state.refuse_all {
        return error(403, "AccessDenied");
    }
    let path = request.key.trim_start_matches('/');
    let (bucket, key) = path.split_once('/').unwrap_or((path, ""));
    if bucket != BUCKET {
        return error(404, "NoSuchBucket");
    }
    let has = |name: &str| request.query.contains_key(name);
    match request.method.as_str() {
        "GET" if key.is_empty() && has("uploads") => list_uploads(request, state),
        "GET" if key.is_empty() => list_objects(request, state),
        "GET" | "HEAD" => get(request, key, state),
        "PUT" if has("uploadId") => put_part(request, state),
        "PUT" => put(request, key, state),
        "POST" if has("uploads") => start_upload(key, state),
        "POST" if has("uploadId") => complete(request, key, state),
        "DELETE" if has("uploadId") => match state.uploads.remove(&request.query["uploadId"]) {
            Some(_) => reply(204, Vec::new()),
            None => error(404, "NoSuchUpload"),
        },
        "DELETE" => {
            state.objects.remove(key);
            reply(204, Vec::new())
        }
        _ => error(501, "NotImplemented"),
    }
}

fn put(request: &Request, key: &str, state: &mut State) -> Response {
    let current = state.objects.get(key).map(|body| etag(body));
    if request.headers.contains_key("if-none-match") && current.is_some() {
        return error(412, "PreconditionFailed");
    }
    if let Some(expected) = request.headers.get("if-match")
        && current.as_ref() != Some(expected)
    {
        return error(412, "PreconditionFailed");
    }
    state.objects.insert(key.to_owned(), request.body.clone());
    with_etag(reply(200, Vec::new()), &request.body)
}

fn get(request: &Request, key: &str, state: &State) -> Response {
    let Some(body) = state.objects.get(key) else {
        return error(404, "NoSuchKey");
    };
    let Some(range) = request.headers.get("range") else {
        return with_etag(reply(200, body.clone()), body);
    };
    let (start, end) = range
        .trim_start_matches("bytes=")
        .split_once('-')
        .unwrap_or(("0", ""));
    let start: usize = start.parse().unwrap_or(0);
    if start >= body.len() {
        return error(416, "InvalidRange");
    }
    let end = end
        .parse()
        .map_or(body.len(), |end: usize| body.len().min(end + 1));
    with_etag(reply(206, body[start..end].to_vec()), body)
}

fn list_objects(request: &Request, state: &mut State) -> Response {
    match &mut state.list_pages_left {
        Some(0) => return error(403, "AccessDenied"),
        Some(left) => *left -= 1,
        None => {}
    }
    let prefix = request.query.get("prefix").cloned().unwrap_or_default();
    let after = request.query.get("continuation-token").cloned();
    let matching: Vec<_> = state
        .objects
        .iter()
        .filter(|(key, _)| key.starts_with(&prefix))
        .filter(|(key, _)| after.as_ref().is_none_or(|after| *key > after))
        .collect();
    let page = &matching[..matching.len().min(PAGE)];
    let truncated = matching.len() > page.len();
    let mut xml = format!(
        "<ListBucketResult><Name>{BUCKET}</Name><Prefix>{}</Prefix><MaxKeys>{PAGE}</MaxKeys>\
         <IsTruncated>{truncated}</IsTruncated>",
        escape(&prefix)
    );
    if let (true, Some((key, _))) = (truncated, page.last()) {
        xml.push_str(&format!(
            "<NextContinuationToken>{}</NextContinuationToken>",
            escape(key)
        ));
    }
    for (key, body) in page {
        xml.push_str(&format!(
            "<Contents><Key>{}</Key><LastModified>2026-01-02T03:04:05.000Z</LastModified>\
             <ETag>{}</ETag><Size>{}</Size><StorageClass>STANDARD</StorageClass></Contents>",
            escape(key),
            escape(&etag(body)),
            body.len()
        ));
    }
    reply(200, (xml + "</ListBucketResult>").into_bytes())
}

fn list_uploads(request: &Request, state: &State) -> Response {
    let prefix = request.query.get("prefix").cloned().unwrap_or_default();
    let mut xml = format!(
        "<ListMultipartUploadsResult><Bucket>{BUCKET}</Bucket><KeyMarker></KeyMarker>\
         <UploadIdMarker></UploadIdMarker><MaxUploads>1000</MaxUploads>\
         <IsTruncated>false</IsTruncated>"
    );
    for (id, (key, _)) in &state.uploads {
        if key.starts_with(&prefix) {
            xml.push_str(&format!(
                "<Upload><Key>{}</Key><UploadId>{id}</UploadId>\
                 <Initiated>2026-01-02T03:04:05.000Z</Initiated>\
                 <StorageClass>STANDARD</StorageClass></Upload>",
                escape(key)
            ));
        }
    }
    reply(200, (xml + "</ListMultipartUploadsResult>").into_bytes())
}

fn start_upload(key: &str, state: &mut State) -> Response {
    state.next_upload += 1;
    let id = format!("upload-{}", state.next_upload);
    state
        .uploads
        .insert(id.clone(), (key.to_owned(), BTreeMap::new()));
    reply(
        200,
        format!(
            "<InitiateMultipartUploadResult><Bucket>{BUCKET}</Bucket><Key>{}</Key>\
             <UploadId>{id}</UploadId></InitiateMultipartUploadResult>",
            escape(key)
        )
        .into_bytes(),
    )
}

fn put_part(request: &Request, state: &mut State) -> Response {
    let Some((_, parts)) = state.uploads.get_mut(&request.query["uploadId"]) else {
        return error(404, "NoSuchUpload");
    };
    let number = request
        .query
        .get("partNumber")
        .and_then(|number| number.parse().ok())
        .unwrap_or(0);
    if !(1..=10_000).contains(&number) {
        return error(400, "InvalidArgument");
    }
    parts.insert(number, request.body.clone());
    with_etag(reply(200, Vec::new()), &request.body)
}

fn complete(request: &Request, key: &str, state: &mut State) -> Response {
    match &mut state.files_left {
        Some(0) => {
            state.refuse_all = true;
            return error(403, "AccessDenied");
        }
        Some(left) => *left -= 1,
        None => {}
    }
    let Some((_, parts)) = state.uploads.remove(&request.query["uploadId"]) else {
        return error(404, "NoSuchUpload");
    };
    let last = parts.len().saturating_sub(1);
    if parts.values().take(last).any(|part| part.len() < MIN_PART) {
        return error(400, "EntityTooSmall");
    }
    let body: Vec<u8> = parts.into_values().flatten().collect();
    let tag = escape(&etag(&body));
    state.objects.insert(key.to_owned(), body);
    reply(
        200,
        format!(
            "<CompleteMultipartUploadResult><Bucket>{BUCKET}</Bucket><Key>{}</Key>\
             <ETag>{tag}</ETag></CompleteMultipartUploadResult>",
            escape(key)
        )
        .into_bytes(),
    )
}

/// A quoted tag that changes with the content. Nothing here compares it to a real MD5.
fn etag(body: &[u8]) -> String {
    let hash = body.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("\"{hash:016x}\"")
}

fn with_etag(mut response: Response, body: &[u8]) -> Response {
    response.headers.push(("ETag".to_owned(), etag(body)));
    response
}

fn reply(status: u16, body: Vec<u8>) -> Response {
    Response {
        status,
        headers: Vec::new(),
        body,
    }
}

fn error(status: u16, code: &str) -> Response {
    reply(
        status,
        format!("<Error><Code>{code}</Code><Message>refused by the test server</Message></Error>")
            .into_bytes(),
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
