mod config;
mod mp4;
mod pages;
mod server;
mod store;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    if std::env::args().len() > 1 {
        print!("{}", config::HELP);
        return ExitCode::SUCCESS;
    }
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let config = config::Config::load(|name| std::env::var(format!("METAL_GALLERY_{name}")).ok())?;
    let store = store::Store::open(&config.data, config.max_total)
        .map_err(|e| format!("Can't use the data folder {}: {e}", config.data.display()))?;
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .map_err(|e| format!("Can't listen on {}: {e}", config.listen))?;
    println!("Gallery ready on http://{} for {}", config.listen, config.public_url);
    server::serve(listener, server::app(config, store)).await;
    Ok(())
}
