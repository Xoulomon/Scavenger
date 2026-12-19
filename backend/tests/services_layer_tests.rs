//! Unit tests for the backend services layer — issue #1897.
//!
//! Each service is exercised via its public trait and a hand-rolled mock
//! repository, covering success paths, error branches, and state transitions.
//! The pattern mirrors the existing `MockVerificationRepository` in
//! `services/verification.rs` and `verification_repository.rs`.
//!
//! No `mockall` macro is used: hand-rolled mocks are already the established
//! convention in this codebase and require no additional dev-dependency.

// ─────────────────────────────────────────────────────────────────────────────
// Export service — ExportController + InMemoryExportRepository
// ─────────────────────────────────────────────────────────────────────────────

mod export_service {
    use scavenger_backend::services::export::{
        ExportController, ExportData, ExportError, ExportFormat, ExportHistoryEntry,
        ExportRepository, InMemoryExportRepository, ScheduledExport,
    };
    use std::sync::Arc;

    fn sample_data() -> Vec<ExportData> {
        vec![
            ExportData {
                id: "w-001".to_string(),
                waste_type: "plastic".to_string(),
                weight: 100,
                status: "pending".to_string(),
                created_at: "2024-01-01T00:00:00Z".to_string(),
            },
            ExportData {
                id: "w-002".to_string(),
                waste_type: "metal".to_string(),
                weight: 200,
                status: "approved".to_string(),
                created_at: "2024-01-02T00:00:00Z".to_string(),
            },
        ]
    }

    fn controller() -> ExportController {
        ExportController::new(Arc::new(InMemoryExportRepository::new()))
    }

    // ── Happy paths ───────────────────────────────────────────────────────────

    #[test]
    fn export_csv_returns_non_empty_bytes() {
        let ctrl = controller();
        let bytes = ctrl
            .export_data(ExportFormat::CSV, sample_data(), false)
            .expect("CSV export must succeed");
        assert!(!bytes.is_empty());
        let text = String::from_utf8(bytes).expect("CSV should be valid UTF-8");
        assert!(text.contains("w-001"), "CSV must contain the first record id");
    }

    #[test]
    fn export_json_returns_non_empty_bytes() {
        let ctrl = controller();
        let bytes = ctrl
            .export_data(ExportFormat::JSON, sample_data(), false)
            .expect("JSON export must succeed");
        let text = String::from_utf8(bytes).expect("JSON should be valid UTF-8");
        assert!(text.contains("w-001"));
        assert!(text.contains("plastic"));
    }

    #[test]
    fn export_with_anonymize_hides_original_ids() {
        let ctrl = controller();
        let bytes = ctrl
            .export_data(ExportFormat::JSON, sample_data(), true)
            .expect("anonymized JSON export must succeed");
        let text = String::from_utf8(bytes).unwrap();
        assert!(
            !text.contains("w-001"),
            "original id must not appear in anonymized output"
        );
    }

    #[test]
    fn export_and_record_persists_to_history() {
        let repo = Arc::new(InMemoryExportRepository::new());
        let ctrl = ExportController::new(repo.clone());

        let entry = ctrl
            .export_and_record(
                ExportFormat::CSV,
                "waste",
                sample_data(),
                false,
                Some("user-001".to_string()),
            )
            .expect("export_and_record must succeed");

        assert_eq!(entry.status, "completed");
        assert_eq!(entry.data_type, "waste");
        assert_eq!(entry.record_count, Some(2));
        assert!(!entry.anonymized);

        let history = ctrl.get_history().expect("history must be readable");
        assert_eq!(history.len(), 1, "one history entry should be stored");
        assert_eq!(history[0].id, entry.id);
    }

    #[test]
    fn get_history_returns_empty_on_new_repository() {
        let ctrl = controller();
        let history = ctrl.get_history().expect("listing history must not fail");
        assert!(history.is_empty());
    }

    #[test]
    fn schedule_and_list_exports() {
        let ctrl = controller();
        let scheduled = ScheduledExport {
            id: "sched-001".to_string(),
            format: "csv".to_string(),
            data_type: "waste".to_string(),
            schedule: "0 0 * * *".to_string(),
            recipients: vec!["admin@example.com".to_string()],
            anonymize: false,
            enabled: true,
            last_run: None,
            next_run: None,
            created_at: chrono::Utc::now(),
        };

        ctrl.schedule_export(scheduled).expect("schedule_export must succeed");
        let list = ctrl
            .get_scheduled_exports()
            .expect("listing scheduled exports must not fail");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "sched-001");
    }

    #[test]
    fn cancel_scheduled_export_removes_it() {
        let ctrl = controller();
        let scheduled = ScheduledExport {
            id: "sched-002".to_string(),
            format: "json".to_string(),
            data_type: "participants".to_string(),
            schedule: "0 1 * * *".to_string(),
            recipients: vec![],
            anonymize: true,
            enabled: true,
            last_run: None,
            next_run: None,
            created_at: chrono::Utc::now(),
        };

        ctrl.schedule_export(scheduled).unwrap();
        let removed = ctrl
            .cancel_scheduled_export("sched-002")
            .expect("cancel must succeed");
        assert!(removed, "cancel should return true when item existed");

        let list = ctrl.get_scheduled_exports().unwrap();
        assert!(list.is_empty(), "scheduled list should be empty after cancellation");
    }

    #[test]
    fn cancel_nonexistent_scheduled_export_returns_false() {
        let ctrl = controller();
        let removed = ctrl
            .cancel_scheduled_export("does-not-exist")
            .expect("cancel of unknown id must not error");
        assert!(!removed, "cancel should return false for unknown id");
    }

    // ── Error branches ────────────────────────────────────────────────────────

    /// A repository that always fails writes so we can exercise the error path.
    struct FailingExportRepository;

    impl ExportRepository for FailingExportRepository {
        fn save_history(&self, _entry: ExportHistoryEntry) -> Result<(), ExportError> {
            Err(ExportError::SerializationError("disk full".to_string()))
        }
        fn list_history(&self) -> Result<Vec<ExportHistoryEntry>, ExportError> {
            Err(ExportError::SerializationError("disk full".to_string()))
        }
        fn save_scheduled(&self, _scheduled: ScheduledExport) -> Result<(), ExportError> {
            Err(ExportError::SerializationError("disk full".to_string()))
        }
        fn list_scheduled(&self) -> Result<Vec<ScheduledExport>, ExportError> {
            Err(ExportError::SerializationError("disk full".to_string()))
        }
        fn delete_scheduled(&self, _id: &str) -> Result<bool, ExportError> {
            Err(ExportError::SerializationError("disk full".to_string()))
        }
    }

    #[test]
    fn export_and_record_propagates_repository_error() {
        let ctrl = ExportController::new(Arc::new(FailingExportRepository));
        let result = ctrl.export_and_record(ExportFormat::CSV, "waste", sample_data(), false, None);
        assert!(result.is_err(), "must propagate repository save error");
    }

    #[test]
    fn get_history_propagates_repository_error() {
        let ctrl = ExportController::new(Arc::new(FailingExportRepository));
        assert!(ctrl.get_history().is_err());
    }

    #[test]
    fn schedule_export_propagates_repository_error() {
        let ctrl = ExportController::new(Arc::new(FailingExportRepository));
        let scheduled = ScheduledExport {
            id: "s".to_string(),
            format: "csv".to_string(),
            data_type: "waste".to_string(),
            schedule: "daily".to_string(),
            recipients: vec![],
            anonymize: false,
            enabled: true,
            last_run: None,
            next_run: None,
            created_at: chrono::Utc::now(),
        };
        assert!(ctrl.schedule_export(scheduled).is_err());
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Archival service — ArchivalService with mock storage / contract
// ─────────────────────────────────────────────────────────────────────────────

mod archival_service {
    use scavenger_backend::services::archival::{
        ArchivalService, ArchiveQuery, ArchiveRecord, ArchiveStatus, InMemoryArchivalRepository,
        InMemoryArchivalStorage, InMemoryContractState, StorageTier,
    };
    use std::sync::Arc;

    fn default_record(id: &str) -> ArchiveRecord {
        ArchiveRecord {
            id: id.to_string(),
            payload: vec![1, 2, 3],
            tier: StorageTier::Cold,
        }
    }

    fn make_service() -> ArchivalService {
        ArchivalService::with_repository(
            Arc::new(InMemoryArchivalStorage::default()),
            Arc::new(InMemoryContractState::new()),
            Arc::new(InMemoryArchivalRepository::new()),
        )
    }

    // ── Happy paths ───────────────────────────────────────────────────────────

    #[test]
    fn fresh_service_has_zero_stats() {
        let service = make_service();
        let stats = service.stats();
        assert_eq!(stats.archived, 0);
        assert_eq!(stats.failed, 0);
        assert_eq!(stats.rolled_back, 0);
    }

    #[test]
    fn archive_record_succeeds_and_increments_stats() {
        let service = make_service();
        let record = default_record("rec-001");
        let result = service.archive_record(&record);
        assert!(result.is_ok(), "archive_record must succeed");
        assert_eq!(result.unwrap(), ArchiveStatus::Completed);
        assert_eq!(service.stats().archived, 1);
    }

    #[test]
    fn archiving_same_record_twice_is_idempotent() {
        let service = make_service();
        let record = default_record("rec-idempotent");
        service.archive_record(&record).unwrap();
        // Second call must not increment archived again.
        let result = service.archive_record(&record);
        assert_eq!(result.unwrap(), ArchiveStatus::Completed);
        assert_eq!(service.stats().archived, 1, "idempotent re-archive must not increment stats");
    }

    #[test]
    fn archive_batch_via_archive_method_completes() {
        let service = make_service();
        let records = vec![default_record("r-1"), default_record("r-2")];
        let job = service.archive("job-batch", &records);
        assert_eq!(job.id, "job-batch");
        assert_eq!(job.status, ArchiveStatus::Completed);
        assert_eq!(service.stats().archived, 2);
    }

    #[test]
    fn get_job_returns_none_for_unknown_id() {
        let service = make_service();
        let result = service.get_job("unknown").expect("get_job must not error");
        assert!(result.is_none());
    }

    #[test]
    fn create_job_with_preloaded_records_succeeds() {
        let records = vec![default_record("r-preloaded")];
        let repo = Arc::new(InMemoryArchivalRepository::with_records(records));
        let service = ArchivalService::with_repository(
            Arc::new(InMemoryArchivalStorage::default()),
            Arc::new(InMemoryContractState::new()),
            repo,
        );
        let query = ArchiveQuery {
            older_than_days: 0,
            tier: StorageTier::Cold,
        };
        let job = service.create_job("job-001", &query).expect("create_job must succeed");
        assert_eq!(job.id, "job-001");
        assert_eq!(job.status, ArchiveStatus::Completed);
        // Now retrievable
        let fetched = service.get_job("job-001").unwrap();
        assert!(fetched.is_some());
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Verification service — additional mock-repository error branches
// ─────────────────────────────────────────────────────────────────────────────

mod verification_service_errors {
    use async_trait::async_trait;
    use scavenger_backend::services::verification::{
        DefaultVerificationService, Document, InMemoryVerificationRepository,
        ParticipantVerification, VerificationRepository, VerificationService,
        MAX_VERIFICATION_RETRIES,
    };
    use std::sync::Arc;

    /// A repository that always returns `Err` from every method.
    struct AlwaysFailRepository;

    #[async_trait]
    impl VerificationRepository for AlwaysFailRepository {
        async fn get(&self, _participant_id: &str) -> Result<Option<ParticipantVerification>, String> {
            Err("storage unavailable".to_string())
        }
        async fn save(&self, _verification: ParticipantVerification) -> Result<(), String> {
            Err("storage unavailable".to_string())
        }
        async fn list(&self) -> Result<Vec<ParticipantVerification>, String> {
            Err("storage unavailable".to_string())
        }
        async fn find_document(&self, _doc_id: &str) -> Result<Option<Document>, String> {
            Err("storage unavailable".to_string())
        }
        async fn update_document(&self, _doc: Document) -> Result<(), String> {
            Err("storage unavailable".to_string())
        }
    }

    fn failing_service() -> DefaultVerificationService {
        DefaultVerificationService::with_repository(Arc::new(AlwaysFailRepository))
    }

    #[tokio::test]
    async fn start_verification_propagates_save_error() {
        let result = failing_service().start_verification("p".to_string()).await;
        assert!(result.is_err(), "must propagate repository save error");
        assert!(result.unwrap_err().contains("storage unavailable"));
    }

    #[tokio::test]
    async fn get_pending_reviews_propagates_list_error() {
        let result = failing_service().get_pending_reviews().await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn verify_document_propagates_find_error() {
        let result = failing_service().verify_document("doc-1".to_string()).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn retry_exceeding_max_returns_error() {
        let repo = Arc::new(InMemoryVerificationRepository::new());
        let svc = DefaultVerificationService::with_repository(repo);
        svc.start_verification("exhausted".to_string()).await.unwrap();

        for _ in 0..MAX_VERIFICATION_RETRIES {
            svc.retry_verification("exhausted".to_string()).await.unwrap();
        }

        let result = svc.retry_verification("exhausted".to_string()).await;
        assert!(
            result.is_err(),
            "retry after MAX_VERIFICATION_RETRIES must return Err"
        );
    }

    #[tokio::test]
    async fn submit_document_for_unknown_participant_errors() {
        let svc = DefaultVerificationService::with_repository(Arc::new(InMemoryVerificationRepository::new()));
        let result = svc
            .submit_document("ghost".to_string(), "passport".to_string(), "https://x.com/d".to_string())
            .await;
        assert!(result.is_err(), "submit_document must Err for unknown participant");
    }

    #[tokio::test]
    async fn reject_participant_stores_reason_and_reviewer() {
        let repo = Arc::new(InMemoryVerificationRepository::new());
        let svc = DefaultVerificationService::with_repository(repo);
        svc.start_verification("reject-me".to_string()).await.unwrap();
        svc.reject_participant(
            "reject-me".to_string(),
            "expired documents".to_string(),
            "reviewer-x".to_string(),
        )
        .await
        .unwrap();
        let v = svc.get_verification_status("reject-me".to_string()).await.unwrap();
        assert_eq!(v.notes.as_deref(), Some("expired documents"));
        assert_eq!(v.reviewed_by.as_deref(), Some("reviewer-x"));
    }
}
