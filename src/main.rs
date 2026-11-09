#[cfg(target_os = "linux")]
mod app;
// Reuse the exact server snapshot validators in the local adapter on every target.
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod core;
mod mcp;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod modules;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments.first().is_some_and(|argument| argument == "mcp") {
        return mcp::entry(&arguments).await;
    }
    #[cfg(target_os = "linux")]
    return app::entry(arguments).await;
    #[cfg(not(target_os = "linux"))]
    {
        eprintln!("Usage: personal-hub mcp --config <absolute-config-path>");
        std::process::ExitCode::FAILURE
    }
}
