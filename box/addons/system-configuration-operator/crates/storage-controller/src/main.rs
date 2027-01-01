#[tokio::main(worker_threads = 2)]
async fn main() {
    system_configuration_storage::start().await;
}
