use axum::{Json, Router, http::StatusCode, routing::post};
use serde_json::{Value, json};
use std::{
    env,
    error::Error,
    fmt::{Debug, Display},
    future::Future,
    io,
};
use tokio::net::TcpListener;

mod operation;
#[cfg(test)]
#[path = "../tests/unit/http.rs"]
mod tests;

async fn handle(
    Json(input): Json<operation::Request>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    operation::process(input).map(Json).map_err(|message| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error":message})),
        )
    })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("serve") => {
            let address = args.get(1).map_or("127.0.0.1:8791", String::as_str);
            serve(TcpListener::bind(address).await, tokio::signal::ctrl_c()).await?;
        }
        None => println!(
            "{}",
            operation::process(serde_json::from_reader(io::stdin())?)?
        ),
        Some(_) => println!("{}", operation::local(&args)?),
    }
    Ok(())
}

async fn serve<L: axum::serve::Listener>(
    listener: io::Result<L>,
    shutdown: impl Future<Output = io::Result<()>> + Send + 'static,
) -> io::Result<()>
where
    L::Addr: Display + Debug,
{
    let listener = listener?;
    eprintln!("http://{}", listener.local_addr()?);
    let app = Router::new().route("/v1/subtitles", post(handle));
    axum::serve(listener, app.into_make_service())
        .with_graceful_shutdown(async move {
            let _ = shutdown.await;
        })
        .await
}
