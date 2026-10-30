mod app;
mod core;
mod mcp;
mod modules;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    app::entry().await
}
