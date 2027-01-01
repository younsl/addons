//! Every HTTPS client of the storage controllers offers the hybrid key exchange first.

use std::collections::BTreeMap;
use std::time::Duration;

use aws_sdk_ec2::config::Credentials;
use system_configuration_common::tls::{self, testing};

use crate::{alertmanager, grafana, promql};

const TIMEOUT: Duration = Duration::from_secs(5);

async fn aws(endpoint: &str) -> aws_config::SdkConfig {
    aws_config::defaults(aws_config::BehaviorVersion::latest())
        .region("us-east-1")
        .credentials_provider(Credentials::new("test", "test", None, None, "test"))
        .retry_config(aws_config::retry::RetryConfig::disabled())
        .endpoint_url(endpoint)
        .load()
        .await
}

#[tokio::test]
async fn ec2_client() {
    tls::install();
    let (url, reading) = testing::listen();
    let client = aws_sdk_ec2::Client::new(&aws(&url).await);
    assert!(client.describe_instances().send().await.is_err());
    reading.join().unwrap().assert_prefers_post_quantum();
}

#[tokio::test]
async fn ssm_client() {
    tls::install();
    let (url, reading) = testing::listen();
    let client = aws_sdk_ssm::Client::new(&aws(&url).await);
    assert!(client.describe_instance_information().send().await.is_err());
    reading.join().unwrap().assert_prefers_post_quantum();
}

#[tokio::test]
async fn prometheus_client() {
    tls::install();
    let (url, reading) = testing::listen();
    let client = promql::Client::new(&url, "", TIMEOUT, BTreeMap::new());
    assert!(client.query("up").await.is_err());
    reading.join().unwrap().assert_prefers_post_quantum();
}

#[tokio::test]
async fn grafana_client() {
    tls::install();
    let (url, reading) = testing::listen();
    let client = grafana::Client::new(&url, "", TIMEOUT, Vec::new());
    assert!(client.preflight().await.is_err());
    reading.join().unwrap().assert_prefers_post_quantum();
}

#[tokio::test]
async fn alertmanager_client() {
    tls::install();
    let (url, reading) = testing::listen();
    let client = alertmanager::Client::new(&url, TIMEOUT, BTreeMap::new(), "");
    assert!(client.preflight().await.is_err());
    reading.join().unwrap().assert_prefers_post_quantum();
}
