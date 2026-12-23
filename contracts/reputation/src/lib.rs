#![no_std]
//! OpenAjo `reputation` — permanent cross-circle history per address.
//!
//! Authorized reporter contracts (the `circle` contract) record completions
//! and defaults, each tagged with the reporting circle's id as `context`.
//! Anyone can read. Deposits price default within one circle; this contract is
//! what makes repeat defaulting visible across circles.
//!
//! Records use the long TTL window and every read refreshes it, but Soroban can
//! still archive an entry nobody touches for ~175 days. Archived history is
//! retained by the network, not deleted: a client restores the `RepV2(member)`
//! ledger entry before reading. See `docs/design/reputation.md`.

mod errors;
mod events;
mod types;

use errors::Error;
use soroban_sdk::xdr::ToXdr;
use soroban_sdk::{
    contract, contractimpl, panic_with_error, token, Address, Bytes, BytesN, Env, Executable,
    String, Vec,
};
use ttl_helpers::{extend_instance, extend_persistent, extend_persistent_long};
use types::{
    AttestationPayload, DataKey, Reputation, ReputationAttestation, ReputationTier, ReputationV1,
    TierThresholds,
};

/// Maximum number of members accepted by `get_reputations`.
const MAX_BATCH: u32 = 50;

/// Basis points in a whole (100 %): the divisor for every basis-point value
/// here, the full history retention and the best possible score.
pub const BPS_DENOMINATOR: u32 = 10_000;

/// `BPS_DENOMINATOR` widened once for the `u64` weight arithmetic.
const BPS: u64 = BPS_DENOMINATOR as u64;
const DEFAULT_ATTESTATION_TTL_SECS: u64 = 86_400;
const DEFAULT_SILVER_THRESHOLD: u32 = 7_000;
const DEFAULT_GOLD_THRESHOLD: u32 = 9_000;

#[contract]
pub struct ReputationContract;

#[contractimpl]
impl ReputationContract {
    /// Callable once by anyone; sets the admin who manages reporters.
    pub fn initialize(env: Env, admin: Address) {
        if env.storage().instance().has(&DataKey::Admin) {
            panic_with_error!(&env, Error::AlreadyInitialized);
        }

        env.storage().instance().set(&DataKey::Admin, &admin);
        extend_instance(&env);
        events::init(&env, &admin);
    }

    fn tier_thresholds(env: &Env) -> TierThresholds {
        env.storage()
            .instance()
            .get(&DataKey::TierThresholds)
            .unwrap_or(TierThresholds {
                silver: DEFAULT_SILVER_THRESHOLD,
                gold: DEFAULT_GOLD_THRESHOLD,
            })
    }

    fn tier_for_score(thresholds: TierThresholds, score: u32) -> ReputationTier {
        if score >= thresholds.gold {
            ReputationTier::Gold
        } else if score >= thresholds.silver {
            ReputationTier::Silver
        } else {
            ReputationTier::Bronze
        }
    }

    fn refresh_tier_for_member(env: &Env, member: &Address) -> ReputationTier {
        let score = Self::score(env.clone(), member.clone());
        let current = Self::tier_for_score(Self::tier_thresholds(env), score);
        let key = DataKey::MemberTier(member.clone());
        let previous = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or(ReputationTier::Bronze);
        if previous != current {
            events::tier_changed(env, member, &previous, &current, score);
        }
        env.storage().persistent().set(&key, &current);
        Self::extend_record(env, &key);
        current
    }

    /// Admin only: allow or revoke a contract address as an outcome reporter.
    ///
    /// `reporter` must be a contract address (Wasm or Stellar Asset Contract),
    /// not a plain account address. Reporters are trusted intermediaries; only
    /// contracts can invoke the report functions and provide the required auth.
    pub fn set_reporter(env: Env, admin: Address, reporter: Address, allowed: bool) {
        admin.require_auth();
        let stored: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| panic_with_error!(&env, Error::NotInitialized));
        if stored != admin {
            panic_with_error!(&env, Error::NotAdmin);
        }
        // Reject plain Stellar account addresses — they cannot invoke contracts.
        if matches!(reporter.executable(), Some(Executable::Account)) {
            panic_with_error!(&env, Error::NotContractAddress);
        }
        let key = DataKey::Reporter(reporter.clone());
        env.storage().persistent().set(&key, &allowed);
        extend_persistent(&env, &key);
        events::reporter_set(&env, &reporter, allowed);
    }

    /// Admin only: set the TTL (in ledgers) applied to reputation records when
    /// they are written and whenever a read refreshes them.
    ///
    /// Before this is set, records use the default long TTL window
    /// ([`LONG_TTL_EXTEND`](ttl_helpers::LONG_TTL_EXTEND), ~175 days). A smaller
    /// value lets history expire sooner; `u32::MAX` keeps records as long as
    /// the network allows (it clamps to the maximum entry TTL). The value
    /// applies only to records written or read after this call.
    pub fn set_record_ttl(env: Env, record_ttl_ledgers: u32) {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| panic_with_error!(&env, Error::NotInitialized));
        admin.require_auth();
        env.storage()
            .instance()
            .set(&DataKey::RecordTtl, &record_ttl_ledgers);
        extend_instance(&env);
        events::record_ttl_set(&env, record_ttl_ledgers);
    }

    /// Anyone: the configured record TTL in ledgers, or `None` when records use
    /// the default long TTL window.
    pub fn get_record_ttl(env: Env) -> Option<u32> {
        env.storage().instance().get(&DataKey::RecordTtl)
    }

    /// Admin only: configure the Ed25519 public key for an external attestation
    /// signer. The corresponding private key must remain off-chain.
    pub fn set_attestor_key(env: Env, key: BytesN<32>) {
        Self::get_admin(env.clone()).require_auth();
        env.storage().instance().set(&DataKey::AttestorKey, &key);
        extend_instance(&env);
    }

    /// Admin only: set the lifetime of new attestations in seconds.
    pub fn set_attestation_ttl(env: Env, ttl_secs: u64) {
        Self::get_admin(env.clone()).require_auth();
        if ttl_secs == 0 {
            panic_with_error!(&env, Error::InvalidAttestationTtl);
        }
        env.storage()
            .instance()
            .set(&DataKey::AttestationTtl, &ttl_secs);
        extend_instance(&env);
    }

    /// Anyone: get the canonical payload that the configured signer must sign.
    ///
    /// `issued_at` must be current or in the past, and the payload must still
    /// be within its validity window when this method is called.
    pub fn attestation_payload(env: Env, member: Address, issued_at: u64) -> AttestationPayload {
        let payload = Self::build_attestation_payload(&env, member, issued_at);
        if let Err(error) = Self::validate_attestation_window(&env, &payload) {
            panic_with_error!(&env, error);
        }
        payload
    }

    /// Anyone: verify an external signature and package it as an attestation.
    ///
    /// The signature is over the XDR serialization of `payload`, as returned
    /// by `attestation_payload`. A contract can call `verify_attestation`
    /// before trusting the score.
    pub fn issue_attestation(
        env: Env,
        payload: AttestationPayload,
        signature: BytesN<64>,
    ) -> ReputationAttestation {
        if let Err(error) = Self::validate_attestation_window(&env, &payload) {
            panic_with_error!(&env, error);
        }
        let key = Self::attestor_key(&env);
        let current_score = Self::score(env.clone(), payload.member.clone());
        if payload.contract != env.current_contract_address() || payload.score != current_score {
            panic_with_error!(&env, Error::InvalidAttestation);
        }
        env.crypto()
            .ed25519_verify(&key, &payload.clone().to_xdr(&env), &signature);
        ReputationAttestation { payload, signature }
    }

    /// Anyone: validate an attestation's domain, expiry and Ed25519 signature.
    ///
    /// Invalid or expired payload fields return `false`; an invalid
    /// cryptographic signature aborts verification.
    pub fn verify_attestation(env: Env, attestation: ReputationAttestation) -> bool {
        let payload = &attestation.payload;
        let now = env.ledger().timestamp();
        if payload.contract != env.current_contract_address()
            || payload.score > BPS_DENOMINATOR
            || payload.issued_at > now
            || payload.expires_at <= now
            || payload.expires_at <= payload.issued_at
        {
            return false;
        }
        let key = Self::attestor_key(&env);
        env.crypto()
            .ed25519_verify(&key, &payload.to_xdr(&env), &attestation.signature);
        true
    }

    /// Authorized reporters only: record a cleanly completed circle.
    /// `context` is the reporting circle's id (0 when a reporter has none).
    pub fn report_completion(env: Env, reporter: Address, member: Address, context: u64) {
        Self::authorize_reporter(&env, &reporter);
        let mut rep = Self::get_reputation(env.clone(), member.clone());
        Self::weight(&env, &member, &rep, true);
        rep.completed += 1;
        rep.last_completed_at = Some(env.ledger().timestamp());
        Self::write_rep(&env, &member, &rep);
        Self::refresh_tier_for_member(&env, &member);
        events::completion(&env, &member, context);
    }

    /// Authorized reporters only: record a default.
    /// `context` is the reporting circle's id (0 when a reporter has none).
    pub fn report_default(env: Env, reporter: Address, member: Address, context: u64) {
        Self::authorize_reporter(&env, &reporter);
        let mut rep = Self::get_reputation(env.clone(), member.clone());
        Self::weight(&env, &member, &rep, false);
        rep.defaulted += 1;
        rep.last_defaulted_at = Some(env.ledger().timestamp());
        Self::write_rep(&env, &member, &rep);
        Self::slash(&env, &member);
        Self::refresh_tier_for_member(&env, &member);
        events::defaulted(&env, &member, context);
    }

    /// Authorized reporter only: record that `member` shared one circle with
    /// every address in `co_members`. Repeated reports for the same reporter,
    /// circle context and pair are ignored.
    pub fn record_co_memberships(
        env: Env,
        reporter: Address,
        member: Address,
        co_members: Vec<Address>,
        context: u64,
    ) {
        Self::authorize_reporter(&env, &reporter);
        for co_member in co_members.iter() {
            if member == co_member {
                panic_with_error!(&env, Error::SameCoMember);
            }
            let seen = DataKey::ReportedCoMembership(
                reporter.clone(),
                context,
                member.clone(),
                co_member.clone(),
            );
            if env.storage().persistent().has(&seen) {
                extend_persistent_long(&env, &seen);
                continue;
            }
            let reverse = DataKey::ReportedCoMembership(
                reporter.clone(),
                context,
                co_member.clone(),
                member.clone(),
            );
            env.storage().persistent().set(&seen, &true);
            extend_persistent_long(&env, &seen);
            env.storage().persistent().set(&reverse, &true);
            extend_persistent_long(&env, &reverse);
            Self::record_co_member(&env, &member, &co_member);
            Self::record_co_member(&env, &co_member, &member);
        }
    }

    /// Admin only: overwrite a member's counters to correct a reporting error.
    ///
    /// `reason_hash` is an arbitrary bytes payload (e.g. SHA-256 of an
    /// off-chain justification document). The before/after state is emitted in
    /// the event so the correction is auditable on-chain.
    pub fn correct(env: Env, member: Address, completed: u32, defaulted: u32, reason_hash: Bytes) {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| panic_with_error!(&env, Error::NotInitialized));
        admin.require_auth();
        let before = Self::get_reputation(env.clone(), member.clone());
        let after = Reputation {
            completed,
            defaulted,
            last_completed_at: before.last_completed_at,
            last_defaulted_at: before.last_defaulted_at,
        };
        env.storage()
            .persistent()
            .remove(&DataKey::Weighted(member.clone()));
        Self::write_rep(&env, &member, &after);
        Self::refresh_tier_for_member(&env, &member);
        events::correction(&env, &member, &before, &after, &reason_hash);
    }

    /// Admin: retain this many basis points of earlier outcomes per report.
    /// A missing setting preserves the original equal-weight calculation.
    pub fn set_decay(env: Env, retained_bps: u32) {
        Self::get_admin(env.clone()).require_auth();
        if retained_bps > BPS_DENOMINATOR {
            panic_with_error!(&env, Error::InvalidDecay);
        }
        env.storage().instance().set(&DataKey::Decay, &retained_bps);
        extend_instance(&env);
    }

    /// Anyone: current history retention in basis points.
    pub fn decay(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::Decay)
            .unwrap_or(BPS_DENOMINATOR)
    }

    /// Admin only: configure the minimum scores for Silver and Gold.
    pub fn set_tier_thresholds(env: Env, silver: u32, gold: u32) {
        Self::get_admin(env.clone()).require_auth();
        if silver >= gold || gold > BPS_DENOMINATOR {
            panic_with_error!(&env, Error::InvalidTierThresholds);
        }
        env.storage()
            .instance()
            .set(&DataKey::TierThresholds, &TierThresholds { silver, gold });
        extend_instance(&env);
        events::tier_thresholds_set(&env, silver, gold);
    }

    /// Anyone: the current score thresholds, defaulting to 7,000/9,000 bps.
    pub fn get_tier_thresholds(env: Env) -> TierThresholds {
        Self::tier_thresholds(&env)
    }

    /// Anyone: the member's current reputation tier.
    pub fn get_tier(env: Env, member: Address) -> ReputationTier {
        Self::tier_for_score(Self::tier_thresholds(&env), Self::score(env, member))
    }

    /// Anyone: persist a tier change caused by a threshold update and emit its
    /// event. Score-changing contract calls also refresh tiers automatically.
    pub fn refresh_tier(env: Env, member: Address) -> ReputationTier {
        Self::refresh_tier_for_member(&env, &member)
    }

    fn weights(env: &Env, member: &Address, rep: &Reputation) -> (u64, u64) {
        let key = DataKey::Weighted(member.clone());
        if let Some(pair) = env.storage().persistent().get(&key) {
            Self::extend_record(env, &key);
            pair
        } else {
            (
                u64::from(rep.completed) * BPS,
                u64::from(rep.defaulted) * BPS,
            )
        }
    }

    fn weight(env: &Env, member: &Address, rep: &Reputation, good: bool) {
        let factor = u64::from(Self::decay(env.clone()));
        let key = DataKey::Weighted(member.clone());
        if factor == BPS && !env.storage().persistent().has(&key) {
            return;
        }
        let (yes, no) = Self::weights(env, member, rep);
        let pair = (
            yes * factor / BPS + u64::from(good) * BPS,
            no * factor / BPS + u64::from(!good) * BPS,
        );
        env.storage().persistent().set(&key, &pair);
        Self::extend_record(env, &key);
    }

    /// Admin: permanently choose the trusted token, slash recipient and
    /// number of smallest units per percentage point.
    pub fn configure_staking(env: Env, asset: Address, treasury: Address, unit: i128) {
        Self::get_admin(env.clone()).require_auth();
        if unit <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }
        if env.storage().instance().has(&DataKey::StakeConfig) {
            panic_with_error!(&env, Error::StakeConfigured);
        }
        env.storage()
            .instance()
            .set(&DataKey::StakeConfig, &(asset, treasury, unit));
        extend_instance(&env);
    }

    fn config(env: &Env) -> (Address, Address, i128) {
        env.storage()
            .instance()
            .get(&DataKey::StakeConfig)
            .unwrap_or_else(|| panic_with_error!(env, Error::StakingDisabled))
    }

    fn attestor_key(env: &Env) -> BytesN<32> {
        env.storage()
            .instance()
            .get(&DataKey::AttestorKey)
            .unwrap_or_else(|| panic_with_error!(env, Error::AttestorKeyNotSet))
    }

    fn record_co_member(env: &Env, member: &Address, co_member: &Address) {
        let pair_key = DataKey::SharedCircles(member.clone(), co_member.clone());
        let shared: u32 = env.storage().persistent().get(&pair_key).unwrap_or(0);
        let next_shared = shared
            .checked_add(1)
            .unwrap_or_else(|| panic_with_error!(env, Error::SocialGraphOverflow));
        env.storage().persistent().set(&pair_key, &next_shared);
        extend_persistent_long(env, &pair_key);

        let index_key = DataKey::CoMemberIndex(member.clone(), co_member.clone());
        if !env.storage().persistent().has(&index_key) {
            let count_key = DataKey::CoMemberCount(member.clone());
            let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
            let next_count = count
                .checked_add(1)
                .unwrap_or_else(|| panic_with_error!(env, Error::SocialGraphOverflow));
            let at_key = DataKey::CoMemberAt(member.clone(), count);
            env.storage().persistent().set(&at_key, co_member);
            extend_persistent_long(env, &at_key);
            env.storage().persistent().set(&count_key, &next_count);
            extend_persistent_long(env, &count_key);
            env.storage().persistent().set(&index_key, &true);
            extend_persistent_long(env, &index_key);
        } else {
            extend_persistent_long(env, &index_key);
        }
    }

    fn build_attestation_payload(env: &Env, member: Address, issued_at: u64) -> AttestationPayload {
        let ttl = env
            .storage()
            .instance()
            .get(&DataKey::AttestationTtl)
            .unwrap_or(DEFAULT_ATTESTATION_TTL_SECS);
        let expires_at = issued_at
            .checked_add(ttl)
            .unwrap_or_else(|| panic_with_error!(env, Error::InvalidAttestation));
        AttestationPayload {
            contract: env.current_contract_address(),
            score: Self::score(env.clone(), member.clone()),
            member,
            issued_at,
            expires_at,
        }
    }

    fn validate_attestation_window(env: &Env, payload: &AttestationPayload) -> Result<(), Error> {
        let now = env.ledger().timestamp();
        let ttl = env
            .storage()
            .instance()
            .get(&DataKey::AttestationTtl)
            .unwrap_or(DEFAULT_ATTESTATION_TTL_SECS);
        if payload.issued_at > now
            || payload.expires_at != payload.issued_at.checked_add(ttl).unwrap_or(u64::MAX)
        {
            return Err(Error::InvalidAttestation);
        }
        if now >= payload.expires_at {
            return Err(Error::AttestationExpired);
        }
        Ok(())
    }

    fn position(env: &Env, member: &Address) -> (i128, u64) {
        let key = DataKey::Stake(member.clone());
        if let Some(value) = env.storage().persistent().get(&key) {
            extend_persistent_long(env, &key);
            value
        } else {
            (0, 0)
        }
    }

    fn save_stake(env: &Env, member: &Address, amount: i128, unlock: u64) {
        let key = DataKey::Stake(member.clone());
        if amount == 0 {
            env.storage().persistent().remove(&key);
        } else {
            env.storage().persistent().set(&key, &(amount, unlock));
            extend_persistent_long(env, &key);
        }
        extend_instance(env);
    }

    /// Member only: deposit tokens and restart the seven-day lock.
    pub fn stake(env: Env, member: Address, amount: i128) {
        member.require_auth();
        if amount <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }
        let (asset, _, _) = Self::config(&env);
        let total = Self::position(&env, &member)
            .0
            .checked_add(amount)
            .unwrap_or_else(|| panic_with_error!(&env, Error::InvalidAmount));
        Self::save_stake(
            &env,
            &member,
            total,
            env.ledger().timestamp().saturating_add(604_800),
        );
        token::Client::new(&env, &asset).transfer(&member, env.current_contract_address(), &amount);
        Self::refresh_tier_for_member(&env, &member);
    }

    /// Member only: withdraw up to the remaining balance after the lock.
    pub fn unstake(env: Env, member: Address, amount: i128) {
        member.require_auth();
        let (balance, unlock) = Self::position(&env, &member);
        if amount <= 0 || amount > balance {
            panic_with_error!(&env, Error::InvalidAmount);
        }
        if env.ledger().timestamp() < unlock {
            panic_with_error!(&env, Error::StakeLocked);
        }
        let (asset, _, _) = Self::config(&env);
        Self::save_stake(&env, &member, balance - amount, unlock);
        token::Client::new(&env, &asset).transfer(
            &env.current_contract_address(),
            &member,
            &amount,
        );
        Self::refresh_tier_for_member(&env, &member);
    }

    fn slash(env: &Env, member: &Address) {
        let (balance, unlock) = Self::position(env, member);
        if balance == 0 {
            return;
        }
        let (asset, treasury, _) = Self::config(env);
        let penalty = 1 + (balance - 1) / 10;
        Self::save_stake(env, member, balance - penalty, unlock);
        token::Client::new(env, &asset).transfer(
            &env.current_contract_address(),
            &treasury,
            &penalty,
        );
    }

    /// Anyone: history, stake in smallest units, and Unix unlock timestamp.
    /// The existing get_reputation ABI remains unchanged for circle clients.
    pub fn reputation_view(env: Env, member: Address) -> (Reputation, i128, u64) {
        let (balance, unlock) = Self::position(&env, &member);
        (Self::get_reputation(env, member), balance, unlock)
    }

    /// Anyone: weighted success rate plus at most 1,000 stake basis points.
    pub fn score(env: Env, member: Address) -> u32 {
        let (rep, balance, _) = Self::reputation_view(env.clone(), member.clone());
        let (yes, no) = Self::weights(&env, &member, &rep);
        let base = (yes * BPS).checked_div(yes + no).unwrap_or(0) as u32;
        let boost = if balance > 0 {
            (balance / Self::config(&env).2).min(10) as u32 * 100
        } else {
            0
        };
        (base + boost).min(BPS_DENOMINATOR)
    }

    /// Anyone: circle join score in whole percentage points, rounded down.
    pub fn get_score(env: Env, member: Address) -> u32 {
        Self::score(env, member) / 100
    }

    /// Anyone: a member's cross-circle history; zeroes if unknown.
    ///
    /// A read of an existing record also refreshes its long TTL, so active
    /// readers keep history live. A read-only simulation does not persist that
    /// refresh (it is not a transaction); if the entry has already been
    /// archived, the caller must restore it first — see the design docs.
    ///
    /// Transparently migrates a legacy `Rep` (v1, no timestamps) entry to
    /// `RepV2` on first read.
    pub fn get_reputation(env: Env, member: Address) -> Reputation {
        let v2_key = DataKey::RepV2(member.clone());
        if let Some(rep) = env.storage().persistent().get::<_, Reputation>(&v2_key) {
            Self::extend_record(&env, &v2_key);
            return rep;
        }
        // Migrate from v1 if present.
        let v1_key = DataKey::Rep(member.clone());
        if let Some(v1) = env.storage().persistent().get::<_, ReputationV1>(&v1_key) {
            let rep: Reputation = v1.into();
            env.storage().persistent().set(&v2_key, &rep);
            Self::extend_record(&env, &v2_key);
            // Leave the v1 entry in place so an in-flight restore still works;
            // it will expire naturally when its TTL is not refreshed.
            return rep;
        }
        Reputation {
            completed: 0,
            defaulted: 0,
            last_completed_at: None,
            last_defaulted_at: None,
        }
    }

    /// Anyone: batch reputation lookup; order is preserved and unknown members
    /// read as zeroes. Panics `BatchTooLarge` if `members` exceeds `MAX_BATCH`.
    pub fn get_reputations(env: Env, members: Vec<Address>) -> Vec<Reputation> {
        if members.len() > MAX_BATCH {
            panic_with_error!(&env, Error::BatchTooLarge);
        }
        let mut out = Vec::new(&env);
        for member in members.iter() {
            out.push_back(Self::get_reputation(env.clone(), member));
        }
        out
    }

    /// Anyone: return the complete list of addresses that shared a circle with
    /// `member`, in first-seen order.
    pub fn get_co_members(env: Env, member: Address) -> Vec<Address> {
        let count: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::CoMemberCount(member.clone()))
            .unwrap_or(0);
        let mut members = Vec::new(&env);
        for index in 0..count {
            let key = DataKey::CoMemberAt(member.clone(), index);
            let co_member: Address = env
                .storage()
                .persistent()
                .get(&key)
                .unwrap_or_else(|| panic_with_error!(&env, Error::SocialGraphIncomplete));
            extend_persistent_long(&env, &key);
            members.push_back(co_member);
        }
        extend_persistent_long(&env, &DataKey::CoMemberCount(member));
        members
    }

    /// Anyone: number of circles shared by `member` and `co_member`.
    pub fn shared_circles(env: Env, member: Address, co_member: Address) -> u32 {
        let key = DataKey::SharedCircles(member, co_member);
        let count = env.storage().persistent().get(&key).unwrap_or(0);
        if count > 0 {
            extend_persistent_long(&env, &key);
        }
        count
    }

    /// Anyone: returns `true` if `address` is currently an authorized reporter.
    pub fn is_reporter(env: Env, address: Address) -> bool {
        let key = DataKey::Reporter(address);
        env.storage().persistent().get(&key).unwrap_or(false)
    }

    /// Anyone: returns the admin address. Panics `NotInitialized` before setup.
    pub fn get_admin(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| panic_with_error!(&env, Error::NotInitialized))
    }

    /// Invoker auth (the reporter contract authorizes its own call) plus the
    /// on-storage allow-list — both are required, always.
    fn authorize_reporter(env: &Env, reporter: &Address) {
        reporter.require_auth();
        let key = DataKey::Reporter(reporter.clone());
        let allowed: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if !allowed {
            panic_with_error!(env, Error::NotReporter);
        }
        // An allow-listed reporter that keeps reporting stays live; a revoked
        // or unused flag is allowed to expire.
        extend_persistent(env, &key);
    }

    fn write_rep(env: &Env, member: &Address, rep: &Reputation) {
        let key = DataKey::RepV2(member.clone());
        env.storage().persistent().set(&key, rep);
        Self::extend_record(env, &key);
    }

    /// Extend a record's persistent TTL, honouring the admin-configured
    /// [`DataKey::RecordTtl`] when set (#262) and otherwise falling back to the
    /// default long TTL window. `extend_ttl` only ever lengthens a TTL, so a
    /// configured value shorter than the entry's current TTL is a no-op.
    fn extend_record(env: &Env, key: &DataKey) {
        match env.storage().instance().get::<_, u32>(&DataKey::RecordTtl) {
            Some(ttl) => env.storage().persistent().extend_ttl(key, ttl, ttl),
            None => extend_persistent_long(env, key),
        }
    }

    /// Returns the CARGO_PKG_VERSION of this build as a string.
    pub fn version(env: Env) -> String {
        String::from_str(&env, env!("CARGO_PKG_VERSION"))
    }
}

mod test;

#[cfg(test)]
mod test_attestation;

#[cfg(test)]
mod test_tiers;

#[cfg(test)]
mod test_social_graph;

#[cfg(test)]
mod test_events;
