//! Actual access-key CLI and HTTP acceptance, using only private mock secrets.
use super::*;
pub(crate) const WRONG_KEY: &str =
    "phubk1_0000000000000000000000000000000000000000000000000000000000000000";

pub(crate) fn login_command(f: &Fixture, args: &[&str], key: &str) -> Output {
    login_command_with(f.command(), args, key)
}
pub(crate) fn login_command_with(mut command: Command, args: &[&str], key: &str) -> Output {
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
        .write_all(key.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&out.stdout).contains(key));
    assert!(!String::from_utf8_lossy(&out.stderr).contains(key));
    out
}
pub(crate) fn owner_terminal(f: &Fixture, action: &str) -> Output {
    Command::new("script")
        .args([
            "-qec",
            "exec \"$PHUB_TEST_BINARY\" owner \"$PHUB_TEST_ACTION\"",
            "/dev/null",
        ])
        .current_dir(f.directory.path())
        .env("PHUB_TEST_BINARY", BINARY)
        .env("PHUB_TEST_ACTION", action)
        .env("PERSONAL_HUB_DB_PATH", &f.db)
        .env("PERSONAL_HUB_BIND", "127.0.0.1:0")
        .output()
        .unwrap()
}
pub(crate) fn owner_key(f: &Fixture, action: &str) -> String {
    let output = owner_terminal(f, action);
    assert!(output.status.success(), "owner {action} failed");
    let text = String::from_utf8(output.stdout).unwrap();
    let mut lines = text.lines().filter(|line| line.starts_with("phubk1_"));
    let key = lines.next().expect("terminal returned no access key");
    assert!(lines.next().is_none() && key.len() == 71);
    assert_eq!(text.matches(key).count(), 1);
    assert!(!String::from_utf8_lossy(&output.stderr).contains(key));
    key.to_owned()
}
pub(crate) fn key_login(
    f: &Fixture,
    s: &Server,
    key: &str,
    client: Option<Value>,
    program: bool,
) -> Response {
    let h = f.header(
        &format!("login-{}.headers", process::random_hex()),
        &format!("X-Personal-Hub-Login: 1\nOrigin: http://{}\n", s.address),
    );
    let mut body = json!({"access_key":key,"program":program});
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
