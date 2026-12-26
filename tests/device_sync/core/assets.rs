//! Every shipped resource and the native module graph must load through the same hardened service.
use super::*;

fn inventory(directory: &Path, relative: &str, result: &mut Vec<(String, &'static str, String)>) {
    let mut paths: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    paths.sort();
    for file in paths {
        let name = file.file_name().unwrap().to_str().unwrap();
        let relative = format!("{relative}{name}");
        if matches!(
            relative.as_str(),
            "shared/workspace-header.html" | "login.html" | "login.css" | "login.js" | "invite.js"
        ) {
            continue;
        }
        if file.is_dir() {
            inventory(&file, &format!("{relative}/"), result);
        } else {
            let mime = match file.extension().unwrap().to_str().unwrap() {
                "js" => "text/javascript; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "html" => "text/html; charset=utf-8",
                extension => panic!("unreviewed web resource type: {extension}"),
            };
            let url = match relative.as_str() {
                "service-worker.js" => "/service-worker.js".to_owned(),
                "home/index.html" => "/".to_owned(),
                "probe/index.html" => "/probe".to_owned(),
                _ => format!("/assets/{relative}"),
            };
            result.push((url, mime, fs::read_to_string(file).unwrap()));
        }
    }
}

fn inventory_frontend_dist(
    directory: &Path,
    relative: &str,
    result: &mut Vec<(String, &'static str, String)>,
) {
    let mut paths: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    paths.sort();
    for file in paths {
        let name = file.file_name().unwrap().to_str().unwrap();
        let relative = format!("{relative}{name}");
        if file.is_dir() {
            inventory_frontend_dist(&file, &format!("{relative}/"), result);
        } else {
            if relative == "index.html" {
                let html = fs::read_to_string(file).unwrap();
                result.push(("/".to_owned(), "text/html; charset=utf-8", html.clone()));
                result.push((
                    "/materials".to_owned(),
                    "text/html; charset=utf-8",
                    html.clone(),
                ));
                result.push((
                    "/finance".to_owned(),
                    "text/html; charset=utf-8",
                    html.clone(),
                ));
                result.push((
                    "/calendar".to_owned(),
                    "text/html; charset=utf-8",
                    html.clone(),
                ));
                result.push(("/mail".to_owned(), "text/html; charset=utf-8", html));
                continue;
            }
            let (url, mime) = match relative.as_str() {
                _ if relative.starts_with("assets/app/") && relative.ends_with(".js") => {
                    (format!("/{relative}"), "text/javascript; charset=utf-8")
                }
                _ if relative.starts_with("assets/app/") && relative.ends_with(".css") => {
                    (format!("/{relative}"), "text/css; charset=utf-8")
                }
                other => panic!("unreviewed frontend dist resource: {other}"),
            };
            result.push((url, mime, fs::read_to_string(file).unwrap()));
        }
    }
}

fn check_frontend_csp_content(path: &str, source: &str) {
    const ALLOWED_URLS: &[&str] = &[
        "http://www.w3.org/2000/svg",
        "http://www.w3.org/1999/xhtml",
        "http://www.w3.org/1998/Math/MathML",
        "http://www.w3.org/1999/xlink",
        "http://www.w3.org/XML/1998/namespace",
        "https://react.dev/errors/",
        "https://tailwindcss.com",
    ];
    for forbidden in [
        "data:image/",
        "data:font/",
        "data:text/",
        "data:application/",
        "url(data:",
    ] {
        assert!(
            !source.to_ascii_lowercase().contains(forbidden),
            "{path}: forbidden {forbidden}"
        );
    }
    for scheme in ["http://", "https://"] {
        let mut rest = source;
        while let Some(idx) = rest.find(scheme) {
            let tail = &rest[idx..];
            let end = tail
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | ')')
                })
                .unwrap_or(tail.len());
            let url = &tail[..end];
            assert!(
                ALLOWED_URLS.iter().any(|prefix| url.starts_with(prefix)),
                "{path}: disallowed external URL {url}"
            );
            rest = &tail[end..];
        }
    }
    if matches!(path, "/" | "/materials" | "/finance" | "/calendar") {
        let lower = source.to_ascii_lowercase();
        assert!(
            !lower.contains("<style"),
            "{path}: inline <style> forbidden"
        );
        assert!(
            !lower.contains(" style="),
            "{path}: inline style= forbidden"
        );
        assert!(
            source.contains("class=\"dark\""),
            "{path}: missing static dark root"
        );
        for meta in [
            "name=\"color-scheme\" content=\"dark\"",
            "name=\"theme-color\" content=\"#0f131a\"",
        ] {
            assert!(source.contains(meta), "{path}: missing {meta}");
        }
        let mut rest = source;
        while let Some(start) = rest.find("<script") {
            let after = &rest[start..];
            let open_end = after.find('>').unwrap();
            let attrs = &after[..open_end];
            let close = after[open_end + 1..].find("</script>").unwrap();
            let body = after[open_end + 1..open_end + 1 + close].trim();
            assert!(body.is_empty(), "{path}: inline <script> body forbidden");
            assert!(
                attrs.contains("src=\"/assets/app/"),
                "{path}: script src must stay under /assets/app/: {attrs}"
            );
            rest = &after[open_end + 1 + close + "</script>".len()..];
        }
    } else if path.ends_with(".js") {
        assert!(!source.contains("eval("), "{path}: eval() forbidden");
        assert!(
            !source.contains("new Function("),
            "{path}: new Function() forbidden"
        );
        assert!(
            !source.contains("createElement(\"style\")")
                && !source.contains("createElement('style')"),
            "{path}: runtime <style> injection forbidden"
        );
    } else if path.ends_with(".css") {
        assert!(
            !source.to_ascii_lowercase().contains("@import"),
            "{path}: @import forbidden"
        );
        for prefix in ["url(http", "url(\"http", "url('http", "url(//"] {
            assert!(
                !source.contains(prefix),
                "{path}: external CSS url() forbidden"
            );
        }
    }
}

fn expected_workspace_page(path: &str, template: &str, header: &str) -> String {
    if matches!(
        path,
        "/" | "/materials" | "/finance" | "/calendar" | "/mail"
    ) {
        return template.to_owned();
    }
    let (title, refresh) = match path {
        "/probe" => ("探针", "刷新数据"),
        _ => panic!("unreviewed workspace page: {path}"),
    };
    let (before, after) = template.split_once("<!-- workspace-header -->").unwrap();
    let html = before
        .split_once("<html ")
        .unwrap()
        .1
        .split_once('>')
        .unwrap()
        .0;
    assert!(
        html.contains("class=\"dark\""),
        "{path}: missing static dark root"
    );
    for meta in [
        "name=\"color-scheme\" content=\"dark\"",
        "name=\"theme-color\" content=\"#141821\"",
    ] {
        assert!(before.contains(meta), "{path}: missing {meta}");
    }
    let link = format!("href=\"{path}\" data-workspace-link");
    assert!(header.contains(&link));
    let header = header
        .replace(&link, &format!("{link} aria-current=\"page\""))
        .replace("{{title}}", title)
        .replace("{{refresh}}", refresh);
    format!("{before}{header}{after}")
}

#[test]
fn calendar_local_page_assets_use_same_service_and_do_not_embed_device_credentials() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let a = f.add("A");
    let mut s = Server::start(&f);
    let login = key_login(&f, &s, &key, None, false);
    let browser = cookie_header(&f, &login, false, None);
    let mut resources = Vec::new();
    inventory(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("web"),
        "",
        &mut resources,
    );
    inventory_frontend_dist(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend/dist"),
        "",
        &mut resources,
    );
    let header = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("web/shared/workspace-header.html"),
    )
    .unwrap();
    for (path, mime, source) in &mut resources {
        if *mime == "text/html; charset=utf-8" {
            *source = expected_workspace_page(path, source, &header);
        }
    }
    let urls: std::collections::BTreeSet<_> =
        resources.iter().map(|(url, _, _)| url.as_str()).collect();
    let credential = fs::read_to_string(&a).unwrap();
    for (path, mime, source) in &resources {
        let response = request(&f, &s.address, Some(&browser), "GET", path, None);
        assert_eq!(response.status, 200, "missing resource {path}");
        let meta = response.headers.to_ascii_lowercase();
        assert!(meta.contains(&format!("content-type: {mime}\r\n")));
        let is_html = *mime == "text/html; charset=utf-8";
        let expected_cache = if is_html {
            "cache-control: no-store"
        } else {
            "cache-control: private, no-cache"
        };
        for header in [
            expected_cache,
            "x-content-type-options: nosniff",
            "referrer-policy: no-referrer",
            "content-security-policy:",
            "script-src 'self'",
            "worker-src 'self'",
            "connect-src 'self'",
            "frame-ancestors 'none'",
        ] {
            assert!(meta.contains(header), "{path}: missing {header}");
        }
        if matches!(
            path.as_str(),
            "/" | "/materials" | "/finance" | "/calendar" | "/mail"
        ) {
            assert!(
                meta.contains("frame-src 'self'"),
                "{path}: SPA entry document must include frame-src 'self'"
            );
        } else {
            assert!(
                !meta.contains("frame-src"),
                "{path}: non-SPA page or static asset must not include frame-src"
            );
        }
        if !is_html {
            assert!(
                meta.contains("vary: cookie"),
                "{path}: missing vary: cookie"
            );
            assert!(meta.contains("etag: \""), "{path}: missing etag");
        }
        if path == "/service-worker.js" {
            assert!(response.bytes.ends_with(source.as_bytes()));
            assert!(meta.contains("service-worker-allowed: /\r\n"));
            let body = String::from_utf8(response.bytes.clone()).unwrap();
            let header = body.lines().next().unwrap();
            let manifest: Value = serde_json::from_str(
                header
                    .strip_prefix("const SHELL_MANIFEST = ")
                    .unwrap()
                    .strip_suffix(';')
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(manifest["version"].as_str().unwrap().len(), 64);
            assert_eq!(
                manifest["pages"],
                json!([
                    "/",
                    "/materials",
                    "/finance",
                    "/calendar",
                    "/mail",
                    "/probe"
                ])
            );
            let files = manifest["files"].as_array().unwrap();
            let expected: std::collections::BTreeMap<_, _> = resources
                .iter()
                .filter(|(url, _, _)| url != "/service-worker.js")
                .map(|(url, _, source)| {
                    (
                        url.as_str(),
                        Sha256::digest(source.as_bytes())
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>(),
                    )
                })
                .collect();
            let actual: std::collections::BTreeMap<_, _> = files
                .iter()
                .map(|entry| {
                    (
                        entry[0].as_str().unwrap(),
                        entry[1].as_str().unwrap().to_owned(),
                    )
                })
                .collect();
            assert_eq!(files.len(), actual.len(), "duplicate shell paths");
            assert_eq!(
                actual, expected,
                "shell must contain every shipped static asset and no dynamic endpoint"
            );
        } else {
            assert!(
                response.bytes == source.as_bytes(),
                "embedded asset differs from web/: {path}"
            );
        }
        assert!(!source.contains(credential.trim()));
        if matches!(
            path.as_str(),
            "/" | "/materials" | "/finance" | "/calendar" | "/mail"
        ) || path.starts_with("/assets/app/")
        {
            check_frontend_csp_content(path, source);
        } else if path == "/assets/shared/basecoat-1.1.0.min.css" {
            // The pinned upstream bundle contains a license URL and inline SVG
            // namespaces, not remote requests. Native controls replace its data
            // backgrounds under the unchanged self-only image CSP.
            assert!(!source.contains("@import"));
            for prefix in ["url(http", "url(\"http", "url('http", "url(//"] {
                assert!(!source.contains(prefix), "external CSS request: {path}");
            }
            assert_eq!(
                Sha256::digest(source.as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
                "e6354ef1e99adc94257e579507f18cb00307a08cc2b976deb320368eb7c28e70"
            );
        } else {
            assert!(
                !source.contains("https://") && !source.contains("http://"),
                "runtime resources must stay local"
            );
        }
        // Check every static module import, including relative imports, against the served inventory.
        if path.ends_with(".js") && !path.starts_with("/assets/app/") {
            for marker in ["from \"", "import \""] {
                for tail in source.split(marker).skip(1) {
                    let import = tail.split('"').next().unwrap();
                    let resolved = if import.starts_with("/assets/") {
                        import.to_owned()
                    } else {
                        assert!(
                            import.starts_with('.'),
                            "external module in {path}: {import}"
                        );
                        let base = Path::new(path).parent().unwrap().join(import);
                        let mut parts = Vec::new();
                        for part in base.components() {
                            use std::path::Component;
                            match part {
                                Component::Normal(p) => parts.push(p.to_str().unwrap()),
                                Component::ParentDir => {
                                    assert!(parts.pop().is_some());
                                }
                                Component::RootDir | Component::CurDir => {}
                                _ => panic!("invalid module path"),
                            }
                        }
                        format!("/{}", parts.join("/"))
                    };
                    assert!(
                        urls.contains(resolved.as_str()),
                        "{path} imports missing {resolved}"
                    );
                }
            }
        }
    }
    // Resource-only modules and removed legacy material/finance/calendar/mail assets must not be served.
    for removed in [
        "/assets/calendar.js",
        "/assets/calendar.css",
        "/assets/time/calendar.css",
        "/assets/time/calendar.js",
        "/assets/time/page.js",
        "/assets/time/snapshot.js",
        "/assets/time/session.js",
        "/assets/time/todos.js",
        "/assets/time/projects.js",
        "/assets/time/reminders.js",
        "/assets/time/events.js",
        "/assets/time/series.js",
        "/assets/time/todo-series.js",
        "/assets/time/missing.js",
        "/assets/material/page.js",
        "/assets/finance.js",
        "/assets/finance-snapshot.js",
        "/assets/finance.css",
        "/assets/finance/page.js",
        "/assets/finance/snapshot.js",
        "/assets/mail/hosted.js",
        "/assets/mail/message-order.js",
        "/assets/mail/workspace.js",
        "/assets/mail/style.css",
        "/assets/mail/page.js",
        "/assets/mail/reference.js",
        "/assets/mail/snapshot.js",
        "/assets/mail/session.js",
        "/assets/mail/accounts.js",
        "/assets/mail/messages.js",
        "/assets/mail/content.js",
        "/assets/mail/reading.js",
        "/assets/mail/fields.js",
        "/assets/mail/local-editor.js",
        "/assets/mail/sync-jobs.js",
        "/assets/shared/workspace-header.html",
    ] {
        assert_eq!(
            request(&f, &s.address, Some(&browser), "GET", removed, None).status,
            404,
            "removed or internal asset must return 404: {removed}"
        );
    }
    // Unauthenticated visitors with no entry cookie cannot see /, /materials, /finance, /calendar, /mail or /assets/app/*.
    let app_asset_path = resources
        .iter()
        .find(|(url, mime, _)| {
            url.starts_with("/assets/app/") && *mime == "text/javascript; charset=utf-8"
        })
        .map(|(url, _, _)| url.as_str())
        .expect("built app JS asset");
    for gated in [
        "/",
        "/materials",
        "/finance",
        "/calendar",
        "/mail",
        app_asset_path,
    ] {
        assert_eq!(
            request(&f, &s.address, None, "GET", gated, None).status,
            404,
            "unauthenticated visitor must not access {gated}"
        );
    }
    // Entry-only (not logged in) redirects / to /login?next=/ and never exposes /assets/app/*.
    let invite_out = f.admin(&["entry", "invite"]);
    assert!(invite_out.status.success());
    let invite_secret = String::from_utf8(invite_out.stdout)
        .unwrap()
        .trim()
        .split_once('#')
        .unwrap()
        .1
        .to_owned();
    let origin_hdr = f.header(
        "entry-only-origin",
        &format!("Origin: http://{}\n", s.address),
    );
    let redeemed = call(
        &f,
        &s,
        &origin_hdr,
        "POST",
        "/invite",
        Some(&Value::String(invite_secret)),
    );
    assert_eq!(redeemed.status, 204);
    let entry_cookie_pair = redeemed
        .headers
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, v)| v.trim().split(';').next().unwrap().to_owned())
        })
        .unwrap();
    let entry_only = f.header(
        "entry-only.headers",
        &format!("Cookie: {entry_cookie_pair}\n"),
    );
    let redirect = request(&f, &s.address, Some(&entry_only), "GET", "/", None);
    assert_eq!(redirect.status, 303);
    assert!(
        redirect
            .headers
            .to_ascii_lowercase()
            .contains("location: /login?next=/\r\n")
    );
    let materials_redirect = request(&f, &s.address, Some(&entry_only), "GET", "/materials", None);
    assert_eq!(materials_redirect.status, 303);
    assert!(
        materials_redirect
            .headers
            .to_ascii_lowercase()
            .contains("location: /login?next=/materials\r\n")
    );
    let finance_redirect = request(&f, &s.address, Some(&entry_only), "GET", "/finance", None);
    assert_eq!(finance_redirect.status, 303);
    assert!(
        finance_redirect
            .headers
            .to_ascii_lowercase()
            .contains("location: /login?next=/finance\r\n")
    );
    let calendar_redirect = request(&f, &s.address, Some(&entry_only), "GET", "/calendar", None);
    assert_eq!(calendar_redirect.status, 303);
    assert!(
        calendar_redirect
            .headers
            .to_ascii_lowercase()
            .contains("location: /login?next=/calendar\r\n")
    );
    let mail_redirect = request(&f, &s.address, Some(&entry_only), "GET", "/mail", None);
    assert_eq!(mail_redirect.status, 303);
    assert!(
        mail_redirect
            .headers
            .to_ascii_lowercase()
            .contains("location: /login?next=/mail\r\n")
    );
    assert!(
        !String::from_utf8(mail_redirect.bytes.clone())
            .unwrap()
            .contains("/assets/app/"),
        "redirected /mail must never leak main workbench bundle"
    );
    let login_html = request(&f, &s.address, Some(&entry_only), "GET", "/login", None);
    assert_eq!(login_html.status, 200);
    assert!(
        !login_html
            .headers
            .to_ascii_lowercase()
            .contains("frame-src"),
        "/login must not include frame-src"
    );
    assert!(
        !String::from_utf8(login_html.bytes.clone())
            .unwrap()
            .contains("/assets/app/"),
        "/login must never reference main workbench bundle"
    );
    let invite_html = request(&f, &s.address, None, "GET", "/invite", None);
    assert_eq!(invite_html.status, 404);
    assert!(
        !invite_html
            .headers
            .to_ascii_lowercase()
            .contains("frame-src"),
        "/invite must not include frame-src"
    );
    for auth_asset in ["/login.js", "/login.css", "/invite.js"] {
        let res = request(&f, &s.address, Some(&entry_only), "GET", auth_asset, None);
        assert_eq!(res.status, 200, "missing auth asset {auth_asset}");
        assert!(
            !res.headers.to_ascii_lowercase().contains("frame-src"),
            "{auth_asset} must not include frame-src"
        );
    }
    let gated_app = request(
        &f,
        &s.address,
        Some(&entry_only),
        "GET",
        app_asset_path,
        None,
    );
    assert_eq!(gated_app.status, 404);
    assert!(
        gated_app
            .headers
            .to_ascii_lowercase()
            .contains("x-entry-state: denied")
    );

    // Conditional ETag returns 304 for authorized browsers, and 404 (entry denied) after revocation.
    let mut inm_headers = Vec::new();
    for (idx, asset_path) in ["/assets/shared/dom.js", app_asset_path].iter().enumerate() {
        let first = request(&f, &s.address, Some(&browser), "GET", asset_path, None);
        assert_eq!(first.status, 200, "{asset_path}");
        let etag = first
            .headers
            .lines()
            .find_map(|l| {
                l.split_once(':')
                    .filter(|(k, _)| k.eq_ignore_ascii_case("etag"))
                    .map(|(_, v)| v.trim().to_owned())
            })
            .expect("asset must emit ETag");
        let inm = f.header(
            &format!("inm-{idx}.headers"),
            &format!(
                "{}If-None-Match: {etag}\n",
                fs::read_to_string(&browser).unwrap()
            ),
        );
        let not_modified = request(&f, &s.address, Some(&inm), "GET", asset_path, None);
        assert_eq!(not_modified.status, 304, "{asset_path}");
        assert!(not_modified.bytes.is_empty(), "{asset_path}");
        inm_headers.push((*asset_path, inm));
    }

    assert!(f.admin(&["entry", "revoke-all"]).status.success());
    for (path, inm) in &inm_headers {
        let revoked = request(&f, &s.address, Some(inm), "GET", path, None);
        assert_eq!(revoked.status, 404, "{path}");
        assert!(
            revoked
                .headers
                .to_ascii_lowercase()
                .contains("x-entry-state: denied")
        );
    }
    s.stop();
}
