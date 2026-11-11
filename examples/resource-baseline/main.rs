//! Isolated Linux resource sample; run with an explicitly selected server binary.
#[cfg(target_os = "linux")]
mod fixture;
#[cfg(target_os = "linux")]
mod http;
#[cfg(target_os = "linux")]
mod measure;
#[cfg(target_os = "linux")]
mod options;
#[cfg(target_os = "linux")]
mod workload;
#[cfg(target_os = "linux")]
type Result<T> = std::result::Result<T, &'static str>;

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let result = async {
        let Some(options) = options::Options::parse()? else {
            return Ok(());
        };
        let client = http::client()?;
        let mut fixture = fixture::Fixture::start(&options, &client).await?;
        let mut report = measure::run(&options, &fixture, &client).await?;
        fixture.stop()?;
        fixture.remove()?;
        report["cleanup"] =
            serde_json::json!({"server_reaped":true,"temporary_directory_removed":true});
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|_| "report_failed")?
        );
        Ok::<_, &'static str>(())
    }
    .await;
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(code) => {
            eprintln!("{}", serde_json::json!({"error":code}));
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("resource-baseline requires Linux /proc, taskset and script");
    std::process::exit(1);
}
