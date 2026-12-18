#[tokio::main]
async fn main() {
    ghes_site_admin_operator::start().await;
}
