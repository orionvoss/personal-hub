//! Actual account/password CLI and HTTP acceptance, using only private mock secrets.
use super::*;
pub(crate) const OWNER_PASSWORD: &str = "test-only-password-2026";
pub(crate) fn password_command(f: &Fixture, args: &[&str], password: &str) -> Output {
    password_command_with(f.command(), args, password)
}
pub(crate) fn password_command_with(mut command: Command, args: &[&str], password: &str) -> Output {
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(password.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&out.stdout).contains(password));
    assert!(!String::from_utf8_lossy(&out.stderr).contains(password));
    out
}
pub(crate) fn initialize_owner(f: &Fixture) {
    assert!(
        password_command(
            f,
            &["owner", "init", "owner", "--password-stdin"],
            OWNER_PASSWORD
        )
        .status
        .success()
    );
}
pub(crate) fn account_login(
    f: &Fixture,
    s: &Server,
    client: Option<Value>,
    program: bool,
) -> Response {
    let h = f.header(
        &format!("login-{}.headers", process::random_hex()),
        &format!("X-Personal-Hub-Login: 1\nOrigin: http://{}\n", s.address),
    );
    let mut body = json!({"username":"owner","password":OWNER_PASSWORD,"program":program});
    if let Some(c) = client {
        body["client"] = c;
    }
    call(f, s, &h, "POST", "/auth/login", Some(&body))
}
pub(crate) fn program_header(f: &Fixture, response: &Response) -> PathBuf {
    assert_eq!(response.status, 200);
    f.header(
        &format!("program-{}.header", process::random_hex()),
        &format!(
            "Authorization: Bearer {}\n",
            response.body["session_token"].as_str().unwrap()
        ),
    )
}
pub(crate) fn cookie_header(
    f: &Fixture,
    response: &Response,
    csrf: bool,
    client: Option<&Value>,
) -> PathBuf {
    assert_eq!(response.status, 200);
    let cookie = response
        .headers
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, v)| v.trim().split(';').next().unwrap())
        })
        .unwrap();
    let mut text = format!("Cookie: {cookie}\n");
    if csrf {
        text += &format!(
            "X-Personal-Hub-CSRF: {}\n",
            response.body["csrf"].as_str().unwrap()
        );
    }
    if let Some(c) = client {
        text += &format!(
            "X-Personal-Hub-Client: {}\nX-Personal-Hub-Client-Proof: {}\n",
            c["id"].as_str().unwrap(),
            c["secret"].as_str().unwrap()
        );
    }
    f.header(&format!("cookie-{}.headers", process::random_hex()), &text)
}
