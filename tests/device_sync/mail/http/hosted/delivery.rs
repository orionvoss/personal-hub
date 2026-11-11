//! Real per-recipient queue effects. Never resubmits the original Send.
use super::*;

fn policy(path: &Path, value: &[u8]) {
    let mut temp = NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    temp.write_all(value).unwrap();
    temp.as_file().sync_all().unwrap();
    temp.persist(path).unwrap();
}
struct RestorePolicy {
    path: PathBuf,
    original: Vec<u8>,
}
impl Drop for RestorePolicy {
    fn drop(&mut self) {
        policy(&self.path, &self.original);
    }
}
pub(super) fn partial(f: &Fixture, s: &Server, h: &Path, account: &str) {
    let directory = PathBuf::from(std::env::var("PHUB_TEST_SMTP_STATE").unwrap())
        .canonicalize()
        .unwrap();
    assert!(
        directory
            .to_str()
            .unwrap()
            .starts_with("/root/Project/target/mail-hosted/")
    );
    let path = directory.join("policy.json");
    let original = fs::read(&path).unwrap();
    let _restore = RestorePolicy {
        path: path.clone(),
        original: original.clone(),
    };
    let mut settings: Value = serde_json::from_slice(&original).unwrap();
    settings["release_deferred"] = json!(false);
    policy(&path, &serde_json::to_vec(&settings).unwrap());
    let subject = format!("Hosted mixed recipients {account}");
    let mut data = draft_data(account, &subject);
    data["to"] = json!([{"name":"Accepted","address":"ok@mx-fixture.test"}]);
    data["cc"] = json!([{"name":"Deferred","address":"defer@mx-fixture.test"}]);
    data["bcc"] = json!([{"name":"Permanent failure","address":"permanent@mx-fixture.test"}]);
    draft(f, s, h, "mixed-draft", data);
    let accepted = operation(
        f,
        s,
        h,
        "mixed-send",
        account,
        json!({"type":"send","draft_id":"mixed-draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
    );
    assert_eq!(accepted["data"]["state"], "accepted", "{accepted}");
    let ids = accepted["data"]["remote_ids"].as_array().unwrap().clone();
    assert_eq!(ids.len(), 3);
    let deadline = Instant::now() + Duration::from_secs(30);
    for n in 0..100 {
        sync(f, s, h, account, &format!("mixed-pending-{n}"));
        let current = object(f, s, h, "operations", "mixed-send");
        assert_eq!(current["data"]["remote_ids"], json!(ids));
        if current["data"]["phase"] == "smtp_partial_failure" {
            assert_eq!(current["data"]["state"], "accepted");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "not observed partial failure: {current}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        object(f, s, h, "operations", "mixed-send")["data"]["phase"],
        "smtp_partial_failure"
    );
    assert!(
        messages(f, s, h, account).iter().any(|v| {
            let Some(hash) = v["data"]["mime"]["hash"].as_str() else {
                return false;
            };
            let raw = bytes(f, hash);
            let raw = String::from_utf8_lossy(&raw);
            raw.contains("multipart/report")
                && raw.contains(&subject)
                && raw.contains("permanent@mx-fixture.test")
        }),
        "real permanent-failure DSN must be saved through IMAP"
    );
    settings["release_deferred"] = json!(true);
    policy(&path, &serde_json::to_vec(&settings).unwrap());
    let config = runtime();
    for id in &ids {
        let id = id.as_str().unwrap().strip_prefix("queue:").unwrap();
        let mut command = Command::new(config.parent().unwrap().join("mox"));
        let result = command
            .arg("-config")
            .arg(&config)
            .args(["queue", "retired", "print", id])
            .output()
            .unwrap();
        if !result.status.success() {
            let result = Command::new(config.parent().unwrap().join("mox"))
                .arg("-config")
                .arg(&config)
                .args(["queue", "schedule", "-ids", id, "-now", "0"])
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "schedule same synthetic queue item"
            );
        }
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    for n in 0..100 {
        sync(f, s, h, account, &format!("mixed-complete-{n}"));
        let current = object(f, s, h, "operations", "mixed-send");
        assert_eq!(current["data"]["remote_ids"], json!(ids));
        if current["data"]["phase"] == "smtp_failed" {
            assert_eq!(current["data"]["state"], "failed");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "not observed final partial failure: {current}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    panic!("mixed delivery remained pending");
}
