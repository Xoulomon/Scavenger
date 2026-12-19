//! RPC client tests with recorded testnet responses — issue #1911.
//!
//! Each test loads a JSON fixture recorded from the Stellar testnet and
//! replays it via `wiremock`, exercising decoding, retry behaviour, and
//! graceful-failure paths without a live node.
//!
//! Fixture files live in `tests/fixtures/rpc/`.

use std::path::Path;
use std::time::Duration;

use scavenger_backend::rpc::{RetryConfig, RpcError, StellarRpcClient, StellarRpcConfig};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ── helpers ───────────────────────────────────────────────────────────────────

fn fixture(name: &str) -> serde_json::Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/rpc")
        .join(name);
    let raw = std::fs::read_to_string(&p)
        .unwrap_or_else(|e| panic!("cannot read fixture {name}: {e}"));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("cannot parse fixture {name}: {e}"))
}

fn fast_retry_config(server: &MockServer) -> StellarRpcConfig {
    StellarRpcConfig {
        horizon_url: server.uri(),
        soroban_rpc_url: server.uri(),
        network_passphrase: "Test SDF Network ; September 2015".to_string(),
        contract_id: "CTEST".to_string(),
        request_timeout: Duration::from_millis(500),
        retry: RetryConfig {
            max_attempts: 3,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
            retryable_status: vec![500, 502, 503, 504, 408],
        },
    }
}

// ── account fixture tests ─────────────────────────────────────────────────────

/// Decode a recorded testnet account response.
#[tokio::test]
async fn recorded_account_response_is_decoded_correctly() {
    let fixture_body = fixture("account_testnet.json");
    let account_id = fixture_body["id"].as_str().unwrap().to_string();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/accounts/{account_id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture_body))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let account = client.get_account(&account_id).await.unwrap();

    assert_eq!(account.id, account_id);
    assert!(!account.sequence.is_empty());
    assert!(!account.balances.is_empty());
}

/// A single transient 500 before the recorded response is retried successfully.
#[tokio::test]
async fn recorded_account_response_returned_after_one_retry() {
    let fixture_body = fixture("account_testnet.json");
    let account_id = fixture_body["id"].as_str().unwrap().to_string();
    let account_path = format!("/accounts/{account_id}");

    let server = MockServer::start().await;
    // First attempt fails
    Mock::given(method("GET"))
        .and(path(account_path.clone()))
        .respond_with(ResponseTemplate::new(500).set_body_string("transient error"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    // Second attempt returns the fixture
    Mock::given(method("GET"))
        .and(path(account_path))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture_body))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let account = client.get_account(&account_id).await.unwrap();
    assert_eq!(account.id, fixture_body["id"].as_str().unwrap());
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

// ── ledger fixture tests ──────────────────────────────────────────────────────

/// Decode a recorded testnet ledger page.
#[tokio::test]
async fn recorded_ledger_response_is_decoded_correctly() {
    let fixture_body = fixture("ledger_page_testnet.json");
    let expected_sequence = fixture_body["_embedded"]["records"][0]["sequence"]
        .as_u64()
        .unwrap() as u32;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/ledgers"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture_body))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let ledger = client.get_latest_ledger().await.unwrap();

    assert_eq!(ledger.sequence, expected_sequence);
    assert!(ledger.transaction_count > 0);
    assert!(ledger.operation_count > 0);
}

/// Three consecutive 503s exhaust retries on the ledger endpoint.
#[tokio::test]
async fn ledger_endpoint_exhausts_retries_on_persistent_503() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/ledgers"))
        .respond_with(ResponseTemplate::new(503).set_body_string("service unavailable"))
        .mount(&server)
        .await;

    let config = StellarRpcConfig {
        retry: RetryConfig {
            max_attempts: 3,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
            retryable_status: vec![503],
        },
        ..fast_retry_config(&server)
    };
    let client = StellarRpcClient::new(config).unwrap();
    let err = client.get_latest_ledger().await.unwrap_err();

    assert!(
        matches!(err, RpcError::RetriesExhausted { attempts: 3, .. }),
        "expected RetriesExhausted(3), got {err:?}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

/// Two 503s then the fixture → succeeds on the third attempt.
#[tokio::test]
async fn ledger_endpoint_succeeds_after_two_transient_errors() {
    let fixture_body = fixture("ledger_page_testnet.json");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/ledgers"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/ledgers"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture_body))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let ledger = client.get_latest_ledger().await.unwrap();
    assert_eq!(
        ledger.sequence,
        fixture_body["_embedded"]["records"][0]["sequence"].as_u64().unwrap() as u32
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

// ── transaction fixture tests ─────────────────────────────────────────────────

/// Decode a recorded testnet transaction response.
#[tokio::test]
async fn recorded_transaction_response_is_decoded_correctly() {
    let fixture_body = fixture("transaction_success_testnet.json");
    let expected_hash = fixture_body["hash"].as_str().unwrap().to_string();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture_body))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let result = client.submit_transaction("AAAAA").await.unwrap();
    assert_eq!(result.hash, expected_hash);
    assert!(result.successful);
}

/// A 500 before the fixture → retried and succeeds.
#[tokio::test]
async fn transaction_submission_retried_once_on_500_then_succeeds() {
    let fixture_body = fixture("transaction_success_testnet.json");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture_body))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let result = client.submit_transaction("AAAAA").await.unwrap();
    assert!(result.successful);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

// ── Soroban health fixture tests ──────────────────────────────────────────────

/// Health check decoded from a recorded testnet response.
#[tokio::test]
async fn recorded_soroban_health_check_succeeds() {
    let fixture_body = fixture("soroban_health_testnet.json");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&fixture_body))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    client.health_check().await.unwrap();
}

// ── 429 — no retry on rate limit ─────────────────────────────────────────────

/// A 429 from any endpoint must map to `RpcError::RateLimited` immediately —
/// no retries even when 429 is in the retryable list.
#[tokio::test]
async fn rate_limited_response_returns_error_without_retrying() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).set_body_string("slow down"))
        .mount(&server)
        .await;

    let config = StellarRpcConfig {
        retry: RetryConfig {
            retryable_status: vec![429, 500],
            ..fast_retry_config(&server).retry
        },
        ..fast_retry_config(&server)
    };
    let client = StellarRpcClient::new(config).unwrap();
    let err = client.get_latest_ledger().await.unwrap_err();
    assert!(matches!(err, RpcError::RateLimited), "expected RateLimited, got {err:?}");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

// ── malformed response ────────────────────────────────────────────────────────

/// A syntactically invalid JSON body must return `RpcError::Deserialize` without retrying.
#[tokio::test]
async fn malformed_json_body_returns_deserialize_error_without_retrying() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{bad json !!!"))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let err = client.get_latest_ledger().await.unwrap_err();
    assert!(matches!(err, RpcError::Deserialize(_)), "expected Deserialize, got {err:?}");
}

// ── 404 — no retry ────────────────────────────────────────────────────────────

/// A 404 on the account endpoint must fail fast — not retried.
#[tokio::test]
async fn missing_account_404_fails_fast() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/accounts/GMISSING"))
        .respond_with(ResponseTemplate::new(404).set_body_string("not found"))
        .mount(&server)
        .await;

    let client = StellarRpcClient::new(fast_retry_config(&server)).unwrap();
    let err = client.get_account("GMISSING").await.unwrap_err();
    assert!(matches!(err, RpcError::Http { status: 404, .. }), "got {err:?}");
    assert_eq!(server.received_requests().await.unwrap().len(), 1, "404 must not trigger retries");
}
