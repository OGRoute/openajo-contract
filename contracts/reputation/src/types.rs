use soroban_sdk::{contracttype, Address};

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// Admin address — manages the reporter allow-list. Instance storage.
    Admin,
    /// Proposed next admin awaiting acceptance — instance storage.
    PendingAdmin,
    /// Configured record TTL in ledgers, applied to reputation records on
    /// write and on read-refresh. Absent = the default long TTL window.
    /// Instance storage.
    RecordTtl,
    /// Contracts allowed to report outcomes. Persistent storage.
    Reporter(Address),
    /// Legacy member reputation (v1, no timestamps). Persistent storage.
    Rep(Address),
    /// Member reputation with timestamps (v2). Persistent storage.
    RepV2(Address),
    /// Number of history records written for a member (#226). Absent = 0.
    /// Persistent storage.
    HistLen(Address),
    /// One history record by (member, 0-based index) in insertion order
    /// (#226). Persistent storage.
    HistRec(Address, u32),
    Decay,
    Weighted(Address),
    StakeConfig,
    Stake(Address),
    /// Public key used to verify externally signed reputation attestations.
    AttestorKey,
    /// Attestation lifetime in seconds. Absent = one day.
    AttestationTtl,
    /// Configurable score thresholds for Silver and Gold tiers.
    TierThresholds,
    /// Last tier observed for a member, used to publish tier-change events.
    MemberTier(Address),
    /// Number of addresses in a member's social-graph adjacency list.
    CoMemberCount(Address),
    /// One member in an adjacency list, keyed by zero-based position.
    CoMemberAt(Address, u32),
    /// Whether an adjacency entry already exists.
    CoMemberIndex(Address, Address),
    /// Number of circles shared by an ordered pair.
    SharedCircles(Address, Address),
    /// Idempotency marker for a reporter/context/member pair.
    ReportedCoMembership(Address, u64, Address, Address),
}

/// Which outcome a [`ReputationRecord`] records.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// A cleanly completed circle, from `report_completion`.
    Completed,
    /// A default, from `report_default`.
    Defaulted,
}

/// One recorded outcome, appended on every report so a member's history can
/// be read back in order instead of only as counters (#226).
///
/// `correct` does not append a record: it fixes the aggregate counters in
/// [`Reputation`], so after a correction the history and the counters can
/// legitimately disagree.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReputationRecord {
    pub outcome: Outcome,
    /// The reporting circle's id (0 when the reporter has none).
    pub context: u64,
    /// Ledger timestamp (seconds) when the outcome was reported.
    pub at: u64,
}

/// Legacy record shape, kept for in-place migration when `get_reputation` reads
/// a `Rep` key that has not yet been upgraded.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReputationV1 {
    pub completed: u32,
    pub defaulted: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reputation {
    pub completed: u32,
    pub defaulted: u32,
    /// Unix timestamp (seconds) of the most recent completion, or `None`.
    pub last_completed_at: Option<u64>,
    /// Unix timestamp (seconds) of the most recent default, or `None`.
    pub last_defaulted_at: Option<u64>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttestationPayload {
    /// Domain separator: the reputation contract that issued this payload.
    pub contract: Address,
    pub member: Address,
    pub score: u32,
    pub issued_at: u64,
    pub expires_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReputationAttestation {
    pub payload: AttestationPayload,
    pub signature: soroban_sdk::BytesN<64>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReputationTier {
    Bronze,
    Silver,
    Gold,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TierThresholds {
    pub silver: u32,
    pub gold: u32,
}

impl From<ReputationV1> for Reputation {
    fn from(v1: ReputationV1) -> Self {
        Reputation {
            completed: v1.completed,
            defaulted: v1.defaulted,
            last_completed_at: None,
            last_defaulted_at: None,
        }
    }
}
