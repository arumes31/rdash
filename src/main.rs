use std::net::SocketAddr;
use std::process::ExitCode;

use tracing_subscriber::EnvFilter;

fn usage() -> ExitCode {
    eprintln!("usage: rdash [serve|healthcheck]");
    ExitCode::from(2)
}

#[tokio::main]
async fn main() -> ExitCode {
    let cmd = std::env::args().nth(1);
    match cmd.as_deref() {
        None | Some("serve") => match serve().await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("rdash: {e:#}");
                ExitCode::FAILURE
            }
        },
        Some("healthcheck") => healthcheck().await,
        _ => usage(),
    }
}

async fn serve() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let listen = rdash::config::listen_addr();
    let config_dir = rdash::config::config_dir();
    let fresh = !rdash::config::Config::new(&config_dir).db_path().exists();
    let state = rdash::build_state(&config_dir).await?;
    if fresh {
        let pw = std::env::var("RDASH_ADMIN_PASSWORD").ok();
        match rdash::secure_fresh_admin(&state, pw).await? {
            Some(file) => tracing::warn!(
                "new database: the password of user admin is in {}",
                file.display()
            ),
            None => tracing::info!("new database: admin password set from RDASH_ADMIN_PASSWORD"),
        }
    }
    let boot = state.clone();
    tokio::spawn(async move { rdash::enhanced::applist::refresh(&boot).await });
    let app = rdash::router(state);
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!("listening on {listen}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await?;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
    tracing::info!("shutting down");
}

/// GET http://<listen address>/health for the Docker HEALTHCHECK (no curl in the image).
async fn healthcheck() -> ExitCode {
    rdash::init_tls();
    let url = format!(
        "http://{}/health",
        probe_addr(&rdash::config::listen_addr())
    );
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
    {
        Ok(c) => c,
        Err(_) => return ExitCode::FAILURE,
    };
    match client.get(url.as_str()).send().await {
        Ok(r) if r.status().is_success() => ExitCode::SUCCESS,
        Ok(r) => {
            eprintln!("{url}: {}", r.status());
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("{url}: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where the healthcheck connects: the listen address, with a wildcard (`0.0.0.0`, `[::]`)
/// replaced by the loopback address of the same family. A host name is used as given.
fn probe_addr(listen: &str) -> String {
    let Ok(mut addr) = listen.parse::<SocketAddr>() else {
        return listen.to_string();
    };
    if addr.ip().is_unspecified() {
        addr.set_ip(match addr {
            SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    addr.to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn probe_addr() {
        let p = super::probe_addr;
        assert_eq!(p("0.0.0.0:80"), "127.0.0.1:80");
        assert_eq!(p("[::]:8080"), "[::1]:8080");
        assert_eq!(p("[::1]:8080"), "[::1]:8080");
        assert_eq!(p("192.168.1.5:81"), "192.168.1.5:81");
        assert_eq!(p("localhost:81"), "localhost:81");
    }
}
