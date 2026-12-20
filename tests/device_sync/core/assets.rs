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
            // These are Rust compile-time fragments, not additional HTTP resources.
            if matches!(
                relative.as_str(),
                "time/styles/source" | "time/templates/source"
            ) {
                continue;
            }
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
                "time/index.html" => "/calendar".to_owned(),
                "finance/index.html" => "/finance".to_owned(),
                "vault/index.html" => "/vault".to_owned(),
                "mail/index.html" => "/mail".to_owned(),
                "material/index.html" => "/materials".to_owned(),
                "probe/index.html" => "/probe".to_owned(),
                _ => format!("/assets/{relative}"),
            };
            result.push((url, mime, fs::read_to_string(file).unwrap()));
        }
    }
}

fn time_fragments(directory: &str, files: &[&str]) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("web/time")
        .join(directory);
    files
        .iter()
        .map(|name| fs::read_to_string(root.join(name)).unwrap())
        .collect()
}

fn expected_workspace_page(path: &str, template: &str, header: &str) -> String {
    let (title, refresh) = match path {
        "/" => ("工作台", "刷新工作台"),
        "/calendar" => ("日程", "刷新数据"),
        "/finance" => ("记账", "刷新数据"),
        "/materials" => ("资料", "刷新资料"),
        "/mail" => ("邮件", "刷新 Hub 数据"),
        "/vault" => ("密码库", "同步密文"),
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
    let calendar_css = time_fragments(
        "styles/source",
        &[
            "base.css",
            "calendar.css",
            "task-list.css",
            "forms.css",
            "responsive.css",
            "recurrence.css",
            "task-editor.css",
            "calendar-filters.css",
            "projects.css",
        ],
    );
    resources.push((
        "/calendar".into(),
        "text/html; charset=utf-8",
        time_fragments(
            "templates/source",
            &[
                "page.html",
                "project-dialog.html",
                "event-dialog.html",
                "todo-dialog.html",
                "todo-repeat-dialog.html",
                "todo-occurrence-dialog.html",
                "series-dialog.html",
                "end.html",
            ],
        ),
    ));
    for url in ["/assets/calendar.css", "/assets/time/calendar.css"] {
        resources.push((url.into(), "text/css; charset=utf-8", calendar_css.clone()));
    }
    resources.push((
        "/assets/finance.css".into(),
        "text/css; charset=utf-8",
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("web/finance/finance.css"))
            .unwrap(),
    ));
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
                    "/calendar",
                    "/finance",
                    "/mail",
                    "/materials",
                    "/vault",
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
        if matches!(path.as_str(), "/calendar" | "/finance") {
            let login = source
                .split_once("<form id=\"login-form\"")
                .unwrap()
                .1
                .split_once("</form>")
                .unwrap()
                .0;
            assert_eq!(login.matches("<input ").count(), 1, "{path}");
            assert!(
                login.contains("访问密钥") && login.contains("id=\"login-key\" type=\"password\"")
            );
            assert!(login.contains("autocomplete=\"off\"") && !login.contains("name="));
        }
        if path == "/finance" {
            assert!(source.contains("id=\"editor\" aria-labelledby=\"editor-title\""));
        }
        if matches!(
            path.as_str(),
            "/assets/finance/accounts.js"
                | "/assets/finance/transactions.js"
                | "/assets/finance/budgets.js"
        ) {
            assert!(source.contains("formatAmount(") && !source.contains(".display"));
        }
        if path == "/assets/shared/basecoat-1.1.0.min.css" {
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
        if path.ends_with(".js") {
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
    // Resource-only modules must not turn a typo into a successful JavaScript response.
    assert_eq!(
        request(
            &f,
            &s.address,
            Some(&browser),
            "GET",
            "/assets/time/missing.js",
            None
        )
        .status,
        404
    );
    assert_eq!(
        request(
            &f,
            &s.address,
            Some(&browser),
            "GET",
            "/assets/shared/workspace-header.html",
            None
        )
        .status,
        404
    );
    // Conditional ETag returns 304 for authorized browsers, and 404 (entry denied) after revocation.
    let asset_path = "/assets/shared/dom.js";
    let first = request(&f, &s.address, Some(&browser), "GET", asset_path, None);
    assert_eq!(first.status, 200);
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
        "inm.headers",
        &format!(
            "{}If-None-Match: {etag}\n",
            fs::read_to_string(&browser).unwrap()
        ),
    );
    let not_modified = request(&f, &s.address, Some(&inm), "GET", asset_path, None);
    assert_eq!(not_modified.status, 304);
    assert!(not_modified.bytes.is_empty());

    assert!(f.admin(&["entry", "revoke-all"]).status.success());
    let revoked = request(&f, &s.address, Some(&inm), "GET", asset_path, None);
    assert_eq!(revoked.status, 404);
    assert!(
        revoked
            .headers
            .to_ascii_lowercase()
            .contains("x-entry-state: denied")
    );
    s.stop();
}
