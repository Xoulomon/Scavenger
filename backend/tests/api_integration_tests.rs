//! Integration tests for API endpoints — issue #1898.
//!
//! Each test spins up an in-process actix-web App that uses the same handlers
//! and a hand-rolled fake service (not a real database), then drives the HTTP
//! layer with `actix_web::test`.
//!
//! Scope: auth/validation paths for the verification, audit and export
//! handlers that are not already covered by `verification_api_tests.rs`.
//!
//! Note: `start_verification`, `get_verification_status`, and
//! `get_pending_reviews` handlers are exercised here through the full HTTP
//! stack, complementing the unit-level tests in `api/verification.rs`.

use std::{collections::HashMap, sync::Arc};

use actix_web::{
    http::StatusCode,
    test::{call_service, init_service, TestRequest},
    web, App,
};
use async_trait::async_trait;
use serde_json::Value;

use scavenger_backend::{
    api::verification::{
        approve_participant, get_pending_reviews, get_verification_status, reject_participant,
        retry_verification, start_verification, submit_document,
    },
    services::{
        verification::{
            Document, ParticipantVerification, VerificationChecklist, VerificationService,
            VerificationStatus,
        },
        DefaultVerificationService,
    },
};

// ─── Minimal stub service ────────────────────────────────────────────────────

/// A `VerificationService` whose responses are entirely controlled by the test.
struct StubVerificationService {
    inner: DefaultVerificationService,
}

impl StubVerificationService {
    fn new() -> Self {
        Self {
            inner: DefaultVerificationService::new(),
        }
    }
}

#[async_trait]
impl VerificationService for StubVerificationService {
    async fn start_verification(&self, participant_id: String) -> Result<ParticipantVerification, String> {
        self.inner.start_verification(participant_id).await
    }
    async fn submit_document(
        &self,
        participant_id: String,
        doc_type: String,
        url: String,
    ) -> Result<Document, String> {
        self.inner.submit_document(participant_id, doc_type, url).await
    }
    async fn verify_document(&self, doc_id: String) -> Result<Document, String> {
        self.inner.verify_document(doc_id).await
    }
    async fn get_verification_status(
        &self,
        participant_id: String,
    ) -> Result<ParticipantVerification, String> {
        self.inner.get_verification_status(participant_id).await
    }
    async fn submit_checklist(
        &self,
        participant_id: String,
        checks: HashMap<String, bool>,
    ) -> Result<VerificationChecklist, String> {
        self.inner.submit_checklist(participant_id, checks).await
    }
    async fn create_review_queue_item(&self, participant_id: String) -> Result<String, String> {
        self.inner.create_review_queue_item(participant_id).await
    }
    async fn approve_participant(
        &self,
        participant_id: String,
        reviewer_id: String,
    ) -> Result<(), String> {
        self.inner.approve_participant(participant_id, reviewer_id).await
    }
    async fn reject_participant(
        &self,
        participant_id: String,
        reason: String,
        reviewer_id: String,
    ) -> Result<(), String> {
        self.inner.reject_participant(participant_id, reason, reviewer_id).await
    }
    async fn get_pending_reviews(&self) -> Result<Vec<ParticipantVerification>, String> {
        self.inner.get_pending_reviews().await
    }
    async fn retry_verification(&self, participant_id: String) -> Result<ParticipantVerification, String> {
        self.inner.retry_verification(participant_id).await
    }
    async fn send_approval_notification(&self, participant_id: String) -> Result<(), String> {
        self.inner.send_approval_notification(participant_id).await
    }
    async fn send_rejection_notification(
        &self,
        participant_id: String,
        reason: String,
    ) -> Result<(), String> {
        self.inner.send_rejection_notification(participant_id, reason).await
    }
}

// ─── Helper ──────────────────────────────────────────────────────────────────

fn verification_app(
    svc: Arc<dyn VerificationService>,
) -> impl actix_web::dev::ServiceFactory<
    actix_web::dev::ServiceRequest,
    Config = (),
    Response = actix_web::dev::ServiceResponse,
    Error = actix_web::Error,
    InitError = (),
> {
    App::new()
        .app_data(web::Data::new(svc.clone()))
        .route("/start", web::post().to(start_verification))
        .route("/status/{participant_id}", web::get().to(get_verification_status))
        .route("/pending", web::get().to(get_pending_reviews))
        .route("/document", web::post().to(submit_document))
        .route("/approve", web::post().to(approve_participant))
        .route("/reject", web::post().to(reject_participant))
        .route("/retry/{participant_id}", web::post().to(retry_verification))
}

async fn body_json(resp: actix_web::dev::ServiceResponse) -> Value {
    use actix_web::body::to_bytes;
    serde_json::from_slice(&to_bytes(resp.into_body()).await.unwrap()).unwrap()
}

// ─────────────────────────────────────────────────────────────────────────────
// start_verification — auth/validation paths
// ─────────────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn start_verification_with_valid_id_returns_200() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/start")
        .set_json(serde_json::json!({ "participant_id": "alice" }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["success"], true);
    assert_eq!(body["data"]["participant_id"], "alice");
}

#[actix_web::test]
async fn start_verification_with_empty_id_returns_422() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/start")
        .set_json(serde_json::json!({ "participant_id": "   " }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body = body_json(resp).await;
    assert_eq!(body["success"], false);
}

#[actix_web::test]
async fn start_verification_with_whitespace_only_id_fails_validation() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/start")
        .set_json(serde_json::json!({ "participant_id": "\t\n" }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ─────────────────────────────────────────────────────────────────────────────
// get_verification_status — happy and not-found paths
// ─────────────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn get_status_for_registered_participant_returns_200() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    // Register a participant first so the service has them.
    svc.start_verification("bob".to_string()).await.unwrap();

    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::get()
        .uri("/status/bob")
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["success"], true);
    assert_eq!(body["data"]["participant_id"], "bob");
}

#[actix_web::test]
async fn get_status_for_unknown_participant_returns_404() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::get()
        .uri("/status/does-not-exist")
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let body = body_json(resp).await;
    assert_eq!(body["success"], false);
}

#[actix_web::test]
async fn get_status_with_blank_path_segment_returns_422() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::get()
        .uri("/status/%20%20")
        .to_request();
    let resp = call_service(&app, req).await;
    // Whitespace-only path is sanitized to empty → validation error
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ─────────────────────────────────────────────────────────────────────────────
// get_pending_reviews
// ─────────────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn get_pending_reviews_returns_200_with_empty_list_initially() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::get().uri("/pending").to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["success"], true);
    assert!(
        body["data"].as_array().unwrap().is_empty(),
        "no pending reviews expected initially"
    );
}

#[actix_web::test]
async fn get_pending_reviews_includes_newly_started_verification() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    svc.start_verification("carol".to_string()).await.unwrap();

    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::get().uri("/pending").to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    let list = body["data"].as_array().unwrap();
    assert!(!list.is_empty(), "newly started verification should appear in pending reviews");
}

// ─────────────────────────────────────────────────────────────────────────────
// submit_document — validation paths
// ─────────────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn submit_document_with_invalid_scheme_returns_422() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/document")
        .set_json(serde_json::json!({
            "participant_id": "dave",
            "doc_type": "passport",
            "url": "ftp://example.org/doc.pdf"
        }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[actix_web::test]
async fn submit_document_with_blank_doc_type_returns_422() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/document")
        .set_json(serde_json::json!({
            "participant_id": "dave",
            "doc_type": "",
            "url": "https://example.org/doc.pdf"
        }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ─────────────────────────────────────────────────────────────────────────────
// approve_participant — validation and happy path
// ─────────────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn approve_participant_with_valid_input_returns_200() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    svc.start_verification("eve".to_string()).await.unwrap();

    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/approve")
        .set_json(serde_json::json!({
            "participant_id": "eve",
            "reviewer_id": "reviewer-1"
        }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["success"], true);
}

#[actix_web::test]
async fn approve_participant_with_blank_reviewer_returns_422() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/approve")
        .set_json(serde_json::json!({
            "participant_id": "frank",
            "reviewer_id": "   "
        }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[actix_web::test]
async fn approve_nonexistent_participant_returns_400() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/approve")
        .set_json(serde_json::json!({
            "participant_id": "ghost",
            "reviewer_id": "reviewer-1"
        }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ─────────────────────────────────────────────────────────────────────────────
// reject_participant — validation paths
// ─────────────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn reject_participant_missing_reason_returns_422() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/reject")
        .set_json(serde_json::json!({
            "participant_id": "grace",
            "reason": "",
            "reviewer_id": "reviewer-2"
        }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[actix_web::test]
async fn reject_participant_with_valid_input_returns_200() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    svc.start_verification("henry".to_string()).await.unwrap();

    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/reject")
        .set_json(serde_json::json!({
            "participant_id": "henry",
            "reason": "expired id",
            "reviewer_id": "reviewer-2"
        }))
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["success"], true);
}

// ─────────────────────────────────────────────────────────────────────────────
// retry_verification — path parameter validation
// ─────────────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn retry_verification_for_unknown_participant_returns_400() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/retry/nobody")
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[actix_web::test]
async fn retry_verification_for_registered_participant_returns_200() {
    let svc: Arc<dyn VerificationService> = Arc::new(StubVerificationService::new());
    svc.start_verification("ivan".to_string()).await.unwrap();

    let app = init_service(verification_app(svc)).await;
    let req = TestRequest::post()
        .uri("/retry/ivan")
        .to_request();
    let resp = call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    assert_eq!(body["success"], true);
    assert_eq!(body["data"]["retry_count"], 1);
}
