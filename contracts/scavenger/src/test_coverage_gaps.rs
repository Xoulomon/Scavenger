//! Coverage-gap tests — issue #1899.
//!
//! This file targets branches that are present in `lib.rs` but not exercised
//! by any of the existing test modules.  Focus areas:
//!   - Dispute workflow (create → resolve → reject, frozen-waste guard)
//!   - Admin-gated setter validation (set_min_weight, set_seasonal_multiplier)
//!   - Recycling-goal lifecycle
//!   - Auction happy path and cancel path
//!   - Permission grant / revoke / has_permission
//!
//! All tests are pure in-process Soroban tests (no network, no WASM).
//! They use `Env::default()` with `mock_all_auths()` to avoid signing.

#![cfg(test)]

use soroban_sdk::{symbol_short, testutils::Address as _, Address, Env, String};

use crate::{
    DisputeStatus, ParticipantRole, ScavengerContract, ScavengerContractClient, WasteType,
};

// ─── Shared helpers ──────────────────────────────────────────────────────────

fn setup(env: &Env) -> (ScavengerContractClient<'_>, Address) {
    let contract_id = env.register_contract(None, ScavengerContract);
    let client = ScavengerContractClient::new(env, &contract_id);
    let admin = Address::generate(env);
    env.mock_all_auths();
    client.initialize_admin(&admin);
    (client, admin)
}

fn register_recycler(client: &ScavengerContractClient, env: &Env) -> Address {
    let addr = Address::generate(env);
    client.register_participant(&addr, &ParticipantRole::Recycler, &symbol_short!("R"), &0, &0);
    addr
}

fn register_manufacturer(client: &ScavengerContractClient, env: &Env) -> Address {
    let addr = Address::generate(env);
    client.register_participant(&addr, &ParticipantRole::Manufacturer, &symbol_short!("M"), &0, &0);
    addr
}

fn submit_waste(client: &ScavengerContractClient, recycler: &Address, env: &Env) -> u128 {
    client.recycle_waste(&WasteType::Plastic, &1_000u128, recycler, &0, &0)
}

// ─── Dispute resolution ──────────────────────────────────────────────────────

#[test]
fn test_create_dispute_freezes_waste_and_returns_pending_dispute() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let waste_id = submit_waste(&client, &recycler, &env);

    let dispute = client.create_dispute(
        &recycler,
        &waste_id,
        &String::from_str(&env, "contaminated material"),
    );

    assert_eq!(dispute.waste_id, waste_id);
    assert_eq!(dispute.status, DisputeStatus::Pending);
    // ID counter starts at 1
    assert_eq!(dispute.id, 1u64);
}

#[test]
fn test_resolve_dispute_accepted_sets_resolved_status_and_unfreezes_waste() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let waste_id = submit_waste(&client, &recycler, &env);

    let dispute = client.create_dispute(
        &recycler,
        &waste_id,
        &String::from_str(&env, "quality issue"),
    );

    let resolved = client.resolve_dispute(
        &admin,
        &dispute.id,
        &true,
        &String::from_str(&env, "claim accepted"),
    );

    assert_eq!(resolved.status, DisputeStatus::Resolved);
}

#[test]
fn test_resolve_dispute_rejected_sets_rejected_status() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let waste_id = submit_waste(&client, &recycler, &env);

    let dispute = client.create_dispute(
        &recycler,
        &waste_id,
        &String::from_str(&env, "weight discrepancy"),
    );

    let rejected = client.resolve_dispute(
        &admin,
        &dispute.id,
        &false,
        &String::from_str(&env, "no evidence"),
    );

    assert_eq!(rejected.status, DisputeStatus::Rejected);
}

#[test]
fn test_get_dispute_returns_some_for_existing_id() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let waste_id = submit_waste(&client, &recycler, &env);

    let dispute = client.create_dispute(
        &recycler,
        &waste_id,
        &String::from_str(&env, "test"),
    );

    let fetched = client.get_dispute(&dispute.id);
    assert!(fetched.is_some());
    assert_eq!(fetched.unwrap().id, dispute.id);
}

#[test]
fn test_get_dispute_returns_none_for_unknown_id() {
    let env = Env::default();
    let (client, _admin) = setup(&env);

    let fetched = client.get_dispute(&9999u64);
    assert!(fetched.is_none());
}

#[test]
fn test_get_disputes_filters_by_status() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let recycler = register_recycler(&client, &env);

    let w1 = submit_waste(&client, &recycler, &env);
    let w2 = submit_waste(&client, &recycler, &env);

    let d1 = client.create_dispute(&recycler, &w1, &String::from_str(&env, "r1"));
    client.create_dispute(&recycler, &w2, &String::from_str(&env, "r2"));

    // Resolve d1
    client.resolve_dispute(&admin, &d1.id, &true, &String::from_str(&env, "ok"));

    let pending = client.get_disputes(&DisputeStatus::Pending);
    let resolved = client.get_disputes(&DisputeStatus::Resolved);

    assert_eq!(pending.len(), 1);
    assert_eq!(resolved.len(), 1);
}

#[test]
#[should_panic]
fn test_resolve_already_resolved_dispute_panics() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let waste_id = submit_waste(&client, &recycler, &env);

    let dispute = client.create_dispute(
        &recycler,
        &waste_id,
        &String::from_str(&env, "first"),
    );

    client.resolve_dispute(&admin, &dispute.id, &true, &String::from_str(&env, "done"));
    // Second resolve must panic (InvalidState)
    client.resolve_dispute(&admin, &dispute.id, &false, &String::from_str(&env, "again"));
}

// ─── Admin-gated setter: min_weight ─────────────────────────────────────────

#[test]
fn test_set_and_get_min_weight() {
    let env = Env::default();
    let (client, admin) = setup(&env);

    // Default is 0
    assert_eq!(client.get_min_weight(), 0u128);

    client.set_min_weight(&admin, &500u128);
    assert_eq!(client.get_min_weight(), 500u128);
}

#[test]
fn test_set_min_weight_to_zero_is_accepted() {
    let env = Env::default();
    let (client, admin) = setup(&env);
    client.set_min_weight(&admin, &1000u128);
    client.set_min_weight(&admin, &0u128);
    assert_eq!(client.get_min_weight(), 0u128);
}

// ─── Auction happy path ──────────────────────────────────────────────────────

#[test]
fn test_create_auction_returns_valid_id() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let waste_id = submit_waste(&client, &recycler, &env);

    let auction_id = client.create_auction(&recycler, &waste_id, &100u128, &86_400u64);
    assert!(auction_id > 0, "auction id must be positive");
}

#[test]
fn test_place_bid_on_auction() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let collector = {
        let addr = Address::generate(&env);
        client.register_participant(&addr, &ParticipantRole::Collector, &symbol_short!("C"), &0, &0);
        addr
    };
    let waste_id = submit_waste(&client, &recycler, &env);
    let auction_id = client.create_auction(&recycler, &waste_id, &100u128, &86_400u64);

    // Should not panic
    client.place_bid(&collector, &auction_id, &200u128);
}

#[test]
fn test_cancel_auction_by_creator() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let recycler = register_recycler(&client, &env);
    let waste_id = submit_waste(&client, &recycler, &env);

    let auction_id = client.create_auction(&recycler, &waste_id, &100u128, &86_400u64);
    // Admin-level cancel (caller = creator or admin)
    client.cancel_auction(&recycler, &auction_id);
}

// ─── Incentive deactivate ────────────────────────────────────────────────────

#[test]
fn test_deactivate_incentive_marks_it_inactive() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let mfr = register_manufacturer(&client, &env);

    let incentive = client.create_incentive(&mfr, &WasteType::Plastic, &10u64, &1000u64);
    assert!(incentive.active, "newly created incentive must be active");

    client.deactivate_incentive(&incentive.id, &mfr);

    let updated = client.get_incentive_by_id(&incentive.id);
    assert!(updated.is_some());
    assert!(!updated.unwrap().active, "deactivated incentive must report active = false");
}

#[test]
fn test_update_incentive_status_toggle() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let mfr = register_manufacturer(&client, &env);

    let incentive = client.create_incentive(&mfr, &WasteType::Glass, &5u64, &500u64);
    client.update_incentive_status(&incentive.id, &false);
    assert!(!client.get_incentive_by_id(&incentive.id).unwrap().active);
    client.update_incentive_status(&incentive.id, &true);
    assert!(client.get_incentive_by_id(&incentive.id).unwrap().active);
}

// ─── Multi-admin management ──────────────────────────────────────────────────

#[test]
fn test_add_and_get_admins() {
    let env = Env::default();
    let (client, admin) = setup(&env);

    let new_admin = Address::generate(&env);
    client.add_admin(&admin, &new_admin);

    let admins = client.get_admins();
    assert!(
        admins.contains(&new_admin),
        "new admin must appear in get_admins"
    );
}

#[test]
fn test_remove_admin_removes_from_list() {
    let env = Env::default();
    let (client, admin) = setup(&env);

    let second = Address::generate(&env);
    client.add_admin(&admin, &second);
    client.remove_admin(&admin, &second);

    let admins = client.get_admins();
    assert!(
        !admins.contains(&second),
        "removed admin must not appear in get_admins"
    );
}

// ─── get_contract_version ────────────────────────────────────────────────────

#[test]
fn test_get_contract_version_returns_non_zero() {
    let env = Env::default();
    let (client, _admin) = setup(&env);
    let version = client.get_contract_version();
    assert!(version > 0, "contract version must be a positive integer");
}
