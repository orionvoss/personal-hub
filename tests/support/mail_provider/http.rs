use super::State;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpStream,
};
pub(super) struct Request {
    pub(super) method: String,
    pub(super) url: reqwest::Url,
    pub(super) headers: BTreeMap<String, String>,
    pub(super) bytes: Vec<u8>,
}
pub(super) struct Response {
    pub(super) status: u16,
    pub(super) content_type: &'static str,
    pub(super) headers: Vec<(&'static str, String)>,
    pub(super) bytes: Vec<u8>,
}
pub(super) fn json_response(status: u16, value: Value) -> Response {
    Response {
        status,
        content_type: "application/json",
        headers: Vec::new(),
        bytes: serde_json::to_vec(&value).unwrap(),
    }
}
pub(super) fn bytes_response(content_type: &'static str, bytes: Vec<u8>) -> Response {
    Response {
        status: 200,
        content_type,
        headers: Vec::new(),
        bytes,
    }
}
pub(super) fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut buffer).ok()?;
        if n == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..n]);
        if let Some(p) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            header_end = p + 4;
            break;
        }
        if bytes.len() > 64 * 1024 {
            return None;
        }
    }
    let header = std::str::from_utf8(&bytes[..header_end]).ok()?;
    let mut lines = header.lines();
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_owned();
    let url = reqwest::Url::parse(&format!("http://peer.invalid{}", first.next()?)).ok()?;
    let headers: BTreeMap<String, String> = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_owned()))
        })
        .collect();
    let length = headers
        .get("content-length")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    if length > 32 * 1024 * 1024 {
        return None;
    }
    while bytes.len() < header_end + length {
        let n = stream.read(&mut buffer).ok()?;
        if n == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..n]);
    }
    Some(Request {
        method,
        url,
        headers,
        bytes: bytes[header_end..header_end + length].to_vec(),
    })
}
pub(super) fn write_response(stream: &mut TcpStream, response: Response) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {} Mock\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        response.content_type,
        response.bytes.len()
    )?;
    for (name, value) in response.headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(&response.bytes)
}
pub(super) fn fail(state: &mut State, code: &str) -> Option<Response> {
    state.errors.push(code.to_owned());
    Some(json_response(
        400,
        json!({"error":"isolated_protocol_mismatch"}),
    ))
}

pub(super) fn oauth_authorize(
    state: &mut State,
    query: &BTreeMap<String, String>,
    code: &str,
) -> Option<Response> {
    if query.get("code_challenge_method").map(String::as_str) != Some("S256") {
        return fail(state, "PKCE missing");
    }
    state.challenge = query.get("code_challenge").cloned();
    let mut location = reqwest::Url::parse(query.get("redirect_uri")?).ok()?;
    location
        .query_pairs_mut()
        .append_pair("code", code)
        .append_pair("state", query.get("state")?);
    Some(Response {
        status: 302,
        content_type: "text/plain",
        headers: vec![("Location", location.into())],
        bytes: vec![],
    })
}

pub(super) fn oauth_token(
    state: &mut State,
    request: &Request,
    client: (&str, &str),
    expected_code: Option<&str>,
    expected_refresh: &str,
    revoked: &mut bool,
    token_body: Value,
) -> Option<Response> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};

    let form = reqwest::Url::parse(&format!(
        "http://peer.invalid/?{}",
        String::from_utf8_lossy(&request.bytes)
    ))
    .ok()?;
    let fields: BTreeMap<_, _> = form.query_pairs().into_owned().collect();
    if fields.get("client_id").map(String::as_str) != Some(client.0)
        || fields.get("client_secret").map(String::as_str) != Some(client.1)
    {
        return fail(state, "OAuth client mismatch");
    }
    match fields.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let verifier = fields.get("code_verifier")?;
            if state.challenge.as_ref()
                != Some(&URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())))
                || expected_code
                    .is_some_and(|code| fields.get("code").map(String::as_str) != Some(code))
            {
                return fail(state, "PKCE mismatch");
            }
            *revoked = false;
        }
        Some("refresh_token") => {
            if *revoked {
                return Some(json_response(400, json!({"error":"invalid_grant"})));
            }
            if fields.get("refresh_token").map(String::as_str) != Some(expected_refresh) {
                return fail(state, "refresh mismatch");
            }
            state.refresh_count += 1;
        }
        _ => return fail(state, "OAuth grant mismatch"),
    }
    Some(json_response(200, token_body))
}
