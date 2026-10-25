mod app;
mod core;
mod modules;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    app::entry().await
}
