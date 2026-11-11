//! Opt-in Android empty-baseline / real CLI restore fixture. No production fault hooks.
#[allow(dead_code, unused_imports)]
#[path = "support/mod.rs"]
mod support;
use support::*;

#[test]
#[ignore = "owned by scripts/android-recovery-fixture.sh; waits for external Android phases"]
fn android_empty_restore_fixture() {
    let stop = PathBuf::from(
        std::env::var("PHUB_ANDROID_STOP_FILE").expect("use android-recovery-fixture.sh"),
    );
    let restore = stop.with_file_name("restore");
    let ready = stop.with_file_name("restored.json");
    let ready_temp = stop.with_file_name("restored.tmp");
    let port: u16 = std::env::var("PHUB_ANDROID_RECOVERY_PORT")
        .unwrap_or_else(|_| "3392".into())
        .parse()
        .expect("PHUB_ANDROID_RECOVERY_PORT must be a port");
    assert_ne!(port, 0);
    let mut fixture = Fixture::new();
    let key = owner_key(&fixture, "init");
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 0);
    let old_generation = fixture.generation();
    let start = |fixture: &Fixture| {
        let mut command = fixture.command();
        command
            .env("PERSONAL_HUB_BIND", format!("127.0.0.1:{port}"))
            .env_remove("PERSONAL_HUB_PUBLIC_ORIGIN");
        Server::start_command(fixture, command)
    };
    let mut server = start(&fixture);
    println!("ANDROID_RECOVERY_URL=http://127.0.0.1:{port}");
    println!("ANDROID_RECOVERY_MOCK_KEY={key}");
    println!(
        "ANDROID_RECOVERY_CONTROL={}",
        stop.parent().unwrap().display()
    );
    println!("ANDROID_RECOVERY_READY=1; empty authority; only synthetic Android acceptance");
    let mut restored = false;
    while !stop.exists() {
        if restore.exists() {
            assert!(
                !restored,
                "this fixture supports one explicit restore; start a new fixture for another run"
            );
            fs::remove_file(&restore).expect("consume owned restore signal");
            server.stop();
            let backup = fixture.directory.path().join("android-backup");
            let destination = fixture.directory.path().join("android-restored");
            backup_ok(&fixture, "create", &fixture.db, Some(&backup));
            backup_ok(&fixture, "check", &backup, None);
            backup_ok(&fixture, "restore", &backup, Some(&destination));
            fixture.db = destination.join("database.sqlite3");
            let generation = fixture.generation();
            assert_ne!(old_generation, generation);
            assert_eq!(
                fixture.count("SELECT count(*) FROM devices WHERE revoked=0"),
                0
            );
            assert_eq!(
                fixture.count("SELECT count(*) FROM owner_sessions WHERE revoked=0"),
                0
            );
            server = start(&fixture);
            let evidence = json!({"restored":true,"old_generation":old_generation.clone(),"generation":generation,
                "sequence":fixture.count("SELECT coalesce(max(sequence),0) FROM sync_changes")});
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&ready_temp)
                .unwrap();
            file.write_all(serde_json::to_string(&evidence).unwrap().as_bytes())
                .unwrap();
            file.sync_all().unwrap();
            drop(file);
            fs::rename(&ready_temp, &ready).unwrap();
            restored = true;
            println!(
                "ANDROID_RECOVERY_RESTORED=1; normal CLI backup/check/restore; new generation; old clients revoked"
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
    server.stop();
    drop(server);
    drop(fixture);
    println!("ANDROID_RECOVERY_CLEANED=1");
}
