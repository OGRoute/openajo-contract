#![no_std]
#![allow(clippy::too_many_arguments)]
//! OpenAjo `circle` — the full ROSCA (ajo/esusu/adashe) lifecycle.
//!
//! One instance manages many circles. A circle escrows a flat deposit from
//! each member, collects a fixed contribution per cycle, and pays the whole
//! pot to each member in join order, one cycle at a time. Missed contributions
//! are slashed from the member's deposit; a deposit that cannot cover a miss
//! marks the member defaulted (skipped in rotation, reported to `reputation`).
//!
//! # Deposit and slash accounting
//!
//! A member's deposit is tracked in `MemberState::deposit_remaining`. It only
//! ever goes down, and it ends at zero in every finished or cancelled circle.
//!
//! 1. **Escrow.** Creating or joining a circle transfers `deposit` from the
//!    member to the contract and sets `deposit_remaining = deposit`. While the
//!    circle is `Open`, `leave`, `remove_member` and `cancel` return it in full.
//! 2. **Slash.** When `settle_cycle` runs, each active member who did not pay
//!    the cycle loses `min(deposit_remaining, contribution)`. The slash joins
//!    the pot in place of the missing contribution. The tokens are already in
//!    escrow, so this moves no tokens until the pot is paid out.
//! 3. **Default.** If the slash is smaller than `contribution`, the member
//!    defaults. The slash took everything that was left, so their
//!    `deposit_remaining` is zero and nothing is refunded. They can no longer
//!    contribute or receive a pot, and later pots are one contribution smaller.
//!    A pot they received before defaulting stays with them.
//! 4. **Refund.** When no active member is still owed a pot, the circle
//!    completes and every member who has not defaulted gets their
//!    `deposit_remaining` back: the deposit minus any slashes.
//!
//! Between cycles the contract therefore holds, for each circle, exactly the
//! sum of its members' `deposit_remaining` — plus, for circles using
//! `prepay_contribution` (#41), each member's prepaid balance
//! (`prepaid_cycles * contribution`) and any contribution a prepaid cycle
//! has already been applied to for the unsettled current cycle. Prepaid
//! balances are consumed one cycle at a time as those cycles become
//! current, and whatever is left when a circle completes early is refunded
//! at completion, so tokens are never stranded by prepayment.
//!
//! ## Worked example
//!
//! Members A, B, C and D start with 1000 each and join in that order. The
//! contribution is 100 and the deposit 150, with no protocol fee or keeper
//! reward. D never contributes.
//!
//! | Step | What happens | A | B | C | D | Escrow |
//! | --- | --- | ---: | ---: | ---: | ---: | ---: |
//! | Joined | Each escrows 150 | 850 | 850 | 850 | 850 | 600 |
//! | Cycle 0 | D is slashed 100 and has 50 left; A receives 400 | 1150 | 750 | 750 | 850 | 500 |
//! | Cycle 1 | D is slashed the last 50 and defaults; B receives 350 | 1050 | 1000 | 650 | 850 | 450 |
//! | Cycle 2 | C receives 300; the circle completes | 950 | 900 | 850 | 850 | 450 |
//! | Refund | A, B and C each get 150 back | 1100 | 1050 | 1000 | 850 | 0 |
//!
//! The refund happens in the same `settle_cycle` call as cycle 2. D loses the
//! whole deposit of 150: 100 of it went to A and 50 to B. C, last in the order,
//! breaks even, because D had nothing left to cover the third pot. The balances
//! still add up to 4000.
//!
//! ## Special cases
//!
//! - **Keeper reward and protocol fee.** Both come out of the pot before the
//!   recipient is paid, never out of `deposit_remaining`. The keeper reward is
//!   a share of that cycle's slashes; the fee is a share of what is left.
//! - **No recipient left.** If a settlement's defaults remove every member who
//!   was still owed a pot, each payer gets their contribution back plus an
//!   equal share of the slashes (the first payer also gets the rounding
//!   remainder). If nobody paid, each slash goes back to the member it came
//!   from. No fee or keeper reward is taken in either case.
//!
//! A circle may also set `max_misses`, after which a member is exited with
//! what is left of their deposit instead of staying until they default.

#[cfg(test)]
extern crate std;

mod errors;
mod events;
mod metrics;
mod settlement;
mod storage;
mod types;
mod validation;

use errors::{fail, Error};
use soroban_sdk::{
    contract, contractclient, contractimpl, token, vec, Address, Bytes, BytesN, Env, String, Vec,
};
use storage::DataKey;
use ttl_helpers::{extend_instance, extend_persistent};
use types::{
    AnchorDeposit, AnchorDepositStatus, Circle, CircleParams, CircleStatus, CircleTemplate,
    EarlyBonus, GlobalConfig, MemberState, MemberStats, PayoutSchedule, PenaltyEscalation,
    RecurringCircleParams, ReputationRecord,
};

/// Maximum number of circles returned by `get_circles` per call.
pub const MAX_PAGE_SIZE: u32 = 50;

/// Time (in seconds) the admin must wait after a full-default stall before
/// calling `resume_circle`. 24 hours.
pub const RESUME_TIMELOCK_SECS: u64 = 86_400;

/// Canonical Stellar strkey of the all-zero contract address (`CAAA…BSC4`
/// with a zero 32-byte payload), used by [`is_zero_address`] (#234).
const ZERO_CONTRACT_STRKEY: &str = "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4";
/// Canonical Stellar strkey of the all-zero account address (`GAAA…WHF`
/// with a zero 32-byte payload), used by [`is_zero_address`] (#234).
const ZERO_ACCOUNT_STRKEY: &str = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF";

/// Whether `address` is the zero address — an all-zero payload, in either
/// its contract (`C…`) or account (`G…`) form (#234).
///
/// The SDK exposes no payload accessor for `Address` in a Wasm build, so
/// this compares against the two canonical zero strkeys instead. That is
/// sound: a strkey encodes its payload plus a checksum, so exactly one
/// strkey per address type maps to the all-zero payload.
fn is_zero_address(env: &Env, address: &Address) -> bool {
    *address == Address::from_str(env, ZERO_CONTRACT_STRKEY)
        || *address == Address::from_str(env, ZERO_ACCOUNT_STRKEY)
}

/// Shortest cycle a circle may run, in seconds (one hour).
///
/// `create_circle` reverts with `BadParams` when `period_secs` is below this.
/// The settlement deadline of every cycle is `started_at + (cycle + 1) *
/// period_secs`, so this is also the shortest time members get to contribute.
pub const MIN_PERIOD_SECS: u64 = 3600;

/// The longest cycle a circle may have: 365 days. Without a cap a huge period
/// overflows the deadline arithmetic and locks the circle for good.
pub const MAX_PERIOD_SECS: u64 = 365 * 24 * 60 * 60;

/// Largest `size` a circle may have.
///
/// `settle_cycle` walks every member several times, so its cost grows with
/// the circle. This keeps one settlement inside Stellar's per-transaction
/// resource limits. `create_circle` reverts with `BadParams` above it.
pub const MAX_CIRCLE_SIZE: u32 = 500;

/// Basis points in a whole (100 %): the divisor for every `*_bps` rate.
pub const BPS_DENOMINATOR: u32 = 10_000;

/// Hard cap on the protocol fee: 10 % (1 000 basis points).
pub const MAX_FEE_BPS: u32 = 1_000;

/// Upper bound on a circle's `slash_bps`: 10 000 basis points, the whole
/// missed contribution (#228).
///
/// A circle may slash less than a missed contribution but never more — the
/// deposit prices default, it is not a punitive pool. `create_circle*`
/// reverts `BadParams` above this bound.
pub const MAX_SLASH_BPS: u32 = 10_000;

/// Hard cap on the keeper reward: 5 % (500 basis points) of the amount
/// slashed in a cycle (#218).
///
/// `keeper_reward_bps` is chosen by the circle creator; without a cap a
/// creator could set it to 10 000 (100 %) and route every slashed unit to
/// whoever calls `settle_cycle`. `create_circle` (and its variants)
/// reverts with `BadParams` above this bound — analogous to
/// [`MAX_FEE_BPS`] for the protocol fee.
pub const MAX_KEEPER_REWARD_BPS: u32 = 500;

/// Shortest and longest an anchor may give a deposit to complete (#341).
pub const MIN_ANCHOR_TIMEOUT_SECS: u64 = 60;
pub const MAX_ANCHOR_TIMEOUT_SECS: u64 = 604_800;

/// Maximum UTF-8 byte lengths for circle metadata.
pub const MAX_CIRCLE_NAME_BYTES: u32 = 64;
pub const MAX_CIRCLE_DESCRIPTION_BYTES: u32 = 256;

/// Minimal interface of the `reputation` contract (same workspace).
/// `context` is this circle's id, recorded in the reputation event so an
/// outcome can be traced back to the circle that produced it.
#[contractclient(name = "ReputationClient")]
pub trait ReputationIface {
    fn report_completion(env: Env, reporter: Address, member: Address, context: u64);
    fn report_default(env: Env, reporter: Address, member: Address, context: u64);
    fn record_co_memberships(
        env: Env,
        reporter: Address,
        member: Address,
        co_members: Vec<Address>,
        context: u64,
    );
    /// Report a completion for several members in one cross-contract call
    /// (#225). Settlement uses this instead of one call per member.
    fn batch_report_completion(env: Env, reporter: Address, members: Vec<Address>, context: u64);
    /// Report a default for several members in one cross-contract call (#225).
    fn batch_report_default(env: Env, reporter: Address, members: Vec<Address>, context: u64);
    /// A member's reputation score on a 0–100 scale, used by the `min_score`
    /// join gate (#263).
    fn get_score(env: Env, member: Address) -> u32;
    /// A member's full reputation record, used by the optional
    /// `max_defaults` join gate (#39): the caller refuses a joiner whose
    /// recorded `defaulted` count exceeds the circle's limit.
    fn get_reputation(env: Env, member: Address) -> ReputationRecord;
}

#[contract]
pub struct CircleContract;

#[contractimpl]
#[allow(clippy::too_many_arguments)]
impl CircleContract {
    /// Stores the admin and the reputation contract. Runs once, inside the
    /// deployment transaction, so nobody else can ever set them.
    /// Panics `BadParams` when `reputation` is the zero address (#234):
    /// settlement reports outcomes to the reputation contract, so a zero
    /// address there would only fail mid-settlement, after deposits had
    /// already been slashed. Rejecting it here keeps that misconfiguration
    /// from ever being stored.
    pub fn __constructor(env: Env, admin: Address, reputation: Address) {
        if is_zero_address(&env, &reputation) {
            fail(&env, Error::BadParams, "__constructor", None, None);
        }
        admin.require_auth();
        env.storage().instance().set(
            &DataKey::Config,
            &GlobalConfig {
                admin: admin.clone(),
                reputation: reputation.clone(),
                open_circle_cap: u32::MAX,
                fee_bps: 0,
                fee_recipient: admin.clone(),
                referral_bps: 0,
                min_contribution: 0,
                creation_fee: 0,
                creation_fee_token: None,
            },
        );
        env.storage().instance().set(&DataKey::Count, &0u32);
        extend_instance(&env);
        events::init(&env, &admin, &reputation);
    }

    /// Admin only: replace this contract's Wasm with `new_wasm_hash` (#30).
    ///
    /// `admin` must sign and match `config.admin`, otherwise the call panics
    /// with `NotAdmin`. The hash must already be uploaded to the ledger. Emits
    /// an `upgrade` event with the new hash. The swap takes effect after this
    /// invocation returns successfully; storage (circles, deposits, config)
    /// stays in place. See `docs/design/upgrades.md` for the upgrade policy.
    #[allow(deprecated)]
    pub fn upgrade(env: Env, admin: Address, new_wasm_hash: BytesN<32>) {
        admin.require_auth();
        let config: GlobalConfig = storage::read_config(&env);
        if config.admin != admin {
            fail(&env, Error::NotAdmin, "upgrade", None, None);
        }
        events::upgrade(&env, &new_wasm_hash);
        env.deployer().update_current_contract_wasm(new_wasm_hash);
    }

    /// Admin only: propose `new_admin` as the next admin (#32). Requires
    /// `admin` auth and `admin == config.admin` (`NotAdmin` otherwise). Emits
    /// a `propose_admin` event. The stored admin does not change until
    /// `new_admin` calls [`Self::accept_admin`].
    pub fn propose_admin(env: Env, admin: Address, new_admin: Address) {
        admin.require_auth();
        let config: GlobalConfig = storage::read_config(&env);
        if config.admin != admin {
            fail(&env, Error::NotAdmin, "propose_admin", None, None);
        }
        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &new_admin);
        extend_instance(&env);
        events::admin_proposed(&env, &new_admin);
    }

    /// Proposed admin only: accept the admin transfer and become the stored
    /// admin (#32). Requires `new_admin` auth and a matching pending proposal
    /// (`NotPendingAdmin` otherwise). Clears the proposal, updates
    /// `config.admin`, and emits an `accept_admin` event.
    pub fn accept_admin(env: Env, new_admin: Address) {
        new_admin.require_auth();
        let pending: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .unwrap_or_else(|| fail(&env, Error::NotPendingAdmin, "accept_admin", None, None));
        if pending != new_admin {
            fail(&env, Error::NotPendingAdmin, "accept_admin", None, None);
        }
        let mut config: GlobalConfig = storage::read_config(&env);
        config.admin = new_admin.clone();
        env.storage().instance().set(&DataKey::Config, &config);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        extend_instance(&env);
        events::admin_accepted(&env, &new_admin);
    }

    /// Admin only: sets the cap on the number of `Open` circles a single creator
    /// may have at once. `u32::MAX` means no cap (the initialization default).
    /// Requires `config.admin` auth.
    pub fn set_open_circle_cap(env: Env, cap: u32) {
        let mut config: GlobalConfig = storage::read_config(&env);
        config.admin.require_auth();
        config.open_circle_cap = cap;
        env.storage().instance().set(&DataKey::Config, &config);
        extend_instance(&env);
    }

    /// Admin only: sets the smallest per-cycle `contribution` a new circle may
    /// have, in raw token units, so circles of dust amounts cannot fill the
    /// ledger. 0 means no floor (the initialization default). Existing
    /// circles are not affected. Panics `BadParams` when `amount` is
    /// negative. Requires `config.admin` auth.
    pub fn set_min_contribution(env: Env, amount: i128) {
        let mut config: GlobalConfig = storage::read_config(&env);
        config.admin.require_auth();
        if amount < 0 {
            fail(&env, Error::BadParams, "set_min_contribution", None, None);
        }
        config.min_contribution = amount;
        env.storage().instance().set(&DataKey::Config, &config);
        extend_instance(&env);
    }

    /// Admin only: set the flat protocol fee charged to the creator on
    /// every `create_circle` (#217), denominated in `token` (raw units,
    /// independent of the created circle's own token). The fee is
    /// transferred from the creator to `config.fee_recipient` before the
    /// creator's deposit is escrowed; a fee of 0 disables it (no transfer
    /// is attempted). Panics `BadParams` when `fee` is negative.
    /// Requires `config.admin` auth; emits a `FeeUpdated` event.
    pub fn set_creation_fee(env: Env, fee: i128, token: Address) {
        let mut config: GlobalConfig = storage::read_config(&env);
        config.admin.require_auth();
        if fee < 0 {
            fail(&env, Error::BadParams, "set_creation_fee", None, None);
        }
        config.creation_fee = fee;
        config.creation_fee_token = Some(token.clone());
        env.storage().instance().set(&DataKey::Config, &config);
        extend_instance(&env);
        events::fee_updated(&env, fee, &token, &config.fee_recipient);
    }

    /// Fund the shared early-bonus pool for `token`. The funding address must
    /// authorize the transfer; a protocol treasury can fund it like any wallet.
    pub fn fund_bonus_pool(env: Env, token: Address, funder: Address, amount: i128) {
        funder.require_auth();
        if amount <= 0 {
            fail(
                &env,
                Error::BadParams,
                "fund_bonus_pool",
                None,
                Some(&funder),
            );
        }
        let balance = storage::read_bonus_pool(&env, &token);
        let new_balance = balance.checked_add(amount).unwrap_or_else(|| {
            fail(
                &env,
                Error::BadParams,
                "fund_bonus_pool",
                None,
                Some(&funder),
            )
        });
        token::Client::new(&env, &token).transfer(&funder, env.current_contract_address(), &amount);
        storage::write_bonus_pool(&env, &token, new_balance);
    }

    /// Admin only: recover unused early-bonus funds from a token pool.
    pub fn withdraw_bonus_pool(env: Env, token: Address, recipient: Address, amount: i128) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        let balance = storage::read_bonus_pool(&env, &token);
        if amount <= 0 || amount > balance {
            fail(&env, Error::BadParams, "withdraw_bonus_pool", None, None);
        }
        storage::write_bonus_pool(&env, &token, balance - amount);
        token::Client::new(&env, &token).transfer(
            &env.current_contract_address(),
            &recipient,
            &amount,
        );
    }

    /// Creator only: configure the early reward window and bonus rate on an
    /// Open circle. The pool must be funded before an eligible contribution.
    pub fn set_early_bonus(
        env: Env,
        circle_id: u32,
        creator: Address,
        deadline_percent: u32,
        bonus_bps: u32,
    ) {
        creator.require_auth();
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_open(&circle, circle_id, &env);
        if !(1..=100).contains(&deadline_percent) || bonus_bps == 0 || bonus_bps > BPS_DENOMINATOR {
            fail(
                &env,
                Error::BadParams,
                "set_early_bonus",
                Some(circle_id),
                Some(&creator),
            );
        }
        storage::write_early_bonus(
            &env,
            circle_id,
            &EarlyBonus {
                deadline_percent,
                bonus_bps,
            },
        );
    }

    /// View the optional early bonus configuration for a circle.
    pub fn get_early_bonus(env: Env, circle_id: u32) -> Option<EarlyBonus> {
        storage::read_circle(&env, circle_id);
        storage::read_early_bonus(&env, circle_id)
    }

    /// View the available early-bonus pool balance for a token.
    pub fn get_bonus_pool(env: Env, token: Address) -> i128 {
        storage::read_bonus_pool(&env, &token)
    }

    /// Admin only: store a named reusable set of circle parameters.
    pub fn create_template(env: Env, name: Bytes, params: CircleParams) -> u32 {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        validate_circle_template(&env, &name, &params);
        let id: u32 = env
            .storage()
            .instance()
            .get(&DataKey::TemplateCount)
            .unwrap_or(0);
        let next_id = id
            .checked_add(1)
            .unwrap_or_else(|| fail(&env, Error::BadParams, "create_template", None, None));
        storage::write_template(&env, id, &CircleTemplate { name, params });
        env.storage()
            .instance()
            .set(&DataKey::TemplateCount, &next_id);
        extend_instance(&env);
        id
    }

    /// Admin only: replace a template's name and circle parameters.
    pub fn update_template(env: Env, template_id: u32, name: Bytes, params: CircleParams) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        if !storage::has_template(&env, template_id) {
            fail(
                &env,
                Error::NotFound,
                "update_template",
                Some(template_id),
                None,
            );
        }
        validate_circle_template(&env, &name, &params);
        storage::write_template(&env, template_id, &CircleTemplate { name, params });
    }

    /// Admin only: delete a stored template. Circle ids are never reused.
    pub fn delete_template(env: Env, template_id: u32) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        if !storage::has_template(&env, template_id) {
            fail(
                &env,
                Error::NotFound,
                "delete_template",
                Some(template_id),
                None,
            );
        }
        storage::remove_template(&env, template_id);
    }

    /// Read one template, or raise `NotFound` for an unknown/deleted id.
    pub fn get_template(env: Env, template_id: u32) -> CircleTemplate {
        storage::read_template(&env, template_id)
    }

    /// Total number of templates ever created; ids run from zero.
    pub fn total_templates(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::TemplateCount)
            .unwrap_or(0)
    }

    /// List up to `MAX_PAGE_SIZE` templates from `start`, skipping deleted ids.
    pub fn get_templates(env: Env, start: u32, limit: u32) -> Vec<(u32, CircleTemplate)> {
        let total: u32 = env
            .storage()
            .instance()
            .get(&DataKey::TemplateCount)
            .unwrap_or(0);
        let end = total.min(start.saturating_add(limit.min(MAX_PAGE_SIZE)));
        let mut result = Vec::new(&env);
        for id in start..end {
            if storage::has_template(&env, id) {
                result.push_back((id, storage::read_template(&env, id)));
            }
        }
        result
    }

    /// Create a circle using the stored parameters for `template_id`.
    pub fn create_circle_from_template(env: Env, creator: Address, template_id: u32) -> u32 {
        let template = storage::read_template(&env, template_id);
        create_circle_from_params(env, creator, template.params)
    }

    /// Creator only: open a new circle and escrow the creator's deposit.
    #[allow(clippy::too_many_arguments)]
    pub fn create_circle(
        env: Env,
        creator: Address,
        token: Address,
        contribution: i128,
        deposit: i128,
        size: u32,
        period_secs: u64,
        meta: Option<BytesN<32>>,
        start_at: u64,
        auto_settle: bool,
        randomize_order: bool,
        keeper_reward_bps: u32,
    ) -> u32 {
        create_circle_inner(
            env.clone(),
            creator,
            token,
            contribution,
            deposit,
            size,
            period_secs,
            0,
            meta,
            start_at,
            auto_settle,
            randomize_order,
            keeper_reward_bps,
            0,
            None,
            None,
            Bytes::new(&env),
            None,
            false,
            None,
            MAX_SLASH_BPS,
            0,
            false,
            0,
        )
    }

    /// Creator only: open a new circle with a configured settlement grace period.
    #[allow(clippy::too_many_arguments)]
    pub fn create_circle_with_grace(
        env: Env,
        creator: Address,
        token: Address,
        contribution: i128,
        deposit: i128,
        size: u32,
        period_secs: u64,
        grace_secs: u64,
        meta: Option<BytesN<32>>,
        start_at: u64,
        auto_settle: bool,
        randomize_order: bool,
        keeper_reward_bps: u32,
    ) -> u32 {
        create_circle_inner(
            env.clone(),
            creator,
            token,
            contribution,
            deposit,
            size,
            period_secs,
            grace_secs,
            meta,
            start_at,
            auto_settle,
            randomize_order,
            keeper_reward_bps,
            0,
            None,
            None,
            Bytes::new(&env),
            None,
            false,
            None,
            MAX_SLASH_BPS,
            0,
            false,
            0,
        )
    }

    /// Creator only: open a new circle using a [`CircleParams`] bundle. This is
    /// the way to set `max_misses`.
    pub fn create_circle_with_params(env: Env, creator: Address, params: CircleParams) -> u32 {
        create_circle_from_params(env, creator, params)
    }

    /// Creator only: create a circle using a named payout interval. The
    /// schedule overrides `params.period_secs`; `Custom` preserves arbitrary
    /// periods and is validated like the existing raw-period entry points.
    pub fn create_circle_with_schedule(
        env: Env,
        creator: Address,
        mut params: CircleParams,
        schedule: PayoutSchedule,
    ) -> u32 {
        params.period_secs = match schedule {
            PayoutSchedule::Weekly => 604_800,
            PayoutSchedule::Biweekly => 1_209_600,
            PayoutSchedule::Monthly => 2_592_000,
            PayoutSchedule::Custom(period_secs) => period_secs,
        };
        create_circle_from_params(env, creator, params)
    }

    /// Creator only: create a circle with a configurable escalating slash
    /// fraction for consecutive missed contributions.
    pub fn create_circle_with_escalation(
        env: Env,
        creator: Address,
        params: CircleParams,
        schedule: PenaltyEscalation,
    ) -> u32 {
        if schedule.base_bps == 0
            || schedule.step_bps == 0
            || schedule.cap_bps < schedule.base_bps
            || schedule.cap_bps > BPS_DENOMINATOR
        {
            fail(
                &env,
                Error::BadParams,
                "create_circle_with_escalation",
                None,
                Some(&creator),
            );
        }
        let id = create_circle_from_params(env.clone(), creator, params);
        storage::write_penalty_escalation(&env, id, &schedule);
        id
    }

    /// View the optional escalating penalty schedule for a circle.
    pub fn get_penalty_escalation(env: Env, circle_id: u32) -> Option<PenaltyEscalation> {
        storage::read_circle(&env, circle_id);
        storage::read_penalty_escalation(&env, circle_id)
    }

    /// Creator only: create a circle from parameters and configure whether it
    /// automatically renews when completed.
    pub fn create_circle_with_recurrence(
        env: Env,
        creator: Address,
        params: RecurringCircleParams,
    ) -> u32 {
        let circle = params.circle;
        create_circle_inner(
            env,
            creator,
            circle.token,
            circle.contribution,
            circle.deposit,
            circle.size,
            circle.period_secs,
            params.grace_secs,
            params.meta,
            params.start_at,
            params.auto_settle,
            params.randomize_order,
            params.keeper_reward_bps,
            circle.max_misses,
            circle.min_score,
            circle.max_defaults,
            circle.name,
            circle.description,
            circle.invite_only,
            circle.join_deadline,
            circle.slash_bps,
            circle.post_payout_lock_secs,
            params.auto_renew,
            0,
        )
    }

    /// Creator only: open a new circle with a dispute window.
    ///
    /// `dispute_window_secs` is the number of seconds after `settle_cycle`
    /// during which any member may call `dispute_settlement`. Set to 0 to
    /// disable the dispute window.
    #[allow(clippy::too_many_arguments)]
    pub fn create_circle_dispute(
        env: Env,
        creator: Address,
        token: Address,
        contribution: i128,
        deposit: i128,
        size: u32,
        period_secs: u64,
        grace_secs: u64,
        meta: Option<BytesN<32>>,
        start_at: u64,
        auto_settle: bool,
        randomize_order: bool,
        keeper_reward_bps: u32,
        dispute_window_secs: u64,
    ) -> u32 {
        create_circle_inner(
            env.clone(),
            creator,
            token,
            contribution,
            deposit,
            size,
            period_secs,
            grace_secs,
            meta,
            start_at,
            auto_settle,
            randomize_order,
            keeper_reward_bps,
            0,
            None,
            None,
            Bytes::new(&env),
            None,
            false,
            None,
            MAX_SLASH_BPS,
            0,
            false,
            dispute_window_secs,
        )
    }

    /// Creator only: open a new circle that belongs to a parent circle group
    /// (#272). The circle behaves exactly like a standalone circle; its
    /// `parent_circle_id` records the group it belongs to, letting an indexer
    /// present related circles together. Reverts `NotFound` if `parent_circle_id`
    /// is not an existing circle.
    #[allow(clippy::too_many_arguments)]
    pub fn create_circle_in_group(
        env: Env,
        creator: Address,
        token: Address,
        contribution: i128,
        deposit: i128,
        size: u32,
        period_secs: u64,
        meta: Option<BytesN<32>>,
        start_at: u64,
        auto_settle: bool,
        randomize_order: bool,
        keeper_reward_bps: u32,
        parent_circle_id: u32,
    ) -> u32 {
        // Reverts NotFound if the parent does not exist.
        let _ = storage::read_circle(&env, parent_circle_id);
        let id = create_circle_inner(
            env.clone(),
            creator,
            token,
            contribution,
            deposit,
            size,
            period_secs,
            0,
            meta,
            start_at,
            auto_settle,
            randomize_order,
            keeper_reward_bps,
            0,
            None,
            None,
            Bytes::new(&env),
            None,
            false,
            None,
            MAX_SLASH_BPS,
            0,
            false,
            0,
        );
        let mut circle = storage::read_circle(&env, id);
        circle.parent_circle_id = Some(parent_circle_id);
        storage::write_circle(&env, id, &circle);
        id
    }

    /// Member only: join an Open circle, escrowing the deposit. Activates the
    /// circle when it reaches `size`.
    pub fn join(env: Env, circle_id: u32, member: Address) {
        join_circle_inner(env, circle_id, member, None, None);
    }

    /// Member only: join an Open circle, supplying an invite code when required.
    pub fn join_circle(env: Env, circle_id: u32, member: Address, invite_code: Option<BytesN<32>>) {
        join_circle_inner(env, circle_id, member, invite_code, None);
    }

    /// Member only: opt out of the next automatic renewal while the circle is
    /// active. The choice cannot be changed after it is made.
    pub fn opt_out_of_renewal(env: Env, circle_id: u32, member: Address) {
        member.require_auth();
        let circle = storage::read_circle(&env, circle_id);
        if circle.status != CircleStatus::Active || !storage::auto_renew(&env, circle_id) {
            fail(
                &env,
                Error::BadStatus,
                "opt_out_of_renewal",
                Some(circle_id),
                Some(&member),
            );
        }
        storage::read_member(&env, circle_id, &member);
        if storage::renewal_opted_out(&env, circle_id, &member) {
            return;
        }
        storage::write_renewal_opt_out(&env, circle_id, &member);
        events::renewal_opt_out(&env, circle_id, &member);
    }

    /// Anyone: whether a circle is configured to create a successor on completion.
    pub fn is_auto_renewing(env: Env, circle_id: u32) -> bool {
        storage::read_circle(&env, circle_id);
        storage::auto_renew(&env, circle_id)
    }

    /// Anyone: the completed circle that created this one, if it was renewed.
    pub fn renewal_parent(env: Env, circle_id: u32) -> Option<u32> {
        storage::read_circle(&env, circle_id);
        storage::renewal_parent(&env, circle_id)
    }

    /// Creator only, while Open: update the circle's name and description.
    pub fn update_circle_metadata(
        env: Env,
        circle_id: u32,
        creator: Address,
        name: Bytes,
        description: Option<Bytes>,
    ) {
        creator.require_auth();
        extend_instance(&env);
        let mut circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_open(&circle, circle_id, &env);
        validation::validate_circle_metadata(&name, &description, &env);
        circle.name = name;
        circle.description = description;
        storage::write_circle(&env, circle_id, &circle);
    }

    /// Creator only, while Open: set or rotate an invite-only circle's code hash.
    pub fn set_invite_code(env: Env, circle_id: u32, creator: Address, hash: BytesN<32>) {
        creator.require_auth();
        extend_instance(&env);
        let mut circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_open(&circle, circle_id, &env);
        if !circle.invite_only {
            fail(
                &env,
                Error::BadStatus,
                "set_invite_code",
                Some(circle_id),
                Some(&creator),
            );
        }
        circle.invite_hash = Some(hash);
        storage::write_circle(&env, circle_id, &circle);
    }

    /// Creator only, while Open: invite `member` to an invite-only circle
    /// by adding them to the creator-managed allow-list (#38). An invited
    /// address may `join` without an invite code; the invitation is
    /// consumed by that join, so the same address must be invited again to
    /// rejoin after leaving. Inviting is idempotent for an address that
    /// has not joined yet. Emits an `invite` event.
    ///
    /// Panics `NotCreator` for a non-creator caller, `BadStatus` unless the
    /// circle is `Open` and `invite_only`, and `AlreadyMember` if `member`
    /// is already in the circle (the creator included — they are member 0).
    pub fn invite(env: Env, circle_id: u32, creator: Address, member: Address) {
        creator.require_auth();
        extend_instance(&env);
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_open(&circle, circle_id, &env);
        if !circle.invite_only {
            fail(
                &env,
                Error::BadStatus,
                "invite",
                Some(circle_id),
                Some(&member),
            );
        }
        let members = storage::read_members(&env, circle_id);
        validation::validate_not_member(&members, circle_id, &member, &env);
        storage::write_invite(&env, circle_id, &member);
        events::invite(&env, circle_id, &creator, &member);
    }

    /// Anyone: whether `member` currently holds an unused invitation to
    /// circle `circle_id` (#38). False for unknown circles and addresses
    /// that were never invited or have already joined on their invitation.
    pub fn is_invited(env: Env, circle_id: u32, member: Address) -> bool {
        storage::is_invited(&env, circle_id, &member)
    }

    /// Like `join` but records `referrer` in the member's state for referral
    /// payouts during settlement (#272).
    pub fn join_with_referrer(env: Env, circle_id: u32, member: Address, referrer: Address) {
        join_circle_inner(env, circle_id, member, None, Some(referrer));
    }

    /// Member only, not the creator: exit the circle and reclaim what is left
    /// of the deposit.
    ///
    /// While the circle is `Open` this removes the member outright and refunds
    /// the whole deposit; the remaining members keep their join order, so
    /// payout order is unchanged. The creator can leave only when they are
    /// the sole member, which cancels the circle (#37); with others in it
    /// they panic `IsCreator` and must `cancel` or `transfer_creator` first.
    ///
    /// On an `Active` circle (#227) only a member who has **already received
    /// their pot** may leave, and only once the circle's
    /// `post_payout_lock_secs` has elapsed since that payout — otherwise this
    /// reverts `BadStatus`. Such a member is marked `exited` rather than
    /// removed from the members list, exactly as the `max_misses` exit does:
    /// they leave the rotation, the rest of their deposit is returned, and
    /// `circle`/`exited` is emitted. The lock is what stops a recipient from
    /// taking the pot and walking out of the remaining cycles the moment they
    /// are paid.
    ///
    /// Every other case reverts `BadStatus`: an `Active` member still owed a
    /// payout, a `Completed` or `Cancelled` circle, and a non-member.
    pub fn leave(env: Env, circle_id: u32, member: Address) {
        member.require_auth();
        extend_instance(&env);
        let circle = storage::read_circle(&env, circle_id);
        if circle.status != CircleStatus::Open {
            // #227: the one non-Open exit — a paid-out member past the lock.
            if circle.status == CircleStatus::Active
                && member != circle.creator
                && Self::is_member(env.clone(), circle_id, member.clone())
            {
                let mut state = storage::read_member(&env, circle_id, &member);
                if state.received {
                    let unlock_at = state
                        .received_at
                        .saturating_add(circle.post_payout_lock_secs);
                    if env.ledger().timestamp() < unlock_at {
                        fail(
                            &env,
                            Error::BadStatus,
                            "leave",
                            Some(circle_id),
                            Some(&member),
                        );
                    }
                    let refund = state.deposit_remaining;
                    if refund > 0 {
                        token::Client::new(&env, &circle.token).transfer(
                            &env.current_contract_address(),
                            &member,
                            &refund,
                        );
                        state.deposit_remaining = 0;
                    }
                    state.exited = true;
                    storage::write_member(&env, circle_id, &member, &state);
                    events::exited(&env, circle_id, &member, refund);
                    return;
                }
            }
            // Any other non-Open status (or an unpaid member) cannot leave.
            validation::validate_circle_open(&circle, circle_id, &env);
        }
        let mut members = storage::read_members(&env, circle_id);
        if member == circle.creator && members.len() == 1 {
            cancel_open_circle(&env, circle_id, circle);
            return;
        }
        validation::validate_not_creator(&circle, circle_id, &member, &env);
        let state = storage::read_member(&env, circle_id, &member);

        if state.deposit_remaining > 0 {
            token::Client::new(&env, &circle.token).transfer(
                &env.current_contract_address(),
                &member,
                &state.deposit_remaining,
            );
        }
        // `read_member` above already rejects a non-member. `remove` shifts the
        // later members down, so join order, which is payout order, is kept.
        if let Some(index) = members.first_index_of(&member) {
            members.remove(index);
        }
        storage::write_members(&env, circle_id, &members);
        env.storage()
            .persistent()
            .remove(&DataKey::Member(circle_id, member.clone()));
        events::leave(&env, circle_id, &member);
    }

    /// Creator only, while Open: remove a member and refund their deposit.
    /// The remaining members keep their join order, so payout order is
    /// unchanged. The creator cannot be removed; they cancel instead.
    pub fn remove_member(env: Env, circle_id: u32, creator: Address, member: Address) {
        creator.require_auth();
        extend_instance(&env);
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_open(&circle, circle_id, &env);
        validation::validate_not_creator(&circle, circle_id, &member, &env);
        let state = storage::read_member(&env, circle_id, &member);
        let mut members = storage::read_members(&env, circle_id);

        if state.deposit_remaining > 0 {
            token::Client::new(&env, &circle.token).transfer(
                &env.current_contract_address(),
                &member,
                &state.deposit_remaining,
            );
        }
        // `remove` shifts the later members down, so join order, which is
        // payout order, is kept. Mirrors `leave`.
        if let Some(index) = members.first_index_of(&member) {
            members.remove(index);
        }
        storage::write_members(&env, circle_id, &members);
        env.storage()
            .persistent()
            .remove(&DataKey::Member(circle_id, member.clone()));
        events::remove(&env, circle_id, &member);
    }

    /// Creator only, while Open: cancel and refund every member's deposit.
    pub fn cancel(env: Env, circle_id: u32, creator: Address) {
        creator.require_auth();
        extend_instance(&env);
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_open(&circle, circle_id, &env);
        cancel_open_circle(&env, circle_id, circle);
    }

    /// Permissionless: once an `Open` circle's `join_deadline` has passed,
    /// anyone may expire it, refunding every member's deposit and marking it
    /// `Cancelled` (#35). No auth is required, so deposits cannot be stranded
    /// by a creator who has disappeared. Not blocked by a pause.
    ///
    /// Panics `BadStatus` unless the circle is `Open` and has a deadline, and
    /// `NotDue` while `timestamp <= join_deadline`.
    pub fn expire(env: Env, circle_id: u32) {
        extend_instance(&env);
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_circle_open(&circle, circle_id, &env);
        let deadline = match circle.join_deadline {
            Some(deadline) => deadline,
            None => fail(&env, Error::BadStatus, "expire", Some(circle_id), None),
        };
        if env.ledger().timestamp() <= deadline {
            fail(&env, Error::NotDue, "expire", Some(circle_id), None);
        }
        events::expire(&env, circle_id);
        cancel_open_circle(&env, circle_id, circle);
    }

    /// Creator only, while Open: hand the creator role to another member
    /// (#36). Requires auth from both `creator` and `new_creator`. Join order,
    /// and so payout order, is unchanged; the old creator becomes an ordinary
    /// member and may `leave`. The circle moves from the old creator's open
    /// circle count to the new one's.
    ///
    /// Panics `NotCreator`, `BadStatus` unless `Open`, `NotMember` if
    /// `new_creator` is not in the circle, `BadParams` if it is already the
    /// creator, and `OpenCircleCapExceeded` if the new creator is at the cap.
    pub fn transfer_creator(env: Env, circle_id: u32, creator: Address, new_creator: Address) {
        creator.require_auth();
        // Before the second `require_auth`: one address cannot authorize the
        // same invocation twice, which would surface as a host auth error.
        if new_creator == creator {
            fail(
                &env,
                Error::BadParams,
                "transfer_creator",
                Some(circle_id),
                Some(&creator),
            );
        }
        new_creator.require_auth();
        let mut circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_open(&circle, circle_id, &env);
        // Panics `NotMember` for an address that is not in the circle.
        storage::read_member(&env, circle_id, &new_creator);

        let config = storage::read_config(&env);
        let new_key = DataKey::OpenCircles(new_creator.clone());
        let new_count: u32 = env.storage().persistent().get(&new_key).unwrap_or(0);
        if new_count >= config.open_circle_cap {
            fail(
                &env,
                Error::OpenCircleCapExceeded,
                "transfer_creator",
                Some(circle_id),
                Some(&creator),
            );
        }
        env.storage().persistent().set(&new_key, &(new_count + 1));
        extend_persistent(&env, &new_key);
        release_open_slot(&env, &creator);

        circle.creator = new_creator.clone();
        storage::write_circle(&env, circle_id, &circle);
        extend_instance(&env);
        events::creator_transferred(&env, circle_id, &creator, &new_creator);
    }

    /// Admin only: pause or unpause new funds entering the contract (#34).
    /// While paused, `create_circle*`, `join`, `join_circle`, `contribute`,
    /// `contribute_for` and `prepay_contribution` revert with `Paused`.
    /// `leave`, `remove_member`, `cancel`, `expire` and `settle_cycle` are never
    /// blocked.
    ///
    /// Settlement keeps running, so a cycle whose deadline passes during a
    /// pause slashes members who could not contribute. Unpause before the
    /// affected deadlines, or account for that.
    /// Requires `config.admin` auth; emits `paused`.
    pub fn set_paused(env: Env, paused: bool) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        env.storage().instance().set(&DataKey::Paused, &paused);
        extend_instance(&env);
        events::paused(&env, paused);
    }

    /// Admin only: emit a `("circle", "metrics")` snapshot every `interval`
    /// settlements (#345). `0` turns the events off (the default). Requires
    /// `config.admin` auth.
    pub fn set_metrics_interval(env: Env, interval: u32) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        metrics::set_interval(&env, interval);
        extend_instance(&env);
    }

    /// Anyone: the protocol counters and the configured interval (#345).
    pub fn get_metrics(env: Env) -> metrics::Metrics {
        metrics::read(&env)
    }

    /// Anyone: whether the contract is paused (#34).
    pub fn is_paused(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false)
    }

    /// Member only, while Active: pay this cycle's contribution.
    pub fn contribute(env: Env, circle_id: u32, member: Address) {
        contribute_inner(env, circle_id, member.clone(), member, false);
    }

    /// Sponsor only, while Active: pay `member`'s contribution for this
    /// cycle (#40). `payer` authorises and funds the transfer; `member` —
    /// who need not sign, and may be travelling or otherwise offline — is
    /// marked paid for the cycle. All of `contribute`'s member checks apply
    /// to `member`: a defaulted or exited member is still rejected, as is a
    /// member who has already paid (by any route) this cycle.
    ///
    /// Emits the usual `contrib` event for the credited member plus a
    /// `contrib_for` event naming both addresses, so existing indexer
    /// consumers are unaffected and new ones can attribute the payment to
    /// the sponsor. Auto-settle behaves exactly as in `contribute`, with
    /// `payer` as the keeper if settlement triggers inline.
    pub fn contribute_for(env: Env, circle_id: u32, payer: Address, member: Address) {
        contribute_inner(env, circle_id, payer, member, true);
    }

    /// The entry point for an incoming token transfer (#342): the call a
    /// wallet, router or token wrapper makes *instead of* a bare `transfer`
    /// to the circle, so the contract can match the transfer to a circle and a
    /// member and credit it in one step.
    ///
    /// SEP-41 tokens never call the recipient of a transfer, so a contract
    /// cannot react to a plain `transfer` and must not take a caller's word
    /// that one happened. This function therefore does not *observe* a
    /// transfer, it *performs* it: it pulls `amount` of `token` from `from`
    /// (who authorizes exactly this call) and credits `member`, who defaults
    /// to `from`. Nothing is credited that did not arrive.
    ///
    /// A transfer that is not exactly what the circle expects is rejected, and
    /// moves nothing: `WrongToken` for a token other than the circle's,
    /// `WrongAmount` for any amount other than one `contribution`, and every
    /// check `contribute` makes (`NotFound`, `BadStatus`, `NotMember`,
    /// `Defaulted`, `Exited`, `AlreadyPaid`, `Paused`) for the circle and the
    /// member. Tokens sent to the circle's address with a bare `transfer` are
    /// not observed and not credited.
    ///
    /// Emits `contrib` (and `contrib_for` when `member` differs from `from`)
    /// as usual, plus `received` with the token and amount. Requires `from`
    /// auth. Use [`expected_contribution`] to learn what to send.
    pub fn receive_transfer(
        env: Env,
        token: Address,
        from: Address,
        amount: i128,
        circle_id: u32,
        member: Option<Address>,
    ) {
        let circle = storage::read_circle(&env, circle_id);
        let credited = member.unwrap_or_else(|| from.clone());
        if token != circle.token {
            fail(
                &env,
                Error::WrongToken,
                "receive_transfer",
                Some(circle_id),
                Some(&from),
            );
        }
        if amount != circle.contribution {
            fail(
                &env,
                Error::WrongAmount,
                "receive_transfer",
                Some(circle_id),
                Some(&from),
            );
        }
        let on_behalf = credited != from;
        contribute_inner(
            env.clone(),
            circle_id,
            from.clone(),
            credited.clone(),
            on_behalf,
        );
        events::received(&env, circle_id, &token, &from, &credited, amount);
    }

    // ---- Anchor deposits (#341) -------------------------------------------

    /// Admin only: allow (`allowed = true`) or remove an anchor, an address the
    /// admin trusts to open and confirm deposits on behalf of members who pay
    /// in fiat through a SEP-24 or SEP-31 anchor. Idempotent. Requires
    /// `config.admin` auth; emits `anchor_set`.
    pub fn set_anchor(env: Env, anchor: Address, allowed: bool) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        let key = DataKey::Anchor(anchor.clone());
        if allowed {
            env.storage().persistent().set(&key, &true);
            extend_persistent(&env, &key);
        } else {
            env.storage().persistent().remove(&key);
        }
        extend_instance(&env);
        events::anchor_set(&env, &anchor, allowed);
    }

    /// Anyone: whether `anchor` is currently an allowed anchor.
    pub fn is_anchor(env: Env, anchor: Address) -> bool {
        env.storage()
            .persistent()
            .get(&DataKey::Anchor(anchor))
            .unwrap_or(false)
    }

    /// Anchor only: announce that `member` of an `Active` circle is paying one
    /// contribution in fiat through this anchor, and that the anchor will fund
    /// it on-chain when that completes (#341).
    ///
    /// `deposit_ref` is the anchor's own unique reference for the transaction
    /// (for example the SHA-256 of its SEP-24 transaction id). `timeout_secs`
    /// says how long the anchor has to confirm, between
    /// [`MIN_ANCHOR_TIMEOUT_SECS`] and [`MAX_ANCHOR_TIMEOUT_SECS`].
    ///
    /// Nothing moves and nothing is held: the contract only records the
    /// promise. Requires `anchor` auth, and that `anchor` is allowed
    /// (`NotAnchor`); `AnchorDepositExists` if the reference is taken; the
    /// circle and member checks of `contribute` apply. Emits `anchor_open`.
    pub fn open_anchor_deposit(
        env: Env,
        anchor: Address,
        circle_id: u32,
        member: Address,
        deposit_ref: BytesN<32>,
        timeout_secs: u64,
    ) {
        anchor.require_auth();
        require_not_paused(&env);
        require_anchor(&env, &anchor, circle_id);
        if !(MIN_ANCHOR_TIMEOUT_SECS..=MAX_ANCHOR_TIMEOUT_SECS).contains(&timeout_secs) {
            fail(
                &env,
                Error::BadParams,
                "open_anchor_deposit",
                Some(circle_id),
                Some(&member),
            );
        }
        let key = DataKey::AnchorDeposit(deposit_ref.clone());
        if env.storage().persistent().has(&key) {
            fail(
                &env,
                Error::AnchorDepositExists,
                "open_anchor_deposit",
                Some(circle_id),
                Some(&member),
            );
        }
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_circle_active(&circle, circle_id, &env);
        let state = storage::read_member(&env, circle_id, &member);
        validation::validate_active_member(&state, circle_id, &member, &env);

        let opened_at = env.ledger().timestamp();
        let expires_at = opened_at.saturating_add(timeout_secs);
        env.storage().persistent().set(
            &key,
            &AnchorDeposit {
                anchor: anchor.clone(),
                circle_id,
                member: member.clone(),
                amount: circle.contribution,
                opened_at,
                expires_at,
                status: AnchorDepositStatus::Pending,
            },
        );
        extend_persistent(&env, &key);
        extend_instance(&env);
        events::anchor_open(&env, circle_id, &anchor, &member, &deposit_ref, expires_at);
    }

    /// Anchor only: the fiat deposit completed, so fund the contribution
    /// (#341). Pulls one `contribution` of the circle's token from `anchor`
    /// and credits the member named when the deposit was opened, exactly as
    /// `contribute_for` does with `anchor` as the sponsor, so every check
    /// `contribute` makes applies at this moment (including `AlreadyPaid`
    /// if the member paid another way while the deposit was pending).
    ///
    /// Only the anchor that opened the deposit may confirm it (`NotAnchor`),
    /// only while it is pending (`AnchorDepositClosed`) and only until its
    /// timeout (`AnchorDepositExpired`). Emits `anchor_conf` plus the usual
    /// `contrib` and `contrib_for`. Requires `anchor` auth.
    pub fn confirm_anchor_deposit(env: Env, anchor: Address, deposit_ref: BytesN<32>) {
        // `anchor`'s authorisation is required by `contribute_inner`, which
        // takes it as the payer. Requiring it here too would be rejected as a
        // duplicate in the same call. The status change below is atomic with
        // that transfer, so a caller who cannot authorise confirms nothing.
        let key = DataKey::AnchorDeposit(deposit_ref.clone());
        let mut deposit = read_anchor_deposit(&env, &deposit_ref);
        if deposit.anchor != anchor || !Self::is_anchor(env.clone(), anchor.clone()) {
            fail(
                &env,
                Error::NotAnchor,
                "confirm_anchor_deposit",
                Some(deposit.circle_id),
                Some(&anchor),
            );
        }
        require_pending(&env, &deposit, "confirm_anchor_deposit");
        if env.ledger().timestamp() > deposit.expires_at {
            fail(
                &env,
                Error::AnchorDepositExpired,
                "confirm_anchor_deposit",
                Some(deposit.circle_id),
                Some(&deposit.member),
            );
        }
        // Effects before the transfer; a failed transfer rolls this back.
        deposit.status = AnchorDepositStatus::Confirmed;
        env.storage().persistent().set(&key, &deposit);
        extend_persistent(&env, &key);
        contribute_inner(
            env.clone(),
            deposit.circle_id,
            anchor.clone(),
            deposit.member.clone(),
            true,
        );
        events::anchor_confirmed(
            &env,
            deposit.circle_id,
            &anchor,
            &deposit.member,
            &deposit_ref,
            deposit.amount,
        );
    }

    /// Anyone: close a pending anchor deposit whose timeout has passed (#341),
    /// so it can no longer be confirmed and shows as `Expired`. Nothing is
    /// refunded because nothing was held. `AnchorDepositNotExpired` before the
    /// timeout, `AnchorDepositClosed` if it is already confirmed or expired.
    /// Emits `anchor_exp`. No auth.
    pub fn expire_anchor_deposit(env: Env, deposit_ref: BytesN<32>) {
        let key = DataKey::AnchorDeposit(deposit_ref.clone());
        let mut deposit = read_anchor_deposit(&env, &deposit_ref);
        require_pending(&env, &deposit, "expire_anchor_deposit");
        if env.ledger().timestamp() <= deposit.expires_at {
            fail(
                &env,
                Error::AnchorDepositNotExpired,
                "expire_anchor_deposit",
                Some(deposit.circle_id),
                Some(&deposit.member),
            );
        }
        deposit.status = AnchorDepositStatus::Expired;
        env.storage().persistent().set(&key, &deposit);
        extend_persistent(&env, &key);
        extend_instance(&env);
        events::anchor_expired(
            &env,
            deposit.circle_id,
            &deposit.anchor,
            &deposit.member,
            &deposit_ref,
        );
    }

    /// Anyone: an anchor deposit by its reference (#341). `AnchorDepositNotFound`
    /// if there is none (or its record has since been archived).
    pub fn get_anchor_deposit(env: Env, deposit_ref: BytesN<32>) -> AnchorDeposit {
        read_anchor_deposit(&env, &deposit_ref)
    }

    /// Anyone: what a transfer must carry to be credited to `member` of
    /// circle `circle_id` right now (#342): the circle's token and its
    /// contribution. `None` if the circle is not `Active`, the address is not
    /// an active member, or the member has already paid this cycle.
    pub fn expected_contribution(
        env: Env,
        circle_id: u32,
        member: Address,
    ) -> Option<(Address, i128)> {
        let circle: Circle = env
            .storage()
            .persistent()
            .get(&DataKey::Circle(circle_id))?;
        if circle.status != CircleStatus::Active {
            return None;
        }
        let state: MemberState = env
            .storage()
            .persistent()
            .get(&DataKey::Member(circle_id, member.clone()))?;
        if !state.is_active()
            || storage::is_paid_or_prepaid(&env, circle_id, circle.current_cycle, &member, &state)
        {
            return None;
        }
        Some((circle.token, circle.contribution))
    }

    /// Member only, while Active: escrow contributions for several cycles
    /// up front (#41), so a member who is travelling or paid irregularly
    /// does not have to act inside every cycle window.
    ///
    /// `cycles` counts from the earliest cycle the member has not yet
    /// paid: the current cycle if it is still unpaid (that cycle is marked
    /// paid immediately, exactly as `contribute` would mark it), otherwise
    /// the next cycle. The remaining cycles are stored in
    /// `MemberState::prepaid_cycles`; each is applied automatically when
    /// its cycle becomes current, and settlement treats the member as paid
    /// for those cycles — no miss, no slash. `cycles * contribution` is
    /// transferred from the member in this call and held by the contract
    /// until each cycle settles.
    ///
    /// Funding is bounded by the cycles the circle has left
    /// (`size - current_cycle`, minus the current cycle when it is already
    /// paid, and counting any prepaid balance the member already holds):
    /// paying for cycles that cannot exist in this circle is `BadParams`,
    /// as is `cycles == 0`. A circle can still end before the prepaid
    /// cycles are consumed — defaults can shorten the rotation — in which
    /// case the unconsumed balance is refunded to the member when the
    /// circle completes (see `settlement`), so prepayment never strands
    /// funds. Emits a `prepaid` event with the cycles funded and amount.
    pub fn prepay_contribution(env: Env, circle_id: u32, member: Address, cycles: u32) {
        member.require_auth();
        extend_instance(&env);
        require_not_paused(&env);
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_circle_active(&circle, circle_id, &env);
        if env.ledger().timestamp() < circle.started_at {
            fail(
                &env,
                Error::NotStarted,
                "prepay_contribution",
                Some(circle_id),
                Some(&member),
            );
        }
        let mut state = storage::read_member(&env, circle_id, &member);
        validation::validate_active_member(&state, circle_id, &member, &env);

        let current_paid = storage::is_paid(&env, circle_id, circle.current_cycle, &member);
        // Cycles after the current one that still exist in this circle.
        // `size` bounds the rotation length; defaults ending the circle
        // early are handled by refunding the unconsumed balance.
        let future_cycles = circle.size - circle.current_cycle - 1;
        let new_future = if current_paid {
            cycles
        } else {
            cycles.saturating_sub(1)
        };
        if cycles == 0
            || cycles > future_cycles + u32::from(!current_paid)
            || state.prepaid_cycles + new_future > future_cycles
        {
            fail(
                &env,
                Error::BadParams,
                "prepay_contribution",
                Some(circle_id),
                Some(&member),
            );
        }

        let amount = circle
            .contribution
            .checked_mul(i128::from(cycles))
            .unwrap_or_else(|| {
                fail(
                    &env,
                    Error::Overflow,
                    "prepay_contribution",
                    Some(circle_id),
                    Some(&member),
                )
            });
        token::Client::new(&env, &circle.token).transfer(
            &member,
            env.current_contract_address(),
            &amount,
        );

        // The first prepaid cycle pays the current cycle immediately when
        // it is still unpaid; the rest wait in `prepaid_cycles` for their
        // own cycles to become current.
        if !current_paid {
            storage::write_paid(&env, circle_id, circle.current_cycle, &member, &circle);
            storage::write_default_streak(&env, circle_id, &member, 0);
        }
        state.prepaid_cycles += new_future;
        storage::write_member(&env, circle_id, &member, &state);
        events::prepaid(&env, circle_id, &member, cycles, amount);
    }

    /// Permissionless crank: anyone may settle a due cycle. `keeper` is the
    /// address that will receive a keeper reward from any slashes this cycle,
    /// proportional to the circle's `keeper_reward_bps`. No auth is required.
    pub fn settle_cycle(env: Env, circle_id: u32, keeper: Address) {
        settlement::settle_cycle(env, circle_id, keeper);
    }

    /// Permissionless crank for circles created with `auto_settle = true`,
    /// meant for a keeper bot to call on a schedule. Settles the current
    /// cycle exactly as `settle_cycle` would, with the same events and the
    /// same keeper reward to `keeper`, and returns `true`. Returns `false`
    /// and changes nothing when the circle is not `Active`, has
    /// `auto_settle = false`, or the cycle is not yet due (unpaid members and
    /// the deadline plus grace not yet passed). No auth is required.
    pub fn settle_if_due(env: Env, circle_id: u32, keeper: Address) -> bool {
        settlement::settle_if_due(env, circle_id, keeper)
    }

    /// Admin only, emergency override (#224): skip the current cycle's
    /// payout entirely instead of settling it — e.g. when the member due
    /// to receive this cycle is irretrievably defaulted and paying anyone
    /// (or slashing the whole circle against the deadline) would be wrong.
    /// The contributions already escrowed for this cycle stay in the
    /// contract as `carried_pot` and are added to the next cycle's pot;
    /// nobody is slashed or has a miss recorded for the skipped cycle, and
    /// the skipped recipient forfeits this turn (marked `received`).
    ///
    /// Guarded by `config.admin` auth and a deadline timelock: panics
    /// `BadStatus` unless the circle is `Active` and the current ledger
    /// time is strictly before the cycle deadline
    /// (`started_at + (current_cycle + 1) * period_secs`) — at or after the
    /// deadline the members' grace-period rights apply and the normal
    /// `settle_cycle` path must be used. Emits a `CycleSkipped` event.
    pub fn force_skip_cycle(env: Env, circle_id: u32) {
        settlement::force_skip_cycle(env, circle_id);
    }

    /// Creator only, before the first cycle settles: store a custom payout
    /// order that overrides the default join order. Requires auth from every
    /// active member so no single party can re-route payouts.
    pub fn set_payout_order(env: Env, circle_id: u32, creator: Address, order: Vec<Address>) {
        creator.require_auth();
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_is_creator(&circle, circle_id, &creator, &env);
        validation::validate_circle_active(&circle, circle_id, &env);
        if circle.current_cycle != 0 {
            fail(
                &env,
                Error::BadStatus,
                "set_payout_order",
                Some(circle_id),
                Some(&creator),
            );
        }
        let members = storage::read_members(&env, circle_id);
        // Require every active member to co-sign.
        for m in members.iter() {
            let st = storage::read_member(&env, circle_id, &m);
            if st.is_active() {
                m.require_auth();
            }
        }
        // Validate that order is a permutation of the member list.
        if order.len() != members.len() {
            fail(
                &env,
                Error::BadOrder,
                "set_payout_order",
                Some(circle_id),
                Some(&creator),
            );
        }
        for m in members.iter() {
            if !order.contains(&m) {
                fail(
                    &env,
                    Error::BadOrder,
                    "set_payout_order",
                    Some(circle_id),
                    Some(&creator),
                );
            }
        }
        storage::write_payout_order(&env, circle_id, &order);
        extend_instance(&env);
        events::order_set(&env, circle_id);
    }

    /// Admin only: set the protocol fee. `fee_bps` must not exceed
    /// [`MAX_FEE_BPS`] (10 %). `fee_recipient` receives the fee each
    /// settlement. Requires `config.admin` auth.
    pub fn set_fee(env: Env, fee_bps: u32, fee_recipient: Address) {
        let mut config: GlobalConfig = storage::read_config(&env);
        config.admin.require_auth();
        if fee_bps > MAX_FEE_BPS {
            fail(&env, Error::FeeTooHigh, "set_fee", None, None);
        }
        config.fee_bps = fee_bps;
        config.fee_recipient = fee_recipient;
        env.storage().instance().set(&DataKey::Config, &config);
        extend_instance(&env);
    }

    /// Admin only: set the referral basis points (0 = disable referrals).
    ///
    /// When a referred member is paid, this fraction of their net payout is
    /// redirected to their referrer (#272). Reverts `BadParams` above
    /// [`BPS_DENOMINATOR`] (100 %), which would drive the recipient's share
    /// negative.
    pub fn set_referral_bps(env: Env, referral_bps: u32) {
        let mut config: GlobalConfig = storage::read_config(&env);
        config.admin.require_auth();
        if referral_bps > BPS_DENOMINATOR {
            fail(&env, Error::BadParams, "set_referral_bps", None, None);
        }
        config.referral_bps = referral_bps;
        env.storage().instance().set(&DataKey::Config, &config);
        extend_instance(&env);
    }

    // ---- Token allow-list (#260) ------------------------------------------

    /// Admin only: add `token` to the allow-list. Idempotent. Requires
    /// `config.admin` auth. Has no effect on circle creation until the
    /// allow-list is enabled with [`set_token_allowlist_enabled`].
    pub fn add_token_allowlist(env: Env, token: Address) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        let key = DataKey::TokenAllowed(token.clone());
        env.storage().persistent().set(&key, &true);
        extend_persistent(&env, &key);
        extend_instance(&env);
        events::token_allowed(&env, &token, true);
    }

    /// Admin only: remove `token` from the allow-list. Idempotent. Requires
    /// `config.admin` auth.
    pub fn remove_token_allowlist(env: Env, token: Address) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        env.storage()
            .persistent()
            .remove(&DataKey::TokenAllowed(token.clone()));
        extend_instance(&env);
        events::token_allowed(&env, &token, false);
    }

    /// Admin only: enable or disable allow-list enforcement on `create_circle`.
    /// When disabled (the default) any token may be used. Requires
    /// `config.admin` auth.
    pub fn set_token_allowlist_enabled(env: Env, enabled: bool) {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        env.storage()
            .instance()
            .set(&DataKey::AllowlistEnabled, &enabled);
        extend_instance(&env);
        events::allowlist_set(&env, enabled);
    }

    /// Admin only: set `token`'s allow-list membership in one call (#28) —
    /// `true` adds it, `false` removes it. A thin convenience wrapper over
    /// [`add_token_allowlist`] / [`remove_token_allowlist`]; both require
    /// `config.admin` auth, so this does too.
    pub fn set_token_allowed(env: Env, token: Address, allowed: bool) {
        if allowed {
            Self::add_token_allowlist(env, token);
        } else {
            Self::remove_token_allowlist(env, token);
        }
    }

    /// Anyone: whether `token` is currently on the allow-list.
    pub fn is_token_allowed(env: Env, token: Address) -> bool {
        env.storage()
            .persistent()
            .get(&DataKey::TokenAllowed(token))
            .unwrap_or(false)
    }

    /// Anyone: whether allow-list enforcement is currently enabled.
    pub fn token_allowlist_enabled(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::AllowlistEnabled)
            .unwrap_or(false)
    }

    // ---- Protocol fee accounting (#261) -----------------------------------

    /// Anyone: the cumulative protocol fees transferred to the fee recipient
    /// since the counter was last reset — settlement fees (`fee_bps`,
    /// streamed as each cycle settles, #261) plus flat creation fees charged
    /// in `create_circle` (#217). This is the running total for accounting,
    /// not a balance held by the contract.
    pub fn get_total_fees_collected(env: Env) -> i128 {
        env.storage()
            .instance()
            .get(&DataKey::TotalFees)
            .unwrap_or(0)
    }

    /// Admin only: reset the cumulative fee counter to zero and return the
    /// amount that was recorded. Fees are already paid out to the fee recipient
    /// at settlement time; this acknowledges that total for off-chain
    /// accounting. Requires `config.admin` auth.
    pub fn withdraw_fees(env: Env) -> i128 {
        let config = storage::read_config(&env);
        config.admin.require_auth();
        let total: i128 = env
            .storage()
            .instance()
            .get(&DataKey::TotalFees)
            .unwrap_or(0);
        env.storage().instance().set(&DataKey::TotalFees, &0i128);
        extend_instance(&env);
        events::fees_withdrawn(&env, &config.fee_recipient, total);
        total
    }

    /// Swap the payout positions of two members in an Open or Active circle.
    /// Both members must auth. Neither may have already received a payout,
    /// defaulted or been exited.
    pub fn swap_positions(env: Env, circle_id: u32, a: Address, b: Address) {
        a.require_auth();
        b.require_auth();
        let st_a = storage::read_member(&env, circle_id, &a);
        let st_b = storage::read_member(&env, circle_id, &b);
        if st_a.received || !st_a.is_active() || st_b.received || !st_b.is_active() {
            fail(
                &env,
                Error::CannotSwap,
                "swap_positions",
                Some(circle_id),
                None,
            );
        }
        let mut members = storage::read_members(&env, circle_id);
        let idx_a = members.first_index_of(&a).unwrap_or_else(|| {
            fail(
                &env,
                Error::NotMember,
                "swap_positions",
                Some(circle_id),
                Some(&a),
            )
        });
        let idx_b = members.first_index_of(&b).unwrap_or_else(|| {
            fail(
                &env,
                Error::NotMember,
                "swap_positions",
                Some(circle_id),
                Some(&b),
            )
        });
        members.set(idx_a, b.clone());
        members.set(idx_b, a.clone());
        storage::write_members(&env, circle_id, &members);
        events::swap_pos(&env, circle_id, &a, &b);
        extend_instance(&env);
    }

    /// Any member: flag a settled cycle as disputed during the dispute window.
    ///
    /// Reverts with [`Error::DisputeWindowClosed`] if the window has elapsed
    /// or the circle has no dispute window, and with [`Error::AlreadyDisputed`]
    /// if `disputer` has already filed a dispute for this cycle.
    pub fn dispute_settlement(env: Env, circle_id: u32, cycle: u32, disputer: Address) {
        disputer.require_auth();
        // Caller must be a member.
        if !env
            .storage()
            .persistent()
            .has(&DataKey::Member(circle_id, disputer.clone()))
        {
            fail(
                &env,
                Error::NotMember,
                "dispute_settlement",
                Some(circle_id),
                Some(&disputer),
            );
        }
        let circle = storage::read_circle(&env, circle_id);
        // Dispute window must be enabled.
        if circle.dispute_window_secs == 0 {
            fail(
                &env,
                Error::DisputeWindowClosed,
                "dispute_settlement",
                Some(circle_id),
                Some(&disputer),
            );
        }
        // The cycle must have been settled (SettledAt exists).
        let settled_at: Option<u64> = env
            .storage()
            .temporary()
            .get(&DataKey::SettledAt(circle_id, cycle));
        let settled_at = match settled_at {
            Some(t) => t,
            None => fail(
                &env,
                Error::DisputeWindowClosed,
                "dispute_settlement",
                Some(circle_id),
                Some(&disputer),
            ),
        };
        // Check the window is still open.
        let now = env.ledger().timestamp();
        if now > settled_at.saturating_add(circle.dispute_window_secs) {
            fail(
                &env,
                Error::DisputeWindowClosed,
                "dispute_settlement",
                Some(circle_id),
                Some(&disputer),
            );
        }
        // Guard against duplicate disputes from the same address.
        let dispute_key = DataKey::Disputed(circle_id, cycle);
        if env
            .storage()
            .temporary()
            .get::<_, bool>(&dispute_key)
            .unwrap_or(false)
        {
            fail(
                &env,
                Error::AlreadyDisputed,
                "dispute_settlement",
                Some(circle_id),
                Some(&disputer),
            );
        }
        env.storage().temporary().set(&dispute_key, &true);
        events::disputed(&env, circle_id, cycle, &disputer);
        extend_instance(&env);
    }

    // ---- Views ------------------------------------------------------------

    /// Anyone: returns the full record of a circle.
    /// Panics `NotFound` if the circle does not exist.
    pub fn get_circle(env: Env, circle_id: u32) -> Circle {
        storage::read_circle(&env, circle_id)
    }

    /// Anyone: returns the circle's members in default payout order (join
    /// order, unless shuffled at activation or changed by `swap_positions`).
    /// Panics `NotFound` if the circle does not exist.
    pub fn get_members(env: Env, circle_id: u32) -> Vec<Address> {
        storage::read_members(&env, circle_id)
    }

    /// Anyone: returns a member's remaining deposit, payout and default status.
    /// Panics `NotMember` if `member` is not in the circle.
    pub fn get_member(env: Env, circle_id: u32, member: Address) -> MemberState {
        storage::read_member(&env, circle_id, &member)
    }

    /// Returns `member`'s remaining escrowed deposit in `circle_id` — the
    /// deposit still held against them, after any slashes for missed
    /// contributions (#235). This is exactly `MemberState::deposit_remaining`
    /// for the member, as a lightweight scalar for members and frontends.
    ///
    /// Read-only: it reads persistent storage directly and never extends
    /// the entry's TTL. Returns `0` for an unknown circle or a member who
    /// is not (or is no longer) in the circle — including members whose
    /// deposit was fully slashed or refunded, whose `deposit_remaining`
    /// is also `0`.
    pub fn get_deposit_remaining(env: Env, circle_id: u32, member: Address) -> i128 {
        env.storage()
            .persistent()
            .get::<_, MemberState>(&DataKey::Member(circle_id, member))
            .map(|state| state.deposit_remaining)
            .unwrap_or(0)
    }

    /// Anyone: unix time by which the current cycle must settle, or `0` when
    /// the circle is not `Active` (`Open`, `Completed` or `Cancelled`), since
    /// none of those has a cycle running. Panics `NotFound` if the circle
    /// does not exist.
    pub fn cycle_deadline(env: Env, circle_id: u32) -> u64 {
        let circle = storage::read_circle(&env, circle_id);
        // Only an `Active` circle has a running cycle. An `Open` one has
        // `started_at == 0`, so the deadline would be a date in 1970.
        if circle.status != CircleStatus::Active {
            return 0;
        }
        settlement::cycle_deadline(&env, circle_id, &circle, circle.current_cycle)
    }

    /// Anyone: returns how many circles were ever created. Ids run from 0 to
    /// `total_circles - 1`.
    pub fn total_circles(env: Env) -> u32 {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    }

    // ---- New views (#66 #67 #68 #69) --------------------------------------

    /// Returns the global configuration set at initialization.
    /// Panics `NotInitialized` if called before `initialize`.
    pub fn get_config(env: Env) -> GlobalConfig {
        storage::read_config(&env)
    }

    /// Returns up to `limit` circles starting from `start` (inclusive).
    /// `limit` is capped at [`MAX_PAGE_SIZE`]. Ids past `total_circles` are
    /// silently absent from the result.
    ///
    /// Pagination behaviour (#236), pinned down so callers can rely on it:
    ///
    /// - Circle ids are dense: circle `id` is stored for every
    ///   `0 <= id < total_circles`, and ids are never reused. Cancelling a
    ///   circle does **not** delete its entry — it stays in the page with
    ///   status `Cancelled` — so ids never become sparse and a page is
    ///   never short merely because a circle in the middle was cancelled.
    /// - A page therefore contains exactly `min(limit, MAX_PAGE_SIZE)`
    ///   circles, except when it runs into the end of the id range (or
    ///   `limit` is `0`), so a short page *does* mean the range from
    ///   `start` is exhausted. Callers that want that signal explicitly
    ///   (rather than inferring it from the page length) should use
    ///   [`get_circles_paged`](Self::get_circles_paged), which also returns
    ///   `has_more`.
    pub fn get_circles(env: Env, start: u32, limit: u32) -> Vec<(u32, Circle)> {
        circles_page(&env, start, limit).0
    }

    /// Like [`get_circles`](Self::get_circles), but also returns `has_more`:
    /// `true` when more circle ids exist beyond the returned page
    /// (`start + returned` is still below `total_circles`, taking the
    /// [`MAX_PAGE_SIZE`] cap on `limit` into account), `false` once the
    /// page has reached the last circle. With `limit = 0` the page is
    /// empty and `has_more` is `true` exactly when `start < total_circles`.
    /// See `get_circles` for the pinned pagination behaviour (#236):
    /// cancelled circles are included in pages (status `Cancelled`), so
    /// paging by `start = last_returned_id + 1` walks every circle exactly
    /// once while `has_more` is `true`.
    pub fn get_circles_paged(env: Env, start: u32, limit: u32) -> (Vec<(u32, Circle)>, bool) {
        circles_page(&env, start, limit)
    }

    /// Returns the 0-based cycle in which `member` is due to receive the payout.
    /// Defaulted members ahead of `member` in join order are skipped so their
    /// removed slot does not delay those behind them.
    /// Panics `Defaulted` if `member` itself has defaulted, `Exited` if they
    /// were exited.
    /// Panics `NotMember` if `member` is not in the circle.
    pub fn payout_position(env: Env, circle_id: u32, member: Address) -> u32 {
        let members = storage::read_members(&env, circle_id);
        let member_state = storage::read_member(&env, circle_id, &member);
        validation::validate_active_member(&member_state, circle_id, &member, &env);
        let mut pos = 0u32;
        for m in members.iter() {
            let state = storage::read_member(&env, circle_id, &m);
            if state.is_active() {
                if m == member {
                    return pos;
                }
                pos += 1;
            }
        }
        fail(
            &env,
            Error::NotMember,
            "payout_position",
            Some(circle_id),
            Some(&member),
        )
    }

    /// Returns `true` when `member` is currently in the circle's member list,
    /// `false` for addresses that never joined or that left before activation.
    pub fn is_member(env: Env, circle_id: u32, member: Address) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::Member(circle_id, member))
    }

    /// Returns `true` when `member` has already contributed to the circle's
    /// current cycle, `false` otherwise (including after `settle_cycle` removes
    /// the flag).
    pub fn has_paid(env: Env, circle_id: u32, member: Address) -> bool {
        let circle = storage::read_circle(&env, circle_id);
        if storage::is_paid(&env, circle_id, circle.current_cycle, &member) {
            return true;
        }
        // A prepaid cycle applied to (or still awaiting) the current cycle
        // counts as paid (#41); non-members simply have no state to read.
        env.storage()
            .persistent()
            .get::<_, MemberState>(&DataKey::Member(circle_id, member.clone()))
            .map(|st| st.prepaid_cycles > 0)
            .unwrap_or(false)
    }

    /// Returns how many future cycles after the current one `member` has
    /// already funded with `prepay_contribution` (#41). Panics `NotMember`
    /// if `member` is not in the circle.
    pub fn get_prepaid_cycles(env: Env, circle_id: u32, member: Address) -> u32 {
        storage::read_member(&env, circle_id, &member).prepaid_cycles
    }

    /// Returns whether `member` has contributed during the current cycle.
    /// Unknown circles and non-members return false. This reads the flag
    /// directly and does not extend its TTL.
    pub fn get_member_contributed(env: Env, circle_id: u32, member: Address) -> bool {
        if !env.storage().persistent().has(&DataKey::Circle(circle_id))
            || !env
                .storage()
                .persistent()
                .has(&DataKey::Member(circle_id, member.clone()))
        {
            return false;
        }
        let circle = storage::read_circle(&env, circle_id);
        let state = storage::read_member(&env, circle_id, &member);
        storage::is_paid_or_prepaid(&env, circle_id, circle.current_cycle, &member, &state)
    }

    /// Returns payout order: an explicitly configured order when present,
    /// otherwise the join order (already shuffled at activation if requested).
    /// Unknown circles return an empty vector.
    pub fn get_payout_order(env: Env, circle_id: u32) -> Vec<Address> {
        if !env.storage().persistent().has(&DataKey::Circle(circle_id)) {
            return Vec::new(&env);
        }
        storage::read_payout_order(&env, circle_id)
            .unwrap_or_else(|| storage::read_members(&env, circle_id))
    }

    /// Returns the CARGO_PKG_VERSION of this build as a string.
    pub fn version(env: Env) -> String {
        String::from_str(&env, env!("CARGO_PKG_VERSION"))
    }

    // ---- New views (#62 #63 #64 #65) --------------------------------------

    /// Returns the members who have not yet paid in the current cycle,
    /// excluding any member who has defaulted or been exited (they can never
    /// pay again).
    pub fn get_unpaid(env: Env, circle_id: u32) -> Vec<Address> {
        let circle = storage::read_circle(&env, circle_id);
        let members = storage::read_members(&env, circle_id);
        let cycle = circle.current_cycle;
        let mut unpaid = vec![&env];
        for m in members.iter() {
            let st = storage::read_member(&env, circle_id, &m);
            if st.is_active() && !storage::is_paid_or_prepaid(&env, circle_id, cycle, &m, &st) {
                unpaid.push_back(m);
            }
        }
        unpaid
    }

    /// Returns the first member in join order who is active (not defaulted
    /// or exited)
    /// and has not yet received the pot, or `None` when every active member
    /// has already been paid out.
    pub fn next_recipient(env: Env, circle_id: u32) -> Option<Address> {
        let members = storage::read_members(&env, circle_id);
        for m in members.iter() {
            let st = storage::read_member(&env, circle_id, &m);
            if !st.received && st.is_active() {
                return Some(m);
            }
        }
        None
    }

    /// Returns `true` when the current cycle is ready to settle: either every
    /// active member has already contributed, or the cycle deadline has passed.
    /// Returns `false` for circles that are not currently Active.
    pub fn is_due(env: Env, circle_id: u32) -> bool {
        let circle = storage::read_circle(&env, circle_id);
        if circle.status != CircleStatus::Active {
            return false;
        }
        let members = storage::read_members(&env, circle_id);
        let cycle = circle.current_cycle;
        let now = env.ledger().timestamp();
        let deadline = settlement::cycle_deadline(&env, circle_id, &circle, cycle);
        if now > deadline {
            return true;
        }
        for m in members.iter() {
            let st = storage::read_member(&env, circle_id, &m);
            if !st.is_active() {
                continue;
            }
            if !storage::is_paid_or_prepaid(&env, circle_id, cycle, &m, &st) {
                return false;
            }
        }
        true
    }

    /// Returns the pot that would be collected if `settle_cycle` ran right now:
    /// each active member's contribution when they have paid, or the slash
    /// amount (`min(deposit_remaining, contribution)`) when they have not,
    /// plus any pot carried over from a force-skipped cycle (`carried_pot`,
    /// #224). Defaulted and exited members do not contribute to the pot.
    pub fn pot_preview(env: Env, circle_id: u32) -> i128 {
        let circle = storage::read_circle(&env, circle_id);
        let members = storage::read_members(&env, circle_id);
        let cycle = circle.current_cycle;
        // Contributions rolled over from a force-skipped cycle (#224) are
        // part of the next payout, exactly as `settle_cycle` treats them.
        let mut pot: i128 = circle.carried_pot;
        for m in members.iter() {
            let st = storage::read_member(&env, circle_id, &m);
            if !st.is_active() {
                continue;
            }
            if storage::is_paid_or_prepaid(&env, circle_id, cycle, &m, &st) {
                pot += circle.contribution;
            } else {
                let slash = core::cmp::min(st.deposit_remaining, circle.contribution);
                pot += slash;
            }
        }
        pot
    }

    // ---- Issue #273: member lifetime stats --------------------------------

    /// Returns the lifetime statistics for `member`: how many circles they have
    /// joined, completed without defaulting, and been marked defaulted in.
    ///
    /// The stats are maintained in an O(1) per-address index that is updated at
    /// join time and at settlement. A new address with no history returns all
    /// zeros.
    pub fn get_member_stats(env: Env, member: Address) -> MemberStats {
        storage::read_member_stats(&env, &member)
    }

    // ---- Issue #268: Recoverable circles ----------------------------------

    /// Admin only: stall an `Active` circle after a full-default event (#268).
    ///
    /// Moves the circle to `Stalled` and records `full_default_at` so the
    /// 24 h recovery time-lock starts now. A stalled circle accepts no
    /// contributions or settlements until [`resume_circle`] reactivates it.
    /// Reverts `BadStatus` unless the circle is currently `Active`.
    pub fn stall_circle(env: Env, circle_id: u32) {
        let config: GlobalConfig = storage::read_config(&env);
        config.admin.require_auth();
        let mut circle = storage::read_circle(&env, circle_id);
        if circle.status != CircleStatus::Active {
            fail(
                &env,
                Error::BadStatus,
                "stall_circle",
                Some(circle_id),
                None,
            );
        }
        circle.status = CircleStatus::Stalled;
        circle.full_default_at = Some(env.ledger().timestamp());
        storage::write_circle(&env, circle_id, &circle);
        extend_instance(&env);
        events::stalled(&env, circle_id, &config.admin);
    }

    /// Admin only: resume a stalled circle after the 24 h time-lock.
    ///
    /// A circle enters `Stalled` status when every remaining active member
    /// defaults in a single cycle. After 24 hours the admin may call this to
    /// reset status to `Active` so contributions for the next cycle can begin.
    pub fn resume_circle(env: Env, circle_id: u32) {
        let config: GlobalConfig = storage::read_config(&env);
        config.admin.require_auth();
        let mut circle = storage::read_circle(&env, circle_id);
        if circle.status != CircleStatus::Stalled {
            fail(
                &env,
                Error::BadStatus,
                "resume_circle",
                Some(circle_id),
                None,
            );
        }
        let stalled_at = circle.full_default_at.unwrap_or(0);
        let now = env.ledger().timestamp();
        if now < stalled_at.saturating_add(RESUME_TIMELOCK_SECS) {
            fail(
                &env,
                Error::TimeLockActive,
                "resume_circle",
                Some(circle_id),
                None,
            );
        }
        circle.status = CircleStatus::Active;
        circle.full_default_at = None;
        circle.current_cycle += 1;
        storage::write_circle(&env, circle_id, &circle);
        extend_instance(&env);
        events::resume(&env, circle_id, &config.admin);
    }

    // ---- Issue #269: Transfer circle membership ---------------------------

    /// Transfer membership from the caller to `new_member`. Both the current
    /// member and the new member must authorise. The new member takes the
    /// caller's payout slot and deposit balance; they must not already be
    /// a member of the circle. Only allowed while the circle is Active and
    /// the current member has not yet received their payout.
    pub fn transfer_membership(env: Env, circle_id: u32, old_member: Address, new_member: Address) {
        old_member.require_auth();
        new_member.require_auth();
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_circle_active(&circle, circle_id, &env);
        let mut members = storage::read_members(&env, circle_id);
        // new_member must not already be in the circle.
        if members.contains(&new_member) {
            fail(
                &env,
                Error::AlreadyMember,
                "transfer_membership",
                Some(circle_id),
                Some(&new_member),
            );
        }
        let state = storage::read_member(&env, circle_id, &old_member);
        if state.received {
            fail(
                &env,
                Error::BadStatus,
                "transfer_membership",
                Some(circle_id),
                Some(&old_member),
            );
        }
        // Replace old_member's slot in the members Vec.
        let idx = match members.first_index_of(&old_member) {
            Some(i) => i,
            None => fail(
                &env,
                Error::NotMember,
                "transfer_membership",
                Some(circle_id),
                Some(&old_member),
            ),
        };
        members.set(idx, new_member.clone());
        storage::write_members(&env, circle_id, &members);
        // Move the MemberState to the new member's key.
        storage::write_member(&env, circle_id, &new_member, &state);
        env.storage()
            .persistent()
            .remove(&DataKey::Member(circle_id, old_member.clone()));
        extend_instance(&env);
        events::transfer_member(&env, circle_id, &old_member, &new_member);
    }

    // ---- Issue #270: Delegate contribution --------------------------------

    /// Member only: approve `delegate` to call `contribute_for` on your behalf
    /// in this circle. Auth from the approving member is required.
    pub fn approve_delegate(env: Env, circle_id: u32, member: Address, delegate: Address) {
        member.require_auth();
        // Ensure the member is actually in the circle.
        let _ = storage::read_member(&env, circle_id, &member);
        let key = DataKey::DelegateApproval(circle_id, member.clone(), delegate.clone());
        env.storage().persistent().set(&key, &true);
        extend_persistent(&env, &key);
        extend_instance(&env);
    }

    /// Pay the current cycle's contribution on behalf of `on_behalf_of`.
    /// The caller (`payer`) transfers the funds; the payment is recorded
    /// against `on_behalf_of`. Requires a prior `approve_delegate` from
    /// `on_behalf_of` or that `payer == on_behalf_of`.
    ///
    /// Distinct from `contribute_for` (#40), which lets any payer sponsor
    /// any member without prior approval; this delegate-gated path is for
    /// callers who want that restriction.
    pub fn contribute_for_delegate(
        env: Env,
        circle_id: u32,
        payer: Address,
        on_behalf_of: Address,
    ) {
        payer.require_auth();
        if payer != on_behalf_of {
            let approval_key =
                DataKey::DelegateApproval(circle_id, on_behalf_of.clone(), payer.clone());
            let approved: bool = env
                .storage()
                .persistent()
                .get(&approval_key)
                .unwrap_or(false);
            if !approved {
                fail(
                    &env,
                    Error::NotDelegate,
                    "contribute_for_delegate",
                    Some(circle_id),
                    Some(&payer),
                );
            }
        }
        let circle = storage::read_circle(&env, circle_id);
        validation::validate_circle_active(&circle, circle_id, &env);
        if env.ledger().timestamp() < circle.started_at {
            fail(
                &env,
                Error::NotStarted,
                "contribute_for_delegate",
                Some(circle_id),
                Some(&on_behalf_of),
            );
        }
        let state = storage::read_member(&env, circle_id, &on_behalf_of);
        validation::validate_active_member(&state, circle_id, &on_behalf_of, &env);
        let key = DataKey::Paid(circle_id, circle.current_cycle, on_behalf_of.clone());
        let paid = env.storage().temporary().get(&key).unwrap_or(false);
        validation::validate_not_paid(paid, circle_id, &on_behalf_of, &env);
        let this = env.current_contract_address();
        token::Client::new(&env, &circle.token).transfer(&payer, &this, &circle.contribution);
        env.storage().temporary().set(&key, &true);
        events::delegate_contrib(&env, circle_id, &payer, &on_behalf_of, circle.current_cycle);
    }

    /// Testing only (#238): assert the economic balance invariant for every
    /// circle/tokens pair escrowed by this contract:
    ///
    /// ```text
    /// token.balance(contract) == Σ deposit_remaining          (still at risk)
    ///                             + contributions escrowed      (current cycle, unpaid-out)
    ///                             + carried_pot                 (force-skipped cycles)
    /// ```
    ///
    /// Equivalently, total deposited equals total at risk plus total already
    /// paid out (pots, keeper rewards, protocol fees and deposit refunds):
    /// every escrowed token is accounted for by exactly one of those buckets.
    /// Aggregating per token over *all* circles keeps the check sound when
    /// several circles share one token.
    ///
    /// Exists only under `#[cfg(test)]`, so it never appears in the deployed
    /// wasm spec. Returns `Ok(())` when the invariant holds and panics with a
    /// human-readable message otherwise.
    #[cfg(test)]
    pub fn assert_balance_invariant(env: Env, circle_id: u32) -> Result<(), Error> {
        // `read_circle` panics `NotFound` for an unknown id.
        let _ = storage::read_circle(&env, circle_id);
        let total: u32 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
        let mut tokens: Vec<Address> = vec![&env];
        let mut accounted: Vec<i128> = vec![&env];
        for id in 0..total {
            let circle = storage::read_circle(&env, id);
            let mut acct: i128 = circle.carried_pot;
            let members = storage::read_members(&env, id);
            for m in members.iter() {
                let st = storage::read_member(&env, id, &m);
                acct += st.deposit_remaining;
                if circle.status == CircleStatus::Active
                    && storage::is_paid(&env, id, circle.current_cycle, &m)
                {
                    acct += circle.contribution;
                }
            }
            let mut found = false;
            for i in 0..tokens.len() {
                if tokens.get_unchecked(i) == circle.token {
                    let updated = accounted.get_unchecked(i) + acct;
                    accounted.set(i, updated);
                    found = true;
                    break;
                }
            }
            if !found {
                tokens.push_back(circle.token.clone());
                accounted.push_back(acct);
            }
        }
        for i in 0..tokens.len() {
            let tok_addr = tokens.get_unchecked(i);
            let expected = accounted.get_unchecked(i);
            let held = token::Client::new(&env, &tok_addr).balance(&env.current_contract_address());
            if held != expected {
                panic!(
                    "assert_balance_invariant failed for circle {}: contract holds {} but accounting expects {} (deposits remaining + escrowed contributions + carried pot); total deposited must equal total at risk plus total paid out",
                    circle_id, held, expected
                );
            }
        }
        Ok(())
    }
}

fn read_anchor_deposit(env: &Env, deposit_ref: &BytesN<32>) -> AnchorDeposit {
    env.storage()
        .persistent()
        .get(&DataKey::AnchorDeposit(deposit_ref.clone()))
        .unwrap_or_else(|| {
            fail(
                env,
                Error::AnchorDepositNotFound,
                "read_anchor_deposit",
                None,
                None,
            )
        })
}

fn require_pending(env: &Env, deposit: &AnchorDeposit, site: &'static str) {
    if deposit.status != AnchorDepositStatus::Pending {
        fail(
            env,
            Error::AnchorDepositClosed,
            site,
            Some(deposit.circle_id),
            Some(&deposit.member),
        );
    }
}

fn require_anchor(env: &Env, anchor: &Address, circle_id: u32) {
    let allowed: bool = env
        .storage()
        .persistent()
        .get(&DataKey::Anchor(anchor.clone()))
        .unwrap_or(false);
    if !allowed {
        fail(
            env,
            Error::NotAnchor,
            "require_anchor",
            Some(circle_id),
            Some(anchor),
        );
    }
}

/// One page of circles plus its `has_more` flag (#236), shared by
/// `get_circles` and `get_circles_paged`. `has_more` is `true` exactly when
/// `end < total_circles`, i.e. when circle ids remain beyond `start` past
/// the (capped) page: `false` when `start` is at or past the last circle.
fn circles_page(env: &Env, start: u32, limit: u32) -> (Vec<(u32, Circle)>, bool) {
    let total: u32 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
    let effective_limit = limit.min(MAX_PAGE_SIZE);
    let end = total.min(start.saturating_add(effective_limit));
    let mut result: Vec<(u32, Circle)> = Vec::new(env);
    for id in start..end {
        let circle = storage::read_circle(env, id);
        result.push_back((id, circle));
    }
    (result, end < total)
}

fn require_not_paused(env: &Env) {
    if env
        .storage()
        .instance()
        .get(&DataKey::Paused)
        .unwrap_or(false)
    {
        fail(env, Error::Paused, "require_not_paused", None, None);
    }
}

/// One fewer `Open` circle counted against `creator`'s cap.
fn release_open_slot(env: &Env, creator: &Address) {
    let key = DataKey::OpenCircles(creator.clone());
    let count: u32 = env.storage().persistent().get(&key).unwrap_or(0);
    if count > 0 {
        env.storage().persistent().set(&key, &(count - 1));
        extend_persistent(env, &key);
    }
}

/// Refunds every member of an `Open` circle and marks it `Cancelled`. The one
/// cancel path, shared by `cancel`, `expire` (#35) and a sole creator's
/// `leave` (#37); callers do the authorization and status checks.
fn cancel_open_circle(env: &Env, circle_id: u32, mut circle: Circle) {
    let members = storage::read_members(env, circle_id);
    let tok = token::Client::new(env, &circle.token);
    let total_members = members.len();
    let mut refunded_count: u32 = 0;
    for m in members.iter() {
        let mut state = storage::read_member(env, circle_id, &m);
        if state.deposit_remaining > 0 {
            let amount = state.deposit_remaining;
            tok.transfer(&env.current_contract_address(), &m, &amount);
            state.deposit_remaining = 0;
            storage::write_member(env, circle_id, &m, &state);
            events::refund(env, circle_id, &m, amount);
            refunded_count += 1;
        }
    }
    circle.status = CircleStatus::Cancelled;
    circle.ended_at = env.ledger().timestamp();
    storage::write_circle(env, circle_id, &circle);
    events::cancel(env, circle_id);
    // #223: an `Open` circle is by definition not yet full, so a cancel is
    // always a partial-member cancel; report how many deposits were actually
    // refunded vs. the member count for indexer reconciliation.
    events::cancel_partial(env, circle_id, refunded_count, total_members);
    release_open_slot(env, &circle.creator);
}

fn create_circle_from_params(env: Env, creator: Address, params: CircleParams) -> u32 {
    create_circle_inner(
        env,
        creator,
        params.token,
        params.contribution,
        params.deposit,
        params.size,
        params.period_secs,
        0,
        None,
        0,
        false,
        false,
        0,
        params.max_misses,
        params.min_score,
        params.max_defaults,
        params.name,
        params.description,
        params.invite_only,
        params.join_deadline,
        params.slash_bps,
        params.post_payout_lock_secs,
        false,
        0,
    )
}

fn validate_circle_template(env: &Env, name: &Bytes, params: &CircleParams) {
    if name.is_empty() {
        fail(
            env,
            Error::BadParams,
            "validate_circle_template",
            None,
            None,
        );
    }
    validation::validate_circle_metadata(name, &None, env);
    validation::validate_circle_metadata(&params.name, &params.description, env);
    validation::validate_create_params(
        params.contribution,
        params.deposit,
        params.size,
        params.period_secs,
        env,
    );
}

#[allow(clippy::too_many_arguments)]
fn create_circle_inner(
    env: Env,
    creator: Address,
    token: Address,
    contribution: i128,
    deposit: i128,
    size: u32,
    period_secs: u64,
    grace_secs: u64,
    meta: Option<BytesN<32>>,
    start_at: u64,
    auto_settle: bool,
    randomize_order: bool,
    keeper_reward_bps: u32,
    max_misses: u32,
    min_score: Option<u32>,
    max_defaults: Option<u32>,
    name: Bytes,
    description: Option<Bytes>,
    invite_only: bool,
    join_deadline: Option<u64>,
    slash_bps: u32,
    post_payout_lock_secs: u64,
    auto_renew: bool,
    dispute_window_secs: u64,
) -> u32 {
    creator.require_auth();
    require_not_paused(&env);
    if join_deadline.is_some_and(|deadline| deadline <= env.ledger().timestamp()) {
        fail(
            &env,
            Error::BadParams,
            "create_circle_inner",
            None,
            Some(&creator),
        );
    }
    validation::validate_create_params(contribution, deposit, size, period_secs, &env);
    validation::validate_token_sep41(&env, &token);
    validation::validate_cycle_span(size, period_secs, &env);
    validation::validate_circle_metadata(&name, &description, &env);

    // #218: cap the keeper reward the creator may configure. Without this a
    // creator could set `keeper_reward_bps` to 10 000 and drain every
    // slashed unit to whoever calls `settle_cycle`.
    if keeper_reward_bps > MAX_KEEPER_REWARD_BPS {
        fail(
            &env,
            Error::BadParams,
            "create_circle_inner",
            None,
            Some(&creator),
        );
    }

    // #228: a circle may slash a fraction of a missed contribution, never
    // more than the whole of it.
    if slash_bps > MAX_SLASH_BPS {
        fail(
            &env,
            Error::BadParams,
            "create_circle_inner",
            None,
            Some(&creator),
        );
    }

    // #260: when the token allow-list is enforced, reject any token that is
    // not on it before escrowing the creator's deposit.
    let allowlist_enabled: bool = env
        .storage()
        .instance()
        .get(&DataKey::AllowlistEnabled)
        .unwrap_or(false);
    if allowlist_enabled
        && !env
            .storage()
            .persistent()
            .get(&DataKey::TokenAllowed(token.clone()))
            .unwrap_or(false)
    {
        fail(
            &env,
            Error::TokenNotAllowed,
            "create_circle_inner",
            None,
            Some(&creator),
        );
    }

    let config: GlobalConfig = storage::read_config(&env);
    validation::validate_min_contribution(contribution, config.min_contribution, &env);
    let open_key = DataKey::OpenCircles(creator.clone());
    let open_count: u32 = env.storage().persistent().get(&open_key).unwrap_or(0);
    if open_count >= config.open_circle_cap {
        fail(
            &env,
            Error::OpenCircleCapExceeded,
            "create_circle_inner",
            None,
            Some(&creator),
        );
    }

    let id: u32 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);

    // #217: charge the flat creation fee to `fee_recipient` before any
    // escrow, so a creator who cannot pay it creates nothing. A zero fee
    // (the default) attempts no transfer at all — in particular no token
    // needs to be configured. The amount is added to the cumulative
    // protocol-fee counter (#261) since it is streamed to the same
    // recipient; a transfer failure aborts the whole creation.
    if config.creation_fee > 0 {
        let fee_token: Address = match &config.creation_fee_token {
            Some(token) => token.clone(),
            None => fail(
                &env,
                Error::BadParams,
                "create_circle_inner",
                None,
                Some(&creator),
            ),
        };
        token::Client::new(&env, &fee_token).transfer(
            &creator,
            &config.fee_recipient,
            &config.creation_fee,
        );
        let total_fees: i128 = env
            .storage()
            .instance()
            .get(&DataKey::TotalFees)
            .unwrap_or(0);
        env.storage()
            .instance()
            .set(&DataKey::TotalFees, &(total_fees + config.creation_fee));
    }

    if deposit > 0 {
        token::Client::new(&env, &token).transfer(
            &creator,
            env.current_contract_address(),
            &deposit,
        );
    }

    let circle = Circle {
        creator: creator.clone(),
        token,
        contribution,
        deposit,
        size,
        period_secs,
        grace_secs,
        status: CircleStatus::Open,
        started_at: 0,
        current_cycle: 0,
        slashed_total: 0,
        ended_at: 0,
        meta,
        start_at,
        auto_settle,
        randomize_order,
        keeper_reward_bps,
        max_misses,
        min_score,
        max_defaults,
        name,
        description,
        invite_only,
        invite_hash: None,
        carried_pot: 0,
        join_deadline,
        pot_per_cycle: 0,
        full_default_at: None,
        parent_circle_id: None,
        slash_bps,
        post_payout_lock_secs,
        dispute_window_secs,
    };
    storage::write_circle(&env, id, &circle);
    if auto_renew {
        storage::set_auto_renew(&env, id);
    }
    storage::write_members(&env, id, &vec![&env, creator.clone()]);
    storage::write_member(&env, id, &creator, &MemberState::new(deposit));
    let mut creator_stats = storage::read_member_stats(&env, &creator);
    creator_stats.circles_joined += 1;
    storage::write_member_stats(&env, &creator, &creator_stats);
    env.storage().instance().set(&DataKey::Count, &(id + 1));
    env.storage().persistent().set(&open_key, &(open_count + 1));
    extend_persistent(&env, &open_key);
    extend_instance(&env);
    events::create(&env, id, &creator);
    id
}

fn amount_for_bps(amount: i128, bps: u32) -> i128 {
    let denominator = BPS_DENOMINATOR as i128;
    (amount / denominator) * bps as i128 + (amount % denominator) * bps as i128 / denominator
}

pub(crate) fn create_renewed_circle(
    env: &Env,
    previous_id: u32,
    previous: &Circle,
    members: &Vec<Address>,
) -> u32 {
    let id: u32 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
    let next_count = id.checked_add(1).unwrap_or_else(|| {
        fail(
            env,
            Error::CircleCountOverflow,
            "create_renewed_circle",
            Some(previous_id),
            None,
        )
    });
    let now = env.ledger().timestamp();
    let creator = members.get_unchecked(0);
    let mut circle = previous.clone();
    circle.creator = creator.clone();
    circle.size = members.len();
    circle.status = CircleStatus::Active;
    circle.started_at = now;
    circle.start_at = now;
    circle.current_cycle = 0;
    circle.slashed_total = 0;
    circle.ended_at = 0;
    circle.carried_pot = 0;
    circle.join_deadline = None;

    let custom_order = storage::read_payout_order(env, previous_id);
    let mut next_custom_order = None;
    if let Some(order) = custom_order {
        let mut filtered_order = Vec::new(env);
        for member in order.iter() {
            if members.first_index_of(&member).is_some() {
                filtered_order.push_back(member);
            }
        }
        next_custom_order = Some(filtered_order);
    }

    let mut next_members = members.clone();
    if circle.randomize_order && next_custom_order.is_none() {
        let mut i = next_members.len();
        while i > 1 {
            i -= 1;
            let j = env.prng().gen_range::<u64>(0..=i as u64) as u32;
            let a = next_members.get_unchecked(i);
            let b = next_members.get_unchecked(j);
            next_members.set(i, b);
            next_members.set(j, a);
        }
    }

    storage::write_circle(env, id, &circle);
    storage::set_auto_renew(env, id);
    storage::set_renewal_parent(env, id, previous_id);
    storage::write_members(env, id, &next_members);
    for member in next_members.iter() {
        storage::write_member(env, id, &member, &MemberState::new(circle.deposit));
    }
    if let Some(order) = next_custom_order {
        storage::write_payout_order(env, id, &order);
    }
    env.storage().instance().set(&DataKey::Count, &next_count);
    extend_instance(env);

    let current = env.current_contract_address();
    events::create(env, id, &creator);
    for member in next_members.iter() {
        if member != creator {
            events::join(env, id, &member);
        }
    }
    events::start(env, id);

    let config = storage::read_config(env);
    let reputation = ReputationClient::new(env, &config.reputation);
    let mut prior = Vec::new(env);
    for member in members.iter() {
        reputation.record_co_memberships(&current, &member, &prior, &(id as u64));
        prior.push_back(member);
    }
    id
}

/// Shared implementation of `contribute` and `contribute_for` (#40):
/// `payer` authorises and funds the transfer, `member` is credited for the
/// current cycle. For `contribute` the two are the same address; for
/// `contribute_for`, `on_behalf` additionally emits the `contribfor` event
/// naming both.
fn contribute_inner(env: Env, circle_id: u32, payer: Address, member: Address, on_behalf: bool) {
    payer.require_auth();
    require_not_paused(&env);
    extend_instance(&env);
    let circle = storage::read_circle(&env, circle_id);
    validation::validate_circle_active(&circle, circle_id, &env);
    if env.ledger().timestamp() < circle.started_at {
        fail(
            &env,
            Error::NotStarted,
            "contribute_inner",
            Some(circle_id),
            Some(&member),
        );
    }
    let state = storage::read_member(&env, circle_id, &member);
    validation::validate_active_member(&state, circle_id, &member, &env);
    storage::bump_circle(&env, circle_id, &circle);
    storage::bump_member(&env, circle_id, &member, &circle);
    let paid = storage::is_paid_or_prepaid(&env, circle_id, circle.current_cycle, &member, &state);
    validation::validate_not_paid(paid, circle_id, &member, &env);
    token::Client::new(&env, &circle.token).transfer(
        &payer,
        env.current_contract_address(),
        &circle.contribution,
    );
    if let Some(bonus) = storage::read_early_bonus(&env, circle_id) {
        let cycle_start = circle
            .started_at
            .saturating_add(u64::from(circle.current_cycle).saturating_mul(circle.period_secs));
        let early_deadline = cycle_start.saturating_add(
            circle
                .period_secs
                .saturating_mul(u64::from(bonus.deadline_percent))
                / 100,
        );
        if env.ledger().timestamp() < early_deadline {
            let amount = amount_for_bps(circle.contribution, bonus.bonus_bps);
            if amount > 0 {
                let pool = storage::read_bonus_pool(&env, &circle.token);
                if pool < amount {
                    fail(
                        &env,
                        Error::BonusPoolInsufficient,
                        "contribute_inner",
                        Some(circle_id),
                        Some(&member),
                    );
                }
                token::Client::new(&env, &circle.token).transfer(
                    &env.current_contract_address(),
                    &member,
                    &amount,
                );
                storage::write_bonus_pool(&env, &circle.token, pool - amount);
                events::early_bonus(&env, circle_id, &member, amount, circle.current_cycle);
            }
        }
    }
    storage::write_default_streak(&env, circle_id, &member, 0);
    storage::write_paid(&env, circle_id, circle.current_cycle, &member, &circle);
    events::contrib(&env, circle_id, &member, circle.current_cycle);
    if on_behalf {
        events::contrib_for(&env, circle_id, &payer, &member, circle.current_cycle);
    }

    // Auto-settle: if the circle requested it, check whether every active
    // member has now paid and trigger settlement inline if so. The payer
    // is the keeper if it fires, as with a direct `contribute`. Members
    // whose current cycle was prepaid count as paid here too.
    if circle.auto_settle {
        let members = storage::read_members(&env, circle_id);
        let mut all_active_paid = true;
        for m in members.iter() {
            let st = storage::read_member(&env, circle_id, &m);
            if !st.is_active() {
                continue;
            }
            if !storage::is_paid_or_prepaid(&env, circle_id, circle.current_cycle, &m, &st) {
                all_active_paid = false;
                break;
            }
        }
        if all_active_paid {
            settlement::settle_cycle(env, circle_id, payer);
        }
    }
}

fn join_circle_inner(
    env: Env,
    circle_id: u32,
    member: Address,
    invite_code: Option<BytesN<32>>,
    referrer: Option<Address>,
) {
    member.require_auth();
    require_not_paused(&env);
    extend_instance(&env);
    let mut circle = storage::read_circle(&env, circle_id);
    validation::validate_circle_open(&circle, circle_id, &env);
    if circle
        .join_deadline
        .is_some_and(|deadline| env.ledger().timestamp() > deadline)
    {
        fail(
            &env,
            Error::JoinClosed,
            "join_circle_inner",
            Some(circle_id),
            Some(&member),
        );
    }
    let mut members = storage::read_members(&env, circle_id);
    validation::validate_not_member(&members, circle_id, &member, &env);
    validation::validate_not_full(&members, circle.size, circle_id, &env);

    if circle.invite_only {
        // Two ways in (#38): the creator's per-address allow-list (`invite`)
        // or a valid invite code whose hash the creator set. Either one
        // authorises the join; neither does is a rejection. The error names
        // the mechanism the creator actually configured: with a code hash
        // set, a missing/wrong code is `Unauthorized` (the original code
        // flow); with no code hash, only the allow-list can let someone in,
        // so an uninvited address is `NotInvited`.
        let invited = storage::is_invited(&env, circle_id, &member);
        let valid_code = match (&circle.invite_hash, &invite_code) {
            (Some(expected), Some(code)) => {
                env.crypto().sha256(&code.to_bytes()).to_bytes() == *expected
            }
            _ => false,
        };
        if !invited && !valid_code {
            if circle.invite_hash.is_some() {
                fail(
                    &env,
                    Error::Unauthorized,
                    "join_circle_inner",
                    Some(circle_id),
                    Some(&member),
                );
            }
            fail(
                &env,
                Error::NotInvited,
                "join_circle_inner",
                Some(circle_id),
                Some(&member),
            );
        }
        // An invitation is single-use: whichever way in was used, a later
        // rejoin after leaving needs a fresh invite (or a fresh code).
        if invited {
            storage::remove_invite(&env, circle_id, &member);
        }
    }

    // #39: optional reputation gate on recorded defaults. Read live from
    // the reputation contract at join time (never cached), so a default
    // recorded after the circle was created still counts. `Some(0)`
    // refuses anyone with a prior default; `None` (the default) imposes
    // no gate and the base layer stays open.
    if let Some(max) = circle.max_defaults {
        let config = storage::read_config(&env);
        let rep = ReputationClient::new(&env, &config.reputation);
        if rep.get_reputation(&member).defaulted > max {
            fail(
                &env,
                Error::TooManyDefaults,
                "join_circle_inner",
                Some(circle_id),
                Some(&member),
            );
        }
    }

    if let Some(min) = circle.min_score {
        let config = storage::read_config(&env);
        let rep = ReputationClient::new(&env, &config.reputation);
        if rep.get_score(&member) < min {
            fail(
                &env,
                Error::ScoreTooLow,
                "join_circle_inner",
                Some(circle_id),
                Some(&member),
            );
        }
    }

    if circle.deposit > 0 {
        token::Client::new(&env, &circle.token).transfer(
            &member,
            env.current_contract_address(),
            &circle.deposit,
        );
    }
    let config = storage::read_config(&env);
    let reputation = ReputationClient::new(&env, &config.reputation);
    reputation.record_co_memberships(
        &env.current_contract_address(),
        &member,
        &members,
        &(circle_id as u64),
    );
    members.push_back(member.clone());
    storage::write_members(&env, circle_id, &members);
    let member_state = match referrer {
        Some(referrer) => MemberState::new_with_referrer(circle.deposit, referrer),
        None => MemberState::new(circle.deposit),
    };
    storage::write_member(&env, circle_id, &member, &member_state);
    let mut join_stats = storage::read_member_stats(&env, &member);
    join_stats.circles_joined += 1;
    storage::write_member_stats(&env, &member, &join_stats);
    events::join(&env, circle_id, &member);

    if members.len() == circle.size {
        circle.status = CircleStatus::Active;
        let now = env.ledger().timestamp();
        circle.started_at = core::cmp::max(now, circle.start_at);
        if circle.randomize_order {
            let n = members.len();
            let mut i = n;
            while i > 1 {
                i -= 1;
                let j = env.prng().gen_range::<u64>(0..=i as u64) as u32;
                let a = members.get_unchecked(i);
                let b = members.get_unchecked(j);
                members.set(i, b);
                members.set(j, a);
            }
            storage::write_members(&env, circle_id, &members);
        }
        events::start(&env, circle_id);
        // #233: dedicated activation event carrying the effective start
        // time and member count at activation, so an indexer can record
        // the Open -> Active transition without polling.
        events::activated(&env, circle_id, circle.started_at, members.len());
        // #345: bump the active-circle metrics counter.
        metrics::circle_activated(&env);
        let open_key = DataKey::OpenCircles(circle.creator.clone());
        let open_count: u32 = env.storage().persistent().get(&open_key).unwrap_or(0);
        if open_count > 0 {
            env.storage().persistent().set(&open_key, &(open_count - 1));
            extend_persistent(&env, &open_key);
        }
    }
    storage::write_circle(&env, circle_id, &circle);
    // The first cycle starts now: members who never contribute must still be
    // live when it settles.
    if circle.status == CircleStatus::Active {
        storage::bump_cycle(&env, circle_id, &circle, &members);
    }
}

mod test;

#[cfg(test)]
mod test_dispute;

#[cfg(test)]
mod test_issue_268_272;

#[cfg(test)]
mod test_issue_272_referral;

#[cfg(test)]
mod test_issues_34_35_36_37;

#[cfg(test)]
mod test_report_failure;

#[cfg(test)]
mod test_utils;

mod test_invariants;

mod test_accounting;

mod test_reputation;

mod test_cost;

mod test_admin_upgrade;

mod test_views;

mod test_events;

#[cfg(test)]
mod test_metrics;

#[cfg(test)]
mod test_issues_22_23_24_25;

mod test_paid_ttl;

mod test_limits;

mod test_features;

mod test_issues_217_218_223_224;
mod test_issues_225_227_228;

mod test_issues_237_238_239_240;

#[cfg(test)]
mod test_issues_219_220_221_222;

#[cfg(test)]
mod test_issues_233_234_235_236;

#[cfg(test)]
mod test_issues_38_39_40_41;

#[cfg(test)]
mod test_issue_344;
#[cfg(test)]
mod test_issues_26_27_28_29;
#[cfg(test)]
mod test_token_auth;

#[cfg(test)]
mod test_issue_357;

#[cfg(test)]
mod test_social_graph;

#[cfg(test)]
mod test_recurrence;

#[cfg(test)]
mod test_issue_342;

#[cfg(test)]
mod test_issue_358;

#[cfg(test)]
mod test_issue_359;

#[cfg(test)]
mod test_issue_360;
