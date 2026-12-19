#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let addr = std::env::var("SITE_ADDR").unwrap_or_else(|_| "127.0.0.1:8084".to_string());
    eprintln!("ultimatool-site listening on http://{addr}");
    ultimatool_site::serve(&addr).await
}
