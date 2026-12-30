use axum::Router;
use connectrpc::Limits;
use std::sync::Arc;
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

mod rpc;
connectrpc::include_generated!();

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
    let rpc = connectrpc::Router::new()
        .add_service(Arc::new(rpc::Service))
        .with_route_limits(
            "/mymedia.subtitles.v1.SubtitlesService/Render",
            Limits::default()
                .with_max_request_body_size(8 * 1024 * 1024)
                .with_max_message_size(8 * 1024 * 1024),
        )
        .with_route_limits(
            "/mymedia.subtitles.v1.SubtitlesService/Lookup",
            Limits::default()
                .with_max_request_body_size(4096)
                .with_max_message_size(16 * 1024 * 1024),
        )
        .with_route_limits(
            "/mymedia.subtitles.v1.SubtitlesService/Material",
            Limits::default()
                .with_max_request_body_size(16384)
                .with_max_message_size(8 << 20),
        )
        .into_axum_service();
    let app = Router::new().route_service("/mymedia.subtitles.v1.SubtitlesService/{method}", rpc);
    axum::serve(listener, app.into_make_service())
        .with_graceful_shutdown(async move {
            let _ = shutdown.await;
        })
        .await
}
