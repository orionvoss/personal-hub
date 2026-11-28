use base64::{Engine, engine::general_purpose::STANDARD};
use std::fmt::Write;

pub(crate) fn fixture_mime(
    to: &str,
    subject: &str,
    message_id: &str,
    body: &str,
    attachments: &[(&str, &[u8])],
) -> Vec<u8> {
    const BOUNDARY: &str = "personal-hub-fixture-mixed";
    let mut mime = format!(
        "From: Synthetic sender <sender@example.test>\r\nTo: {to}\r\nReply-To: Reply target <reply@example.test>\r\nSubject: =?UTF-8?B?{}?=\r\nMessage-ID: <{message_id}>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"{BOUNDARY}\"\r\n\r\n",
        STANDARD.encode(subject),
    );
    write!(mime, "--{BOUNDARY}\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n").unwrap();
    base64_lines(&mut mime, body.as_bytes());
    for (name, bytes) in attachments {
        write!(mime, "--{BOUNDARY}\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n").unwrap();
        base64_lines(&mut mime, bytes);
    }
    write!(mime, "--{BOUNDARY}--\r\n").unwrap();
    mime.into_bytes()
}

fn base64_lines(output: &mut String, bytes: &[u8]) {
    for chunk in bytes.chunks(57) {
        STANDARD.encode_string(chunk, output);
        output.push_str("\r\n");
    }
}
