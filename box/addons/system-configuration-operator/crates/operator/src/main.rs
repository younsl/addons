//! The system-configuration-operator binary: the controller.

#[tokio::main(worker_threads = 2)]
async fn main() {
    system_configuration_operator::start().await;
}
