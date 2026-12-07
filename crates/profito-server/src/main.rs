//! `profito` — the daemon binary. `profito --headless` runs it without opening a browser. See `profito --help`.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let logs = profito_server::init_logging();
    let args = profito_server::parse_args()?;
    profito_server::run(args, logs).await
}
