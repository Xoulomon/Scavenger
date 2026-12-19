//! Middleware unit tests — issue #1909.
//!
//! Tests each middleware in isolation with error-mapping coverage.
//! Covers: RequestIdMiddleware, ValidationMiddleware, IdempotencyMiddleware,
//! RateLimitMiddleware, and error type display (RpcError).

use actix_web::{http::StatusCode, test, web, App, HttpResponse};
use scavenger_backend::middleware::{
    IdempotencyMiddleware, RateLimitConfig, RateLimitTier, RequestIdMiddleware,
    ValidationMiddleware,
};
use scavenger_backend::rpc::{RetryConfig, RpcError};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

// ── RequestIdMiddleware ───────────────────────────────────────────────────────

#[actix_web::test]
async fn request_id_middleware_generates_id_when_none_supplied() {
    let app = test::init_service(
        App::new()
            .wrap(RequestIdMiddleware)
            .route("/", web::get().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let resp =
        test::call_service(&app, test::TestRequest::get().uri("/").to_request()).await;
    let id = resp
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(!id.is_empty(), "generated request-id must be non-empty");
}

#[actix_web::test]
async fn request_id_middleware_echoes_client_supplied_id() {
    let app = test::init_service(
        App::new()
            .wrap(RequestIdMiddleware)
            .route("/", web::get().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let req = test::TestRequest::get()
        .uri("/")
        .insert_header(("x-request-id", "my-id-123"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok()),
        Some("my-id-123")
    );
}

#[actix_web::test]
async fn request_id_middleware_propagates_id_on_error_responses() {
    let app = test::init_service(
        App::new()
            .wrap(RequestIdMiddleware)
            .default_service(
                web::route().to(|| async { HttpResponse::InternalServerError().finish() }),
            ),
    )
    .await;

    let req = test::TestRequest::get()
        .uri("/anything")
        .insert_header(("x-request-id", "err-id"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        resp.headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok()),
        Some("err-id"),
        "x-request-id must be echoed even on 5xx responses"
    );
}

#[actix_web::test]
async fn request_id_middleware_generates_different_ids_per_request() {
    let app = test::init_service(
        App::new()
            .wrap(RequestIdMiddleware)
            .route("/", web::get().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let r1 = test::call_service(&app, test::TestRequest::get().uri("/").to_request()).await;
    let r2 = test::call_service(&app, test::TestRequest::get().uri("/").to_request()).await;

    let id1 = r1.headers().get("x-request-id").and_then(|v| v.to_str().ok()).unwrap_or("");
    let id2 = r2.headers().get("x-request-id").and_then(|v| v.to_str().ok()).unwrap_or("");
    assert!(!id1.is_empty());
    assert!(!id2.is_empty());
    assert_ne!(id1, id2, "each request should receive a unique request-id");
}

// ── ValidationMiddleware ──────────────────────────────────────────────────────

#[actix_web::test]
async fn validation_middleware_allows_json_post() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::post().to(|| async { HttpResponse::Created().finish() })),
    )
    .await;

    let req = test::TestRequest::post()
        .uri("/")
        .insert_header(("content-type", "application/json"))
        .set_payload(r#"{"ok":true}"#)
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::CREATED);
}

#[actix_web::test]
async fn validation_middleware_allows_json_put() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::put().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let req = test::TestRequest::put()
        .uri("/")
        .insert_header(("content-type", "application/json"))
        .set_payload(r#"{"x":1}"#)
        .to_request();
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::OK);
}

#[actix_web::test]
async fn validation_middleware_allows_json_patch() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::patch().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let req = test::TestRequest::patch()
        .uri("/")
        .insert_header(("content-type", "application/json"))
        .set_payload(r#"{"x":1}"#)
        .to_request();
    assert_eq!(test::call_service(&app, req).await.status(), StatusCode::OK);
}

#[actix_web::test]
async fn validation_middleware_rejects_non_json_post_with_415() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::post().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let req = test::TestRequest::post()
        .uri("/")
        .insert_header(("content-type", "text/plain"))
        .set_payload("hello")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[actix_web::test]
async fn validation_middleware_rejects_missing_content_type_on_post() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::post().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let req = test::TestRequest::post().uri("/").to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[actix_web::test]
async fn validation_middleware_rejects_oversized_body_with_413() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::post().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    // content-length reports > 1 MB
    let req = test::TestRequest::post()
        .uri("/")
        .insert_header(("content-type", "application/json"))
        .insert_header(("content-length", "2000000"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[actix_web::test]
async fn validation_middleware_allows_get_without_content_type() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::get().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let resp =
        test::call_service(&app, test::TestRequest::get().uri("/").to_request()).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[actix_web::test]
async fn validation_middleware_allows_delete_without_content_type() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::delete().to(|| async { HttpResponse::NoContent().finish() })),
    )
    .await;

    let resp =
        test::call_service(&app, test::TestRequest::delete().uri("/").to_request()).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
}

/// Error response body must carry an `"error"` key (error-mapping contract).
#[actix_web::test]
async fn validation_middleware_error_response_body_contains_error_key() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::post().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let req = test::TestRequest::post()
        .uri("/")
        .insert_header(("content-type", "text/csv"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    let json: serde_json::Value = serde_json::from_slice(&body).expect("response must be JSON");
    assert!(json.get("error").is_some(), "error body must contain 'error' key");
}

/// 413 response body must carry an `"error"` key.
#[actix_web::test]
async fn validation_middleware_413_body_contains_error_key() {
    let app = test::init_service(
        App::new()
            .wrap(ValidationMiddleware)
            .route("/", web::post().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let req = test::TestRequest::post()
        .uri("/")
        .insert_header(("content-type", "application/json"))
        .insert_header(("content-length", "2000000"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    let json: serde_json::Value = serde_json::from_slice(&body).expect("response must be JSON");
    assert!(json.get("error").is_some());
}

// ── IdempotencyMiddleware ─────────────────────────────────────────────────────

#[actix_web::test]
async fn idempotency_middleware_first_write_returns_created_header() {
    let counter = Arc::new(AtomicUsize::new(0));
    let c = counter.clone();
    let app = test::init_service(
        App::new()
            .wrap(IdempotencyMiddleware::new())
            .route(
                "/",
                web::post().to(move || {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        HttpResponse::Ok().json(serde_json::json!({"n": 1}))
                    }
                }),
            ),
    )
    .await;

    let req = test::TestRequest::post()
        .uri("/")
        .insert_header(("idempotency-key", "key-aaa"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("x-idempotency-status")
            .and_then(|v| v.to_str().ok()),
        Some("created")
    );
    assert_eq!(counter.load(Ordering::SeqCst), 1);
}

#[actix_web::test]
async fn idempotency_middleware_duplicate_write_returns_replayed_header() {
    let counter = Arc::new(AtomicUsize::new(0));
    let c = counter.clone();
    let app = test::init_service(
        App::new()
            .wrap(IdempotencyMiddleware::new())
            .route(
                "/",
                web::post().to(move || {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        HttpResponse::Ok().json(serde_json::json!({"n": 1}))
                    }
                }),
            ),
    )
    .await;

    // First request — populates cache
    let _ = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/")
            .insert_header(("idempotency-key", "key-bbb"))
            .to_request(),
    )
    .await;

    // Duplicate — must replay
    let resp2 = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/")
            .insert_header(("idempotency-key", "key-bbb"))
            .to_request(),
    )
    .await;
    assert_eq!(
        resp2
            .headers()
            .get("x-idempotency-status")
            .and_then(|v| v.to_str().ok()),
        Some("replayed")
    );
    assert_eq!(counter.load(Ordering::SeqCst), 1, "handler must not run on replay");
}

#[actix_web::test]
async fn idempotency_middleware_different_keys_run_handler_independently() {
    let counter = Arc::new(AtomicUsize::new(0));
    let c = counter.clone();
    let app = test::init_service(
        App::new()
            .wrap(IdempotencyMiddleware::new())
            .route(
                "/",
                web::post().to(move || {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        HttpResponse::Ok().finish()
                    }
                }),
            ),
    )
    .await;

    for key in &["k1", "k2", "k3"] {
        let _ = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/")
                .insert_header(("idempotency-key", *key))
                .to_request(),
        )
        .await;
    }
    assert_eq!(counter.load(Ordering::SeqCst), 3);
}

#[actix_web::test]
async fn idempotency_middleware_oversized_key_returns_400() {
    let app = test::init_service(
        App::new()
            .wrap(IdempotencyMiddleware::new())
            .route("/", web::post().to(|| async { HttpResponse::Ok().finish() })),
    )
    .await;

    let long_key = "x".repeat(129);
    let req = test::TestRequest::post()
        .uri("/")
        .insert_header(("idempotency-key", long_key.as_str()))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[actix_web::test]
async fn idempotency_middleware_does_not_cache_get_requests() {
    let counter = Arc::new(AtomicUsize::new(0));
    let c = counter.clone();
    let app = test::init_service(
        App::new()
            .wrap(IdempotencyMiddleware::new())
            .route(
                "/",
                web::get().to(move || {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        HttpResponse::Ok().finish()
                    }
                }),
            ),
    )
    .await;

    for _ in 0..3u8 {
        let _ = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/")
                .insert_header(("idempotency-key", "same-key"))
                .to_request(),
        )
        .await;
    }
    assert_eq!(counter.load(Ordering::SeqCst), 3, "GET requests must not be deduplicated");
}

// ── RateLimitMiddleware — tier ordering ───────────────────────────────────────

#[test]
fn rate_limit_tiers_are_ordered_by_capacity() {
    let anon = RateLimitTier::Anonymous.config();
    let free = RateLimitTier::Free.config();
    let premium = RateLimitTier::Premium.config();
    let admin = RateLimitTier::Admin.config();

    assert!(anon.requests_per_minute < free.requests_per_minute);
    assert!(free.requests_per_minute < premium.requests_per_minute);
    assert!(premium.requests_per_minute < admin.requests_per_minute);
    assert!(anon.requests_per_hour < admin.requests_per_hour);
}

#[test]
fn rate_limit_config_default_matches_free_tier() {
    let default = RateLimitConfig::default();
    let free = RateLimitTier::Free.config();
    assert_eq!(default.requests_per_minute, free.requests_per_minute);
    assert_eq!(default.requests_per_hour, free.requests_per_hour);
}

#[test]
fn rate_limit_anonymous_tier_is_most_restrictive() {
    let anon = RateLimitTier::Anonymous.config();
    let admin = RateLimitTier::Admin.config();
    assert!(anon.requests_per_minute < admin.requests_per_minute);
    assert!(anon.requests_per_hour < admin.requests_per_hour);
}

#[test]
fn rate_limit_premium_tier_has_higher_limits_than_free() {
    let free = RateLimitTier::Free.config();
    let premium = RateLimitTier::Premium.config();
    assert!(premium.requests_per_minute > free.requests_per_minute);
    assert!(premium.requests_per_hour > free.requests_per_hour);
}

// ── RpcError display — error-mapping contract ─────────────────────────────────

#[test]
fn rpc_error_http_display_includes_status_code() {
    let e = RpcError::Http { status: 503, message: "unavailable".to_string() };
    assert!(e.to_string().contains("503"), "display: {}", e);
}

#[test]
fn rpc_error_retries_exhausted_display_includes_attempt_count() {
    let e = RpcError::RetriesExhausted { attempts: 4, last_error: "timeout".to_string() };
    assert!(e.to_string().contains("4"), "display: {}", e);
}

#[test]
fn rpc_error_rate_limited_display_mentions_429() {
    let e = RpcError::RateLimited;
    assert!(e.to_string().contains("429"), "display: {}", e);
}

#[test]
fn retry_config_retryable_status_lookup() {
    let cfg = RetryConfig {
        max_attempts: 3,
        base_delay: std::time::Duration::from_millis(100),
        max_delay: std::time::Duration::from_millis(500),
        retryable_status: vec![500, 503],
    };
    assert!(cfg.retryable_status.contains(&500));
    assert!(cfg.retryable_status.contains(&503));
    assert!(!cfg.retryable_status.contains(&404));
}
