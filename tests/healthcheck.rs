use std::process::Command;

#[tokio::test]
async fn healthcheck_uses_the_listener_and_reports_failure() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            axum::Router::new().route("/healthz", axum::routing::get(|| async { "ok" })),
        )
        .await
        .unwrap();
    });
    let run = move || {
        Command::new(env!("CARGO_BIN_EXE_unifork"))
            .arg("healthcheck")
            .env("UNIFORK_BIND", address.to_string())
            .env("UNIFORK_TLS", "off")
            .output()
            .unwrap()
    };
    assert!(
        tokio::task::spawn_blocking(run)
            .await
            .unwrap()
            .status
            .success()
    );
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
    assert_eq!(
        tokio::task::spawn_blocking(run)
            .await
            .unwrap()
            .status
            .code(),
        Some(1)
    );
}
